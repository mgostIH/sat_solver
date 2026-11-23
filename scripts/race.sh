#!/usr/bin/env bash
# Usage: scripts/race.sh --incumbent NAME --arm 'NAME=COMMAND {input}' ... [race options]
# Timings at 16 jobs are exploratory; headline measurements require an idle machine.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BENCH="$ROOT/target/release/sat-bench"
INSTANCES="$ROOT/benchmarks/gbd/dev-race"
SET="$ROOT/benchmarks/sets/dev-race.tsv"
[[ -x "$BENCH" ]] || (cd "$ROOT" && cargo build --release -q -p sat-bench)
[[ -d "$INSTANCES" ]] || "$ROOT/scripts/fetch-gbd.sh" "$SET" "$INSTANCES"
mkdir -p "$ROOT/runs"
OUT="$ROOT/runs/race-$(date -u +%Y%m%dT%H%M%SZ).jsonl"
jobs="${JOBS:-16}"
[[ "${BUDGET:-time}" == ticks ]] && jobs="${JOBS:-32}"
replay=0
args=("$@")
for ((i=0; i<${#args[@]}; i++)); do
  case "${args[i]}" in
    --jobs) ((i+=1)); jobs="${args[i]}" ;;
    --jobs=*) jobs="${args[i]#--jobs=}" ;;
    --replay|--replay=*) replay=1 ;;
  esac
done
if ((jobs > 1 && !replay)); then
  exec 9>/tmp/sat-machine.lock
  /usr/bin/flock 9
fi
if [[ "${BUDGET:-time}" == ticks ]]; then
  exec "$BENCH" race --instances "$INSTANCES" --set "$SET" --timeout "${TIMEOUT:-400}" \
    --tick-limit "${TICKS:-5300000000}" --jobs "${JOBS:-32}" \
    --out "$OUT" --cache "$ROOT/runs/race-cache.jsonl" --cache-dir /tmp/sat-bench-cache "$@"
fi
exec "$BENCH" race --instances "$INSTANCES" --set "$SET" --timeout 20 --jobs "${JOBS:-16}" \
  --out "$OUT" --cache "$ROOT/runs/race-cache.jsonl" --cache-dir /tmp/sat-bench-cache "$@"
