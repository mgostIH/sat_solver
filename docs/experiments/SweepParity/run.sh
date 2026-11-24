#!/usr/bin/env bash
set -u
root=/tmp/SweepParity
repo=${SAT_REPO:-/home/dennis/Desktop/Coding/sat_solver}
bench=/tmp/review-bins/sat-bench-8c7d812
native=$root/sat-solver
reference=${REFERENCE_BIN:-$root/kissat-src/build/kissat}
native=${NATIVE_BIN:-$native}
family_list=${FAMILIES:-x f b}
for arm in "$@"; do
    for family in $family_list; do
        horizon=5000
        [[ $family == x ]] && horizon=100000
        [[ ${PHASE:-h} == solve ]] && horizon=2000000
        for seed in ${SEEDS:-1 2 3 4 5}; do
            input="$root/cnf/$family$seed.cnf"
            label="${PHASE:-h}-$arm-$family$seed"
            output="$root/logs/$label"
            proof="$root/proof/$label.drat"
            proof_arg=()
            if [[ ${PHASE:-h} == solve || $family == f ]]; then
                proof_arg=("$proof")
            fi
            flags=()
            engine=*
            mode=
            trace=1
            case "$arm" in
                ref) engine=$reference;;
                ref-notrace) engine=$reference; trace=;;
                ref-nosweep) engine=$reference; flags+=(--sweep=false);;
                ref-nopre) engine=$reference; flags+=(--preprocessweep=false);;
                ref-depth2) engine=$reference; flags+=(--sweepmaxdepth=2);;
                ref-nogrowth) engine=$reference; flags+=(--sweepmaxdepth=2 --sweepmaxvars=256 --sweepmaxclauses=1024);;
                ref-oneround) engine=$reference; flags+=(--proberounds=1);;
                ref-nobulkflip) engine=$reference; flags+=(--sweepfliprounds=0);;
                ref-nofloor) engine=$reference; flags+=(--mineffort=0);;
                ref-lowrate) engine=$reference; flags+=(--sweepeffort=50);;
                ref-norepeat) engine=$reference; mode=norepeat;;
                ref-noflip) engine=$reference; mode=noflip;;
                base) engine=$native;;
                on) engine=$native; flags+=(--sweep --sweep-trace);;
                on-notrace) engine=$native; trace=; flags+=(--sweep --sweep-trace);;
                floor10) engine=$native; flags+=(--sweep --sweep-min-effort 10000000);;
                min0) engine=$native; flags+=(--sweep --sweep-min-effort 0);;
                rate2) engine=$native; flags+=(--sweep --sweep-effort-permille 200);;
                depth3) engine=$native; flags+=(--sweep --sweep-depth 3);;
                *) engine=$native; flags+=(--sweep); mode=$arm;;
            esac
            if [[ $arm == ref* ]]; then flags+=(-s -n --conflicts="$horizon"); else flags+=(-n --conflicts "$horizon"); fi
            if [[ -n $trace ]]; then trace_env=(SWEEP_PARITY_TRACE=1); else trace_env=(-u SWEEP_PARITY_TRACE); fi
            # Cover existing proof-generation path without keeping large artifacts after verification.
            printf '%s %s %s: ' "$(date +%H:%M)" "$label" "$horizon"
            timeout 300 env "${trace_env[@]}" SWEEP_PARITY_MODE="$mode" "$engine" "${flags[@]}" "$input" "${proof_arg[@]}" > "$output" 2>&1
            rc=$?
            printf '%s\n' "$rc" > "$output.exit"
            echo "$rc"
            if [[ $rc == 20 && ${#proof_arg[@]} == 1 ]]; then
                (cd "$repo"; "$bench" check-proof --timeout 180 "$input" "$proof") > "$output.check" 2>&1
                check=$?
                printf '%s\n' "$check" > "$output.check-exit"
                if [[ $check == 0 ]]; then rm "$proof"; fi
            elif [[ -e $proof ]]; then
                rm "$proof"
            fi
        done
    done
done
