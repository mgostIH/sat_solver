#!/usr/bin/env bash
# Build the same-binary range on/off treatment from an existing pinned static Bitwuzla build.
# Use scripts/capture-vectorcast-traces.sh to build Bitwuzla+CaDiCaL first; leave that tree unchanged.
set -euo pipefail
if [[ $# != 3 ]]; then echo "usage: $0 BITWUZLA_BUILD DEPENDENCY_PREFIX NEW_OUTPUT_DIR" >&2; exit 2; fi
build=$(realpath "$1"); prefix=$(realpath "$2"); output=$(realpath -m "$3")
scripts=$(cd "$(dirname "$0")" && pwd)
mkdir "$output"
cp "$build/../src/preprocess/preprocessor.cpp" "$output/preprocessor.cpp"
patch "$output/preprocessor.cpp" "$scripts/../docs/experiments/typed-memory-bitwuzla.patch"
cd "$build"
c++ -O3 -DNDEBUG -std=c++20 -fPIC -DBZLA_USE_CADICAL -DBZLA_IS_SAT_SOLVER_CONFIGURED -DHAVE_RUSAGE \
    -DMPFR_USE_C99_FEATURE=1 -Isrc -I../src -I../include -I"$prefix/include" -I"$scripts" \
    -isystem ../subprojects/symfpu -c "$output/preprocessor.cpp" -o "$output/preprocessor.o"
objects=(src/main/bitwuzla.p/{main,options,time_limit}.cpp.o "$output/preprocessor.o" -Wl,--as-needed \
    -Wl,--no-undefined -Wl,-O1 -Wl,--start-group src/libbitwuzla.a "$prefix"/lib/{libgmp.a,libmpfr.a,libcadical.a} \
    -Wl,--end-group -pthread)
c++ -o "$output/bitwuzla-range" "${objects[@]}"
c++ -O3 -DNDEBUG -std=c++20 -I"$prefix/include" -o "$output/bitwuzla-range-count" "$scripts/typed-counters.cpp" \
    -Wl,--wrap=_ZN7CaDiCaL6Solver5solveEv "${objects[@]}"
sha256sum "$output/bitwuzla-range" "$output/bitwuzla-range-count"
