#!/usr/bin/env bash
# Run in the caller's existing Substrate Lake workspace.
set -euo pipefail
src=$(realpath "$(dirname "$0")/Runtime/WarcRoundTrip.lean")
cd "${SUBSTRATE_HOME:?set SUBSTRATE_HOME to the Substrate Lake project}"
test -f lean-toolchain
[[ -f Substrate/Algebra/Navigation/Federation.lean ]] || {
    echo 'Missing Substrate.Algebra.Navigation.Federation in this checkout' >&2
    exit 1
}
export LEAN_NUM_THREADS=1 MALLOC_ARENA_MAX=1
guard=${APEIRON_HOME:?set APEIRON_HOME to a checkout with tools/ci-memory.sh}/tools/ci-memory.sh
PROOF_PHASE=federation "$guard" lake build Substrate.Algebra.Navigation.Federation
PROOF_PHASE=warc "$guard" lake env lean -j1 -DwarningAsError=true "$src"
