#!/usr/bin/env bash
# Compile the synthetic timing programs only in an isolated test package.
set -euo pipefail
cd "$(dirname "$0")"
source ./env.sh
stage=$(mktemp -d)
echo "Testing in $stage"
export SWB_TEST_DATA="$PWD/../swb-core/data"
cp ./*.blood fixtures/*.blood python/_swb_host.c "$stage/"
SWB_RULESET=reference SWB_TEST_PROGRAMS=1 SWB_GENERATED="$stage" python3 -B tools/bytecode.py
cd "$stage"
blood test "$@"
