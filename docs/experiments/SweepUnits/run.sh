#!/usr/bin/env bash
set -euo pipefail

root=${ROOT:-/tmp/SweepUnits}
bench=/tmp/review-bins/sat-bench-8c7d812
pinned=/tmp/review-bins/sat-solver-sweepbatch-a820b22
script=$(realpath "$0")

# sat-bench captures the verdict/model; retain the full original stats too.
if [[ ${1:?phase or capture required} == capture ]]; then
    shift
    log=$1
    shift
    "$@" 2> "$log.err" | tee "$log"
    exit
fi

phase=$1
shift
if [[ $phase == solve ]]; then
    cap=2000000
    guard=600
else
    cap=$phase
    guard=300
fi
mkdir -p "$root/logs"
for arm; do
    for copy in ${COPIES:-a1 a2 a3 a4 a5 b1 b2 b3 b4 b5}; do
        input=$root/cnf/$copy.cnf
        log=$root/logs/$arm-$copy.$phase
        case $copy in
            orig-a1) dump_seed=63;;
            orig-b1) dump_seed=154;;
            *) dump_seed=;;
        esac
        case $arm in
            native) cmd=("$pinned" --sweep --sweep-trace --conflicts "$cap");;
            ref-hard-clauses) cmd=(env SWEEP_PARITY_TRACE=1 SWEEP_UNITS_TRACE=1 SWEEP_UNITS_HARD_CLAUSES=1 "$root/kissat-ablate" -s "--conflicts=$cap");;
            trace-native) cmd=(env SWEEP_UNITS_TRACE=1 SWEEP_UNITS_FORMULA="$dump_seed" "$root/native-trace" --sweep --sweep-trace --conflicts "$cap");;
            intervention) cmd=("$root/native-intervention" --sweep --sweep-trace --conflicts "$cap");;
            intervention-long) cmd=("$root/native-intervention" --sweep --sweep-trace --sweep-query-conflicts 18446744073709551615 --conflicts "$cap");;
            native-long) cmd=("$pinned" --sweep --sweep-trace --sweep-query-conflicts 18446744073709551615 --conflicts "$cap");;
            ref) cmd=(tools/bin/kissat -s "--conflicts=$cap");;
            trace-ref) cmd=(env SWEEP_PARITY_TRACE=1 SWEEP_UNITS_TRACE=1 SWEEP_UNITS_FORMULA="$dump_seed" "$root/kissat-trace" -s "--conflicts=$cap");;
            ref-nosweep) cmd=(tools/bin/kissat -s --sweep=false "--conflicts=$cap");;
            ref-fixed-vars) cmd=(env SWEEP_PARITY_TRACE=1 "$root/kissat-trace" -s --sweepmaxvars=256 "--conflicts=$cap");;
            ref-fixed-clauses) cmd=(env SWEEP_PARITY_TRACE=1 "$root/kissat-trace" -s --sweepmaxclauses=1024 "--conflicts=$cap");;
            ref-depth2) cmd=(env SWEEP_PARITY_TRACE=1 "$root/kissat-trace" -s --sweepmaxdepth=2 "--conflicts=$cap");;
            *) printf 'unknown arm: %s\n' "$arm" >&2; exit 2;;
        esac
        if [[ $phase == solve ]]; then
            printf -v template '%s ' bash "$script" capture "$log" "${cmd[@]}" '{input}'
            "$bench" run --solver "$arm=$template" --timeout "$guard" --jobs 1 \
                --instances "$input" --out "$root/$arm-$copy.checked.jsonl" --tag SweepUnits
        else
            rc=0
            timeout "$guard" "${cmd[@]}" "$input" > "$log" 2>&1 || rc=$?
            printf '%s\n' "$rc" > "$log.exit"
        fi
        printf '%(%H:%M)T %s %s %s\n' -1 "$arm" "$copy" "$phase"
    done
done
