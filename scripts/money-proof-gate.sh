#!/usr/bin/env bash
# money-proof-gate — build the three money-core Lean proof bundles and exit non-zero if any is red.
#
#   formance-verify  settlement_order_free, applyGuarded_nonneg, check_then_debit_can_go_negative (numscript `send`)
#   telos-verify     Cedar / OPA / GoRules-JDM combinators + Numscript obligations      (telos permit decisions)
#   meteroid/proof   proration, tax rounding, tiered_price_ignores_block_size            (Meteroid billing)
#
# Usage:   scripts/money-proof-gate.sh            # exit 0 = all green, 1 = at least one red
# Strict:  GATE_STRICT_SORRY=1 scripts/...        # any `sorry` is fatal (ignores scripts/money-proof-gate.sorry-baseline)
#
# Every source is overridable, nothing is an absolute path baked into the script:
#   <NAME>_SRC / <NAME>_REF  for NAME in FORMANCE_VERIFY METEROID TELOS_VERIFY  (SRC = git URL or local repo path)
#   SONG_URL / SONG_REV      the song dependency that the `../../song` path-dependants resolve to
#   GATE_WORK                parent dir for per-run scratch (default: <repo>/.proof-gate-work, never /tmp)
#
# Concurrency: each run gets its own mktemp dir and its own clones; lake's .lake build cache lives inside
# each clone. Nothing outside $GATE_WORK/run.* is written, so two runs (or two workers) cannot collide.
# Sources are cloned from a ref, never built in place, so a dirty shared checkout cannot leak into the result.
set -u -o pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(git -C "$HERE" rev-parse --show-toplevel)

SONG_URL=${SONG_URL:-https://gitlab.tas.twn.network/twn/RnD/song.git}
# Last song rev with Song/Foundation.lean at the package root (song main moved it under lean/Song/kernel/).
SONG_REV=${SONG_REV:-a663fc0ffa594c0ff87e872d90c13c74862613f0}
FORMANCE_VERIFY_SRC=${FORMANCE_VERIFY_SRC:-https://github.com/Tasmanian-Cloud/formance-verify.git}
FORMANCE_VERIFY_REF=${FORMANCE_VERIFY_REF:-origin/master}
METEROID_SRC=${METEROID_SRC:-https://github.com/Tasmanian-Cloud/meteroid.git}
METEROID_REF=${METEROID_REF:-origin/formal-verification/meteroid-metering-pricing-proration}
TELOS_VERIFY_SRC=${TELOS_VERIFY_SRC:-https://github.com/Ptyktos/telos-verify.git}
TELOS_VERIFY_REF=${TELOS_VERIFY_REF:-origin/main}
GATE_WORK=${GATE_WORK:-$REPO_ROOT/.proof-gate-work}
BASELINE=${GATE_SORRY_BASELINE:-$HERE/money-proof-gate.sorry-baseline}
STRICT=${GATE_STRICT_SORRY:-0}

mkdir -p "$GATE_WORK"
RUN=$(mktemp -d "$GATE_WORK/run.XXXXXX")
LOGS=$RUN/logs; mkdir -p "$LOGS"
FAIL=0
declare -A RESULT

say()  { printf '%s\n' "$*"; }
fail() { FAIL=1; say "RED: $*"; }

clone_at() { # name src ref -> $RUN/name
  local name=$1 src=$2 ref=$3
  if ! git clone -q "$src" "$RUN/$name" >"$LOGS/clone-$name.log" 2>&1 \
     || ! git -C "$RUN/$name" checkout -q --detach "$ref" >>"$LOGS/clone-$name.log" 2>&1; then
    fail "$name: cannot materialise $src @ $ref (see $LOGS/clone-$name.log)"
    tail -3 "$LOGS/clone-$name.log"
    return 1
  fi
  say "  $name @ $(git -C "$RUN/$name" rev-parse --short=12 HEAD)  ($src @ $ref)"
}

baseline_for() { awk -v n="$1" '$1==n {print $2; found=1} END {if(!found) print 0}' "$BASELINE" 2>/dev/null || echo 0; }

# Reproducibility lint: a Lake dependency that is a filesystem path outside the repo, or a git dependency
# with no pinned rev, makes the proof mean "whatever is checked out on this machine".
lint_lakefile() { # name file
  local name=$1 f=$2
  if grep -nE '^require .* from +"/' "$f" >"$LOGS/lint-$name.log"; then
    fail "$name: absolute-path dependency in $f: $(cat "$LOGS/lint-$name.log")"
  fi
  if grep -nE '^require .* from +git' "$f" >/dev/null && ! grep -qE '@ *"[0-9a-f]{40}"' "$f"; then
    fail "$name: git dependency in $f is not pinned to a full 40-hex commit"
  fi
}

build_bundle() { # name dir
  local name=$1 dir=$2 log rc nsorry base
  log=$LOGS/build-$name.log
  say "== build $name  (cd ${dir#"$RUN"/} && lake build)"
  [ -d "$dir" ] || { RESULT[$name]="RED (no source)"; fail "$name: missing $dir"; return; }
  lint_lakefile "$name" "$dir/lakefile.lean"
  ( cd "$dir" && lake build ) >"$log" 2>&1; rc=$?
  tail -3 "$log" | sed 's/^/    /'
  nsorry=$(grep -c "declaration uses .sorry." "$log")
  base=$(baseline_for "$name")
  [ "$STRICT" = 1 ] && base=0
  if [ $rc -ne 0 ]; then
    RESULT[$name]="RED lake exit=$rc"; fail "$name: lake build exit $rc (log: $log)"
    grep -E "error" "$log" | head -5 | sed 's/^/    /'
  elif [ "$nsorry" -gt "$base" ]; then
    RESULT[$name]="RED lake exit=0 but sorry=$nsorry > allowed $base"
    fail "$name: $nsorry 'sorry' declarations (allowed $base): $(grep "declaration uses .sorry." "$log" | head -6 | tr '\n' ' ')"
  elif [ "$nsorry" -gt 0 ]; then
    RESULT[$name]="GREEN-with-known-open lake exit=0 sorry=$nsorry (baseline $base)"
    say "  KNOWN-OPEN: $nsorry sorry (baseline $base):"; grep "declaration uses .sorry." "$log" | sed 's/^/    /'
  else
    RESULT[$name]="GREEN lake exit=0 sorry=0"
  fi
}

say "money-proof-gate run dir: $RUN"
say "-- sources"
OK_SRC=1
clone_at song            "$SONG_URL"            "$SONG_REV"            || OK_SRC=0
clone_at formance-verify "$FORMANCE_VERIFY_SRC" "$FORMANCE_VERIFY_REF" || OK_SRC=0
clone_at meteroid        "$METEROID_SRC"        "$METEROID_REF"        || OK_SRC=0
clone_at telos-verify    "$TELOS_VERIFY_SRC"    "$TELOS_VERIFY_REF"    || OK_SRC=0

# formance-verify/proof and meteroid/proof say `require song from "../../song"`: with the sibling layout
# $RUN/{song,formance-verify,meteroid} that resolves to the pinned $RUN/song clone above.
# telos-verify pins song itself by git URL + SHA; require it to agree with SONG_REV.
if [ -f "$RUN/telos-verify/lakefile.lean" ] && ! grep -q "$SONG_REV" "$RUN/telos-verify/lakefile.lean"; then
  fail "telos-verify/lakefile.lean does not pin song to SONG_REV=$SONG_REV"
fi

build_bundle formance-verify "$RUN/formance-verify/proof"
build_bundle meteroid        "$RUN/meteroid/proof"
build_bundle telos-verify    "$RUN/telos-verify"

say; say "== money-proof-gate summary"
for n in formance-verify telos-verify meteroid; do printf '  %-16s %s\n' "$n" "${RESULT[$n]:-RED (not built)}"; done
if [ $FAIL -ne 0 ] || [ $OK_SRC -ne 1 ]; then say "money-proof-gate: RED (exit 1)  logs: $LOGS"; exit 1; fi
say "money-proof-gate: GREEN (exit 0)  logs: $LOGS"
