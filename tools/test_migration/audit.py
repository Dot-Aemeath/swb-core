"""Diagnostic runner for isolated BLOOD test builds. No production ABI changes."""
from __future__ import annotations
import ctypes as C
import collections
from pathlib import Path
import argparse
import json
import os
import pickle
import sys
import subprocess
import re
from vectors import Vector


U64_PTR=C.POINTER(C.c_uint64)


def replay(lib,vector):
    words=(C.c_uint64*len(vector.words))(*vector.words)
    reply=(C.c_uint64*3)()
    ok=lib(words,len(words),reply,len(reply))
    if ok:
        return
    i,want,got=reply
    if not i:
        return ("native trap",0,0,0,0)
    step=sum(x=="action" for x in vector.fields[:i])
    return (vector.fields[i-1],step,want,got,i)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("work",type=Path)
    p.add_argument("--batch",default="batch")
    p.add_argument("--filter",default=".")
    p.add_argument("--output",default="issues")
    p.add_argument("--verbose",action="store_true")
    p.add_argument("--skip",nargs="*",default=[])
    args=p.parse_args()
    directory=args.work/args.batch
    with (directory/"vectors.pkl").open("rb") as f: cases=pickle.load(f)
    lib=C.CDLL(str(args.work/"tests.so")).swb_test_scenario
    lib.argtypes=[U64_PTR,C.c_size_t,U64_PTR,C.c_size_t]
    lib.restype=C.c_uint32
    issues={}
    ok=[]
    problems=collections.Counter()
    with (directory/"last").open("w") as log:
        for key,vecs in cases.items():
            if not re.search(args.filter,key) or key in args.skip: continue
            failed=[]
            for i,vector in enumerate(vecs):
                print(key,i,file=log,flush=True)
                res=replay(lib,vector)
                if res:
                    failed.append((i,*res))
                    if args.verbose: print(key,i,*res,flush=True)
            if failed:
                issues[key]=failed
                problems[failed[0][1]]+=1
            else:
                ok.append(key)
    print("pass",len(ok),"fail",len(issues),"groups",problems.most_common(14))
    output=directory/args.output
    output.with_suffix(".json").write_text(json.dumps(issues,indent=2))
    output.with_suffix(".passed").write_text("\n".join(ok)+"\n")


if __name__=="__main__":
    main()
