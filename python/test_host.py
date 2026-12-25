import json
import unittest
from swb_blood import Catalog, ROOT, battles, replay


class Host(unittest.TestCase):
    def test_constructed(self):
        cards = json.loads((ROOT / "supported.json").read_bytes())
        ids = []
        catalog = Catalog()
        for leader in (1, 2):
            pool = [c["id"] for c in cards if c["collectible"] and c["class_id"] in (0, leader)]
            deck = (pool * 3)[:40]
            self.assertIsNotNone(catalog.validate([(leader, deck)])[0])
            ids.extend(deck)
        self.assertEqual(len(battles(ids, range(100))), 100)
        self.assertEqual(replay(ids, 123).turn, 1)

    def test_real_decks(self):
        c = Catalog()
        decks = json.loads((ROOT.parent / "swb-core/data/decks/fixtures.json").read_bytes())
        for d in decks:
            leader, ids = d["class_id"], d["card_ids"]
            checked, short, long, bad = c.validate([(leader, ids), (leader, ids[:39]),
                                                    (leader, ids + [0]), (0, ids)])
            self.assertEqual([c.cards[i]["card_id"] for i in checked], ids)
            self.assertEqual((short, long, bad), (None, None, None))
            size, rows, additions = c.edit(leader, enumerate(ids), 40, ids)
            self.assertEqual((size, rows, additions), (40, checked, ()))
            count, rows, choices = c.edit(leader, [*enumerate(ids), (0, 0)], 39, ids)
            self.assertEqual((count, rows), (39, None))
            self.assertIn(ids[0], choices)
            self.assertTrue(set(choices).issubset(ids))

    def test_hidden_cards(self):
        ids = [10021110] * 80
        d = replay(ids, 42)
        offset = (1-d.seat) * 40
        ids[offset:offset+40] = [10001130] * 40
        self.assertEqual(replay(ids, 42), d)

    def test_validated_steps(self):
        ids = [10021110] * 80
        d = replay(ids, 7)
        self.assertEqual(len(d.hand), 5)
        self.assertEqual(d.legal, (0, 1, 2, 3, 4, 5))
        with self.assertRaises(ValueError):
            replay(ids, 7, [111])
        with self.assertRaises(ValueError):
            battles([12345] * 80, [1])
        actions = []
        for _ in range(100):
            d = replay(ids, 7, actions)
            line, _ = d.lethal()
            if line:
                end = replay(ids, 7, actions + list(line))
                self.assertEqual((end.winner, end.hand, end.legal), (d.seat, (), ()))
                break
            actions.append(next((a for a in d.legal if 1 <= a < 40), 0))
        else:
            self.fail("No lethal line")
        self.assertEqual(battles(ids, [41, 42])[1], battles(ids, [42])[0])


if __name__ == "__main__":
    unittest.main()
