"""Build an isolated PGO candidate and verify simulation outputs.

Run python -B tools/pgo_build.py --work <new directory> with llvm-profdata
from the rustc toolchain. Override the merge executable with LLVM_PROFDATA.
Each stage uses a fresh directory. The active extension is never replaced.
"""

from __future__ import annotations

import argparse
import json
import tempfile
import os
import shutil
import subprocess
import sys
from pathlib import Path

CORE = Path(__file__).resolve().parents[1]
WORKLOADS = [("rl1", 4), ("rl16", 4), ("v4-rl1", 4), ("v4-rl16", 4),
             ("sp", 2), ("teach", 1), ("m1", 2)]
EXTENSION = "swb_core.pyd" if os.name == "nt" else "swb_core.so"

def rustc(*args: str) -> str:
    # run where cargo runs, so a toolchain override picks the same LLVM
    return subprocess.run(["rustc", *args], cwd=CORE, check=True, capture_output=True, text=True).stdout


def profdata() -> Path:
    host = next(l.split(":", 1)[1].strip() for l in rustc("-vV").splitlines() if l.startswith("host:"))
    exe = "llvm-profdata.exe" if os.name == "nt" else "llvm-profdata"
    p = Path(rustc("--print", "sysroot").strip()) / "lib" / "rustlib" / host / "bin" / exe
    if "LLVM_PROFDATA" in os.environ:
        p = Path(os.environ["LLVM_PROFDATA"]).resolve()
    if not p.is_file():
        raise SystemExit(f"{p} not found; run: rustup component add llvm-tools-preview")
    return p


def build(target: Path, flag: str, *, trace: bool = False) -> Path:
    host = next(x.split(": ", 1)[1] for x in rustc("-vV").splitlines() if x.startswith("host: "))
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        flags = env.get("RUSTFLAGS", "").split()
    if any("profile-generate" in f or "profile-use" in f for f in flags):
        raise SystemExit("Remove pre-existing PGO flags before building")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(f for f in [*flags, flag] if f)
    args = ["cargo", "build", "--release", "--locked", "--target", host, "--features", "python", "--lib"]
    if trace:
        args.extend(["--example", "diff_trace", "--example", "compare_traces"])
    subprocess.run(args, cwd=CORE, env=env, check=True)
    name = "swb_core.dll" if os.name == "nt" else ("libswb_core.dylib" if sys.platform == "darwin" else "libswb_core.so")
    return target / host / "release" / name


def workload(module: Path, part: str, seed: int, **extra: str) -> dict:
    cmd = [sys.executable, "-B", str(CORE / "tools/pgo_workload.py"), str(module), part, str(seed)]
    result = subprocess.run(cmd, cwd=CORE, env={**os.environ, **extra}, check=True, stdout=subprocess.PIPE)
    row = json.loads(result.stdout)
    print(json.dumps(row), flush=True)
    return row


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path)
    parser.add_argument("--seed", type=int, default=9001)
    parser.add_argument("--trace", action="store_true", help="also compile trace comparison examples with PGO")
    args = parser.parse_args()
    merge = profdata()
    if args.work:
        work = args.work.resolve()
        work.mkdir(parents=True, exist_ok=False)
    else:
        (CORE / "target").mkdir(exist_ok=True)
        work = Path(tempfile.mkdtemp(prefix="pgo-", dir=CORE / "target"))
    print(f"PGO work directory: {work}", flush=True)
    raw = work / "raw"
    raw.mkdir()
    lib = build(work / "gen", f"-Cprofile-generate={raw.as_posix()}")
    mod = work / "instrumented"
    mod.mkdir()
    shutil.copy2(lib, mod / EXTENSION)
    inputs, outputs = [], {}
    for part, weight in WORKLOADS:
        run = raw / part
        run.mkdir()
        result = workload(mod, part, args.seed, LLVM_PROFILE_FILE=(run / "swb-%p-%m.profraw").as_posix())
        outputs[part] = result["sha"]
        profiles = sorted(run.glob("*.profraw"))
        if not profiles:
            raise RuntimeError(f"{part} produced no profile")
        inputs.extend(f"-weighted-input={weight},{f}" for f in profiles)
    merged = work / "merged.profdata"
    subprocess.run([str(merge), "merge", "-o", str(merged), *inputs], check=True)
    lib = build(work / "use", f"-Cprofile-use={merged.as_posix()}", trace=args.trace)
    candidate = work / "native"
    candidate.mkdir()
    shutil.copy2(lib, candidate / EXTENSION)
    for part, _ in WORKLOADS:
        if workload(candidate, part, args.seed)["sha"] != outputs[part]:
            raise RuntimeError(f"{part} output diverged")
    (work / "verified.json").write_text(json.dumps({"seed": args.seed, "outputs": outputs}, indent=2), encoding="utf-8")
    print(f"Verified {candidate / EXTENSION}")


if __name__ == "__main__":
    main()
