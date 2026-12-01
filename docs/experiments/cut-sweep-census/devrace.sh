#!/bin/bash
# args: hash sha family
R=/home/dennis/Desktop/Coding/sat_solver
f=$R/.cache/sat-bench/$2.cnf
sz=$(stat -L -c %s "$f")
if [ "$sz" -gt 25000000 ]; then echo -e "$1\t$3\tskipped_size\t$sz"; exit 0; fi
c=$(timeout 120 nice -n 10 uv run --no-project python /tmp/cutsweep/devrace.py "$f" 2>/dev/null | tail -1)
[ -z "$c" ] && c="timeout"
o=$(timeout 60 /tmp/cutsweep/target/release/sat-solver --conflicts 1 -n "$f" 2>&1)
g=$(echo "$o" | awk '/^c congruence_(and|xor|ite)_gates/{s+=$3} END{print s+0}')
m=$(echo "$o" | awk '/^c congruence_merges/{print $3}')
u=$(echo "$o" | awk '/^c congruence_units/{print $3}')
s=$(echo "$o" | awk '/^c substituted_vars/{print $3}')
echo -e "$1\t$3\t$c\t|\t$g\t$m\t$u\t$s"
