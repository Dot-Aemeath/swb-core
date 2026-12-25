"""Time both batch engines on the same pre-recorded commands. One CPU worker."""
import hashlib
import json
import statistics
import time

import numpy as np
from compare_native import decks, rust, blood


def benchmark(width, lanes=256, steps=160):
    pairs = [decks(i,leaders=(1+i%7,1+(i//7)%7)) for i in range(lanes)]
    seeds = list(range(40000,40000+lanes))
    prefix = "rl" if width == 1024 else "rl_v4"
    trace = []
    rng = np.random.default_rng(41529)

    def play(lib, check=False):
        env = lib.BatchEnv(pairs,seeds,1)
        o,c,m,r,d,p = buffers = [np.zeros(lanes*w,np.float32 if i==3 else np.uint8)
                                 for i,w in enumerate((width,256,112,1,1,1))]
        step = getattr(env,"step_"+prefix+"_into")
        getattr(env,"reset_"+prefix+"_into")(o,c,m,p)
        digest = hashlib.sha256()
        begin = time.perf_counter()
        for i in range(steps):
            if i==len(trace):
                trace.append((rng.random((lanes,112))*m.reshape(lanes,112)).argmax(axis=1).astype(np.int64))
            step(trace[i],o,c,m,r,d,p)
            if check:
                for buf in buffers:
                    digest.update(buf)
        elapsed = time.perf_counter()-begin
        assert not sum(env.errors()) and not sum(env.truncations())
        return elapsed, sum(env.episodes()), digest.hexdigest()

    _, episodes, digest = play(rust,True)
    assert play(blood,True)[1:] == (episodes,digest)
    results = {lib.__name__:[] for lib in (rust,blood)}
    for rep in range(7):
        for lib in ((rust,blood) if rep%2==0 else (blood,rust)):
            elapsed,n,_ = play(lib)
            assert n == episodes
            results[lib.__name__].append(elapsed)
    a,b = [statistics.median(v) for v in results.values()]
    print(json.dumps(dict(width=width,lanes=lanes,steps=steps,episodes=episodes,worker=1,
                          sha256=digest,seconds=results,rust_sps=lanes*steps/a,
                          blood_sps=lanes*steps/b,speedup=a/b)),flush=True)


if __name__=="__main__":
    benchmark(1024)
    benchmark(1792)
