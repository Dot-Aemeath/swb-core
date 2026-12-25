"""Track native ports separately from reference tests and sampled comparisons.

Use 'python3 tools/parity.py --record path/to/cargo-test.log' to update the
test-name manifest after running the unmodified Rust default feature suite.
The manifest is also checked against the reference source digest.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
from collections import Counter

ROOT = Path(__file__).resolve().parents[1]
REF = ROOT.parent / "swb-core"
TESTS = ROOT / "oracle" / "reference_cases.json"


def fingerprint():
    digest = hashlib.sha256()
    for p in sorted(f for d in ("src", "tests") for f in (REF / d).rglob("*")
                    if f.suffix in (".rs", ".json", ".py")):
        digest.update(p.relative_to(REF).as_posix().encode() + b"\x00")
        digest.update(hashlib.sha256(p.read_bytes()).digest())
    return digest.hexdigest()


def manifest(log):
    cases, suite, total, failed = {}, None, 0, 0
    for line in log.read_text(encoding="utf-8").splitlines():
        m = re.search(r"Running (?:unittests )?(src/lib\.rs|tests/\w+\.rs) ", line)
        if m:
            suite = Path(m[1]).stem
            cases[suite] = []
            continue
        if m := re.fullmatch(r"test (\S+) \.\.\. ok", line):
            cases[suite].append(m[1])
        if m := re.search(r"test result: \S+ (\d+) passed; (\d+) failed", line):
            total += int(m[1])
            failed += int(m[2])
    if failed or total != sum(map(len, cases.values())) or not total:
        raise ValueError("Reference test output incomplete")
    expected = {p.stem for p in (REF / "tests").glob("*.rs")} | {"lib"}
    if cases.keys() != expected:
        raise ValueError(f"Missing or unexpected test binaries: {expected ^ cases.keys()}")
    return dict(reference_sha256=fingerprint(), total=total,
                cases={k: sorted(v) for k, v in sorted(cases.items())})


def audit():
    index = json.loads(TESTS.read_bytes())
    expected = {f"{suite}::{case}" for suite, names in index["cases"].items() for case in names}
    if fingerprint() != index["reference_sha256"]:
        raise ValueError("Rust reference changed. Refresh the test manifest from a full run.")
    native = {}
    for p in sorted([*ROOT.glob("*.blood"), *(ROOT/"fixtures").glob("*.blood")]):
        if not p.is_file():
            continue
        for line, source in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
            if m := re.match(r'^test "([^"]+::[^"]+)"\s*\{', source):
                if m[1] not in expected or m[1] in native:
                    raise ValueError((p.name, line, m[1]))
                native[m[1]] = f"{p.relative_to(ROOT).as_posix()}:{line}"
    card_index = json.loads((ROOT / "supported.json").read_bytes())
    cards = {r["id"] for r in card_index}
    assert len(cards) == len(card_index)
    rules = json.loads((REF / "data/bundle.json").read_bytes())
    all_ids = {c["card_id"] for c in rules["cards"]}
    assert cards <= all_ids
    enums = (REF / "src/types/timing.rs").read_text()
    events = re.findall(r'\w+ = "([^"]+)"', enums.split("str_enum!(EventType {")[1].split("});")[0])
    incomplete = Counter()
    for row in rules["rules"]:
        if row["card_id"] not in cards:
            incomplete[row["trigger"]] += 1
    missing = sorted(expected - native.keys())
    return dict(reference_sha256=index["reference_sha256"], rust_tests=index["total"],
                blood_counterparts=native, missing_tests=missing, supported=len(cards),
                missing_cards=sorted(all_ids-cards), missing_triggers=incomplete,
                event_types=events)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--record", type=Path)
    parser.add_argument("--require-full", action="store_true")
    parser.add_argument("--output", type=Path, default=ROOT / "parity.json")
    args = parser.parse_args()
    if args.record:
        TESTS.write_text(json.dumps(manifest(args.record), indent=2) + "\n")
    report = audit()
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    print("native tests with reference names", len(report["blood_counterparts"]), "/", report["rust_tests"])
    print("cards", report["supported"], "missing", len(report["missing_cards"]))
    print("event types in reference", len(report["event_types"]))
    if args.require_full and (report["missing_tests"] or report["missing_cards"]):
        raise SystemExit("Missing rule or test ports")
