"""Run seeded, legal Winterfest matches through the public Blood Python API.

Action selection uses only the mask and an independent RNG. Event capture,
byte checks and optional searches are observers and never choose actions.
The test is for consistency and coverage, not a performance benchmark.
"""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import math
import random
from pathlib import Path

import swb_native as native

INDEX = json.loads(Path(__file__).with_name("official.json").read_bytes())
ADDED = frozenset(r[0] for r in INDEX["cards"])
NEW = ADDED - set(INDEX["extra_ids"])


def check(value, message):
    if not value:
        raise AssertionError(message)


def build_pools():
    pool = json.loads(native.BUNDLE_PATH.read_bytes())["cards"]
    check(ADDED <= {r["card_id"] for r in pool}, "select the Winterfest build")
    return {
        (leader, recent): [r["card_id"] for r in pool if r["is_collectible"] and
                           r["class_id"] in (0, leader) and (not recent or r["card_id"] in NEW)]
        for leader in range(1, 8) for recent in (True, False)
    }


def decks(pools, seed, scope):
    rng = random.Random(80911 + seed)
    pair = []
    for side, leader in enumerate((1 + seed % 7, 1 + seed // 7 % 7)):
        fresh = scope == "winter" or (scope == "crossover" and side == seed % 2)
        # Draw without replacement from three physical copies of each card.
        # A short list of only eighteen legal names still supports forty slots.
        pair.extend((rng.sample(pools[leader, fresh] * 3, 40), leader))
    return pair


def view(g):
    return tuple((g.observation_v3(v), g.observation_v4(v)) for v in (0, 1))


def run_match(pools, seed, scope, args, stats):
    pair = decks(pools, seed, scope)
    g = native.Game(*pair, seed)
    g.set_record_events(True)
    g.reset(seed)
    rng = random.Random(seed + 108921)
    path = []
    event_no = 0
    try:
        while not g.terminated:
            check(len(path) < 4096, "non-terminating match")
            legal = g.legal_actions()
            check(legal and g.decision_player in (0, 1), "missing decision")
            a = rng.choice(legal[1:] if legal[0] == 0 and len(legal) > 1 and rng.randrange(20) else legal)
            snapshot = None
            if args.clone and len(path) % args.clone == 0:
                snapshot = g.clone_game()
                check(snapshot.mask() == g.mask(), "clone changed the mask")
            if args.search and len(path) >= 2 and len(path) % args.search == 0:
                original = view(g)
                table = g.search_worlds(seed=seed+1, worlds=4, horizon=3)
                check(set(table) == set(legal) and all(math.isfinite(x) for x in table.values()),
                      "invalid public search result")
                check(g.mask() == bytes(int(i in legal) for i in range(112)) and view(g) == original,
                      "search mutated the root")
                stats["searches"] += 1
            path.append(a)
            result = g.step(a)
            raw = g.drain_events()
            if snapshot:
                check(snapshot.step(a) == result and raw == snapshot.drain_events(), "clone replay diverged")
                check(snapshot.mask() == g.mask() and view(snapshot) == view(g), "clone state diverged")
                stats["clones"] += 1
            events = json.loads(raw)
            for e in events:
                event_no += 1
                check(e["seq"] == event_no and e["seat"] in (0, 1), "non-contiguous event sequence")
                cid = e.get("card_id")
                if e["kind"] == "card_played" and cid in NEW:
                    stats["played"].add(cid)
                    stats["plays"] += 1
                    if e.get("mode", "normal") != "normal":
                        stats["forms"].add((cid, e["mode"]))
                if cid in ADDED:
                    stats["seen"].add(cid)
            stats["events"] += len(events)
            stats["steps"] += 1
        check(g.winner in (0, 1) and not g.legal_actions(), "inconsistent terminal state")
        stats["winners"][g.winner] += 1
    except Exception as error:
        raise RuntimeError(f"scope={scope}, seed={seed}, path={path}") from error


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--games", type=int, default=490)
    ap.add_argument("--begin", type=int, default=0)
    ap.add_argument("--scope", choices=("winter", "crossover", "all", "cycle"), default="cycle")
    ap.add_argument("--clone", type=int, default=13, help="clone every N steps, zero disables")
    ap.add_argument("--search", type=int, default=0, help="public search every N steps, zero disables")
    ap.add_argument("--require-all", action="store_true", help="require actual plays of all new main cards")
    args = ap.parse_args()
    check(args.games > 0 and min(args.begin, args.clone, args.search) >= 0, "invalid counts")
    metadata = native.load_bundle(native.BUNDLE_PATH)
    pools = build_pools()
    stats = dict(steps=0, winners=Counter(), events=0, clones=0, searches=0,
                 played=set(), seen=set(), forms=set(), plays=0)
    for seed in range(args.begin, args.begin + args.games):
        scope = ("winter", "crossover", "all")[seed % 3] if args.scope == "cycle" else args.scope
        run_match(pools, seed, scope, args, stats)
    missing = sorted(NEW - stats["played"])
    stats.update(played=len(stats["played"]), seen=len(stats["seen"]), forms=sorted(stats["forms"]),
                 missing=missing, games=args.games, scope=args.scope, begin=args.begin,
                 rules_sha256=metadata[-1], library_sha256=hashlib.sha256(
                     (native.BUILD / "libswb.so").read_bytes()).hexdigest())
    print(json.dumps(stats, ensure_ascii=False, sort_keys=True))
    check(not args.require_all or not missing, f"new plays still missing: {missing}")


if __name__ == "__main__":
    main()
