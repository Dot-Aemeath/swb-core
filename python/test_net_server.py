"""Wave 1.5 parity tests: describe_action (legal + illegal vs Rust), NetServer, Teacher & M1 validation.

Ports the NetServer / evaluation error / mask contracts from Rust's
tests/test_eval_errors.py and tests/test_net_masks.py, plus full illegal-action
describe_action parity vs swb_core.
"""
from __future__ import annotations

import concurrent.futures
import json
import os
import random
import subprocess
import sys
import threading
import unittest
from pathlib import Path

import numpy as np

import swb_native as sn
from swb_search import _with_servers

try:
    import swb_core as _rust_mod
except ImportError:
    _rust_mod = None


def _is_winter() -> bool:
    return os.environ.get("SWB_BLOOD_BUILD", "") == "winter"


def _rust():
    if _rust_mod is None or _is_winter():
        return None
    return _rust_mod


class EvalFailure(Exception):
    pass


class Callback:
    def __init__(self, cap=8, width=896, with_mask=False):
        self.cap = cap
        self.width = width
        self.obs = np.zeros(cap * width, np.uint8)
        self.val = np.zeros(cap, np.float32)
        self.logits = np.zeros(cap * sn.ACTION_SIZE, np.float32)
        self.mask = np.full(cap * sn.ACTION_SIZE, 255, np.uint8) if with_mask else None
        self.failure = None
        self.calls = 0
        self.captured = []

    def server(self, min_rows=2, max_wait_us=500):
        return sn.NetServer(
            self,
            self.obs,
            self.val,
            self.logits,
            min_rows=min_rows,
            max_wait_us=max_wait_us,
            obs_size=self.width,
            mask_buf=self.mask,
        )

    def __call__(self, n):
        self.calls += 1
        # Verify NaN poisoning happened before callback entry
        assert np.isnan(self.val[:n]).all(), "val_buf not NaN-poisoned before callback"
        assert np.isnan(self.logits[: n * sn.ACTION_SIZE]).all(), "logits_buf not NaN-poisoned"
        if self.mask is not None:
            rows = self.obs[: n * self.width].reshape(n, self.width)
            masks = self.mask[: n * sn.ACTION_SIZE].reshape(n, sn.ACTION_SIZE)
            for row, mask in zip(rows, masks):
                self.captured.append((row.tobytes(), np.flatnonzero(mask).tolist()))
            self.mask.fill(255)
        self.val[:n].fill(0.25)
        self.logits[: n * sn.ACTION_SIZE].fill(-0.125)
        if self.failure:
            self.failure()


class DescribeIllegalParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sn.load_bundle(sn.BUNDLE_PATH)
        r = _rust()
        if r is not None:
            r.load_bundle(str(sn.BUNDLE_PATH))
        cls.decks = {}
        for leader in (1, 2, 3):
            pool = [c["id"] for c in sn._index if c["collectible"] and c["class_id"] in (0, leader)]
            cls.decks[leader] = (pool * 3)[:40]

    def test_describe_action_illegal_and_legal_parity(self):
        r = _rust()
        d1, d2 = self.decks[1], self.decks[2]
        bg = sn.new_game(d1, 1, d2, 2, 42, 0)
        rg = r.new_game(d1, 1, d2, 2, 42, 0) if r is not None else None

        # Negative and >u64 raise OverflowError
        for bad in (-1, -100, 1 << 64):
            with self.assertRaises(OverflowError):
                sn.describe_action(bg, bad)

        probe_actions = (0, 1, 8, 9, 10, 11, 39, 40, 44, 45, 50, 60, 61, 62, 63, 70, 78, 79, 80, 105, 106, 110, 111, 112, 999)

        # Mulligan phase (all legal & illegal actions)
        for a in probe_actions:
            b_desc = sn.describe_action(bg, a)
            parsed = json.loads(b_desc)
            self.assertIn("type", parsed)
            if rg is not None:
                self.assertEqual(b_desc, r.describe_action(rg, a), ("mulligan", a))

        # Step through opening and several turns, checking all 112 + out-of-range actions
        rng = random.Random(1234)
        for step in range(40):
            if bg.terminated:
                break
            legal = bg.legal_actions()
            check_set = sorted(set(probe_actions) | set(legal))
            for a in check_set:
                b_desc = sn.describe_action(bg, a)
                if rg is not None:
                    self.assertEqual(b_desc, r.describe_action(rg, a), (step, a))
            move = rng.choice(legal[1:] if len(legal) > 1 and legal[0] == 0 else legal)
            bg.step(move)
            if rg is not None:
                rg.step(move)


class NetServerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sn.load_bundle(sn.BUNDLE_PATH)

    def test_entry_points_require_loaded_bundle(self):
        py_dir = str(Path(__file__).resolve().parent)
        env = dict(os.environ, PYTHONPATH=py_dir)
        code = (
            "import swb_native as sc\n"
            "for fn, args in (\n"
            "    (sc.scenario, ('{}',)),\n"
            "    (sc.live_position, ('{}',)),\n"
            "    (sc.loaded_bundle_sha256, ()),\n"
            "    (sc.obs_v4_vocab_json, ()),\n"
            "    (sc.Teacher, ()),\n"
            "):\n"
            "    try:\n"
            "        fn(*args)\n"
            "    except RuntimeError as e:\n"
            "        assert 'load_bundle' in str(e), (fn.__name__, str(e))\n"
            "    else:\n"
            "        raise AssertionError(f'{fn.__name__} did not raise RuntimeError')\n"
        )
        res = subprocess.run([sys.executable, "-B", "-c", code], env=env, capture_output=True, text=True)
        self.assertEqual(res.returncode, 0, res.stderr or res.stdout)

    def test_buffer_validation_and_aliasing_rejected(self):
        cb = Callback(cap=8, width=1024, with_mask=True)
        # Non-callable
        with self.assertRaisesRegex(ValueError, "callable"):
            sn.NetServer(123, cb.obs, cb.val, cb.logits, obs_size=1024)
        # Bad obs_size
        with self.assertRaisesRegex(ValueError, "obs_size"):
            sn.NetServer(cb, cb.obs, cb.val, cb.logits, obs_size=512)
        # Output aliasing even without mask (matches test_eval_errors.py)
        with self.assertRaisesRegex(ValueError, "logits_buf"):
            sn.NetServer(cb, cb.obs, cb.logits[:8], cb.logits, obs_size=1024)
        with self.assertRaisesRegex(ValueError, "val_buf"):
            sn.Teacher().set_evaluator(cb, cb.obs, cb.obs.view(np.float32)[:8], obs_size=1024)
        # Bad mask storage (matches test_net_masks.py)
        readonly = cb.mask.view()
        readonly.flags.writeable = False
        for invalid in (cb.mask[::2], readonly, cb.mask[: sn.ACTION_SIZE - 1], cb.obs[: sn.ACTION_SIZE]):
            with self.assertRaises(ValueError):
                sn.NetServer(cb, cb.obs, cb.val, cb.logits, 1, 0, 1024, mask_buf=invalid)

    def test_multithread_batching_chunking_and_mask_order(self):
        for width in (896, 1024, 1792):
            with self.subTest(width=width):
                cb = Callback(cap=3, width=width, with_mask=True)
                srv = cb.server(min_rows=4, max_wait_us=2000)

                def work():
                    def worker(tid):
                        obs = np.full((2, width), tid + 1, np.uint8)
                        msk = np.zeros((2, sn.ACTION_SIZE), np.uint8)
                        msk[0, tid] = 1
                        msk[1, tid + 10] = 1
                        res = srv._submit(obs.ravel(), msk.ravel(), 2)
                        assert res is not None
                        v, lg = res
                        assert v.shape == (2,) and np.all(v == 0.25)
                        assert lg.shape == (2 * sn.ACTION_SIZE,) and np.all(lg == -0.125)
                        return tid

                    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
                        return sorted(ex.map(worker, range(4)))

                out = srv._serve(work)
                self.assertEqual(out, [0, 1, 2, 3])
                st = srv.stats()
                self.assertEqual(st["rows"], 8)
                self.assertEqual(st["requests"], 4)
                self.assertGreaterEqual(st["calls"], 3)  # cap=3 chunks 8 rows into >=3 calls
                self.assertLessEqual(st["max_rows"], 3)
                # Every submitted (obs, mask) pair stayed paired in row order
                for row_bytes, legal in cb.captured:
                    tid = row_bytes[0] - 1
                    self.assertIn(legal, ([tid], [tid + 10]))

    def test_callback_failure_non_finite_stale_and_recovery(self):
        # 1. Callback exception stops work cleanly without deadlock and next call recovers
        cb = Callback(cap=2, width=896)
        srv = cb.server(min_rows=1, max_wait_us=100)

        def fail_first():
            if cb.calls == 1:
                raise EvalFailure("failed first batch")

        cb.failure = fail_first
        obs = np.zeros(896, np.uint8)
        with self.assertRaisesRegex(EvalFailure, "failed first batch"):
            srv._serve(lambda: srv._submit(obs, None, 1))
        self.assertEqual(cb.calls, 1)
        cb.failure = None
        v, lg = srv._serve(lambda: srv._submit(obs, None, 1))
        self.assertEqual(float(v[0]), 0.25)
        self.assertEqual(lg.shape, (sn.ACTION_SIZE,))

        # 2. Failure in later chunk discards entire request (cap=1, n=3, fail on 3rd chunk)
        cb2 = Callback(cap=1, width=896)
        srv2 = cb2.server(min_rows=1, max_wait_us=100)
        cb2.failure = lambda: (_ for _ in ()).throw(EvalFailure("third chunk")) if cb2.calls == 3 else None
        obs3 = np.zeros(3 * 896, np.uint8)
        with self.assertRaisesRegex(EvalFailure, "third chunk"):
            srv2._serve(lambda: srv2._submit(obs3, None, 3))
        self.assertEqual(cb2.calls, 3)

        # 3. Non-finite val/logits raise FloatingPointError
        for field in ("val", "logits"):
            for bad in (np.nan, np.inf, -np.inf):
                with self.subTest(field=field, bad=bad):
                    cb3 = Callback(cap=2, width=896)
                    srv3 = cb3.server(min_rows=1, max_wait_us=100)
                    cb3.failure = lambda f=field, b=bad: getattr(cb3, f).__setitem__(0, b)
                    with self.assertRaisesRegex(FloatingPointError, field):
                        srv3._serve(lambda: srv3._submit(obs, None, 1))

        # 4. Stale outputs cannot satisfy NaN poisoning
        class Partial:
            def __init__(self, miss):
                self.obs = np.zeros(896, np.uint8)
                self.val = np.full(1, 0.5, np.float32)
                self.logits = np.full(sn.ACTION_SIZE, 0.5, np.float32)
                self.miss = miss
                self.calls = 0

            def __call__(self, n):
                self.calls += 1
                if self.miss != "val":
                    self.val[:n].fill(0.1)
                if self.miss != "logits":
                    self.logits[: n * sn.ACTION_SIZE].fill(0.1)

        for miss in ("val", "logits"):
            p = Partial(miss)
            srv_p = sn.NetServer(p, p.obs, p.val, p.logits, min_rows=1, max_wait_us=100)
            with self.assertRaisesRegex(FloatingPointError, miss):
                srv_p._serve(lambda: srv_p._submit(obs, None, 1))

        # 5. Re-entrancy from inside callback raises RuntimeError("already in use")
        cb4 = Callback(cap=2, width=896)
        srv4 = cb4.server(min_rows=1, max_wait_us=100)
        nested_caught = []

        def nested():
            if cb4.calls == 1:
                try:
                    srv4._serve(lambda: None)
                except RuntimeError as e:
                    nested_caught.append(str(e))

        cb4.failure = nested
        srv4._serve(lambda: srv4._submit(obs, None, 1))
        self.assertEqual(len(nested_caught), 1)
        self.assertIn("already in use", nested_caught[0])

    def test_with_servers_rules(self):
        cb1, cb2 = Callback(), Callback()
        s1, s2 = cb1.server(), cb2.server()
        # Two distinct policy NetServers rejected
        with self.assertRaisesRegex(ValueError, "share one NetServer"):
            _with_servers([s1, s2], lambda: None)
        # Same NetServer twice (self-play) accepted
        self.assertEqual(_with_servers([s1, s1], lambda: 42), 42)
        # Two independent value-only servers accepted
        v1 = sn.NetServer._value_only(lambda n: cb1.val[:n].fill(0.0), cb1.obs, cb1.val)
        v2 = sn.NetServer._value_only(lambda n: cb2.val[:n].fill(0.0), cb2.obs, cb2.val)
        self.assertEqual(_with_servers([v1, v2], lambda: 99), 99)

    def test_teacher_validation_and_belief_packing(self):
        t = sn.Teacher(worlds=2, reply=False)
        cb_old, cb_new = Callback(), Callback()
        old_srv = cb_old.server()
        new_srv = cb_new.server()
        t.set_net(old_srv)
        # Invalid win_value preserves original server
        for win in (0.0, -1.0, float("nan")):
            with self.assertRaisesRegex(ValueError, "win_value"):
                t.set_net(new_srv, win_value=win)
            with self.assertRaisesRegex(ValueError, "win_value"):
                t.set_evaluator(cb_new, cb_new.obs, cb_new.val, win_value=win)
        self.assertIs(t._server, old_srv)

        # Arch prior & allowed_ids validation (matches test_m1_public.py)
        allowed = [c["card_id"] for c in sn._table.cards if c["is_collectible"] and c["class_id"] in (0, 2)][:45]
        entries = [(allowed[:40], 0.0, [allowed[40]], [1.0])]
        t.set_belief("arch", {2: {"entries": entries, "alpha": 0.0, "allowed_ids": allowed}})
        for bad_alpha in (float("nan"), float("inf"), -0.01):
            with self.assertRaisesRegex(ValueError, "alpha"):
                t.set_belief("arch", {2: {"entries": entries, "alpha": bad_alpha}})
        with self.assertRaisesRegex(ValueError, "allowed_ids"):
            t.set_belief("arch", {2: {"entries": entries, "allowed_ids": []}})
        # Non-public belief rejected by m1_search_batch
        t.set_belief("oracle")
        with self.assertRaisesRegex(ValueError, "public belief"):
            sn.m1_search_batch(t, [])
        # generate teacher count bounds
        with self.assertRaisesRegex(ValueError, "teacher"):
            sn.generate([], [], 2, 11)
        with self.assertRaisesRegex(ValueError, "teacher"):
            sn.generate([], [t] * 257, 2, 11)


if __name__ == "__main__":
    unittest.main()
