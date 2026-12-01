#!/bin/bash
# one solver process at a time; conflicts and solver-reported time per cell
K=/home/dennis/Desktop/Coding/sat_solver/tools/bin/kissat
S=/tmp/cutsweep/target/release/sat-solver
for f in miter-bd40 mult-ce43 xorchain cec-0876; do
  for s in 1 2 3; do
    for arm in base eq; do
      i=scr/$f-$arm-$s.cnf
      o=$(timeout 70 $K -s -n --time=40 $i 2>&1)
      echo -e "$f\t$s\t$arm\tkissat\t$(echo "$o" | rg '^s ' | cut -c3-)\t$(echo "$o" | rg '^c conflicts:' | awk '{print $3}')\t$(echo "$o" | rg '^c process-time:' | awk '{print $(NF-1)}')"
      o=$(timeout 70 $S -n --time-limit 40 $i 2>&1)
      echo -e "$f\t$s\t$arm\tours\t$(echo "$o" | rg '^s ' | cut -c3-)\t$(echo "$o" | rg '^c conflicts ' | awk '{print $3}')\t$(echo "$o" | rg '^c total_seconds' | awk '{print $3}')"
    done
  done
done
