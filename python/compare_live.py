"""Compare whole games, and positions rebuilt from live JSON, with Rust.

compare_live.py FIRST GAMES [--mode legal|custom|live|resume] [--workers N]

legal and custom check actions, events and all four observations at each step.
live rebuilds every decision from the JSON of both engines, in both engines.
Each rebuilt position must offer its viewer the original actions and view.
resume plays on from rebuilt positions and compares what both players see.
"""
from __future__ import annotations

import argparse
from collections import Counter
from multiprocessing import Pool
from pathlib import Path
import random
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))

METHODS = "observation_v3,observation_v4,observation_oracle,observation_oracle_v4".split(",")


def whole_game(seed, custom=False):
    import json
    import obs_diff
    if not hasattr(obs_diff, "vocab"):
        obs_diff.vocab = json.loads((obs_diff.blood.ROOT.parent / "swb-core/data/bundle.json").read_text(encoding="utf-8"))["cards"]
    args = argparse.Namespace(custom=custom, action_seed=71, methods=METHODS, verbose=False, all=False,
                              last=3, show=[], ignore_events=False)
    return Counter(map(str, obs_diff.run(seed, args)))


def view(game, seat):
    # A pending choice is not part of the live format.
    legal = tuple(game.legal_actions())
    return legal, bytes(game.observation_v3(seat)), bytes(game.observation_v4(seat))


def live_game(seed, only=None):
    from compare_native import blood, cards, decks, rust
    custom = seed % 3 == 2
    pair = decks(seed, custom, cards=cards, leaders=(1 + seed % 7, 1 + (seed // 7) % 7))
    pairs = [(lib, (lib.Game.from_custom_decks if custom else lib.Game)(*pair, seed)) for lib in (rust, blood)]
    for _, game in pairs:
        game.reset(seed)
    real = pairs[0][1]
    rng = random.Random(71 + seed)
    bad = Counter()
    step = 0
    while True:
        legal = real.legal_actions()
        action = rng.choice(legal[1:] if legal[0] == 0 and len(legal) > 1 and rng.randrange(20) else legal)
        for _, game in pairs:
            game.step(action)
        step += 1
        if real.terminated:
            return bad
        # End turn is legal exactly at an ordinary main-phase decision.
        if real.legal_actions()[0] != 0 or (only is not None and step != only):
            continue
        seat = real.decision_player
        expected = view(real, seat)
        for writer, (lib, game) in zip("RB", pairs):
            text = lib.live_view(game, seat, 0)
            for reader, (other, _) in zip("RB", pairs):
                rebuilt = other.live_position(text)
                got = view(rebuilt, rebuilt.decision_player)
                for name, x, y in zip(("actions", "v3", "v4"), expected, got):
                    if x != y:
                        bad[f"{writer}->{reader} {name} at {step}"] += 1


def resumed_game(seed, only=None):
    from compare_native import blood, cards, decks, rust
    pair = decks(seed, True, cards=cards, leaders=(1 + seed % 7, 1 + (seed // 7) % 7))
    real = rust.Game.from_custom_decks(*pair, seed)
    real.reset(seed)
    rng = random.Random(seed)
    bad = Counter()
    step = 0
    while not real.terminated:
        # An open choice is not part of the live format.
        if real.legal_actions()[0] == 0 and rng.random() < 0.3 and only in (None, step):
            text = rust.live_view(real, real.decision_player, 0)
            games = [lib.live_position(text) for lib in (rust, blood)]
            line = random.Random(seed * 1000 + step)
            for depth in range(12):
                seen = [(*view(g, 0), *view(g, 1)) for g in games]
                if seen[0] != seen[1]:
                    bad[f"position {step} after {depth} actions"] += 1
                    break
                if games[0].terminated:
                    break
                action = line.choice(games[0].legal_actions())
                for g in games:
                    g.step(action)
        real.step(rng.choice(real.legal_actions()))
        step += 1
    return bad


def check(job):
    mode, seed, step = job
    try:
        special = {"live": live_game, "resume": resumed_game}.get(mode)
        result = special(seed, step) if special else whole_game(seed, mode == "custom")
    except Exception as error:
        result = Counter([f"{type(error).__name__}: {error}"[:200]])
    return job, result


def compare(jobs, workers=4):
    failures = []
    with Pool(workers) as pool:
        for job, result in pool.imap_unordered(check, jobs, 8):
            if result:
                failures.append((job, result.most_common(4)))
    return sorted(failures, key=str)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("first", type=int)
    parser.add_argument("games", type=int)
    parser.add_argument("--mode", choices=("legal", "custom", "live", "resume"), default="legal")
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    failed = compare([(args.mode, seed, None) for seed in range(args.first, args.first + args.games)], args.workers)
    for row in failed[:40]:
        print(*row)
    print(args.games, args.mode, "games", len(failed), "failed")
    raise SystemExit(bool(failed))
