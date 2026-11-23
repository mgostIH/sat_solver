#!/usr/bin/env bash
# Compares solver variants on a competition set, reusing stored reference results.
#
#   scripts/ab.sh [--full] NAME='COMMAND {input}' [NAME='COMMAND {input}' ...]
#   scripts/ab.sh [--full] --refs        # (re)record kissat and cadical for that set
#
# Default: benchmarks/gbd/dev-quick (36 instances, one per family, chosen by kissat time
# only; 60 s timeout, about 1-3 min per variant at 16 jobs). --full: benchmarks/gbd/dev
# (80 instances, 100 s timeout, about 6-10 min per variant today). Kissat solves every
# dev instance in under 80 s, so 100 s is the bar for "within reach of kissat"; see
# 2026-11-22-gbd-dev-baseline.md.
# Pinned reference solvers only need running again when the set, timeout, job count
# or machine changes; their records live in docs/experiments/reference-<set>.jsonl
# and are summarized together with the new run.
#
# Timings at 16 parallel jobs are exploratory (AGENTS.md); headline numbers need
# --jobs 1. Do not rebuild a binary while a run uses it.
#
# Fixed-budget reference comparisons can use REPEAT=N and `{seed}` in each
# command; merge screening uses scripts/race.sh instead.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SET=dev-quick
TIMEOUT=60
if [[ "${1:-}" == --full ]]; then
  SET=dev
  TIMEOUT=100
  shift
fi
if (($# == 0)); then
  echo "usage: $0 [--full] (--refs | NAME='COMMAND {input}' ...)" >&2
  exit 2
fi

BENCH="$ROOT/target/release/sat-bench"
INSTANCES="$ROOT/benchmarks/gbd/$SET"
REFERENCE="$ROOT/docs/experiments/reference-$SET.jsonl"
[[ -x "$BENCH" ]] || (cd "$ROOT" && cargo build --release -q -p sat-bench)
[[ -d "$INSTANCES" ]] || "$ROOT/scripts/fetch-gbd.sh" "$ROOT/benchmarks/sets/$SET.tsv" "$INSTANCES"

solvers=()
refs=0
if [[ "$1" == --refs ]]; then
  OUT="$REFERENCE"
  refs=1
  # cadical 3.x omits literals from its printed model unless asked to print them all.
  solvers=(--solver "kissat=$ROOT/tools/bin/kissat -q {input}"
    --solver "cadical=$ROOT/tools/bin/cadical -q --modelalllits=true {input}")
else
  OUT="$ROOT/runs/ab-$SET-$(date -u +%Y%m%dT%H%M%SZ).jsonl"
  for solver in "$@"; do
    solvers+=(--solver "$solver")
  done
fi

if ((${JOBS:-16} > 1 || refs)); then
  exec 9>/tmp/sat-machine.lock
  /usr/bin/flock 9
fi
RUN_OUT="$OUT"
if ((refs)); then
  RUN_OUT="$(mktemp "${REFERENCE}.tmp.XXXXXX")"
  trap 'rm -f "$RUN_OUT"' EXIT
fi
"$BENCH" run "${solvers[@]}" --instances "$INSTANCES" --timeout "$TIMEOUT" --jobs "${JOBS:-16}" \
  --repeat "${REPEAT:-1}" --out "$RUN_OUT" --tag "ab-$SET" >&2
if ((refs)); then
  mv -f "$RUN_OUT" "$REFERENCE"
  trap - EXIT
fi
if ((${JOBS:-16} > 1 || refs)); then
  exec 9>&-
fi
inputs=("$OUT")
if [[ "$OUT" != "$REFERENCE" && -f "$REFERENCE" ]]; then
  inputs+=("$REFERENCE")
fi
echo "results: $OUT" >&2
"$BENCH" summarize "${inputs[@]}"
