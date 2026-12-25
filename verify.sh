#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/out/rust}
export LD_LIBRARY_PATH="$PWD/out${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
out/swb-decks ../swb-core/data/bundle.json ../swb-core/data/decks/fixtures.json
python3 -B python/test_host.py -v
cargo run --offline --locked --release --manifest-path oracle/Cargo.toml
