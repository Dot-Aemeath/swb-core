"""Native single and batched M1 regressions with a deterministic zero evaluator."""

import json
import hashlib
import unittest
from pathlib import Path

import numpy as np
import swb_core as sc


def position():
    return {
        "turn": 15, "first": 0,
        "me": {"class_id": 2, "hp": 20, "pp": 2, "max_pp": 2, "turns_started": 8,
               "hand": [10222310, 10031310], "deck": [10002120, 10843310],
               "board": [{"kind": "unit", "card": 10001110, "atk": 1, "hp": 1}]},
        "opp": {"class_id": 2, "hp": 1, "turns_started": 7, "deck_count": 5,
                "board": [{"kind": "unit", "card": 10001130, "atk": 4, "hp": 4},
                          {"kind": "unit", "card": 10002120, "atk": 6, "hp": 7}]},
    }


class TestM1Public(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sc.load_bundle(str(Path(__file__).resolve().parents[1] / "data/bundle.json"))
        cls.teacher = sc.Teacher(worlds=2, reply=False)
        cls.teacher.set_belief("pool", {2: [10001110] * 5})
        obs = np.zeros(256 * 1024, np.uint8)
        values = np.zeros(256, np.float32)
        logits = np.zeros(256 * 112, np.float32)

        def evaluate(n):
            values[:n].fill(0)
            logits[:n * 112].fill(0)

        cls.teacher.set_net(sc.NetServer(evaluate, obs, values, logits, min_rows=1, max_wait_us=1, obs_size=1024))
        cls.kw = dict(worlds=2, rollout_temp=0, prior_coef=0)

    def test_loaded_bytes_match_the_bound_bundle(self):
        expected = hashlib.sha256((Path(__file__).resolve().parents[1] / "data/bundle.json").read_bytes())
        self.assertEqual(sc.loaded_bundle_sha256(), expected.hexdigest())
        self.assertGreaterEqual(sc.ARCH_FORMAT_VERSION, 1)
        self.assertTrue(hasattr(sc.BatchEnv, "truncations"))

    def test_invalid_prior_does_not_reach_the_sampler(self):
        t = sc.Teacher(worlds=1, reply=False)
        entries = [([10001110], 0.0, [10001120], [1.0])]
        t.set_belief("arch", {2: {"entries": entries, "alpha": 0.0}})
        for alpha in [float("nan"), float("inf"), -0.01]:
            with self.assertRaisesRegex(ValueError, "alpha"):
                t.set_belief("arch", {2: {"entries": entries, "alpha": alpha}})
        for lp, weights in [(0.0, []), (0.0, [0.1, 0.2]), (0.0, [float("inf")]),
                            (0.0, [-0.2]), (0.0, [float("nan")]), (float("nan"), [1.0])]:
            with self.assertRaises(ValueError):
                t.set_belief("arch", {2: {"entries": [([10001110], lp, [10001120], weights)]}})

    def test_arch_format_is_checked_before_replacing_the_prior(self):
        t = sc.Teacher(worlds=1, reply=False)
        cards = json.loads((Path(__file__).resolve().parents[1] / "data/bundle.json").read_bytes())["cards"]
        allowed = [c["card_id"] for c in cards if c["is_collectible"] and c["class_id"] in (0, 2)
                   and c["card_set_id"] in {10000, 10005, 10006, 10007, 10008, 10009, 10010}]
        entries = [(allowed[:40], 0., [allowed[40]], [1.])]
        t.set_belief("arch", {2: dict(entries=entries, allowed_ids=allowed)})
        for invalid in ([], allowed[1:], allowed[:40], allowed + [90071110], allowed + [10071130]):
            with self.subTest(size=len(invalid)), self.assertRaisesRegex(ValueError, "allowed_ids"):
                t.set_belief("arch", {2: dict(entries=entries, allowed_ids=invalid)})

    def test_reuse_requires_the_actual_preceding_step(self):
        def attack(hp):
            spec = position()
            unit = dict(kind="unit", card=10001110, atk=1, hp=1, can_attack=True)
            spec["me"].update(board=[unit, unit, unit], hand=[], pp=0)
            spec["opp"].update(board=[], hp=hp)
            return sc.live_position(json.dumps(spec))

        for case in ("unchanged", "different", "different_stepped", "wrong_action", "fork", "normal"):
            with self.subTest(case=case):
                t = sc.Teacher(worlds=1, reply=False)
                t.set_belief("pool", {2: [10001110] * 5})
                g = attack(3)
                first = t.act(g)
                self.assertEqual(first, 10)
                if case in ("different", "different_stepped"):
                    g = attack(20)
                if case == "fork":
                    g = g.clone_game()
                if case in ("normal", "fork", "different_stepped"):
                    g.step(first)
                if case == "wrong_action":
                    g.step(22)
                second = t.act(g)
                self.assertIn(second, g.legal_actions())
                if case in ("normal", "fork"):
                    self.assertEqual((second, t.reused), (16, 1))
                    g.step(second)
                    self.assertEqual((t.act(g), t.reused), (22, 2))
                else:
                    self.assertEqual(t.reused, 0)

    def test_default_teacher_is_independent_of_unrevealed_opponent_deck(self):
        low = [10021110, 10122110, 10201110, 10501110, 10001110, 10001120, 10022110,
               10101110, 10103110, 10121150, 10122130, 10122140, 10202110, 10203120]
        high = [10224120, 10504110, 10622120, 10824120, 10524110, 10604110, 10804110,
                10804120, 10904110, 11004110, 11024110, 10104120, 10822120, 10924120]
        own = low[:10] + [10403120, 10421110, 10601110, 10621110]

        def plan(opponent, belief):
            game = sc.new_game((own * 3)[:40], 2, (opponent * 3)[:40], 2, 23, 0)
            for action in (45, 45, 0, 0, 0, 0):
                game.step(action)
            t = sc.Teacher(worlds=2, reply=True, beam=3, lethal_budget=0)
            if belief == "pool":
                t.set_belief("pool", {})
            elif belief is not None:
                t.set_belief(belief)
            a = t.analyze(game)
            return game.observation_v3(), game.legal_actions(), a["action"], a["q"]

        left, right = plan(low, None), plan(high, None)
        self.assertEqual(left[:2], right[:2])
        self.assertEqual(left[2:], right[2:])
        self.assertEqual(left, plan(low, "pool"))
        # The synthetic privileged control deliberately knows the opponent's multiset.
        self.assertNotEqual(plan(low, "oracle")[3], plan(high, "oracle")[3])

    def test_changing_belief_retires_a_cached_privileged_line(self):
        spec = position()
        unit = dict(kind="unit", card=10001110, atk=1, hp=1, can_attack=True)
        spec["me"].update(board=[unit, unit], hand=[], pp=0)
        spec["opp"].update(board=[], hp=2)
        g = sc.live_position(json.dumps(spec))
        t = sc.Teacher(worlds=1, reply=False)
        t.set_belief("oracle")
        g.step(t.act(g))
        t.set_belief("pool", {})
        self.assertEqual(t.act(g), 16)
        self.assertEqual(t.reused, 0)

    def test_supported_widths_keep_observations_in_row_order(self):
        for width in (896, 1024):
            with self.subTest(width=width):
                teacher = sc.Teacher(worlds=2, reply=False)
                teacher.set_belief("pool", {2: [10001110] * 5})
                obs = np.full((3, width), 255, np.uint8)
                values = np.zeros(3, np.float32)
                logits = np.zeros(3 * sc.ACTION_SIZE, np.float32)
                captured = []

                def capture(n):
                    values[:n].fill(0)
                    logits[:n * sc.ACTION_SIZE].fill(0)
                    captured.extend(obs[:n, [4, 296]].tolist())

                teacher.set_net(sc.NetServer(capture, obs.ravel(), values, logits, 1, 0, width))
                spec = position()
                spec["opp"]["hp"] = 20
                inputs = []
                for hp in range(7, 15):
                    spec["me"]["hp"] = hp
                    inputs.append((json.dumps(spec), 9))
                sc.m1_search_batch(teacher, inputs, threads=2, **self.kw)
                self.assertEqual([hp for hp, _ in captured[:8]], list(range(7, 15)))
                self.assertTrue(all(version == 2 for _, version in captured))

    def test_v4_batches_match_public_rows_and_masks_across_chunks(self):
        teacher = sc.Teacher(worlds=2, reply=False)
        teacher.set_belief("pool", {2: [10001110] * 5})
        obs = np.full((3, sc.OBS_V4_SIZE), 253, np.uint8)
        mask = np.full((3, sc.ACTION_SIZE), 253, np.uint8)
        values = np.empty(3, np.float32)
        logits = np.empty(3 * sc.ACTION_SIZE, np.float32)
        captured = []

        def capture(n):
            values[:n].fill(0)
            logits[:n * sc.ACTION_SIZE].fill(0)
            captured.extend((bytes(obs[i]), bytes(mask[i])) for i in range(n))

        server = sc.NetServer(capture, obs.ravel(), values, logits, 1, 0, sc.OBS_V4_SIZE, mask_buf=mask.ravel())
        teacher.set_net(server, prior_k=2)
        spec = position()
        spec["opp"]["hp"] = 20
        inputs, expected = [], []
        for hp in range(7, 15):
            spec["me"]["hp"] = hp
            text = json.dumps(spec)
            inputs.append((text, 9))
            game = sc.live_position(text)
            expected.append((game.observation_v4(), game.mask()))
        out = sc.m1_search_batch(teacher, inputs, threads=2, **self.kw)
        self.assertEqual(captured[:len(inputs)], expected)
        self.assertTrue(all(row[0] == sc.OBS_V4_VERSION for row, _ in captured))
        self.assertEqual(len(out), len(inputs))
        game.set_obs_v4_unknown(sc.ObsV4Unknown(format_id=2))
        captured.clear()
        sc.m1_search_game(teacher, game, seed=9, threads=1, **self.kw)
        self.assertEqual(captured[0], (game.observation_v4(), game.mask()))
        captured.clear()
        teacher.analyze(game)
        self.assertTrue(captured)
        self.assertTrue(all(row[:2] == bytes([sc.OBS_V4_VERSION, 2]) for row, _ in captured))

    def test_v4_value_only_and_invalid_widths(self):
        teacher = sc.Teacher(worlds=1, reply=False)
        obs = np.full((3, sc.OBS_V4_SIZE), 255, np.uint8)
        val = np.empty(3, np.float32)
        versions = []

        def capture(n):
            val[:n].fill(0)
            versions.extend(obs[:n, 0])

        with self.assertRaisesRegex(ValueError, "obs_size"):
            teacher.set_evaluator(capture, obs.ravel(), val, obs_size=1791)
        teacher.set_evaluator(capture, obs.ravel(), val, obs_size=sc.OBS_V4_SIZE)
        spec = position()
        spec["opp"]["hp"] = 20
        teacher.analyze(sc.live_position(json.dumps(spec)))
        self.assertTrue(versions)
        self.assertEqual(set(versions), {sc.OBS_V4_VERSION})

    def test_unsupported_widths_cannot_silently_reinterpret_rows(self):
        obs = np.zeros(8 * 1792, np.uint8)
        values = np.zeros(8, np.float32)
        logits = np.zeros(8 * sc.ACTION_SIZE, np.float32)
        for width in (0, 895, 897, 1000, 1023, 1025, 1791, 1793):
            with self.subTest(width=width), self.assertRaisesRegex(ValueError, "obs_size"):
                sc.NetServer(lambda n: None, obs, values, logits, obs_size=width)

    def test_invalid_buffers_are_rejected_before_workers_start(self):
        arrays = [np.zeros(2 * 896, np.uint8), np.zeros(2, np.float32), np.zeros(2 * sc.ACTION_SIZE, np.float32)]
        for i in range(3):
            for invalid in ("strided", "read-only"):
                buffers = arrays.copy()
                if invalid == "strided":
                    buffers[i] = np.repeat(arrays[i], 2)[::2]
                else:
                    buffers[i] = arrays[i].view()
                    buffers[i].flags.writeable = False
                with self.subTest(i=i, invalid=invalid), self.assertRaises(ValueError):
                    sc.NetServer(lambda n: None, *buffers)
                if i < 2:
                    with self.subTest(legacy=i, invalid=invalid), self.assertRaises(ValueError):
                        sc.Teacher().set_evaluator(lambda n: None, *buffers[:2])

    def test_incompatible_wins_are_scored_and_equal_scores_are_reproducible(self):
        spec = json.dumps(position())
        rows = sc.m1_search_batch(self.teacher, [(spec, 9)] * 40, threads=2, **self.kw)
        single = sc.m1_search_game(self.teacher, sc.live_position(spec), seed=9, threads=1, **self.kw)
        self.assertEqual(single[2:5], (1, 2, False))
        self.assertEqual([(a, q) for a, q, *_ in single[1]][:2], [(1, 0.5), (2, 0.5)])
        for result in rows:
            self.assertEqual(result[:5], single[:5])

    def test_same_first_draw_has_different_continuations(self):
        spec = position()
        spec["me"].update(deck=[10021110, 10843310], hand=[10031310], board=[])
        spec["opp"]["board"].pop(0)
        row, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), 9)], threads=1, **self.kw)
        self.assertEqual(row[2:5], (1, 2, False))
        self.assertEqual(row[1][0][:2], (1, 1.0), "a drawn card is visible before the next choice")

    def test_evolution_cannot_predict_a_mode_before_a_reveal(self):
        spec = position()
        spec["me"].update(hand=[10623310], deck=[10002120, 10721310], evo=1, max_pp=8)
        spec["opp"]["board"][0]["hp"] = 3
        encoded = json.dumps(spec)
        for threads in (1, 2):
            for seed in (4, 9, 13, 25):
                opts = dict(threads=threads, evo_val=0.0, sevo_val=0.0, **self.kw)
                result, = sc.m1_search_batch(self.teacher, [(encoded, seed)], **opts)
                self.assertEqual(result[:5], sc.m1_search_game(
                    self.teacher, sc.live_position(encoded), seed=seed, **opts)[:5])
                self.assertEqual(result[2:5], (1, 2, False))
                self.assertEqual(next(q for a, q, *_ in result[1] if a == 40), .5)

    def test_winning_continuation_survives_an_optional_evolution(self):
        # The same Ward can be removed before using EP or SEP. A paid
        # evolution is the first DFS witness, but not the only valid start.
        for move, atk in ((40, 1), (106, 2)):
            spec = position()
            spec["me"].update(hand=[10623310], deck=[10002120, 10721310], max_pp=8,
                              evo=int(move == 40), super_evo=int(move == 106))
            spec["me"]["board"][0]["atk"] = spec["opp"]["hp"] = atk
            spec["opp"]["board"][0]["hp"] = 3
            for seed, expected in ((9, .5), (2, 1.)):
                with self.subTest(move=move, seed=seed):
                    row, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), seed)], threads=1, horizon=1,
                                              evo_val=0, sevo_val=0, **self.kw)
                    scores = {a: q for a, q, *_ in row[1]}
                    self.assertEqual(scores[move], expected)
                    self.assertEqual(scores.get(1), expected)
                    self.assertEqual((row[0], row[2]), (1, int(2 * expected)))
            # Removing the evolution cannot invent damage. This direct hit
            # needs the stat gain to finish even if Ward is cleared.
            spec["opp"]["hp"] = atk + 2
            row, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), 2)], threads=1, horizon=1,
                                      evo_val=0, sevo_val=0, **self.kw)
            self.assertEqual((row[0], row[2:5]), (move, (2, 2, True)))
            self.assertNotIn(1, {a for a, *_ in row[1]})

    def test_stage_two_compares_all_modes_of_a_promoted_play(self):
        spec = position()
        spec["me"].update(hand=[10623310], deck=[10002120, 10721310], evo=0, max_pp=8)
        spec["opp"]["board"][0]["hp"] = 3
        # The best mode in the first three worlds loses over all eight.
        values = []
        for stage in (0, 3):
            row, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), 1)], threads=1, worlds=8, horizon=1,
                                      prior_coef=0, evo_val=0, sevo_val=0, rollout_temp=0,
                                      stage1_worlds=stage, stage2_keep=2)
            values.append(next(q for a, q, *_ in row[1] if a == 1))
        self.assertEqual(values, [.5, .5])

    def test_super_trade_precedes_a_confident_end_turn_policy(self):
        spec = position()
        spec["me"].update(pp=2, max_pp=8, hand=[10022110], super_evo=1, board=[])
        spec["opp"]["board"] = [dict(kind="unit", card=10021110, atk=1, hp=1)]
        game = sc.live_position(json.dumps(spec))
        game.step(1)
        game.step(106)
        self.assertEqual(game.legal_actions(), [0, 11])
        t = sc.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: [10022110] * 5})
        t.set_burst_cards([90004310])
        obs, v, lg = np.zeros(8 * 1024, np.uint8), np.zeros(8, np.float32), np.zeros(8 * 112, np.float32)

        def evaluate(n):
            lg.fill(0)
            lg[::112] = 15
            v.fill(0)

        t.set_net(sc.NetServer(evaluate, obs, v, lg, 1, 0, 1024))
        row = sc.m1_search_game(t, game, seed=3, threads=1, worlds=8)
        self.assertEqual((row[0], row[2], row[3]), (11, 8, 8))
        game.step(row[0])
        self.assertEqual(game.winner, 0)

    def test_common_draw_line_wins_both_worlds(self):
        spec = position()
        spec["me"]["deck"] = [10843310, 10843310]
        row, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), 9)], threads=1, **self.kw)
        self.assertEqual(row[0], 2)
        self.assertEqual(row[2:5], (2, 2, True))

    def test_training_candidates_include_only_compared_finalists(self):
        spec = json.dumps(position())
        opts = dict(threads=1, worlds=8, top_k=6, lethal_budget=0, horizon=1, prior_coef=0,
                    rollout_temp=0, stage1_worlds=3, stage2_keep=2, close_margin=0, evo_val=0, sevo_val=0)
        for stage in (3, 0):
            opts["stage1_worlds"] = stage
            full, = sc.m1_search_batch(self.teacher, [(spec, 9)], **opts)
            self.assertEqual([r[0] for r in full[1]], [0, 1, 2, 11])
            result, = sc.m1_search_batch(self.teacher, [(spec, 9)], finalists_only=True, **opts)
            single = sc.m1_search_game(self.teacher, sc.live_position(spec), seed=9, finalists_only=True, **opts)
            self.assertEqual(result, single)
            self.assertEqual(result[1], full[1][:(2 if stage else 4)])
            self.assertEqual((result[0], result[2:]), (full[0], full[2:]))
        self.assertGreaterEqual(sc.M1_FINALIST_VERSION, 1)

    def policy_probe(self, spec, prefer, strength=2., **options):
        t = sc.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: [10001110] * 5})
        obs = np.zeros(256 * 1024, np.uint8)
        v, lg = np.zeros(256, np.float32), np.zeros((256,112), np.float32)

        def evaluate(n):
            v.fill(0)
            lg.fill(0)
            lg[:, prefer] = strength

        t.set_net(sc.NetServer(evaluate, obs, v, lg.ravel(), 1, 0, 1024))
        game = sc.live_position(json.dumps(spec))
        opts = dict(threads=1, worlds=2, horizon=1, prior_coef=.1, rollout_temp=0, lethal_budget=0)
        return sc.m1_search_game(t, game, seed=9, **{**opts, **options})

    def test_optional_combo_considers_a_reordered_play_before_confident_skip(self):
        spec = position()
        spec["opp"].update(hp=20)
        spec["me"].update(class_id=1, hand=[90011110, 90011110, 10914110], board=[], pp=5, max_pp=8)
        args = dict(prefer=3, strength=20., skip_prob=.95, top_k=1)
        baseline = self.policy_probe(spec, **args)
        disabled = self.policy_probe(spec, **args, combo_prefixes=False)
        self.assertEqual(baseline, disabled)
        self.assertEqual((baseline[0], baseline[4]), (3, True))
        enabled = self.policy_probe(spec, **args, combo_prefixes=True)
        self.assertFalse(enabled[4])
        candidates = {row[0]: row for row in enabled[1]}
        self.assertIn(1, candidates)
        self.assertIn(3, candidates)
        self.assertLess(candidates[1][-1], -19.)
        spec["me"]["pp"] = 4
        self.assertTrue(self.policy_probe(spec, **args, combo_prefixes=True)[4])

    def test_composite_log_probability_belongs_to_the_actual_first_move(self):
        spec = position()
        spec["opp"].update(hp=20, board=[])
        spec["me"].update(pp=10, max_pp=10, class_id=4)
        for cid, life in ((10141310, 1), (10141310, 7), (10804110, 1), (10372110, 1)):
            with self.subTest(card=cid, life=life):
                spec["me"].update(hand=[cid], board=[dict(kind="unit", card=10001110, atk=1, hp=life)])
                row = self.policy_probe(spec, 1)
                lp = {a: x for a, _, _, x in row[1]}
                self.assertAlmostEqual(lp[10], -np.log(np.exp(2.) + 2.), places=6)
                # A surviving attacker or an unresolved choice has its
                # own continuation. The bare play must stay available.
                if life == 7 or cid != 10141310:
                    self.assertIn(1, lp)
                    self.assertAlmostEqual(lp[1] - lp[10], 2., places=6)

    def test_play_first_shortcut_does_not_lose_attacks(self):
        spec = position()
        spec["opp"].update(hp=20, board=[])
        spec["me"].update(class_id=3, max_pp=10, board=[dict(kind="unit", card=90031130, atk=2, hp=1)])
        for cid, mana, action, skip in ((10134110, 10, 79, False), (10134110, 9, 1, True),
                                         (10453310, 10, 1, False), (10553110, 10, 1, False),
                                         (10663210, 10, 1, False), (10052310, 10, 1, False)):
            with self.subTest(card=cid, mana=mana):
                spec["me"].update(pp=mana, hand=[cid])
                row = self.policy_probe(spec, action, 16., top_k=1)
                self.assertEqual(row[4], skip)
                if not skip:
                    self.assertEqual({a for a, *_ in row[1]}, {10, action})

    def test_face_first_replays_all_swings_and_follows_a_shifted_board(self):
        obs = np.zeros((64, 1024), np.uint8)
        values = np.zeros(64, np.float32)
        logits = np.zeros((64, 112), np.float32)

        def evaluate(n):
            # At handoff the new decider's HP yields the damage dealt by
            # the old one, with the native sign and factor of two.
            values[:n] = (obs[:n, 4].astype(np.float32) - 20.) / 40.
            logits[:n] = 0.
            logits[:n, 1] = 16.

        t = sc.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: [10001110] * 5})
        t.set_net(sc.NetServer(evaluate, obs.ravel(), values, logits.ravel(), 1, 0, 1024))

        def unit(cid, atk, hp, **kw):
            return dict(kind="unit", card=cid, atk=atk, hp=hp, **kw)

        # The third line kills a Last Words follower when the centaur
        # attacks. It can remove slot 0, moving both unspent attackers.
        for board, enemy, damage in (([unit(10411110, 2, 1)], [], 4),
                                     ([unit(11061120, 2, 1)], [], 10),
                                     ([unit(11052120, 6, 1), unit(10001110, 4, 6), unit(10001110, 3, 6)],
                                      [unit(10203120, 2, 2, evolved=True)], 13)):
            spec = position()
            spec["opp"].update(hp=20, board=enemy)
            spec["me"].update(class_id=5, pp=10, max_pp=10, hand=[10804110], board=board, shadows=4)
            text = json.dumps(spec)
            options = dict(threads=1, worlds=2, horizon=1, lethal_budget=0, prior_coef=.1, rollout_temp=0, top_k=1)
            batch, = sc.m1_search_batch(t, [(text, 11)], **options)
            self.assertEqual(batch, sc.m1_search_game(t, sc.live_position(text), seed=11, **options))
            self.assertEqual(batch[0], 10)
            self.assertAlmostEqual(batch[1][0][1], damage / 20., places=6)

    def test_reducing_the_hp_cap_is_not_an_empty_spell(self):
        spec = position()
        spec["opp"].update(hp=1, max_hp=20, board=[])
        spec["me"].update(pp=10, max_pp=10, hand=[90004310], board=[])
        row = self.policy_probe(spec, 1, prior_coef=0)
        self.assertEqual(next(c[2] for c in row[1] if c[0] == 1), 0.)
        spec["me"].update(class_id=4, hand=[10643310, 10643310], hand_info=[{"cost": 0}, {"cost": 0}])
        row = self.policy_probe(spec, 1, prior_coef=0)
        self.assertLess(next(c[2] for c in row[1] if c[0] == 1), 0.)

    def test_terminal_discount_depends_on_turn_not_prefix_length(self):
        # All lines end on the very same draw. A direct END, a cached
        # [face, END], and END chosen by the policy must get equal Q.
        spec = position()
        spec["opp"].update(hp=20, board=[], deck_count=0)
        spec["me"].update(hand=[], evo=1, super_evo=0)
        for outcome, sign in (("defeat", 1), ("victory", -1)):
            spec["opp"]["empty_deck_outcome"] = outcome
            text = json.dumps(spec)
            for evo in (0., .18):
                opts = dict(threads=1, horizon=1, lethal_budget=0, evo_val=evo, sevo_val=0., **self.kw)
                with self.subTest(outcome=outcome, evo=evo):
                    result, = sc.m1_search_batch(self.teacher, [(text, 9)], **opts)
                    single = sc.m1_search_game(self.teacher, sc.live_position(text), seed=9, **opts)
                    self.assertEqual(result, single)
                    self.assertFalse(result[4])
                    self.assertEqual({r[0] for r in result[1]}, {0, 10, 40})
                    for a, q, *_ in result[1]:
                        self.assertAlmostEqual(q, sign * .995, places=6, msg=str(a))
        spec["opp"].update(hp=1, empty_deck_outcome="defeat")
        result, = sc.m1_search_batch(self.teacher, [(json.dumps(spec), 9)], **opts)
        self.assertEqual(dict((a, q) for a, q, *_ in result[1])[10], 1.)

    def test_activation_is_not_a_paid_evolution(self):
        spec = position()
        spec["opp"].update(hp=20, board=[])
        spec["me"].update(pp=2, board=[dict(kind="amulet", card=90001210)], hand=[])
        row = self.policy_probe(spec, 40, 15., skip_prob=.97)
        self.assertEqual((row[0], row[4]), (40, True))
        spec["me"].update(evo=1, board=[dict(kind="unit", card=10001110, atk=1, hp=1)])
        row = self.policy_probe(spec, 40, 15., skip_prob=.97)
        self.assertFalse(row[4])

    def test_nonfinite_search_parameters_fail_before_evaluation(self):
        g = sc.live_position(json.dumps(position()))
        for key in ("prior_coef", "skip_prob", "rollout_temp", "blend_prev", "min_cand_prob",
                    "close_margin", "early_margin", "evo_val", "sevo_val", "top_k"):
            kw = {key: 0 if key == "top_k" else float("nan")}
            with self.subTest(key=key, mode="one"), self.assertRaisesRegex(ValueError, key):
                sc.m1_search_game(self.teacher, g, threads=1, **kw)
            with self.subTest(key=key, mode="batch"), self.assertRaisesRegex(ValueError, key):
                sc.m1_search_batch(self.teacher, [], threads=1, **kw)
        for weight in (-.01, 1.01, 1.e30):
            with self.subTest(blend_prev=weight), self.assertRaisesRegex(ValueError, "blend_prev"):
                sc.m1_search_game(self.teacher, g, threads=1, blend_prev=weight)

    def test_finite_policy_and_coefficient_produce_finite_scores(self):
        spec = position()
        spec["me"].update(pp=10, max_pp=10, hand=[90004310], board=[])
        spec["opp"].update(hp=20, board=[])
        row = self.policy_probe(spec, 1, strength=np.finfo(np.float32).max, skip_prob=1.01, prior_coef=2.)
        self.assertEqual([a for a, *_ in row[1]], [1, 0])
        self.assertTrue(np.isfinite(row[1]).all(), row)
        self.assertLess(row[1][1][2], -1e30)

    def test_resetting_the_evaluator_resets_its_search_shortcuts(self):
        o, v, lg = np.zeros(1024 * 64, np.uint8), np.zeros(64, np.float32), np.zeros(112 * 64, np.float32)
        server = sc.NetServer(lambda n: None, o, v, lg, obs_size=1024)
        for reset in ("value", "heuristic"):
            t = sc.Teacher(worlds=1, reply=False, beam=3, lethal_budget=0)
            t.set_net(server, prior_k=1, step_prior_k=1, leaf_top=1, reply_leaf_top=1, reply_prior_k=1)
            reference = sc.Teacher(worlds=1, reply=False, beam=3, lethal_budget=0)
            for obj in (t, reference):
                if reset == "value":
                    values = np.zeros(64, np.float32)
                    obj.set_evaluator(lambda n, v=values: v[:n].fill(0), np.zeros(896 * 64, np.uint8), values)
                else:
                    obj.use_heuristic()
            self.assertEqual(t.prior_k, 0)
            a, b = [x.analyze(sc.live_position(json.dumps(position()))) for x in (t, reference)]
            self.assertEqual((a["q"], a["stats"]), (b["q"], b["stats"]))

    def test_invalid_weights_do_not_partially_change_the_teacher(self):
        t = sc.Teacher(worlds=1)
        o, v, lg = np.zeros(896 * 16, np.uint8), np.zeros(16, np.float32), np.zeros(112 * 16, np.float32)
        server = sc.NetServer(lambda n: None, o, v, lg)
        t.set_net(server, prior_k=3)
        for bad in (float("nan"), float("inf"), -float("inf")):
            with self.assertRaises(ValueError):
                t.reply_weight = bad
            with self.assertRaises(ValueError):
                t.set_heuristic(evo_point=999., hand_card=bad)
            for key in ("alpha", "win_value"):
                with self.assertRaises(ValueError):
                    t.set_net(server, **{key: bad})
                with self.assertRaises(ValueError):
                    t.set_evaluator(lambda n: None, o, v, **{key: bad})
            self.assertEqual((t.prior_k, t.reply_weight), (3, 1.))

    def test_constant_large_logit_shift_cannot_create_a_certain_action(self):
        spec = position()
        spec["opp"]["hp"] = 20
        scores = []
        for shift in (0., 1e30):
            t = sc.Teacher(worlds=1)
            o = np.zeros(896 * 32, np.uint8)
            v = np.zeros(32, np.float32)
            lg = np.zeros(112 * 32, np.float32)
            def evaluate(n):
                v[:n] = 0
                lg[:112 * n] = shift
            t.set_net(sc.NetServer(evaluate, o, v, lg, min_rows=1, max_wait_us=0))
            result = sc.m1_search_game(t, sc.live_position(json.dumps(spec)), threads=1, worlds=1,
                                       lethal_budget=0, rollout_temp=0, horizon=1)
            scores.append(result[:5])
        self.assertFalse(scores[0][-1])
        self.assertEqual(*scores)


if __name__ == "__main__":
    unittest.main()
