"""Compare play_match and generate between the Blood and Rust teachers.

Whole games only agree when both sides walk the search in the same order, so
run this against builds without position merging, or read it as a summary.
"""
from __future__ import annotations

import argparse
from concurrent.futures import ProcessPoolExecutor
import importlib
import json
import random
import sys
import time


def where(x, y):
    if getattr(x, "shape", 0) != getattr(y, "shape", 1):
        return str(x)[:200], str(y)[:200]
    at = (x != y).nonzero()
    return [int(i[0]) for i in at], len(at[0]), str(x[at][:4]), str(y[at][:4])


def job(args):
    start, limit, mode, tools = args
    import numpy as np
    import swb_core as rust
    import swb_native as blood
    ct = importlib.import_module(tools)
    sides = rust, blood
    for m in sides:
        m.load_bundle(str(ct.DATA / "bundle.json"))
    cards = json.loads((ct.DATA / "bundle.json").read_bytes())["cards"]
    decks = [(d["card_ids"], d["class_id"]) for d in json.loads((ct.DATA / "decks/fixtures.json").read_bytes())]

    def make(m, case, seed):
        shape, belief, heur, net, _ = case
        t = ct.setup(m, (shape, belief, heur, None, seed), info, None, np)
        if net:
            t.set_net(servers[m], **net)
        t.reuse_lines = seed % 3 != 0
        return t

    stop, seed, games, rows, bad = time.time() + limit, start, 0, 0, []
    while time.time() < stop:
        seed += 1000
        rng = random.Random(seed)
        info = ct.beliefs(cards, rng)
        cases = []
        for side in range(3):
            net = None
            if mode == "net":
                opts = dict(alpha=0.4, prior_k=rng.choice([0, 3]), leaf_top=0, reply_leaf_top=0, step_prior_k=0,
                            reply_prior_k=0, neural_beam=False)
                net = opts
            cases.append((rng.choice(ct.SHAPES[:4]),
                          rng.choice(["default", "pool", "arch", "cheat"]), rng.choice(ct.HEURISTICS), net, seed + side))
        # One server answers every network teacher of a match.
        width, masked, servers = rng.choice([896, 1024, 1792]), rng.random() < 0.5, {}
        for m in sides:
            fn, obs, val, logits, mask = ct.fake_net(np, width, 64, seed, masked)
            servers[m] = m.NetServer(fn, obs, val, logits, 8, 200, width, mask_buf=mask)
        specs = []
        for i in range(4):
            (da, ca), (db, cb) = rng.choice(decks), rng.choice(decks)
            specs.append((da, ca, db, cb, seed + i, i & 1))
        specs.append((da[:39], ca, db, cb, 1, 0))
        threads = rng.choice([1, 3])
        got = [m.play_match(specs, *(make(m, c, c[4]) for c in cases[:2]), threads) for m in sides]
        for i, (a, b) in enumerate(zip(*got)):
            games += 1
            keys = set(a) ^ set(b) or {k for k in a if k not in ("think_us", "error") and a[k] != b[k]}
            if keys or (a["error"] is None) != (b["error"] is None):
                bad.append((seed, i, "match", sorted(keys), a, b))
        a, b = (m.generate(specs, [make(m, c, c[4]) for c in cases], threads, seed) for m in sides)
        rows += int(a["n"])
        for k in sorted(set(a) | set(b)):
            x, y = a.get(k), b.get(k)
            if k == "results":
                same = [r[:3] for r in x] == [r[:3] for r in y] and [r[3] is None for r in x] == [r[3] is None for r in y]
            elif hasattr(x, "dtype"):
                same = x.dtype == y.dtype and x.shape == y.shape and x.tobytes() == y.tobytes()
            else:
                same = x == y
            if not same:
                bad.append((seed, -1, "generate", k, where(x, y)))
    return games, rows, bad


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--seconds", type=float, default=50)
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--mode", choices=["plain", "net"], default="plain")
    ap.add_argument("--start", type=int, default=0)
    ap.add_argument("--tools", default="compare_teacher")
    o = ap.parse_args()
    with ProcessPoolExecutor(o.workers) as pool:
        out = list(pool.map(job, [(o.start + i, o.seconds, o.mode, o.tools) for i in range(o.workers)]))
    bad = [b for r in out for b in r[2]]
    for b in bad[:5]:
        print(json.dumps(b, default=str))
    print(json.dumps(dict(mode=o.mode, games=sum(r[0] for r in out), rows=sum(r[1] for r in out), differ=len(bad))))
    sys.exit(bool(bad))
