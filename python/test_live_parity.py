"""Wave 2 differential & public-invariance tests for live_position, scenario, and live_view.

Runs automatically whenever the loaded libswb.so exports swb_live_position /
swb_scenario / swb_live_view (skips gracefully on older checkpoint builds).
Compares against Rust swb_core when available (982-card base build) and verifies
strict player-visible-only redaction and hidden-card swap invariance.
"""
from __future__ import annotations

import json
import os
import random
import unittest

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


def _has_live_abi() -> bool:
    return hasattr(sn.LIB, "swb_live_position")


def _sample_live_spec():
    return {
        "turn": 9,
        "first": 0,
        "me": {
            "class_id": 2,
            "hp": 16,
            "pp": 6,
            "max_pp": 6,
            "turns_started": 5,
            "evo": 2,
            "super_evo": 2,
            "hand": [10001110, 10001130, 10001210],
            "deck": [10001110, 10001120, 10001130, 10002110, 10002120] * 2,
            "board": [
                {"kind": "unit", "card": 10001110, "atk": 2, "hp": 2},
                {"kind": "amulet", "card": 10001210},
            ],
        },
        "opp": {
            "class_id": 2,
            "hp": 19,
            "pp": 5,
            "max_pp": 5,
            "turns_started": 4,
            "hand_hidden": 4,
            "deck_count": 12,
            "board": [
                {"kind": "unit", "card": 10001130, "atk": 4, "hp": 4},
            ],
        },
    }


def _sample_scenario_spec():
    return {
        "turn": 7,
        "seed": 19,
        "me": {
            "class_id": 2,
            "hp": 18,
            "pp": 4,
            "max_pp": 4,
            "evo": 2,
            "super_evo": 1,
            "hand": [10001110, 10001120],
            "board": [
                {"card": 10001110, "atk": 3, "hp": 3, "can_attack": True},
            ],
        },
        "opp": {
            "class_id": 1,
            "hp": 12,
            "pp": 3,
            "max_pp": 3,
            "hand": [10001110],
            "board": [
                {"card": 10001130, "atk": 2, "hp": 5, "kw": ["守护"]},
            ],
        },
    }


@unittest.skipUnless(_has_live_abi(), "libswb.so does not export swb_live_position yet")
class LiveAndScenarioParityTests(unittest.TestCase):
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

    def test_public_live_version_flag(self):
        self.assertEqual(getattr(sn, "PUBLIC_LIVE_VERSION", 0), 1)

    def test_live_position_and_scenario_parity_vs_rust(self):
        live_json = json.dumps(_sample_live_spec())
        bg = sn.live_position(live_json)
        self.assertEqual(bg.decision_player, 0)
        self.assertEqual(bg.turn, 9)
        self.assertFalse(bg.truncated)
        self.assertGreater(len(bg.legal_actions()), 0)

        # search_worlds must work on live_position games (rows populated from metadata[80..82])
        scores = bg.search_worlds(seed=13, worlds=4, horizon=2)
        self.assertEqual(set(scores), set(bg.legal_actions()))

        scen_json = json.dumps(_sample_scenario_spec())
        bs = sn.scenario(scen_json)
        self.assertEqual(bs.decision_player, 0)
        self.assertEqual(bs.turn, 7)

        r = _rust()
        if r is not None:
            rg = r.live_position(live_json)
            self.assertEqual(bg.mask(), rg.mask())
            self.assertEqual(bg.observation_v3(0), rg.observation_v3(0))
            self.assertEqual(bg.observation_v4(0), rg.observation_v4(0))
            for a in bg.legal_actions():
                self.assertEqual(sn.describe_action(bg, a), r.describe_action(rg, a))

            rs = r.scenario(scen_json)
            self.assertEqual(bs.mask(), rs.mask())
            self.assertEqual(bs.observation_v3(0), rs.observation_v3(0))
            self.assertEqual(bs.observation_v4(0), rs.observation_v4(0))
            self.assertEqual(sn.summary(bs), r.summary(rs))

    def test_live_view_redacts_opponent_private_info_and_is_swap_invariant(self):
        # Swap all hidden opponent cards: live_view(viewer=active) MUST be identical
        # while observation_oracle differs!
        d_own = self.decks[1]
        d_opp_a = self.decks[2]
        d_opp_b = list(d_opp_a)
        random.Random(9090).shuffle(d_opp_b)

        ga = sn.new_game(d_own, 1, d_opp_a, 2, 77, 0)
        gb = sn.new_game(d_own, 1, d_opp_b, 2, 77, 0)
        for g in (ga, gb):
            g.step(45)
            g.step(45)

        self.assertEqual(ga.decision_player, 0)
        self.assertNotEqual(ga.observation_oracle(0), gb.observation_oracle(0))

        va = sn.live_view(ga, 0, seed=11)
        vb = sn.live_view(gb, 0, seed=11)
        self.assertEqual(va, vb)

        spec = json.loads(va)
        opp = spec["opp"]
        for private_key in ("hand_info", "deck", "deck_list", "deck_info"):
            self.assertFalse(opp.get(private_key), f"leaked private field {private_key}")
        self.assertGreater(opp["hand_hidden"], 0)
        self.assertGreater(opp["deck_count"], 0)

        # Roundtrip live_view -> live_position preserves public mask & obs_v4
        rebuilt = sn.live_position(va)
        self.assertEqual(rebuilt.mask(), ga.mask())
        self.assertEqual(rebuilt.observation_v3(0), ga.observation_v3(0))
        self.assertEqual(rebuilt.observation_v4(0), ga.observation_v4(0))

        # Invalid viewer rejected
        for bad in (-1, 2, 9):
            with self.assertRaises(ValueError):
                sn.live_view(ga, bad)

    def test_live_view_roundtrip_multi_turn_vs_rust(self):
        r = _rust()
        if r is None:
            self.skipTest("Rust swb_core reference not available")
        rng = random.Random(31415)
        for seed in range(10):
            bg = sn.new_game(self.decks[1], 1, self.decks[2], 2, 100 + seed, seed % 2)
            rg = r.new_game(self.decks[1], 1, self.decks[2], 2, 100 + seed, seed % 2)
            for _ in range(20):
                if bg.terminated:
                    break
                if bg.agent_steps >= 2:
                    viewer = bg.decision_player
                    b_view = sn.live_view(bg, viewer, seed)
                    r_view = r.live_view(rg, viewer, seed)
                    br = sn.live_position(b_view)
                    rr = r.live_position(r_view)
                    self.assertEqual(br.mask(), rr.mask())
                    self.assertEqual(br.observation_v3(0), rr.observation_v3(0))
                    self.assertEqual(br.observation_v4(0), rr.observation_v4(0))
                legal = bg.legal_actions()
                act = rng.choice(legal[1:] if len(legal) > 1 and legal[0] == 0 else legal)
                bg.step(act)
                rg.step(act)


if __name__ == "__main__":
    unittest.main()
