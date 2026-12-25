"""Run against a separately built Rust Python extension in the same process."""
import json
import random
import sys
from collections import Counter
import swb_core as rust
import swb_native as blood
from swb_native import ROOT

bundle = str(ROOT.parent / "swb-core/data/bundle.json")
assert rust.load_bundle(bundle) == blood.load_bundle(bundle)
cards = blood._index


def decks(seed, mixed=False, cards=cards, leaders=None):
    rng = random.Random(seed)
    result = []
    for leader in (leaders or (1 + (seed % 2), 1 + ((seed // 2) % 2))):
        pool = [c["id"] for c in cards if c["collectible"] and c["class_id"] in (0,leader)]
        rng.shuffle(pool)
        ids = (pool * 3)[:40] if not mixed else rng.choices([c["id"] for c in cards], k=40)
        result.extend((ids,leader))
    return tuple(result)


def compare(n):
    counts = Counter()
    steps = 0
    played, kinds = set(), Counter()
    for seed in range(n):
        pair = decks(seed, seed % 3 == 2, leaders=(1+seed%7,1+(seed//7)%7))
        a, b = [(lib.Game.from_custom_decks if seed%3==2 else lib.Game)(*pair, seed) for lib in (rust,blood)]
        a.set_record_events(True)
        b.set_record_events(True)
        a.reset(seed)
        b.reset(seed)
        path = []
        rng = random.Random(71+seed)
        while True:
            assert a.mask() == b.mask(), (seed,path,a.legal_actions(),b.legal_actions())
            assert a.decision_player == b.decision_player and a.winner == b.winner
            for viewer in [0,1]:
                for method in ["observation_v3","observation_oracle","observation_v4","observation_oracle_v4"]:
                    one, two = [getattr(g,method)(viewer) for g in (a,b)]
                    if one != two:
                        for i,(x,y) in enumerate(zip(one,two)):
                            if x!=y:
                                key=(method,i)
                                if key not in counts and len(counts)<40:
                                    print("diff",seed,len(path),viewer,method,i,x,y,path[-5:])
                                counts[key]+=1
            if a.terminated:
                break
            actions=a.legal_actions()
            action=rng.choice(actions[1:] if actions[0]==0 and len(actions)>1 and rng.randrange(20) else actions)
            path.append(action)
            assert a.step(action)==b.step(action), (seed,path)
            x,y=json.loads(a.drain_events()),json.loads(b.drain_events())
            if x!=y:
                raise AssertionError((seed,len(path),path[-4:],x,y))
            for event in x:
                kinds[event["kind"]]+=1
                if event["kind"]=="card_played":
                    played.add(event["card_id"])
            steps+=1
    print(n, "games", steps, "steps",sum(counts.values()),"different bytes",counts.most_common(12))
    print("unique played",len(played),"not played",sorted({c["id"] for c in cards}-played))
    print("events",sum(kinds.values()),kinds)
    assert not counts


if __name__ == "__main__":
    compare(int(sys.argv[1]))
