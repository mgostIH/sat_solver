#!/usr/bin/env bash
# Sequential, alternating replay. One solver process at a time.
set -euo pipefail
if [[ $# != 2 ]]; then echo "usage: $0 TRACE.icnf OUTPUT_PREFIX" >&2; exit 2; fi
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
trace="$(realpath "$1")"
out="$2"
mkdir -p "$(dirname "$out")"
cc -O3 -c scripts/ipasir-reference.c -o "$out.reference.o"
c++ "$out.reference.o" tools/src/cadical/build/libcadical.a -lpthread -o "$out.cadical-replay"
for run in 1 2; do
for backend in ours cadical; do
  case "$backend" in
    ours) replay=target/release/ipasir-replay ;;
    cadical) replay="$out.cadical-replay" ;;
  esac
  prefix="$out.$backend.$run"
  if /usr/bin/time -f '%e' -o "$prefix.wall" timeout "${IPASIR_REPLAY_TIMEOUT:-900}" "$replay" "$trace" > "$prefix.results" 2> "$prefix.totals"; then
    echo 0 > "$prefix.exit"
  else
    echo "$?" > "$prefix.exit"
  fi
  awk '{print $3}' "$prefix.results" | sort -n | awk '
    { value[NR] = $1 }
    END {
      if (!NR) exit 1
      p50 = int((NR * 50 + 99) / 100)
      p95 = int((NR * 95 + 99) / 100)
      printf "queries=%d p50_seconds=%.9f p95_seconds=%.9f max_seconds=%.9f\n", NR, value[p50], value[p95], value[NR]
    }' > "$prefix.latency" || true
done
done
for run in 1 2; do
  awk '{print $1, $2}' "$out.ours.$run.results" > "$out.ours.$run.status"
  awk '{print $1, $2}' "$out.cadical.$run.results" > "$out.cadical.$run.status"
  diff -u "$out.ours.$run.status" "$out.cadical.$run.status" > "$out.agreement.$run.diff" || true
done
