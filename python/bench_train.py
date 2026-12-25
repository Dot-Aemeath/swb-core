"""Isolated fixed-seed training comparison. No checkpoint reads or writes."""
import copy
import hashlib
import json
import random
import statistics
import time
import os
from dataclasses import asdict

import numpy as np
import torch
from compare_native import decks, rust, blood
from swbrain.rl import league_train as trainer
from swbrain.tests.bench_ppo_graph import adam_hash, rows_hash, weights_hash
from rollout_graph import OrderedNet, RolloutGraph

N = 64
STEPS = 104
SEED = 71051
if os.getenv("SWB_FIXTURE") == "baseline":
    fixture = json.loads((blood.ROOT / "results/full/baseline_cards.json").read_bytes())
    PAIRS = [decks(i%2,cards=fixture) for i in range(N)]
else:
    PAIRS = [decks(i,leaders=(1+i%7,1+(i//7)%7)) for i in range(N)]
SEEDS = list(range(70000,70000+N))
CFG = trainer.NetV3Config(n_arch=256, id_dropout=0., dropout=0.)
TABLE = trainer.load_card_table(trainer.FEATURES, CFG.n_cards - 1)


def trial(lib, rep, graph=False):
    random.seed(SEED)
    np.random.seed(SEED)
    torch.manual_seed(SEED)
    gen = torch.Generator(device="cuda").manual_seed(SEED)
    model = (OrderedNet if graph else trainer.SWBNetV3)(CFG,TABLE).cuda()
    anchor = copy.deepcopy(model).eval().requires_grad_(False)
    opt = torch.optim.AdamW(model.parameters(), lr=4e-5, weight_decay=0.01, fused=True)
    env = trainer.PingPongCollector(lib,PAIRS,SEEDS,threads=1,selfplay_frac=1.)
    torch.cuda.synchronize()
    begin = time.perf_counter()
    policy = RolloutGraph(model) if graph else model
    rows, stats = env.collect(policy,None,STEPS,0.42,0.30,0.,gen)
    torch.cuda.synchronize()
    wall = time.perf_counter()
    assert rows and stats["env_steps"] == N * STEPS
    metrics = trainer.ppo_rnad_update(model,anchor,opt,rows,128,1,0.42,0.15,
                                      0.012,0.025,1.,0.5,gen,cuda_graph=graph)
    torch.cuda.synchronize()
    finish = time.perf_counter()
    assert all(np.isfinite(v) for v in metrics.values())
    result = dict(engine=lib.__name__, graph=graph, rep=rep, rows=len(rows), games=stats["sp_games"],
                  collection=wall-begin, update=finish-wall, seconds=finish-begin,
                  inputs=rows_hash(rows), weights=weights_hash(model), adam=adam_hash(opt,model)[0],
                  metrics={k:float(v) for k,v in metrics.items()})
    print(json.dumps(result),flush=True)
    return result


def main():
    torch.set_num_threads(2)
    print(json.dumps(dict(gpu=torch.cuda.get_device_name(), torch=torch.__version__, config=asdict(CFG),
                          lanes=N, steps=STEPS, seed=SEED, pairs_sha=hashlib.sha256(json.dumps(PAIRS).encode()).hexdigest(),
                          table_sha=hashlib.sha256(TABLE.numpy().tobytes()).hexdigest())),flush=True)
    records=[]
    for rep in range(4):
        r,b = (trial(lib,rep,lib.__name__ in os.getenv("GRAPH","").split(",")) for lib in ((rust,blood) if rep%2==0 else (blood,rust)))
        for field in ("inputs","rows","weights","adam","metrics"):
            assert r[field]==b[field], field
        if rep:
            records.extend([r,b])
    for field in ("collection","update","seconds"):
        a,b=[statistics.median(row[field] for row in records if row["engine"]==lib.__name__)
             for lib in (rust,blood)]
        print(json.dumps(dict(stage=field,rust=a,blood=b,speedup=a/b)),flush=True)


if __name__=="__main__":
    main()
