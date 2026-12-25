"""Summarize a verified run without discarding warmups or individual trials."""
import json
import re
import statistics
import sys
from pathlib import Path

root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "results" / "checked"
raw = (root / "diff.log").read_text()
if "panicked" in raw or "failed to" in raw or "keyword battles matched" not in raw:
    raise ValueError("Incomplete differential run")
for task in ("keyword_games", "constructed_games", "mixed_games", "deck_batch"):
    median = {}
    for engine in ("rust", "blood"):
        records = re.findall(rf"^{task} (\d+) {engine} (\d+)$", raw, re.MULTILINE)
        if [int(i) for i, _ in records] != list(range(8)):
            raise ValueError(f"Expected eight rounds of {task} for {engine}")
        rates = [int(value) for _, value in records]
        median[engine] = statistics.median(rates)
        print(task, engine, "median", median[engine], "range", min(rates), max(rates))
    print(task, "speedup", round(median["blood"] / median["rust"], 3))
lethal = re.findall(r"lethal tested (\d+), replayed (\d+) Blood wins, (\d+) budget-limited, (\d+) limited disagreements", raw)
if len(lethal) != 8:
    raise ValueError("Incomplete lethal run")
print("lethal total / wins / budget-limited / disagreements", [sum(map(int, col)) for col in zip(*lethal)])
public = re.findall(r"public search tested (\d+), replayed (\d+) Blood wins, (\d+) budget-limited", raw)
if len(public) != 16:
    raise ValueError("Incomplete public search run")
print("scripted total / replayed wins / budget-limited", [sum(map(int, col)) for col in zip(*public)])
if (root / "rust-workloads.jsonl").exists():
    records = [json.loads(row) for row in (root / "rust-workloads.jsonl").read_text().splitlines()]
    for kind in ("rotation", "search", "decks"):
        rows = [r for r in records if r["kind"] == kind]
        if len(rows) != 3 or len({r["digest"] for r in rows}) != 1:
            raise ValueError(f"Inconsistent Rust baseline {kind}")
        print("Rust baseline", kind, statistics.median(r["per_sec"] for r in rows), rows[0]["digest"])

if (root / "inputs.sha256").exists():
    worlds = re.search(r"^fixed_worlds .+$", raw, re.M)
    if not worlds:
        raise ValueError("Missing fixed-world comparison")
    print(worlds[0])
    for name in ("public.log", "observations.log", "batch.log"):
        content = (root / name).read_text()
        if name == "public.log" and not content.rstrip().endswith("OK"):
            raise ValueError(name)
        if name == "observations.log" and not re.search(r"^\d+ games \d+ steps 0 different bytes", content):
            raise ValueError(name)
        if name == "batch.log" and content.count("matched ") < 3:
            raise ValueError(name)
    print((root / "observations.log").read_text().splitlines()[0])
    batches = [json.loads(line) for line in (root / "batch.jsonl").read_text().splitlines()]
    if [row["width"] for row in batches] != [1024, 1792]:
        raise ValueError("Missing V3/V4 batch data")
    for row in batches:
        print("batch", row["width"], "Rust", round(row["rust_sps"]), "Blood",
              round(row["blood_sps"]), "speedup", round(row["speedup"], 3))
    if (root / "train.jsonl").exists():
        for name in ("train", "control"):
            rows = [json.loads(line) for line in (root / (name + ".jsonl")).read_text().splitlines()]
            if len(rows) != 12 or rows[-1].get("stage") != "seconds":
                raise ValueError("Incomplete training run")
            for rep in range(4):
                pair = [r for r in rows if r.get("rep") == rep]
                if {r["engine"] for r in pair} != {"swb_core", "swb_native"}:
                    raise ValueError("Missing paired run")
                for r in pair:
                    if r["graph"] != (name == "control" or r["engine"] == "swb_native"):
                        raise ValueError("Unexpected graph setting")
                for field in ("rows", "games", "inputs", "weights", "adam", "metrics"):
                    if pair[0][field] != pair[1][field]:
                        raise ValueError(f"{name} rep {rep} mismatched {field}")
            print(name, "rows", rows[1]["rows"], "games", rows[1]["games"], rows[-1])

