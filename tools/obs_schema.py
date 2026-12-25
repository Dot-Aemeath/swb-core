"""Expose the exact public V4 schema bytes to the isolated native test build."""
import argparse
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "python" / "schema_v4.json"
TARGET = ROOT / "obs_schema_data_tests.blood"


def materialize() -> str:
    source = SCHEMA.read_text(encoding="utf8")
    if not isinstance(json.loads(source), dict):
        raise ValueError("Invalid V4 schema")
    text = json.dumps(source, ensure_ascii=False)
    return (
        "// Generated from python/schema_v4.json by tools/obs_schema.py.\n"
        "namespace swb\n\n"
        f"priv const OBS_SCHEMA_V4:str={text}\n"
    )


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true", help="Fail on a stale generated fixture")
    options = parser.parse_args()
    content = materialize()
    if TARGET.exists() and TARGET.read_text(encoding="utf8") == content:
        return
    if options.check:
        parser.error("Run tools/obs_schema.py to refresh the V4 schema")
    TARGET.write_text(content, encoding="utf8", newline="\n")


if __name__ == "__main__":
    main()
