"""The search must not turn failed Python evaluations into training labels."""

import json
import os
import subprocess
import sys
import unittest
from pathlib import Path

import numpy as np
import swb_core as sc


DECK = [
    10001110, 10001120, 10001130, 10001210, 10002110, 10002120, 10002210,
    10101110, 10101120, 10101310, 10102110, 10102310, 10103110, 10103310,
] * 3
SPECS = [(DECK[:40], 2, DECK[:40], 2, seed, 0) for seed in range(2)]
SPEC = json.dumps({
    "turn": 9, "first": 0,
    "me": {"class_id": 2, "hp": 16, "pp": 6, "max_pp": 6, "turns_started": 5,
           "hand": [10001110, 10001130, 10001210], "deck": DECK[:10]},
    "opp": {"class_id": 2, "hp": 19, "turns_started": 4, "deck_count": 8},
})


def teacher():
    t = sc.Teacher(worlds=2, beam=3, per_root=1, max_depth=4, node_cap=24, reply=False, lethal_budget=4)
    t.set_belief("pool", {2: DECK})
    return t


class EvalFailure(Exception):
    pass


class Callback:
    def __init__(self, cap=8):
        self.obs = np.zeros(cap * 896, np.uint8)
        self.val = np.zeros(cap, np.float32)
        self.logits = np.zeros(cap * sc.ACTION_SIZE, np.float32)
        self.failure = None
        self.calls = 0

    def __call__(self, n):
        self.calls += 1
        self.val[:n].fill(0.25)
        self.logits[:n * sc.ACTION_SIZE].fill(0)
        if self.failure:
            self.failure()

    def bind(self, t, legacy=False):
        if legacy:
            t.set_evaluator(self, self.obs, self.val)
        else:
            t.set_net(sc.NetServer(self, self.obs, self.val, self.logits, 2, 100), prior_k=1)


def search(t, path):
    if path == "game":
        return sc.m1_search_game(t, sc.live_position(SPEC), worlds=2, threads=2)
    if path == "batch":
        return sc.m1_search_batch(t, [(SPEC, 11)] * 6, worlds=2, threads=2)
    if path == "match":
        return sc.play_match(SPECS, t, t, 2)
    if path == "generate":
        return sc.generate(SPECS, [t], 2, 11)
    return getattr(t, path)(sc.live_position(SPEC))


class TestEvalErrors(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sc.load_bundle(str(Path(__file__).resolve().parents[1] / "data/bundle.json"))

    def test_selftest_rejects_wrong_extension_and_missing_directory(self):
        root = Path(__file__).resolve().parents[1]
        cmd = [sys.executable, "-B", str(root / "tools/selftest.py"), "--module-dir"]
        for directory, options, expected in (
            (root / "data", [], "refusing"),
            (Path(sc.__file__).resolve().parent, ["--expected-sha256", "0" * 64], "SHA-256 mismatch"),
        ):
            env = dict(os.environ, PYTHONPATH=str(Path(sc.__file__).resolve().parent))
            result = subprocess.run([*cmd, str(directory), *options], env=env, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(expected, result.stderr)

    def test_entry_points_require_loaded_bundle(self):
        mod_dir = str(Path(sc.__file__).resolve().parent)
        env = dict(os.environ)
        env["PYTHONPATH"] = mod_dir + (os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else "")
        code = (
            "import swb_core as sc\n"
            "for fn, args in (\n"
            "    (sc.scenario, ('{}',)),\n"
            "    (sc.live_position, ('{}',)),\n"
            "    (sc.loaded_bundle_sha256, ()),\n"
            "    (sc.obs_v4_vocab_json, ()),\n"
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

    def test_callback_failure_stops_work_and_next_call_recovers(self):
        for path in ("game", "batch", "act", "analyze", "match", "generate"):
            for legacy in ((False,) if path in ("game", "batch") else (False, True)):
                with self.subTest(path=path, legacy=legacy):
                    t, cb = teacher(), Callback()
                    cb.bind(t, legacy)

                    def fail():
                        if cb.calls == 1:
                            raise EvalFailure("failed first batch")

                    cb.failure = fail
                    with self.assertRaisesRegex(EvalFailure, "failed first batch"):
                        search(t, path)
                    self.assertEqual(cb.calls, 1)
                    cb.failure = None
                    self.assertIsNotNone(search(t, path))
                    self.assertGreater(cb.calls, 1)

    def test_failure_in_a_later_chunk_discards_the_entire_request(self):
        t, cb = teacher(), Callback(cap=1)
        cb.bind(t)

        def fail():
            if cb.calls == 3:
                raise EvalFailure("third chunk")

        cb.failure = fail
        with self.assertRaisesRegex(EvalFailure, "third chunk"):
            search(t, "batch")
        self.assertEqual(cb.calls, 3)

    def test_stale_outputs_do_not_count_as_fresh_predictions(self):
        class Partial(Callback):
            missing = None

            def __call__(self, n):
                if self.calls != 1 or self.missing is None:
                    return super().__call__(n)
                self.calls += 1
                self.val[:n - (self.missing == "val")].fill(-.75)
                self.logits[:n * sc.ACTION_SIZE - (self.missing == "logits")].fill(-.5)

        for field, path, legacy in (("val", "analyze", True), ("val", "analyze", False),
                                    ("logits", "batch", False), ("val", "generate", False)):
            with self.subTest(field=field, path=path, legacy=legacy):
                t, cb = teacher(), Partial(cap=1)
                cb.missing = field
                cb.bind(t, legacy)
                with self.assertRaisesRegex(FloatingPointError, field):
                    search(t, path)
                self.assertEqual(cb.calls, 2)
                cb.missing = None
                self.assertIsNotNone(search(t, path))

    def test_invalid_win_value_keeps_the_original_server(self):
        t, old, new = teacher(), Callback(), Callback()
        old.bind(t)
        other = sc.NetServer(new, new.obs, new.val, new.logits)
        for win in (0., -1.):
            with self.assertRaisesRegex(ValueError, "win_value"):
                t.set_net(other, win_value=win)
            with self.assertRaisesRegex(ValueError, "win_value"):
                t.set_evaluator(new, new.obs, new.val, win_value=win)
        self.assertIsNotNone(search(t, "batch"))
        self.assertGreater(old.calls, 0)
        self.assertEqual(new.calls, 0)

    def test_output_aliases_are_rejected_even_without_a_mask(self):
        cb = Callback()
        with self.assertRaisesRegex(ValueError, "logits_buf"):
            sc.NetServer(cb, cb.obs, cb.logits[:8], cb.logits)
        with self.assertRaisesRegex(ValueError, "val_buf"):
            teacher().set_evaluator(cb, cb.obs, cb.obs.view(np.float32)[:8])

    def test_non_finite_outputs_are_errors(self):
        for field in ("val", "logits"):
            for bad in (np.nan, np.inf, -np.inf):
                with self.subTest(field=field, bad=bad):
                    t, cb = teacher(), Callback()
                    cb.bind(t)
                    cb.failure = lambda: getattr(cb, field).__setitem__(0, bad)
                    with self.assertRaisesRegex(FloatingPointError, field):
                        search(t, "game")

    def test_same_server_cannot_be_started_again_from_callback(self):
        t, cb = teacher(), Callback()
        cb.bind(t)

        def nested():
            if cb.calls == 1:
                with self.assertRaisesRegex(RuntimeError, "already in use"):
                    search(t, "batch")

        cb.failure = nested
        self.assertEqual(len(search(t, "batch")), 6)

    def test_independent_value_only_callbacks_remain_supported(self):
        t1, t2, one, two = teacher(), teacher(), Callback(), Callback()
        one.bind(t1, True)
        two.bind(t2, True)
        results = sc.play_match(SPECS, t1, t2, 2)
        self.assertTrue(all(r["error"] is None for r in results), results)
        self.assertTrue(one.calls and two.calls)

    def test_empty_teacher_pool_cannot_produce_an_empty_training_batch(self):
        with self.assertRaisesRegex(ValueError, "teacher"):
            sc.generate(SPECS, [], 2, 11)
        with self.assertRaisesRegex(ValueError, "teacher"):
            sc.generate(SPECS, [teacher()] * 257, 2, 11)

    def test_zero_depth_choice_has_no_fake_scores(self):
        spec = json.loads(SPEC)
        spec["me"]["hand"] = [10001110, 10021310, 10521310, 10002210, 10521310]
        spec["opp"]["board"] = [{"kind": "unit", "card": 10001130, "atk": 4, "hp": 8}]
        game = sc.live_position(json.dumps(spec))
        game.step(3)
        self.assertEqual(game.legal_actions(), [45, 46])
        for depth in (0, 1):
            t = sc.Teacher(worlds=1, reply=False, max_depth=depth, lethal_budget=0)
            t.set_belief("pool", {2: DECK})
            result = t.analyze(game)
            self.assertIn(result["action"], game.legal_actions())
            self.assertEqual(len(result["q"]), 0 if depth == 0 else 2)
            self.assertTrue(all(np.isfinite(q) for _, q in result["q"]))

    def test_unscored_legal_actions_cannot_outrank_the_teacher(self):
        t, cb = teacher(), Callback(128)
        cb.bind(t)
        for prior in (1, 3):
            with self.subTest(prior=prior):
                t.prior_k = prior
                batch = sc.generate(SPECS * 2, [t], 2, 11)
                n = batch["n"]
                self.assertGreater(n, 0)
                self.assertTrue(all(r[3] is None and not r[1] for r in batch["results"]))
                actions = batch["action"]
                legal = batch["mask"].reshape(n, sc.ACTION_SIZE).astype(bool)
                q = batch["q"].reshape(n, sc.ACTION_SIZE)
                rows = np.arange(n)
                np.testing.assert_array_equal(q[rows, actions], batch["value"])
                np.testing.assert_array_equal(np.where(legal, q, -np.inf).max(1), batch["value"])
                scored = batch["q_mask"].reshape(n, sc.ACTION_SIZE).astype(bool)
                self.assertTrue(scored[rows, actions].all())
                self.assertTrue((legal & ~scored).any())
                self.assertFalse((scored & ~legal).any())
                self.assertTrue((q[~legal] == 0).all())
                self.assertTrue((q[legal & ~scored] == -1).all())
                self.assertTrue(np.isfinite(q).all())


if __name__ == "__main__":
    unittest.main()
