"""Collect independent first divergences with small, replayable seed reports."""
import argparse
from collections import Counter
import json
import random
from compare_native import rust,blood,cards,decks


def short(ev):
    return [tuple(x.get(k) for k in ("kind","card_id","target_card_id","amount","cause")) for x in ev]


def run(seed, pool, detail=False, check=("events","obs","mask"), mixed=None, action_seed=71):
    custom=seed%3==2 if mixed is None else mixed
    pair=decks(seed,custom,cards=pool,leaders=(1+seed%7,1+(seed//7)%7))
    a,b=[(lib.Game.from_custom_decks if custom else lib.Game)(*pair,seed) for lib in (rust,blood)]
    for game in a,b:
        game.set_record_events(detail or "events" in check)
        game.reset(seed)
    path=[]
    rng=random.Random(action_seed+seed)
    action=None
    last=[]
    diffs=[]
    def divergent(key,*things):
        if detail:
            print("path",seed,len(path),path)
            print("last",last[-5:])
            for x in things: print(x)
            print("differences",diffs[:10])
            for mod,game in [(rust,a),(blood,b)]:
                try: print(mod.summary(game))
                except (ValueError, KeyError, IndexError,TypeError): pass
        return key
    while True:
        try: bm=b.mask()
        except Exception as e: return divergent(("mask error",str(e)[:96]))
        if a.mask()!=bm:
            return divergent(("mask",tuple(sorted(set(a.legal_actions())^set(b.legal_actions())))[:4]),a.legal_actions(),b.legal_actions())
        if a.decision_player!=b.decision_player or a.winner!=b.winner:
            return divergent(("winner",a.winner,b.winner),a.decision_player,b.decision_player)
        if "obs" in check:
            for v in (0,1):
                for name in ("observation_v3","observation_v4","observation_oracle","observation_oracle_v4"):
                    x,y=getattr(a,name)(v),getattr(b,name)(v)
                    if x!=y:
                        d=[(i,u,w) for i,(u,w) in enumerate(zip(x,y)) if u!=w]
                        return divergent((name,d[0][0]), v, d[:40])
        if a.terminated: return None
        actions=a.legal_actions()
        action=rng.choice(actions[1:] if actions[0]==0 and len(actions)>1 and rng.randrange(20) else actions)
        path.append(action)
        r=a.step(action)
        try: q=b.step(action)
        except Exception as e: return divergent(("step",str(e)[:88]),a.legal_actions())
        if detail or "events" in check: x,y=json.loads(a.drain_events()),json.loads(b.drain_events())
        else: x=y=[]
        last.append((action,short(x)))
        if x!=y:
            i=next((i for i,(u,w) in enumerate(zip(x,y)) if u!=w),min(len(x),len(y)))
            diffs.append((len(path),x[i:i+1],y[i:i+1]))
            if "events" in check:
                return divergent(("event",tuple(u["kind"] for u in x[i:i+1]),tuple(u["kind"] for u in y[i:i+1])),short(x),short(y))
        if r!=q: return divergent(("result",str(r),str(q)),x,y)


def main():
    p=argparse.ArgumentParser()
    p.add_argument("seeds",nargs="*",type=int)
    p.add_argument("-n", type=int)
    p.add_argument("--begin",type=int,default=0)
    p.add_argument("--check",default="events,obs,mask")
    p.add_argument("--pool")
    p.add_argument("--action-seed",type=int,default=71)
    p.add_argument("--custom",action="store_const",const=True,default=None)
    args=p.parse_args()
    pool=json.load(open(args.pool)) if args.pool else cards
    counts=Counter()
    examples={}
    seeds=range(args.begin,args.begin+args.n) if args.n else args.seeds
    for seed in seeds:
        issue=run(seed,pool,not args.n,args.check.split(","),args.custom,args.action_seed)
        counts[issue]+=1
        if issue is None: continue
        if issue not in examples: examples[issue]=[]
        if len(examples[issue])<6: examples[issue].append(seed)
        if not args.n: print("case",seed,issue)
    if args.n:
        print("total",args.n,"pass",counts[None])
        for k,v in counts.most_common():
            if k is not None: print(v,k,examples[k])


if __name__=="__main__":
    main()
