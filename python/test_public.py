"""Exercise independent public inference, event controls and V4 overlay metadata."""
import json
import random
import unittest
from compare_native import decks, rust, blood, cards


class PublicTests(unittest.TestCase):
    def test_attack_declaration_both_seats(self):
        # Hold the turn schedule fixed. Only change the attacker's controller,
        # printed ability and whether super evolution was paid.
        for seat in (0, 1):
            for card in (90074130, 10154120, 11061120, 10123110, 10162120,
                         10411110, 10654110, 10843110, 10942110):
                for promoted in (False, True):
                    with self.subTest(seat=seat, card=card, promoted=promoted):
                        decks_by_seat = [[10001120] * 40 for _ in range(2)]
                        decks_by_seat[seat] = [card] * 40
                        games = [mod.Game.from_custom_decks(decks_by_seat[0], 1,
                                 decks_by_seat[1], 2, 82) for mod in (rust, blood)]
                        for game in games:
                            game.set_record_events(True)
                            game.reset(82)
                        a, b = games

                        def step(action):
                            self.assertIn(action, a.legal_actions())
                            self.assertEqual(a.step(action), b.step(action))
                            self.assertEqual(a.mask(), b.mask())
                            events = json.loads(a.drain_events())
                            self.assertEqual(events, json.loads(b.drain_events()))
                            for viewer in (0, 1):
                                for method in ("observation_v3", "observation_v4"):
                                    self.assertEqual(getattr(a, method)(viewer), getattr(b, method)(viewer))
                            return events

                        step(45)
                        step(45)
                        while a.turn < 20 or a.decision_player == seat:
                            step(0)
                        step(1)
                        step(0)
                        step(1)
                        if promoted:
                            step(106)
                        elif card in (10162120, 10411110, 10654110):
                            step(40)
                        before = blood.summary(b)["players"][seat]["board"][0]
                        events = step(11)
                        if card in (90074130, 10154120):
                            after = blood.summary(b)["players"][seat]["board"][0]
                            self.assertEqual(before["hp"], after["hp"])
                            self.assertEqual(b.observation_v4(seat)[281], 2 if card == 10154120 else 0)
                            damage = [e for e in events if e["kind"] == "damage_applied"
                                      and e["target_zone"] == "leader"]
                            self.assertEqual([e["amount"] for e in damage], [1] if promoted else [])
                            self.assertFalse(any(e["cause"] == "combat" for e in events if "cause" in e))

    def test_frozen_commands(self):
        for seed in (1841, 110, 1864, 20197, 2630, 1001298, 20758):
            with self.subTest(seed=seed):
                case = json.loads((blood.ROOT / f"oracle/fixtures/combat_{seed}.json").read_bytes())
                self.assertEqual(case["seed"], seed)
                games = [(lib.Game.from_custom_decks if case["custom"] else lib.Game)(
                    *case["decks"], seed) for lib in (rust, blood)]
                a, b = games
                for game in games:
                    game.set_record_events(True)
                    game.reset(seed)
                for step, action in enumerate(case["actions"], 1):
                    self.assertEqual(a.mask(), b.mask(), step)
                    self.assertIn(action, a.legal_actions())
                    self.assertEqual(a.step(action), b.step(action), step)
                    events = json.loads(a.drain_events())
                    self.assertEqual(events, json.loads(b.drain_events()), step)
                    for viewer in (0, 1):
                        self.assertEqual(a.observation_v4(viewer), b.observation_v4(viewer), step)
                        self.assertEqual(a.observation_v3(viewer), b.observation_v3(viewer), step)
                self.assertEqual(events, case["expected"])
                if seed == 1841:
                    self.assertEqual([event["kind"] for event in events], [
                        "attack_declared", "leader_healed", "follower_destroyed", "damage_applied"])
                    self.assertEqual(events[2]["card_id"], events[0]["target_card_id"])
                    self.assertEqual(events[2]["cause"], "effect_destroy")
                    self.assertEqual(events[3]["target_zone"], "leader")
                    self.assertEqual(events[3]["amount"], 1)
                    self.assertNotIn(action, b.legal_actions())

    def test_explicit_first_and_descriptions(self):
        rng = random.Random(2941)
        for seed in range(200):
            pair = decks(seed, leaders=(1 + seed % 7, 1 + (seed // 7) % 7))
            a, b = [mod.new_game(*pair, seed, seed % 2) for mod in (rust, blood)]
            while True:
                self.assertEqual(rust.summary(a), blood.summary(b), (seed, a.agent_steps))
                if a.terminated:
                    self.assertTrue(b.terminated)
                    break
                moves = a.legal_actions()
                move = rng.choice(moves[1:] if len(moves) > 1 and moves[0] == 0 else moves)
                self.assertEqual(rust.describe_action(a, move), blood.describe_action(b, move),
                                 (seed, a.agent_steps, move))
                self.assertEqual(a.step(move), b.step(move))

    def test_schema(self):
        for method in ("obs_v4_schema_json","obs_v4_schema_sha256","obs_v4_vocab_json",
                       "loaded_bundle_sha256","obs_version","action_size"):
            self.assertEqual(getattr(rust,method)(),getattr(blood,method)(),method)

    def test_public_worlds(self):
        # Swap all hidden opposing cards. The active hand, public class and
        # number of hidden cards are unchanged. The two critic views must differ.
        for seed in range(24):
            pair = list(decks(seed))
            a = blood.Game(*pair,seed)
            a.step(45)
            a.step(45)
            opp = 1-a.decision_player
            rng = random.Random(4000+seed)
            rng.shuffle(pair[2*opp])
            b = blood.Game(*pair,seed)
            b.step(45)
            b.step(45)
            self.assertEqual(a.observation_v4(),b.observation_v4())
            self.assertNotEqual(a.observation_oracle(),b.observation_oracle())
            self.assertEqual(a.search_worlds(),b.search_worlds())
            self.assertEqual(a.search_worlds(seed=31),a.clone_game().search_worlds(seed=31))
            self.assertEqual(set(a.search_worlds()),set(a.legal_actions()))

    def test_overlay(self):
        engines = (rust,blood)
        rng = random.Random(5511)
        for seed in range(4):
            games = [lib.Game(*decks(seed),seed) for lib in engines]
            overlays = [lib.ObsV4Unknown(17,13) for lib in engines]
            for name in ("board","action","hand","emblem","faith"):
                attr = name+"_unknown"
                wire = rng.randbytes(len(getattr(overlays[0],attr)))
                for obj in overlays:
                    setattr(obj,attr,wire)
                    self.assertEqual(getattr(obj,attr),wire)
            for g, overlay in zip(games,overlays):
                g.set_record_events(True)
                g.reset(seed)
                g.set_obs_v4_unknown(overlay)
                overlay.global_unknown = 38
            while not games[0].terminated:
                a,b = games
                for viewer in (0,1):
                    self.assertEqual(a.observation(viewer), b.observation(viewer))
                    self.assertEqual(a.observation_v4(viewer),b.observation_v4(viewer))
                    self.assertEqual(a.observation_v4(viewer,overlays[0]),b.observation_v4(viewer,overlays[1]))
                    self.assertEqual(a.observation_oracle_v4(viewer,True),b.observation_oracle_v4(viewer,True))
                move = rng.choice(a.legal_actions())
                self.assertEqual(a.step(move),b.step(move))
                if a.can_cancel_extra_pp() and rng.randrange(2):
                    for g in games:
                        g.cancel_extra_pp()
                self.assertEqual(a.drain_events(),b.drain_events())

    def test_all_id_admission(self):
        allowed = {x["id"] for x in cards}
        for row in blood._table.cards:
            deck = [row["card_id"]]*40
            if row["card_id"] in allowed:
                g = blood.Game.from_custom_decks(deck,1,deck,1,7)
                self.assertEqual(len(g.legal_actions()),16)
            else:
                with self.assertRaises(NotImplementedError):
                    blood.Game.from_custom_decks(deck,1,deck,1,7)


if __name__ == "__main__":
    unittest.main()
