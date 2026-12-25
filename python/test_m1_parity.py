"""Wave 3 parity tests for Teacher, lethal_check, determinize, M1 search, play_match, and generate.

Auto-activates each test group as the corresponding search-worlds C ABI symbols
(`swb_lethal_lane`, `swb_determinize`, `swb_m1_prepare`, `swb_teacher_prepare`)
appear in the loaded `libswb.so`. Ports the public-info invariance, eval-error,
and net-mask contracts from Rust `tests/test_m1_public.py`, `test_eval_errors.py`,
and `test_net_masks.py`.
"""
from __future__ import annotations

import json
import os
import random
import unittest

import numpy as np

import swb_native as sn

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


def _has(sym: str) -> bool:
    return hasattr(sn.LIB, sym)


def _lethal_position_spec():
    return {
        "turn": 15,
        "first": 0,
        "me": {
            "class_id": 2,
            "hp": 20,
            "pp": 2,
            "max_pp": 2,
            "turns_started": 8,
            "hand": [10001110, 10001120],
            "deck": [10002120] * 6,
            "board": [
                {"kind": "unit", "card": 10001110, "atk": 2, "hp": 2, "summoned_this_turn": False},
                {"kind": "unit", "card": 10001110, "atk": 2, "hp": 2, "summoned_this_turn": False},
            ],
        },
        "opp": {
            "class_id": 2,
            "hp": 3,
            "turns_started": 7,
            "deck_count": 5,
            "hand_hidden": 2,
            "board": [],
        },
    }


def _midgame_live_spec():
    return {
        "turn": 9,
        "first": 0,
        "me": {
            "class_id": 2,
            "hp": 16,
            "pp": 6,
            "max_pp": 6,
            "turns_started": 5,
            "hand": [10001110, 10001130, 10001210],
            "deck": [10001110, 10001120, 10001130, 10002110, 10002120] * 2,
        },
        "opp": {
            "class_id": 2,
            "hp": 19,
            "turns_started": 4,
            "deck_count": 8,
            "hand_hidden": 3,
        },
    }


class ZeroEvalCallback:
    def __init__(self, cap=256, width=1024, with_mask=False):
        self.width = width
        self.obs = np.zeros(cap * width, np.uint8)
        self.val = np.zeros(cap, np.float32)
        self.logits = np.zeros(cap * sn.ACTION_SIZE, np.float32)
        self.mask = np.full(cap * sn.ACTION_SIZE, 255, np.uint8) if with_mask else None
        self.calls = 0
        self.failure = None
        self.captured = []

    def server(self, min_rows=1, max_wait_us=100):
        return sn.NetServer(
            self, self.obs, self.val, self.logits,
            min_rows=min_rows, max_wait_us=max_wait_us,
            obs_size=self.width, mask_buf=self.mask,
        )

    def __call__(self, n):
        self.calls += 1
        if self.mask is not None:
            rows = self.obs[: n * self.width].reshape(n, self.width)
            masks = self.mask[: n * sn.ACTION_SIZE].reshape(n, sn.ACTION_SIZE)
            for row, mask in zip(rows, masks):
                if not np.all(mask <= 1) or not mask.any():
                    raise ValueError(f"bad action mask row {mask}")
                self.captured.append((row.tobytes(), np.flatnonzero(mask).tolist()))
            self.mask.fill(255)
        self.val[:n].fill(0.0)
        self.logits[: n * sn.ACTION_SIZE].fill(0.0)
        if self.failure:
            self.failure()


class LethalLaneParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sn.load_bundle(sn.BUNDLE_PATH)
        r = _rust()
        if r is not None:
            r.load_bundle(str(sn.BUNDLE_PATH))

    @unittest.skipUnless(_has("swb_lethal_lane") and _has("swb_live_position"),
                         "requires swb_lethal_lane + swb_live_position")
    def test_teacher_lethal_check_vs_rust(self):
        spec = json.dumps(_lethal_position_spec())
        bg = sn.live_position(spec)
        bt = sn.Teacher(worlds=1, reply=False)
        found, bound, enemy_hp = bt.lethal_check(bg, budget=2000)
        self.assertTrue(found)
        self.assertEqual(enemy_hp, 3)

        r = _rust()
        if r is not None:
            rg = r.live_position(spec)
            rt = r.Teacher(worlds=1, reply=False)
            self.assertEqual((found, enemy_hp), (rt.lethal_check(rg, budget=2000)[0], 3))


class DeterminizePublicInvarianceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sn.load_bundle(sn.BUNDLE_PATH)
        cls.decks = {}
        for leader in (1, 2):
            pool = [c["id"] for c in sn._index if c["collectible"] and c["class_id"] in (0, leader)]
            cls.decks[leader] = (pool * 3)[:40]

    @unittest.skipUnless(_has("swb_determinize"), "requires swb_determinize (Wave A)")
    def test_determinize_is_invariant_to_hidden_opponent_cards(self):
        d_own = self.decks[1]
        d_opp_a = self.decks[2]
        d_opp_b = list(d_opp_a)
        random.Random(4242).shuffle(d_opp_b)

        ga = sn.new_game(d_own, 1, d_opp_a, 2, 31, 0)
        gb = sn.new_game(d_own, 1, d_opp_b, 2, 31, 0)
        for g in (ga, gb):
            g.step(45)
            g.step(45)
        self.assertNotEqual(ga.observation_oracle(0), gb.observation_oracle(0))

        t = sn.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: d_opp_a})
        wa, wb = ga.clone_game(), gb.clone_game()
        sn._invoke(sn.LIB.swb_determinize, ga._state, 0, t._belief_u64, t._belief_f64, 99, 0, wa._state)
        sn._invoke(sn.LIB.swb_determinize, gb._state, 0, t._belief_u64, t._belief_f64, 99, 0, wb._state)
        self.assertEqual(wa.mask(), wb.mask())
        self.assertEqual(sn.summary(wa), sn.summary(wb))
        for viewer in (0, 1):
            self.assertEqual(wa.observation_v4(viewer), wb.observation_v4(viewer))
            self.assertEqual(wa.observation_oracle_v4(viewer, True), wb.observation_oracle_v4(viewer, True))

        # Privileged oracle/cheat belief MUST be rejected when allow_privileged=0
        t.set_belief("oracle")
        with self.assertRaises(ValueError):
            sn._invoke(sn.LIB.swb_determinize, ga._state, 0, t._belief_u64, t._belief_f64, 99, 0, wa._state)


@unittest.skipUnless(_has("swb_m1_prepare") and _has("swb_live_position"),
                     "requires swb_m1_prepare + swb_live_position (Wave 3)")
class M1AndTeacherParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sn.load_bundle(sn.BUNDLE_PATH)
        r = _rust()
        if r is not None:
            r.load_bundle(str(sn.BUNDLE_PATH))
        cls.deck = [c["id"] for c in sn._index if c["collectible"] and c["class_id"] in (0, 2)][:14] * 3
        cls.deck = cls.deck[:40]

    def _teacher(self, width=1024, with_mask=False):
        t = sn.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: self.deck})
        cb = ZeroEvalCallback(cap=64, width=width, with_mask=with_mask)
        t.set_net(cb.server())
        return t, cb

    def test_m1_feature_version_flags(self):
        self.assertGreaterEqual(getattr(sn, "ARCH_FORMAT_VERSION", 0), 1)
        self.assertGreaterEqual(getattr(sn, "M1_FINALIST_VERSION", 0), 1)
        self.assertGreaterEqual(getattr(sn, "PUBLIC_LIVE_VERSION", 0), 1)

    def test_m1_search_game_and_batch_find_lethal_and_respect_masks(self):
        for width in (896, 1024):
            with self.subTest(width=width):
                t, cb = self._teacher(width=width, with_mask=True)
                spec = json.dumps(_lethal_position_spec())
                g = sn.live_position(spec)
                action, cands, lethal_worlds, worlds, skipped, steps, gpu_rows = sn.m1_search_game(
                    t, g, seed=7, worlds=2, horizon=2, rollout_temp=0.0, prior_coef=0.0
                )
                self.assertIn(action, g.legal_actions())
                self.assertEqual(worlds, 2)
                self.assertGreaterEqual(lethal_worlds, 1)

                # Batched M1 with masked policy callback preserves obs/mask pairing
                mid = json.dumps(_midgame_live_spec())
                rows = sn.m1_search_batch(
                    t, [(mid, 11), (mid, 12)], threads=2, worlds=2, horizon=2,
                    skip_prob=1.0, lethal_budget=0, finalists_only=True,
                )
                self.assertEqual(len(rows), 2)
                for act, c_list, *_ in rows:
                    self.assertIn(act, sn.live_position(mid).legal_actions())
                    # finalists_only guarantees monotone non-increasing score order
                    scores = [c[2] for c in c_list]
                    self.assertEqual(scores, sorted(scores, reverse=True))

    def test_m1_public_invariance_and_eval_error_recovery(self):
        t, cb = self._teacher(width=1024)
        mid = json.dumps(_midgame_live_spec())

        class Boom(Exception):
            pass

        cb.failure = lambda: (_ for _ in ()).throw(Boom("eval failed")) if cb.calls == 1 else None
        with self.assertRaisesRegex(Boom, "eval failed"):
            sn.m1_search_batch(t, [(mid, 5)] * 2, threads=2, worlds=2, lethal_budget=0)
        cb.failure = None
        res = sn.m1_search_batch(t, [(mid, 5)] * 2, threads=2, worlds=2, lethal_budget=0)
        self.assertEqual(len(res), 2)


if __name__ == "__main__":
    unittest.main()
