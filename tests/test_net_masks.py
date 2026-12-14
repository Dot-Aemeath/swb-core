"""The policy callback must see the legal set of the exact row being scored."""

import json
from pathlib import Path
import unittest

import numpy as np
import swb_core as sc
from test_eval_errors import Callback, DECK, SPEC, search, teacher
from test_m1_public import position


class MaskCallback(Callback):
    def __init__(self, width=1024, cap=3):
        super().__init__(cap)
        self.width = width
        self.obs = np.zeros(cap * width, np.uint8)
        self.mask = np.full(cap * sc.ACTION_SIZE, 255, np.uint8)
        self.captured = []

    def server(self):
        return sc.NetServer(self, self.obs, self.val, self.logits, 1, 0, self.width, mask_buf=self.mask)

    def __call__(self, n):
        super().__call__(n)
        m = self.mask.reshape(-1, sc.ACTION_SIZE)
        rows = self.obs.reshape(-1, self.width)
        for row, mask in zip(rows[:n], m[:n]):
            if not np.all(mask <= 1) or not mask.any():
                raise ValueError(f"bad action row {mask}")
            self.captured.append((row.tobytes(), np.flatnonzero(mask).tolist()))
        # Every subsequent call must overwrite exactly the consumed rows.
        self.mask.fill(255)


class TestMasks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sc.load_bundle(str(Path(__file__).resolve().parents[1] / "data/bundle.json"))

    def test_mask_follows_root_across_chunks_and_horizons(self):
        for width in (896, 1024):
            t = teacher()
            c = MaskCallback(width)
            t.set_net(c.server())
            inputs = []
            want = []
            for k in range(7):
                spec = position()
                spec["me"].update(hp=10+k, pp=1+k, max_pp=1+k, hand=DECK[k:k+5])
                spec["opp"]["hp"] = 20
                packed = json.dumps(spec)
                g = sc.live_position(packed)
                self.assertGreater(len(g.legal_actions()), 1)
                inputs.append((packed, k))
                want.append((g.observation_v3() if width == 1024 else g.observation(), g.legal_actions()))
            sc.m1_search_batch(t, inputs, threads=2, worlds=2, skip_prob=1., horizon=2, lethal_budget=0)
            self.assertGreater(len(c.captured), len(want))
            self.assertEqual([row[1] for row in c.captured[:len(want)]], [row[1] for row in want])
            self.assertEqual([row[0] for row in c.captured[:len(want)]], [row[0] for row in want])

    def test_direct_game_policy_and_batched_teacher_use_the_same_root(self):
        for path in ("analyze", "game", "batch"):
            with self.subTest(path=path):
                c = MaskCallback()
                t = teacher()
                t.set_net(c.server(), prior_k=1, step_prior_k=1)
                g = sc.live_position(SPEC)
                search(t, path)
                self.assertEqual(c.captured[0], (g.observation_v3(), g.legal_actions()))
                self.assertGreater(len(c.captured), 1)

    def test_unused_rows_and_failure_recovery(self):
        c, t = MaskCallback(), teacher()
        c.mask = np.full(sc.ACTION_SIZE, 255, np.uint8)
        t.set_net(c.server())
        c.failure = lambda: (_ for _ in ()).throw(RuntimeError("test callback"))
        with self.assertRaisesRegex(RuntimeError, "test callback"):
            search(t, "batch")
        c.failure = None
        search(t, "game")
        self.assertEqual(c.captured[0][1], sc.live_position(SPEC).legal_actions())

    def test_bad_mask_storage_is_rejected_at_bind(self):
        c = MaskCallback()
        readonly = c.mask.view()
        readonly.flags.writeable = False
        for invalid in [c.mask[::2], readonly, c.mask[:sc.ACTION_SIZE-1], c.obs[:sc.ACTION_SIZE]]:
            c.mask = invalid
            with self.assertRaises(ValueError):
                c.server()


if __name__ == "__main__":
    unittest.main()
