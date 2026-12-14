"""Smoke test of the pyo3 API (Game + BatchEnv) and clone independence."""
import argparse
import hashlib
import importlib.util
import json
import os
import tomllib
import sys
from pathlib import Path

import numpy as np

CORE = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--module-dir", type=Path, default=os.environ.get("SWB_CORE_PYD") or None)
parser.add_argument("--expected-sha256", help="Expected SHA-256 of the native extension")
args = parser.parse_args()
if args.module_dir:
    sys.path.insert(0, str(args.module_dir.resolve()))
elif importlib.util.find_spec("swb_core") is None:
    sys.path.insert(0, str(CORE / "python"))
spec = importlib.util.find_spec("swb_core")
if not spec or not spec.origin:
    raise ImportError("swb_core not found. Install the package or pass --module-dir.")
if args.module_dir and not Path(spec.origin).resolve().is_relative_to(args.module_dir.resolve()):
    raise ImportError(f"swb_core not found under {args.module_dir}, refusing {spec.origin}")
import swb_core  # noqa: E402

native = Path(getattr(swb_core, "swb_core", swb_core).__file__).resolve()
if args.module_dir and not native.is_relative_to(args.module_dir.resolve()):
    raise ImportError(f"Unexpected extension path {native}")
expected = tomllib.loads((CORE / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
digest = hashlib.sha256(native.read_bytes()).hexdigest()
print(f"swb_core {swb_core.version()} {native} sha256={digest}")
if swb_core.version() != expected:
    raise RuntimeError(f"Expected swb_core {expected}, got {swb_core.version()}")
if args.expected_sha256 and digest != args.expected_sha256.lower():
    raise RuntimeError("Native extension SHA-256 mismatch")
bundle = CORE / "data/bundle.json"
swb_core.load_bundle(str(bundle))
if swb_core.loaded_bundle_sha256() != hashlib.sha256(bundle.read_bytes()).hexdigest():
    raise RuntimeError("Loaded bundle SHA-256 mismatch")
decks = json.loads((CORE / "data/decks/fixtures.json").read_text(encoding="utf-8"))
a, b = decks[0], decks[1]
g = swb_core.Game(a["card_ids"], a["class_id"], b["card_ids"], b["class_id"], 7)
g.reset(7)
rng = np.random.default_rng(1)
for _ in range(40):
    legal = g.legal_actions()
    g.step(int(rng.choice(legal)))
h = g.clone_game()
assert h.fingerprint() == g.fingerprint()
legal = h.legal_actions()
h.step(legal[-1])
assert h.fingerprint() != g.fingerprint(), "clone must not alias the original"
obs = np.frombuffer(g.observation(), dtype=np.uint8)
assert obs.shape == (swb_core.OBS_SIZE,)
assert swb_core.OBS_VERSION == swb_core.obs_version() == 2 and swb_core.OBS_SIZE == 896
assert obs[296] == swb_core.OBS_VERSION, "byte 296 carries the layout version"
env = swb_core.BatchEnv([(a["card_ids"], a["class_id"], b["card_ids"], b["class_id"])] * 8, list(range(1, 9)), 4)
o, m = env.reset()
assert o.dtype == np.uint8 and o.size == 8 * swb_core.OBS_SIZE and m.size == 8 * swb_core.ACTION_SIZE
for _ in range(500):
    mm = m.reshape(8, swb_core.ACTION_SIZE)
    acts = np.array([int(rng.choice(np.flatnonzero(row))) for row in mm], dtype=np.int64)
    o, m, r, d, p = env.step(acts)
assert max(bytes(env.errors())) == 0, env.errors()
print("selftest ok; episodes finished:", env.episodes())
