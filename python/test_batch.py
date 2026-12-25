import numpy as np
from compare_native import decks, rust, blood


def test(width,n,steps):
    pairs = [decks(i%2) for i in range(n)]
    envs = [mod.BatchEnv(pairs,list(range(n)),2) for mod in (rust,blood)]
    buffers = [[np.zeros(n*w,np.float32 if k==3 else np.uint8)
                for k,w in enumerate((width,256,112,1,1,1))] for _ in envs]
    rng = np.random.default_rng(2910)
    prefix = "rl" if width==1024 else "rl_v4"
    for i in range(steps):
        if i:
            actions = (rng.random((n,112))*buffers[0][2].reshape(n,112)).argmax(axis=1).astype(np.int64)
            if i%71==0:
                actions[0]=-1
        for env,(o,c,m,r,d,p) in zip(envs,buffers):
            if i:
                getattr(env,"step_"+prefix+"_into")(actions,o,c,m,r,d,p)
            else:
                getattr(env,"reset_"+prefix+"_into")(o,c,m,p)
        for k,(x,y) in enumerate(zip(*buffers)):
            if not np.array_equal(x,y):
                idx=np.flatnonzero(x!=y)
                raise AssertionError((width,i,k,idx[:8],x[idx[:8]],y[idx[:8]]))
        for name in ("terminal_turns","episodes","errors","truncations"):
            a,b=[getattr(e,name)() for e in envs]
            assert a==b,(name,i,a[:4],b[:4])
    print("matched",width,n,steps,"episodes",sum(envs[0].episodes()))


if __name__=="__main__":
    test(1024,64,256)
    test(1792,64,256)
    test(1024,512,50)
