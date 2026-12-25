#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
root=$PWD
dest=${1:-$(mktemp -d)}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
echo "Writing results to $dest"
export PYTHONDONTWRITEBYTECODE=1
unset SWB_BLOOD_BUILD
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/out/rust}
reference=$(mktemp -d)
(cd ../swb-core && cargo build --offline --locked --release --features python --lib)
cp "$CARGO_TARGET_DIR/release/libswb_core.so" "$reference/swb_core.so"
export PYTHONPATH="$reference:$root/python:$root/.."
(cd out && sha256sum -c release.sha256)
sha256sum -c out/generated.sha256
sha256sum "$reference/swb_core.so" out/libswb.so ../swb-core/data/bundle.json *.blood python/*.py tools/*.py oracle/fixtures/*.json oracle/src/*.rs oracle/combat_matrix.py >"$dest/inputs.sha256"
python3 python/test_public.py -v 2>&1 | tee "$dest/public.log"
python3 oracle/combat_matrix.py | tee "$dest/matrix.log"
python3 python/test_divergence.py -v 2>&1 | tee "$dest/divergence.log"
python3 python/compare_native.py "${SWB_GAMES:-3500}" | tee "$dest/observations.log"
python3 python/test_batch.py | tee "$dest/batch.log"
python3 python/bench_batch.py | tee "$dest/batch.jsonl"
if [[ ${SWB_TRAIN_COMPARE:-0} == 1 ]]; then
    export CUBLAS_WORKSPACE_CONFIG=:4096:8
    GRAPH=swb_native python3 python/bench_train.py | tee "$dest/train.jsonl"
    GRAPH=swb_native,swb_core python3 python/bench_train.py | tee "$dest/control.jsonl"
fi
