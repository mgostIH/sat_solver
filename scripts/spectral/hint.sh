#!/usr/bin/env bash
# usage: hint.sh KIND DIR SUFFIX SOLVER ARGS... INPUT   (KIND is `order` or `phase`)
# Runs SOLVER ARGS... INPUT --KIND-file DIR/<input stem>.SUFFIX; a missing hint file is an error.
kind=$1; dir=$2; suffix=$3; shift 3
input=${!#}
file="$dir/$(basename "$input" .cnf).$suffix"
[ -s "$file" ] || { echo "hint.sh: missing $file" >&2; exit 1; }
exec "$@" "--$kind-file" "$file"
