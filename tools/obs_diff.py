"""Trace the first observation error for reproducible cross-implementation comparisons.

The Rust extension is the reference only. No reference bytes are consumed by
the native writers. The two implementations receive identical input actions.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import random

from compare_native import blood, cards, decks, rust


def short(ev):
    row = ev["kind"]
    for k in ("card_id", "target_card_id", "cause", "amount"):
        if k in ev:
            row += "/" + str(ev[k])
    return row


def token(view, off):
    return int.from_bytes(view[off:off + 2], "little")


def ident(view, off, modern=True):
    index = token(view, off) - (2 if modern else 1)
    return vocab[index]["card_id"] if 0 <= index < len(vocab) else 0


def describe(game, seat):
    v = game.observation_v4(seat)
    return {
        "hand": [(ident(v, j), *v[j + 2:j + 9]) for j in range(92, 182, 10) if v[j:j+2] != b"\0\0"],
        "known": [ident(v, j) for j in range(182, 200, 2) if token(v, j)],
        "board": [(i, ident(v, j), *v[j+2:j+15]) for i, j in enumerate(range(272, 432, 16)) if token(v, j)],
        "emblem": [(i, ident(v, j), *v[j+2:j+7]) for i, j in enumerate(range(432, 512, 8)) if token(v, j)],
        "graves": [(i, ident(v, j), v[j+2]) for i, j in enumerate(range(1152, 1344, 3)) if i % 32 < 2 and token(v, j)],
        "actions": (list(v[64:68]), ident(v, 68), list(v[70:74])),
        "tutors": [(ident(v, j), *v[j+2:j+12]) for j in range(200, 272, 12) if token(v, j)],
        "costs": list(v[1675:1677]),
        "own_history": [(ident(v, j), v[j+2]) for j in range(880, 1008, 4) if token(v, j)],
    }


def run(seed, args):
    custom = args.custom or seed % 3 == 2
    pair = decks(seed, custom, cards=cards, leaders=(1 + seed % 7, 1 + (seed // 7) % 7))
    a, b = [(lib.Game.from_custom_decks if custom else lib.Game)(*pair,seed) for lib in (rust,blood)]
    for game in (a,b):
        game.set_record_events(True)
        game.reset(seed)
    steps = []
    rng = random.Random(args.action_seed + seed)
    result = set()
    first = True
    while True:
        if a.mask() != b.mask() or a.winner != b.winner or a.decision_player != b.decision_player:
            result.add(("state", -1))
            if args.verbose:
                print("divergent actions",seed,len(steps),a.legal_actions(),b.legal_actions())
            break
        for seat in (0,1):
            differences = []
            for method in args.methods:
                x, y = getattr(a,method)(seat), getattr(b,method)(seat)
                if x==y:
                    continue
                if len(x)!=len(y):
                    raise ValueError((method,len(x),len(y)))
                local = [(i,k,v) for i,(k,v) in enumerate(zip(x,y)) if k!=v]
                result.update((method,i) for i,_,_ in local)
                differences.append((method[11:],local))
            if differences and first:
                first = False
                if args.verbose:
                    print("seed",seed,"move",len(steps),"viewer",seat, "last", steps[-args.last:])
                    print("diff", differences)
                    x, y = describe(a,seat), describe(b,seat)
                    for part in args.show:
                        print(part,x[part], "vs",y[part] if x[part]!=y[part] else "=")
                if not args.all:
                    return result
        if a.terminated:
            break
        legal = a.legal_actions()
        action = rng.choice(legal[1:] if legal[0]==0 and len(legal)>1 and rng.randrange(20) else legal)
        r, q = a.step(action), b.step(action)
        x, y = json.loads(a.drain_events()), json.loads(b.drain_events())
        steps.append((action,list(map(short,x))))
        if r!=q or x!=y:
            result.add(("event", -1))
            if args.verbose:
                print("divergent event",seed,len(steps),steps[-1],list(map(short,y)))
            if not args.ignore_events:
                break
    return result


def main():
    p = argparse.ArgumentParser()
    p.add_argument("seeds",type=int,nargs="*")
    p.add_argument("--begin",type=int,default=0)
    p.add_argument("-n","--count",type=int,default=0)
    p.add_argument("--all",action="store_true")
    p.add_argument("--custom",action="store_true")
    p.add_argument("--ignore-events",action="store_true")
    p.add_argument("--action-seed",type=int,default=71)
    p.add_argument("--last",type=int,default=3)
    p.add_argument("--limit",type=int,default=40)
    p.add_argument("--verbose",action="store_true")
    p.add_argument("--show",default="hand,known,board,graves,emblem")
    p.add_argument("--methods",default="observation_v3,observation_v4,observation_oracle,observation_oracle_v4")
    args = p.parse_args()
    args.show = list(filter(None,args.show.split(",")))
    args.methods = args.methods.split(",")
    global vocab
    vocab = json.loads((blood.ROOT.parent / "swb-core/data/bundle.json").read_text(encoding="utf8"))["cards"]
    seeds = args.seeds or range(args.begin,args.begin+args.count)
    if not seeds:
        p.error("specify seeds or --count")
    args.verbose |= bool(args.seeds)
    counts = Counter()
    examples = {}
    stats = Counter()
    for seed in seeds:
        result = run(seed,args)
        counts.update(result)
        stats["matched"] += not result
        stats["different_observation"] += any(i>=0 for _,i in result)
        stats["divergent_rules"] += any(i<0 for _,i in result)
        for key in result:
            if len(examples.setdefault(key,[]))<8:
                examples[key].append(seed)
    print("games",len(seeds),dict(stats))
    if not args.seeds:
        for (name,i),n in sorted(counts.items(),key=lambda item:(-item[1],item[0]))[:args.limit]:
            print(n, name, i, examples[(name,i)])
    return int(bool(counts))


if __name__=="__main__":
    raise SystemExit(main())
