#!/usr/bin/env bash
# Regenerates the small generated development suite into benchmarks/generated/dev/.
# Instances are pure functions of (family, parameters, seed) via the frozen
# SplitMix64 in sat-testkit, so the script, not the files, is the source of truth.
# This suite is for smoke-level comparisons only: random and crafted families,
# no industrial structure. Do not tune against it; see AGENTS.md on held-out sets.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/benchmarks/generated/dev"
# Build from the checkout root so its .cargo/config.toml (tmpfs target-dir) applies.
(cd "$ROOT" && cargo build --quiet --release -p sat-testkit --bin sat-gen)
GEN="$ROOT/target/release/sat-gen"
rm -rf "$OUT"
mkdir -p "$OUT"

for n in 150 200 250; do
  for seed in 1 2 3 4; do
    "$GEN" ksat n=$n ratio=4.26 k=3 seed=$seed > "$OUT/ksat-n$n-s$seed.cnf"
  done
done
for seed in 1 2 3; do
  "$GEN" planted n=2000 ratio=4.2 k=3 seed=$seed > "$OUT/planted-n2000-s$seed.cnf"
done
for holes in 7 8 9 10; do
  "$GEN" php holes=$holes > "$OUT/php-h$holes.cnf"
done
for v in 40 60 80 100; do
  "$GEN" tseitin vertices=$v extra=$((v / 2)) sat=0 seed=1 > "$OUT/tseitin-unsat-v$v.cnf"
done
for v in 60 120; do
  "$GEN" tseitin vertices=$v extra=$((v / 2)) sat=1 seed=1 > "$OUT/tseitin-sat-v$v.cnf"
done
for seed in 1 2 3 4; do
  "$GEN" coloring vertices=120 edges=500 colors=4 seed=$seed > "$OUT/coloring-v120-e500-c4-s$seed.cnf"
done
ls "$OUT" | wc -l
