"""Deterministic simulation workloads for compiler instrumentation.

Each process owns one native module and one process-local profile.
No model, checkpoint or training data is required.
"""

from __future__ import annotations

import hashlib
import json
import random
import sys
import time
from pathlib import Path

import numpy as np

CORE = Path(__file__).resolve().parents[1]
DATA = CORE / "data"


def main() -> None:
    moddir, part, seed = sys.argv[1], sys.argv[2], int(sys.argv[3])
    sys.path.insert(0, str(Path(moddir).resolve()))
    import swb_core as m

    if Path(m.__file__).resolve().parent != Path(moddir).resolve():
        raise RuntimeError("profile workload imported the wrong extension")
    m.load_bundle(str(DATA / "bundle.json"))
    trainable = set(json.loads((DATA / "catalog.json").read_text(encoding="utf-8"))["trainable"])
    cards = json.loads((DATA / "bundle.json").read_text(encoding="utf-8"))["cards"]
    pools = [[c["card_id"] for c in cards if c["card_id"] in trainable and c["class_id"] == cl] for cl in range(8)]
    fixtures = json.loads((DATA / "decks" / "fixtures.json").read_text(encoding="utf-8"))
    rng = random.Random(seed)
    h = hashlib.sha256()
    width = m.ACTION_SIZE

    def pool_pairs(n):
        def deck():
            cl = rng.randrange(1, 8)
            return rng.sample((pools[0] + pools[cl]) * 3, 40), cl
        return [(*deck(), *deck()) for _ in range(n)]

    def fixture_pairs(n):
        out = []
        for i in range(n):
            x, y = fixtures[i % len(fixtures)], fixtures[(i // len(fixtures) + i + 1) % len(fixtures)]
            out.append((x["card_ids"], x["class_id"], y["card_ids"], y["class_id"]))
        return out

    def priorities(n):
        # random priority per action; argmax over legal ones = random legal action
        return np.random.default_rng(seed).integers(1, 1 << 30, size=(16, n, width), dtype=np.int32)

    def run_rl(pairs, threads, steps):
        n = len(pairs)
        pr = priorities(n)
        env = m.BatchEnv(pairs, [seed * 100003 + i for i in range(n)], threads)
        if part.startswith("v4-"):
            public, private = m.OBS_V4_SIZE, m.ORACLE_V4_SIZE
            reset, step = env.reset_rl_v4_into, env.step_rl_v4_into
        else:
            public, private = m.OBS_V3_SIZE, m.ORACLE_OBS_SIZE
            reset, step = env.reset_rl_into, env.step_rl_into
        o = np.zeros(n * public, np.uint8)
        q = np.zeros(n * private, np.uint8)
        mk = np.zeros(n * width, np.uint8)
        r = np.zeros(n, np.float32)
        d = np.zeros(n, np.uint8)
        dp = np.zeros(n, np.uint8)
        reset(o, q, mk, dp)
        if any(env.errors()):
            raise RuntimeError("profile batch failed to reset")
        for i in range(steps):
            a = np.argmax(mk.reshape(n, width) * pr[i % 16], axis=1).astype(np.int64)
            step(a, o, q, mk, r, d, dp)
            if any(env.errors()):
                raise RuntimeError(f"profile step {i} failed")
            h.update(a.tobytes()); h.update(r.tobytes()); h.update(d.tobytes())
        h.update(o.tobytes()); h.update(q.tobytes())

    def run_sp(pairs, threads, steps):
        n = len(pairs)
        pr = priorities(n)
        env = m.BatchEnv(pairs, [seed * 1000003 + i * 7919 for i in range(n)], threads)
        o = np.zeros(n * m.OBS_SIZE, np.uint8)
        mk = np.zeros(n * width, np.uint8)
        r = np.zeros(n, np.float32)
        d = np.zeros(n, np.uint8)
        dp = np.zeros(n, np.uint8)
        env.reset_into(o, mk)
        for i in range(steps):
            a = np.argmax(mk.reshape(n, width) * pr[i % 16], axis=1).astype(np.int64)
            env.step_into(a, o, mk, r, d, dp)
            if any(env.errors()):
                raise RuntimeError(f"self-play step {i} failed")
            h.update(a.tobytes()); h.update(r.tobytes())
        h.update(o.tobytes())

    t0 = time.perf_counter()
    if part in ("rl1", "v4-rl1"):
        run_rl(pool_pairs(256), 1, 500)
        run_rl(fixture_pairs(256), 1, 300)
    elif part in ("rl16", "v4-rl16"):
        run_rl(pool_pairs(2048), 16, 250)
        run_rl(fixture_pairs(2048), 16, 120)
    elif part == "sp":
        run_sp(pool_pairs(512), 16, 300)
        run_sp(fixture_pairs(256), 1, 200)
    elif part == "m1":
        t = m.Teacher(worlds=2, reply=False)
        t.set_belief("pool", {2: [10001110] * 40})
        for size in (m.OBS_V3_SIZE, m.OBS_V4_SIZE):
            obs = np.zeros(128 * size, np.uint8)
            v = np.zeros(128, np.float32)
            logits = np.zeros(128 * width, np.float32)

            def evaluate(n):
                v[:n].fill(0)
                logits[:n * width].fill(0)

            t.set_net(m.NetServer(evaluate, obs, v, logits, 1, 0, size), prior_k=2)
            inputs = []
            for i in range(64):
                spec = {
                    "turn": 15, "first": 0,
                    "me": {"class_id": 2, "hp": 10 + i % 11, "pp": 2 + i % 5, "max_pp": 8, "turns_started": 8,
                           "hand": [10222310, 10031310], "deck": [10002120, 10843310],
                           "board": [{"kind": "unit", "card": 10001110, "atk": 1, "hp": 1}]},
                    "opp": {"class_id": 2, "hp": 12 + i % 9, "turns_started": 7, "deck_count": 5,
                            "board": [{"kind": "unit", "card": 10001130, "atk": 4, "hp": 4}]},
                }
                inputs.append((json.dumps(spec), seed + i))
            rows = m.m1_search_batch(t, inputs, threads=4, worlds=3, horizon=3, rollout_temp=0, lethal_budget=0)
            if len(rows) != len(inputs):
                raise RuntimeError("incomplete M1 workload")
            h.update(json.dumps([row[:5] for row in rows], allow_nan=False).encode())
    elif part == "teach":
        t = m.Teacher(threads=16, seed=seed)
        ps = pool_pairs(3) + fixture_pairs(1)
        specs = [(a, ca, b, cb, seed * 31 + i, i % 2) for i, (a, ca, b, cb) in enumerate(ps)]
        out = m.generate(specs, [t], 16, seed)
        for k in ("obs", "mask", "q", "action", "outcome", "turn", "seat", "game"):
            h.update(np.ascontiguousarray(out[k]).tobytes())
    else:
        raise SystemExit(f"unknown part {part!r}")
    print(json.dumps({"part": part, "seed": seed, "seconds": round(time.perf_counter() - t0, 3), "sha": h.hexdigest()}))


if __name__ == "__main__":
    main()
