"""Decision-by-decision comparison of the Blood and Rust search teachers."""
from __future__ import annotations

import argparse
from concurrent.futures import ProcessPoolExecutor
import json
import math
import os
from pathlib import Path
import random
import time

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT.parent / "swb-core/data"
STATS = "expanded evaluated eval_calls leaves errors lethal_nodes lethal_skipped".split()
SHAPES = [
    dict(worlds=1, beam=4, reply=False),
    dict(worlds=2, beam=6, reply_cap=6),
    dict(worlds=3, beam=8, per_root=1, lethal_budget=400),
    dict(worlds=2, beam=6, max_depth=3, node_cap=60, reply_node_cap=30, reply_cap=5),
    dict(worlds=2, beam=0, per_root=0, max_depth=6),
    dict(worlds=4, beam=12, threads=3, reply_cap=8),
]
HEURISTICS = [{}, dict(ephemeral=0.3, hand_card=0.5, hand_power=0.2, evo_point=1.7), dict(hand_power=0.4, hand_power_cap=3.0)]


def beliefs(cards, rng):
    legal = [c for c in cards if c["is_collectible"]]
    pool = {k: [c["card_id"] for c in legal if c["class_id"] in (0, k)] * 3 for k in range(1, 8)}
    decks = json.loads((DATA / "decks/fixtures.json").read_bytes())
    arch = {}
    for d in decks:
        ids = d["card_ids"]
        fill = sorted(set(ids))
        arch.setdefault(d["class_id"], {"alpha": 0.05, "entries": []})["entries"].append(
            (ids, math.log(rng.uniform(0.05, 1)), fill, [rng.uniform(0.1, 3) for _ in fill]))
    return dict(default=None, pool=pool, arch=arch, oracle=None, cheat=None)


def fake_net(np, width, cap, seed, masked):
    obs, val, logits = np.zeros(cap * width, np.uint8), np.zeros(cap, np.float32), np.zeros(cap * 112, np.float32)
    mask = np.zeros(cap * 112, np.uint8) if masked else None
    r = np.random.default_rng(seed)
    # Every partial sum stays below 2**24, so float32 products are exact.
    a, b = (r.integers(-9, 9, shape).astype(np.float32) for shape in (width, (width, 112)))

    def forward(n):
        x = obs[:n * width].reshape(n, width).astype(np.float32)
        val[:n] = (x @ a % 1009) / 1009 - 0.5
        z = (x @ b % 997).astype(np.float32) / 100
        if masked:
            z = z + mask[:n * 112].reshape(n, 112)
        logits[:n * 112] = z.ravel()
    return forward, obs, val, logits, mask


def setup(module, case, info, burst, np):
    shape, belief, heur, net, seed = case
    t = module.Teacher(**shape, seed=seed)
    if belief in ("oracle", "cheat"):
        t.set_belief(belief)
    elif belief != "default":
        t.set_belief(belief, info[belief])
    if burst is not None:
        t.set_burst_cards(burst)
    if heur:
        t.set_heuristic(**heur)
    if net:
        width, masked, opts, value_only = net
        fn, obs, val, logits, mask = fake_net(np, width, 64, seed, masked)
        if value_only:
            t.set_evaluator(fn, obs, val, 1.0, opts["alpha"], obs_size=width)
        else:
            t.set_net(module.NetServer(fn, obs, val, logits, 8, 200, width, mask_buf=mask), **opts)
    return t


def diff(a, b):
    for k in ("action", "lethal_worlds", "worlds", "trivial", "line", "all_lethal", "q"):
        if a[k] != b[k]:
            return k
    return None


def work(a, b):
    """Counters only. Equivalent positions may be merged by one side alone."""
    return next((k for k in STATS if a["stats"][k] != b["stats"][k]), None)


def job(args):
    start, count, mode, limit, strict = args
    import numpy as np
    import swb_core as rust
    import swb_native as blood
    for m in (rust, blood):
        m.load_bundle(str(DATA / "bundle.json"))
    cards = json.loads((DATA / "bundle.json").read_bytes())["cards"]
    decks = json.loads((DATA / "decks/fixtures.json").read_bytes())
    decks = [(d["card_ids"], d["class_id"]) for d in decks]
    ids = [c["card_id"] for c in cards]
    out, seen, spent, counters = [], 0, [0.0, 0.0], 0
    stop = time.time() + limit
    for seed in range(start, start + count):
        if time.time() > stop:
            break
        rng = random.Random(seed)
        info = beliefs(cards, rng)
        (da, ca), (db, cb) = rng.choice(decks), rng.choice(decks)
        games = [m.new_game(da, ca, db, cb, seed, seed & 1) for m in (rust, blood)]
        burst = rng.choice([None, [], sorted(rng.sample(ids, 60)) + [-x for x in rng.sample(ids, 20)]])
        teachers = []
        for seat in (0, 1):
            shape, heur = rng.choice(SHAPES), rng.choice(HEURISTICS)
            belief = rng.choice(["default", "pool", "arch", "arch", "oracle", "cheat"])
            net = None
            if mode == "net":
                opts = dict(alpha=rng.choice([0.0, 0.4, 1.0]), prior_k=rng.choice([0, 2, 5]), leaf_top=rng.choice([0, 1, 3]),
                            reply_leaf_top=rng.choice([0, 2]), step_prior_k=rng.choice([0, 0, 3]),
                            reply_prior_k=rng.choice([0, 0, 2]), neural_beam=rng.random() < 0.3)
                net = rng.choice([896, 1024, 1792]), rng.random() < 0.5, opts, rng.random() < 0.2
            case = shape, belief, heur, net, seed * 2 + seat
            weight, reuse = rng.choice([1.0, 0.6]), rng.random() < 0.5
            pair = [setup(m, case, info, burst, np) for m in (rust, blood)]
            for t in pair:
                t.reply_weight = weight
                t.reuse_lines = reuse
            teachers.append((pair, case))
        n = 0
        while not games[0].terminated and not games[0].truncated and time.time() < stop:
            seat = games[0].decision_player
            pair, case = teachers[seat]
            try:
                if rng.random() < 0.3:
                    before = [t.reused for t in pair]
                    a, b = (t.act(g) for t, g in zip(pair, games))
                    bad = None if a == b else "act"
                    if [t.reused for t in pair][0] - before[0] != pair[1].reused - before[1]:
                        bad = bad or "reused"
                    move = a
                else:
                    t0 = time.perf_counter()
                    a = pair[0].analyze(games[0])
                    t1 = time.perf_counter()
                    b = pair[1].analyze(games[1])
                    spent[0] += t1 - t0
                    spent[1] += time.perf_counter() - t1
                    bad, move = diff(a, b), a["action"]
            except Exception as exc:
                bad, a, b, move = f"{type(exc).__name__}: {exc}", None, None, None
            seen += 1
            if a is not None and isinstance(a, dict) and not bad:
                k = work(a, b)
                counters += k is not None
                if k and strict:
                    bad = k
            if bad:
                out.append((seed, n, bad, case[:4], a, b))
                break
            for g in games:
                g.step(move)
            n += 1
    return seen, out, spent, counters


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("first", type=int)
    p.add_argument("games", type=int)
    p.add_argument("--mode", choices=["plain", "net"], default="plain")
    p.add_argument("--workers", type=int, default=min(8, os.cpu_count() or 1))
    p.add_argument("--seconds", type=float, default=50)
    p.add_argument("--strict", action="store_true", help="also require equal search counters")
    a = p.parse_args()
    step = -(-a.games // a.workers)
    jobs = [(a.first + i, min(step, a.first + a.games - i - a.first), a.mode, a.seconds, a.strict) for i in range(0, a.games, step)]
    with ProcessPoolExecutor(a.workers) as pool:
        results = list(pool.map(job, jobs))
    bad = [x for _, xs, *_ in results for x in xs]
    for x in bad[:6]:
        print(json.dumps(x, default=str)[:1500])
    rust, blood = (sum(r[2][i] for r in results) for i in (0, 1))
    print(json.dumps(dict(mode=a.mode, decisions=sum(r[0] for r in results), diverged=len(bad), counters_differ=sum(r[3] for r in results),
                          speedup=round(rust / max(blood, 1e-9), 2))))
    raise SystemExit(bool(bad))


if __name__ == "__main__":
    main()
