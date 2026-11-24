#!/usr/bin/env bash
# Reproduce the frozen serial four-arm run on arbitrary native DIMACS cohorts.
set -euo pipefail
if (($# < 5)); then
  echo "usage: $0 BIN_DIR YALSAT NEW_OUTPUT_JSONL CACHE_DIR INPUT [...]" >&2
  exit 2
fi
bin=$(realpath "$1")
yalsat=$(realpath "$2")
out=$3
cache=$4
shift 4
if [[ -e $out ]]; then
  echo "refusing to append to existing output: $out" >&2
  exit 2
fi
front=$(realpath "$(dirname "$0")/cnf-hour-walk.py")
printf '%s  %s\n' \
  04c42e3fe7cf237b56d342881a03abe69f0a65b01421776418255ae73a46fefc "$bin/sat-bench" \
  b0ddf49250e990e00882bd1b1cf1e08924a92e9e4b3cf01b4c568f8c35d459fa "$bin/sat-solver" \
  53ff479bd7890a2448e37b7a4cb4d67741f6622723cdb0509f934ed41241787c "$bin/kissat" \
  906731cd55a1b978380844c52668b1e4b8e52e097c8469faf121a822a79d9ddd "$yalsat" \
  | sha256sum --check --strict
sha256sum "$(realpath "$0")" "$front"
# sat-bench command templates are parsed by shell-words, not by Bash; use its
# portable single-quote escaping even when executable paths contain spaces.
quote() { printf "'%s'" "${1//\'/\'\\\'\'}"; }
host=$(quote "$bin/sat-solver")
kissat=$(quote "$bin/kissat")
front=$(quote "$front")
yalsat=$(quote "$yalsat")
exec /usr/bin/time -f 'elapsed=%e user_with_harness=%U sys_with_harness=%S maxrss_kb=%M' \
  "$bin/sat-bench" run --jobs 1 --timeout 2 --repeat 3 --tag cnf-hour-walk \
  --stat front_stage --stat front_stage_ms --stat front_flips --stat front_mems \
  --stat decisions --stat conflicts --stat walk_flips --stat rephase_walk --stat walks_skipped \
  --stat lucky_pure_true --stat lucky_pure_false --stat lucky_forward_true --stat lucky_forward_false \
  --stat lucky_backward_true --stat lucky_backward_false \
  --cache-dir "$cache" --out "$out" \
  --solver "host=$host --seed {seed} {input}" \
  --solver "no-builtins=$host --no-lucky --no-walk --seed {seed} {input}" \
  --solver "kissat=$kissat --seed={seed} {input}" \
  --solver "front=$front --host $host --yalsat $yalsat --seed {seed} {input}" \
  --instances "$@"
