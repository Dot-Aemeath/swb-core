#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
mkdir -p out
python3 -B tools/cards.py
python3 -B tools/bytecode.py
python3 -B tools/port_vectors.py
python3 -B tools/compile_rules.py
python3 -B tools/coverage_report.py
sha256sum printed.blood scripts.blood supported.json bytecode.blood bytecode.json vectors_tests.blood > out/generated.sha256
dest="$PWD/out"
root="$PWD"
if [[ -n ${SWB_BLOOD_BUILD:-} ]]; then
    [[ "$SWB_BLOOD_BUILD" =~ ^[a-zA-Z0-9_-]+$ ]]
    dest="$dest/$SWB_BLOOD_BUILD"
    mkdir -p "$dest"
fi
# Compile from a clean Linux directory so stale sources and WSL mount latency
# cannot affect the package. Keep the build directory for diagnostics.
stage=$(mktemp -d)
echo "Building from $stage"
export SWB_TEST_DATA="${SWB_TEST_DATA:-$PWD/../swb-core/data}"
cp ./*.blood python/_swb_host.c "$stage/"
cd "$stage"
blood test
blood check
blood lint
blood build swb --release --opt 3 --lto full --emit cdylib --emit-header "$dest/swb.h" -o "$dest/libswb.so"
"$BLOOD_CC" -O3 -march=native -shared -fPIC -pthread "$root/python/_swb_fast.c" -ldl -o "$dest/libswb_fast.so"
blood build swb.main --release --opt 3 -o "$dest/swb-decks"
python3 -B "$root/tools/pack_module.py" "$dest"
cd "$dest"
sha256sum libswb.so libswb_fast.so swb_core.so swb.h swb-decks > release.sha256
