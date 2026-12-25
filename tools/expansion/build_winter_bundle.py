"""Build or verify data/bundle_winter.json from the immutable pack-10 data/bundle.json."""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from expansion import apply, rules_digest  # noqa: E402
from expansion.official import BASE  # noqa: E402

DEFAULT_OUT = ROOT / "data" / "bundle_winter.json"


def render_bundle(bundle: dict) -> bytes:
    return json.dumps(bundle, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", type=Path, default=DEFAULT_OUT)
    ap.add_argument("--check", action="store_true", help="verify existing output matches deterministic overlay")
    args = ap.parse_args()

    source = json.loads(BASE.read_bytes())
    winter = apply(source)
    if winter["rules_sha256"] != rules_digest(winter):
        raise SystemExit("rules_sha256 mismatch after apply()")
    payload = render_bundle(winter)
    sha = hashlib.sha256(payload).hexdigest()
    if args.check:
        actual = args.out.read_bytes()
        if actual != payload:
            raise SystemExit(f"{args.out} drifted from overlay output (expected sha256={sha})")
        print(f"ok: {args.out} cards={len(winter['cards'])} rules_sha256={winter['rules_sha256']} sha256={sha}")
        return
    args.out.write_bytes(payload)
    print(f"wrote: {args.out} cards={len(winter['cards'])} rules_sha256={winter['rules_sha256']} sha256={sha}")


if __name__ == "__main__":
    main()
