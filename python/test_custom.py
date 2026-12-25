"""Check the Blood native custom-opening ABI against explicit policy actions."""
import unittest

import numpy as np

import swb_native as core


class CustomDeckTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        core.load_bundle(core.BUNDLE_PATH)
        cls.cards = [r["id"] for r in core._index if r["collectible"] and r["class_id"] in (0, 3)][:40]

    def test_partial_openings(self):
        for n in range(4, 41):
            decks = [self.cards[:n], self.cards[:44-n]]
            game = core.Game.from_custom_decks(decks[0], 3, decks[1], 3, 57)
            game.reset(7)
            for _ in range(2):
                seat = game.decision_player
                valid = [45 + k for k in range(16) if k.bit_count() <= len(decks[seat]) - 4]
                self.assertEqual(game.legal_actions(), valid)
                before = game._state.copy()
                for who, answer in ((1-seat, "mulligan:0"), (seat, "mulligan:01"), (seat, "bogus:1")):
                    with self.assertRaises(ValueError):
                        game.resolve_mulligan_choice(who, answer)
                    np.testing.assert_array_equal(game._state, before)
                policy = game.clone_game()
                policy.step(valid[-1])
                game.resolve_mulligan_choice(seat, f"mulligan:{valid[-1]-45}")
                self.assertEqual(game.legal_actions(), policy.legal_actions())
                self.assertEqual(game.winner, policy.winner)
                for viewer in (0, 1):
                    self.assertEqual(game.observation_v3(viewer), policy.observation_v3(viewer))
                    self.assertEqual(game.observation_v4(viewer), policy.observation_v4(viewer))
                    self.assertEqual(game.observation_oracle_v4(viewer), policy.observation_oracle_v4(viewer))
            with self.assertRaises(ValueError):
                game.resolve_mulligan_choice(game.decision_player, "mulligan:0")

    def test_custom_capacity_is_not_constructed_capacity(self):
        for size in (0, 3, 41):
            with self.assertRaises(ValueError):
                core.Game.from_custom_decks([10001110]*size, 3, self.cards, 3, 10)
        with self.assertRaises(ValueError):
            core.Game(self.cards[:39], 3, self.cards, 3, 10)

    def test_batch_failure_does_not_modify_an_earlier_slot(self):
        pair = self.cards, 3, self.cards, 3
        invalid = [90071210] + self.cards[1:], 3, self.cards, 3
        batch = core.BatchEnv([pair, pair], [100, 200], threads=1)
        state, rows = batch._state.copy(), batch._rows.copy()
        for i, other in ((1, invalid), (0, pair), (99, pair)):
            with self.assertRaises(ValueError):
                batch.reconfigure_slots([0, i], [pair, other], [111, 222])
            np.testing.assert_array_equal(batch._state, state)
            np.testing.assert_array_equal(batch._rows, rows)
        batch.reconfigure_slots((1, 0), [pair, pair], [303, 304])
        self.assertEqual(batch._rows[:, 82].tolist(), [304, 303])


if __name__ == "__main__":
    unittest.main()
