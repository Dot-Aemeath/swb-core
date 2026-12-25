"""Comprehensive Wave-1 Python API parity tests for swb_native (base 982 & winter 1064)."""
from __future__ import annotations

import hashlib
import json
import os
import unittest
from pathlib import Path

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


class ApiParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.bundle_stats = sn.load_bundle(sn.BUNDLE_PATH)
        r = _rust()
        if r is not None:
            r_stats = r.load_bundle(str(sn.BUNDLE_PATH))
            assert r_stats == cls.bundle_stats, (r_stats, cls.bundle_stats)
        cls.decks = {}
        for leader in (1, 2, 3):
            pool = [c["id"] for c in sn._index if c["collectible"] and c["class_id"] in (0, leader)]
            cls.decks[leader] = (pool * 3)[:40]

    def _pair(self, ca=1, cb=2):
        return (self.decks[ca], ca, self.decks[cb], cb)

    def test_module_constants_and_metadata_caching(self):
        self.assertEqual(sn.OBS_SIZE, 896)
        self.assertEqual(sn.OBS_V3_SIZE, 1024)
        self.assertEqual(sn.OBS_V4_SIZE, 1792)
        self.assertEqual(sn.ORACLE_OBS_SIZE, 256)
        self.assertEqual(sn.ORACLE_V4_SIZE, 256)
        self.assertEqual(sn.V4_VOCAB_MAX_ROWS, 4097)
        self.assertEqual(sn.OBS_VERSION, 2)
        self.assertEqual(sn.OBS_V3_VERSION, 3)
        self.assertEqual(sn.OBS_V4_VERSION, 4)
        self.assertEqual(sn.ACTION_SIZE, 112)
        for name in (
            "SPELLBOOST_RECIPIENT_VERSION",
            "ATTACK_LIMIT_VERSION",
            "EXTRA_PP_FLAGS_VERSION",
            "PLAYED_COSTS_VERSION",
            "ENTRY_PROGRESS_VERSION",
        ):
            self.assertEqual(getattr(sn, name), 1, name)

        expected_sha = hashlib.sha256(Path(sn.BUNDLE_PATH).read_bytes()).hexdigest()
        self.assertEqual(sn.loaded_bundle_sha256(), expected_sha)

        # Cached schema & vocab return identical objects across calls
        s1, s2 = sn.obs_v4_schema_json(), sn.obs_v4_schema_json()
        self.assertIs(s1, s2)
        h1, h2 = sn.obs_v4_schema_sha256(), sn.obs_v4_schema_sha256()
        self.assertIs(h1, h2)
        self.assertEqual(h1, hashlib.sha256(s1.encode("utf8")).hexdigest())

        v1, v2 = sn.obs_v4_vocab_json(), sn.obs_v4_vocab_json()
        self.assertIs(v1, v2)
        vocab = json.loads(v1)
        expected_cards = 1064 if _is_winter() else 982
        self.assertEqual(self.bundle_stats[0], expected_cards)
        self.assertEqual(vocab["count"], expected_cards)
        self.assertEqual(len(vocab["entries"]), expected_cards)
        self.assertEqual(vocab["max_rows"], sn.V4_VOCAB_MAX_ROWS)

        r = _rust()
        if r is not None:
            for name in (
                "SPELLBOOST_RECIPIENT_VERSION",
                "ATTACK_LIMIT_VERSION",
                "EXTRA_PP_FLAGS_VERSION",
                "PLAYED_COSTS_VERSION",
                "ENTRY_PROGRESS_VERSION",
            ):
                self.assertEqual(getattr(sn, name), getattr(r, name), name)
            self.assertEqual(v1, r.obs_v4_vocab_json())
            self.assertEqual(s1, r.obs_v4_schema_json())
            self.assertEqual(h1, r.obs_v4_schema_sha256())

    def test_obs_v4_unknown_bounds_and_fields(self):
        u = sn.ObsV4Unknown(17, 255)
        self.assertEqual(u.format_id, 17)
        self.assertEqual(u.global_unknown, 255)
        u.format_id = np.uint8(9)
        self.assertEqual(u.format_id, 9)
        for attr in ("format_id", "global_unknown"):
            for bad in (-1, 256, 1024):
                with self.assertRaises(OverflowError):
                    setattr(u, attr, bad)
            with self.assertRaises(TypeError):
                setattr(u, attr, "7")

        for attr, n in (
            ("hand_unknown", 9),
            ("board_unknown", 10),
            ("emblem_unknown", 10),
            ("faith_unknown", 8),
            ("action_unknown", 112),
        ):
            self.assertEqual(getattr(u, attr), bytes(n))
            val = bytes((i * 7) % 256 for i in range(n))
            setattr(u, attr, list(val))
            self.assertEqual(getattr(u, attr), val)
            with self.assertRaises(ValueError):
                setattr(u, attr, bytes(n - 1))

    def test_game_properties_clone_perspective_and_truncation(self):
        pair = self._pair()
        g = sn.Game(*pair, 101)
        self.assertEqual(g.ensure_fixes, 0)
        self.assertFalse(g.truncated)
        self.assertFalse(g.terminated)
        self.assertIsNone(g.winner)
        self.assertEqual(g.agent_steps, 0)

        for bad_p in (-1, 2, 99):
            with self.assertRaises(ValueError):
                g.observation_v3(bad_p)
            with self.assertRaises(ValueError):
                g.observation_v4(bad_p)

        # Clone deep-copies ObsV4Unknown and uses independent scratch buffers
        u = sn.ObsV4Unknown(5, 11)
        g.set_obs_v4_unknown(u)
        clone = g.clone_game()
        self.assertIsNot(g._obs_buf, clone._obs_buf)
        self.assertIsNot(g._info_buf, clone._info_buf)
        self.assertIsNot(g._unknown, clone._unknown)
        v_before = clone.observation_v4()
        g.set_obs_v4_unknown(sn.ObsV4Unknown(99, 77))
        self.assertEqual(clone.observation_v4(), v_before)
        self.assertNotEqual(g.observation_v4(), v_before)

        # Truncation via swb_limits is surfaced through Game.step() and Game.truncated
        flags = np.empty(1, np.uint8)
        sn._invoke(sn.LIB.swb_limits, g._state, 3, 200, flags)
        for step_idx in range(3):
            act = g.legal_actions()[0]
            rew, term, trunc = g.step(act)
            self.assertEqual(rew, 0.0)
            self.assertFalse(term)
            self.assertEqual(trunc, step_idx == 2)
            self.assertEqual(g.truncated, step_idx == 2)
        self.assertTrue(g.truncated)
        self.assertEqual(g.legal_actions(), [])
        with self.assertRaises(ValueError):
            g.step(0)

        # Reset clears truncation and restores default 2000/200 limits
        g.reset(102)
        self.assertFalse(g.truncated)
        self.assertEqual(len(g.legal_actions()), 16)
        for _ in range(5):
            g.step(g.legal_actions()[0])
        self.assertFalse(g.truncated)

        # new_game preserves explicit first player and default limits
        ng = sn.new_game(*pair, 77, 1)
        self.assertEqual(ng.decision_player, 1)
        self.assertFalse(ng.truncated)
        ng.reset(78)
        self.assertEqual(ng.decision_player, 1)

    def test_batch_threads_empty_validation_and_v2(self):
        empty = sn.BatchEnv([], [], threads=4)
        self.assertEqual(len(empty), 0)
        self.assertEqual(empty.threads, 0)
        self.assertEqual(empty.errors(), b"")
        self.assertEqual(empty.episodes(), [])
        self.assertEqual(empty.terminal_turns(), [])
        self.assertEqual(empty.truncations(), [])
        z8 = np.empty(0, np.uint8)
        empty.reset_rl_into(z8, z8, z8, z8)
        empty.step_rl_into(np.empty(0, np.int64), z8, z8, z8, np.empty(0, np.float32), z8, z8)
        with self.assertRaises(ValueError):
            empty.game(0)

        pair = self._pair()
        with self.assertRaises(OverflowError):
            sn.BatchEnv([pair], [1], threads=-1)

        env = sn.BatchEnv([pair] * 4, [10, 11, 12, 13], threads=2)
        self.assertEqual(env.threads, 2)
        with self.assertRaises(AttributeError):
            env.threads = 1

        # V2 reset & step match single Game
        obs, mask = env.reset()
        self.assertEqual(obs.shape, (4 * sn.OBS_SIZE,))
        self.assertEqual(mask.shape, (4 * sn.ACTION_SIZE,))
        g0 = sn.Game(*pair, 10)
        self.assertEqual(obs[:sn.OBS_SIZE].tobytes(), g0.observation())
        self.assertEqual(mask[:sn.ACTION_SIZE].tobytes(), g0.mask())

        acts = np.array([45, 45, 45, 45], np.int64)
        o2, m2, r2, d2, p2 = env.step(acts)
        g0.step(45)
        self.assertEqual(o2[:sn.OBS_SIZE].tobytes(), g0.observation())
        self.assertEqual(m2[:sn.ACTION_SIZE].tobytes(), g0.mask())
        self.assertEqual(float(r2[0]), 0.0)
        self.assertEqual(int(d2[0]), 0)
        self.assertEqual(int(p2[0]), g0.decision_player)

        # Overlapping buffers & bad dtypes/striding rejected
        big = np.zeros(4 * sn.OBS_V3_SIZE, np.uint8)
        ora = np.zeros(4 * 256, np.uint8)
        dp = np.zeros(4, np.uint8)
        with self.assertRaisesRegex(ValueError, "overlap"):
            env.reset_rl_into(big, ora, big[:4 * 112], dp)
        ro = np.zeros(4 * 112, np.uint8)
        ro.flags.writeable = False
        with self.assertRaises(ValueError):
            env.reset_rl_into(big, ora, ro, dp)
        with self.assertRaises(ValueError):
            env.reset_rl_into(big, ora, np.zeros(8 * 112, np.uint8)[::2], dp)

    def test_batch_v4_format_id_and_unknown_overlay_parity(self):
        pairs = [self._pair(1, 2), self._pair(2, 3), self._pair(3, 1), self._pair(1, 3)]
        seeds = [201, 202, 203, 204]
        n = len(pairs)

        cases = [
            # (format_id, unknown_format_id, global_unknown)
            (0, None, None),
            (37, None, None),
            (37, 0, 19),   # Regression: unknown.format_id==0 must inherit format_id=37
            (37, 11, 19),  # Explicit unknown.format_id==11 takes precedence over format_id=37
        ]

        r = _rust()
        for fmt_id, u_fmt, g_unk in cases:
            with self.subTest(fmt_id=fmt_id, u_fmt=u_fmt, g_unk=g_unk):
                b_env = sn.BatchEnv(pairs, seeds, threads=1)
                bo = np.zeros(n * sn.OBS_V4_SIZE, np.uint8)
                bc = np.zeros(n * 256, np.uint8)
                bm = np.zeros(n * 112, np.uint8)
                br = np.zeros(n, np.float32)
                bd = np.zeros(n, np.uint8)
                bp = np.zeros(n, np.uint8)

                b_unk = None if u_fmt is None else sn.ObsV4Unknown(u_fmt, g_unk)
                if b_unk is not None:
                    b_unk.hand_unknown = bytes(range(1, 10))
                b_env.reset_rl_v4_into(bo, bc, bm, bp, format_id=fmt_id, unknown=b_unk)

                # Verify effective format_id in every obs_v4 row (byte 1)
                expected_fmt = fmt_id if (u_fmt is None or u_fmt == 0) else u_fmt
                rows = bo.reshape(n, sn.OBS_V4_SIZE)
                self.assertTrue(np.all(rows[:, 1] == expected_fmt))

                # Compare single Game.observation_v4 with equivalent overlay
                g_expected = sn.Game(*pairs[0], seeds[0])
                game_unk = sn.ObsV4Unknown(expected_fmt, 0 if g_unk is None else g_unk)
                if u_fmt is not None:
                    game_unk.hand_unknown = bytes(range(1, 10))
                self.assertEqual(rows[0].tobytes(), g_expected.observation_v4(unknown=game_unk))

                # Also verify step_rl_v4_into
                acts = np.array([45] * n, np.int64)
                b_env.step_rl_v4_into(acts, bo, bc, bm, br, bd, bp, format_id=fmt_id, unknown=b_unk)
                self.assertTrue(np.all(bo.reshape(n, sn.OBS_V4_SIZE)[:, 1] == expected_fmt))

                if r is not None:
                    r_env = r.BatchEnv(pairs, seeds, threads=1)
                    ro = np.zeros_like(bo)
                    rc = np.zeros_like(bc)
                    rm = np.zeros_like(bm)
                    rr = np.zeros_like(br)
                    rd = np.zeros_like(bd)
                    rp = np.zeros_like(bp)
                    r_unk = None if u_fmt is None else r.ObsV4Unknown(u_fmt, g_unk)
                    if r_unk is not None:
                        r_unk.hand_unknown = bytes(range(1, 10))
                    r_env.reset_rl_v4_into(ro, rc, rm, rp, format_id=fmt_id, unknown=r_unk)
                    r_env.step_rl_v4_into(acts, ro, rc, rm, rr, rd, rp, format_id=fmt_id, unknown=r_unk)
                    np.testing.assert_array_equal(bo, ro)
                    np.testing.assert_array_equal(bc, rc)
                    np.testing.assert_array_equal(bm, rm)
                    np.testing.assert_array_equal(br, rr)
                    np.testing.assert_array_equal(bd, rd)
                    np.testing.assert_array_equal(bp, rp)

    def test_batch_truncation_and_subslice_and_reconfigure(self):
        pairs = [self._pair(1, 2)] * 4
        seeds = [301, 302, 303, 304]
        env = sn.BatchEnv(pairs, seeds, threads=1)
        o = np.zeros(4 * 1024, np.uint8)
        c = np.zeros(4 * 256, np.uint8)
        m = np.zeros(4 * 112, np.uint8)
        r = np.zeros(4, np.float32)
        d = np.zeros(4, np.uint8)
        p = np.zeros(4, np.uint8)
        env.reset_rl_into(o, c, m, p)

        # Force slot 1 to truncate after 2 agent steps
        flags = np.empty(1, np.uint8)
        sn._invoke(sn.LIB.swb_limits, env._state[1:2], 2, 200, flags)

        for step_idx in range(2):
            acts = np.array([int(np.flatnonzero(m[i * 112:(i + 1) * 112])[0]) for i in range(4)], np.int64)
            env.step_rl_into(acts, o, c, m, r, d, p)
            if step_idx == 0:
                self.assertEqual(env.truncations(), [False, False, False, False])
            else:
                self.assertEqual(env.truncations(), [False, True, False, False])
                self.assertEqual(int(d[1]), 1)
                self.assertEqual(float(r[1]), 0.0)
                self.assertIsNone(env.terminal_turns()[1])
                self.assertEqual(env.episodes()[1], 1)

        # Sub-slice [1..3) step only touches slots 1 & 2
        so = np.zeros(2 * 1024, np.uint8)
        sc = np.zeros(2 * 256, np.uint8)
        sm = np.zeros(2 * 112, np.uint8)
        sp = np.zeros(2, np.uint8)
        env.reset_rl_into(so, sc, sm, sp, start=1, end=3)
        self.assertEqual(env.game(1).agent_steps, 0)
        self.assertGreater(env.game(0).agent_steps, 0)

        # Reconfigure slot 1 restores default limits (2000/200)
        env.reconfigure_slots([1], [self._pair(2, 3)], [999])
        env.reset_rl_into(o, c, m, p)
        for _ in range(4):
            acts = np.array([int(np.flatnonzero(m[i * 112:(i + 1) * 112])[0]) for i in range(4)], np.int64)
            env.step_rl_into(acts, o, c, m, r, d, p)
        self.assertEqual(env.truncations(), [False, False, False, False])

    def test_batch_anti_loop_reconfigure_and_quarantine_parity(self):
        # Construct a legal class-1 deck containing 3x 10213310 (花园的指引, fuses any class-1 card)
        # so begin_fusion -> fusion:cancel returns to the identical public state on turn 1.
        forest_pool = [
            c["id"] for c in sn._index
            if c["collectible"] and c["class_id"] == 1 and c["id"] != 10213310
        ]
        fusion_deck = [10213310] * 3 + (forest_pool * 3)[:37]
        pair_f = (fusion_deck, 1, fusion_deck, 1)
        pair_other = self._pair(2, 3)

        # Find a seed where player 0 opens with 10213310 in hand and can begin_fusion on turn 1
        found_seed = None
        for seed in range(200):
            g = sn.Game(*pair_f, seed)
            g.step(45)
            g.step(45)
            fusions = [a for a in g.legal_actions() if 79 <= a < 106 and json.loads(sn.describe_action(g, a))["type"] == "begin_fusion"]
            if fusions:
                found_seed = seed
                break
        self.assertIsNotNone(found_seed, "expected a seed with turn-1 begin_fusion")

        r = _rust()
        for anti_loop in (True, False):
            with self.subTest(anti_loop=anti_loop):
                b_env = sn.BatchEnv([pair_f, pair_other], [found_seed, 500], threads=1)
                bo = np.zeros(2 * 1024, np.uint8)
                bc = np.zeros(2 * 256, np.uint8)
                bm = np.zeros(2 * 112, np.uint8)
                br = np.zeros(2, np.float32)
                bd = np.zeros(2, np.uint8)
                bp = np.zeros(2, np.uint8)
                b_env.reset_rl_into(bo, bc, bm, bp, anti_loop=anti_loop)

                r_env = r.BatchEnv([pair_f, pair_other], [found_seed, 500], threads=1) if r is not None else None
                if r_env is not None:
                    ro, rc, rm = np.zeros_like(bo), np.zeros_like(bc), np.zeros_like(bm)
                    rr, rd, rp = np.zeros_like(br), np.zeros_like(bd), np.zeros_like(bp)
                    r_env.reset_rl_into(ro, rc, rm, rp, anti_loop=anti_loop)

                # Step through both mulligans (keep all: 45)
                for _ in range(2):
                    acts = np.array([45, 45], np.int64)
                    b_env.step_rl_into(acts, bo, bc, bm, br, bd, bp, anti_loop=anti_loop)
                    if r_env is not None:
                        r_env.step_rl_into(acts, ro, rc, rm, rr, rd, rp, anti_loop=anti_loop)

                # Locate begin_fusion action on slot 0
                g0 = b_env.game(0)
                fuse_act = next(
                    a for a in g0.legal_actions()
                    if 79 <= a < 106 and json.loads(sn.describe_action(g0, a))["type"] == "begin_fusion"
                )
                self.assertEqual(int(bm[fuse_act]), 1)

                # Execute begin_fusion on slot 0
                acts = np.array([fuse_act, 0], np.int64)
                b_env.step_rl_into(acts, bo, bc, bm, br, bd, bp, anti_loop=anti_loop)
                if r_env is not None:
                    r_env.step_rl_into(acts, ro, rc, rm, rr, rd, rp, anti_loop=anti_loop)

                # Locate fusion:cancel option on slot 0
                g0_mid = b_env.game(0)
                cancel_act = next(
                    a for a in g0_mid.legal_actions()
                    if json.loads(sn.describe_action(g0_mid, a)).get("option", {}).get("option_id") == "fusion:cancel"
                )
                acts = np.array([cancel_act, 0], np.int64)
                b_env.step_rl_into(acts, bo, bc, bm, br, bd, bp, anti_loop=anti_loop)
                if r_env is not None:
                    r_env.step_rl_into(acts, ro, rc, rm, rr, rd, rp, anti_loop=anti_loop)
                    np.testing.assert_array_equal(bo, ro)
                    np.testing.assert_array_equal(bm, rm)

                # Under anti_loop=True, fuse_act is suppressed (0); under anti_loop=False, still 1!
                self.assertEqual(int(bm[fuse_act]), 0 if anti_loop else 1)

        # Differential reconfigure_slots vs Rust: untouched slots keep exact state & episodes
        if r is not None:
            pairs4 = [self._pair(1, 2), self._pair(2, 3), self._pair(3, 1), self._pair(1, 3)]
            seeds4 = [601, 602, 603, 604]
            b_env = sn.BatchEnv(pairs4, seeds4, threads=2)
            r_env = r.BatchEnv(pairs4, seeds4, threads=2)
            bo, bc, bm = np.zeros(4 * 1024, np.uint8), np.zeros(4 * 256, np.uint8), np.zeros(4 * 112, np.uint8)
            br, bd, bp = np.zeros(4, np.float32), np.zeros(4, np.uint8), np.zeros(4, np.uint8)
            ro, rc, rm = np.zeros_like(bo), np.zeros_like(bc), np.zeros_like(bm)
            rr, rd, rp = np.zeros_like(br), np.zeros_like(bd), np.zeros_like(bp)
            b_env.reset_rl_into(bo, bc, bm, bp)
            r_env.reset_rl_into(ro, rc, rm, rp)
            for _ in range(15):
                acts = np.array([int(np.flatnonzero(rm[i * 112:(i + 1) * 112])[0]) for i in range(4)], np.int64)
                b_env.step_rl_into(acts, bo, bc, bm, br, bd, bp)
                r_env.step_rl_into(acts, ro, rc, rm, rr, rd, rp)
            b_env.reconfigure_slots([1, 3], [pair_f, self._pair(1, 2)], [9001, 9002])
            r_env.reconfigure_slots([1, 3], [pair_f, self._pair(1, 2)], [9001, 9002])
            # Reset only the reconfigured slots (leaving untouched slots 0 & 2 mid-game!)
            for slot in (1, 3):
                b_env.reset_rl_into(bo[slot * 1024:(slot + 1) * 1024], bc[slot * 256:(slot + 1) * 256],
                                    bm[slot * 112:(slot + 1) * 112], bp[slot:slot + 1], start=slot, end=slot + 1)
                r_env.reset_rl_into(ro[slot * 1024:(slot + 1) * 1024], rc[slot * 256:(slot + 1) * 256],
                                    rm[slot * 112:(slot + 1) * 112], rp[slot:slot + 1], start=slot, end=slot + 1)
            for _ in range(10):
                acts = np.array([int(np.flatnonzero(rm[i * 112:(i + 1) * 112])[0]) for i in range(4)], np.int64)
                b_env.step_rl_into(acts, bo, bc, bm, br, bd, bp)
                r_env.step_rl_into(acts, ro, rc, rm, rr, rd, rp)
                np.testing.assert_array_equal(bo, ro)
                np.testing.assert_array_equal(bc, rc)
                np.testing.assert_array_equal(bm, rm)
                self.assertEqual(b_env.episodes(), r_env.episodes())
                self.assertEqual(b_env.errors(), r_env.errors())
                self.assertEqual(b_env.terminal_turns(), r_env.terminal_turns())

        # Quarantine check: corrupting a lane's state triggers quarantine (error==3) on step,
        # causes BatchEnv.game(i) to raise RuntimeError("Batch row requires reset"),
        # and reset_rl_into clears quarantine cleanly.
        q_env = sn.BatchEnv([pair_other, pair_other], [701, 702], threads=1)
        qo, qc, qm = np.zeros(2 * 1024, np.uint8), np.zeros(2 * 256, np.uint8), np.zeros(2 * 112, np.uint8)
        qr, qd, qp = np.zeros(2, np.float32), np.zeros(2, np.uint8), np.zeros(2, np.uint8)
        q_env.reset_rl_into(qo, qc, qm, qp)
        # Trigger quarantine on slot 0 cleanly (verify tail layout via default 2000/200 limits,
        # then set Lane.quarantined=true while keeping g.turn valid).
        if int(q_env._state[0, -6]) == 2000 and int(q_env._state[0, -5]) == 200:
            q_env._state[0, -8] |= np.uint64(1 << 8)
            q_env.step_rl_into(np.array([45, 45], np.int64), qo, qc, qm, qr, qd, qp)
            self.assertEqual(q_env.errors()[0], 3)
            self.assertEqual(q_env.errors()[1], 0)
            self.assertEqual(int(qd[0]), 1)
            self.assertEqual(float(qr[0]), 0.0)
            self.assertTrue(np.all(qm[:112] == 0))
            with self.assertRaisesRegex(RuntimeError, "Batch row requires reset"):
                q_env.game(0)
            # Slot 1 remains completely healthy
            self.assertEqual(q_env.game(1).agent_steps, 1)
            # Sub-slice reset clears quarantine cleanly on slot 0
            q_env.reset_rl_into(qo[:1024], qc[:256], qm[:112], qp[:1], start=0, end=1)
            self.assertEqual(q_env.errors()[0], 0)
            self.assertEqual(q_env.game(0).agent_steps, 0)

    def test_winter_build_smoke(self):
        if not _is_winter():
            self.skipTest("winter-only check")
        # Ensure winter-exclusive cards work in both Game and BatchEnv
        winter_ids = [c["id"] for c in sn._index if c["id"] >= 11100000 and c["collectible"]]
        self.assertGreater(len(winter_ids), 50)
        pair = self._pair(1, 2)
        env = sn.BatchEnv([pair] * 8, list(range(500, 508)), threads=2)
        o = np.zeros(8 * sn.OBS_V4_SIZE, np.uint8)
        c = np.zeros(8 * 256, np.uint8)
        m = np.zeros(8 * 112, np.uint8)
        r = np.zeros(8, np.float32)
        d = np.zeros(8, np.uint8)
        p = np.zeros(8, np.uint8)
        env.reset_rl_v4_into(o, c, m, p, format_id=5)
        for _ in range(30):
            acts = np.array([int(np.flatnonzero(m[i * 112:(i + 1) * 112])[0]) for i in range(8)], np.int64)
            env.step_rl_v4_into(acts, o, c, m, r, d, p, format_id=5)
        self.assertEqual(env.errors(), bytes(8))
        self.assertTrue(np.all(o.reshape(8, sn.OBS_V4_SIZE)[:, 1] == 5))


if __name__ == "__main__":
    unittest.main()
