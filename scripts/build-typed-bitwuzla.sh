#!/usr/bin/env bash
# Build one isolated preprocessing experiment from the existing static Bitwuzla build.
# Use scripts/capture-vectorcast-traces.sh to build Bitwuzla+CaDiCaL first; leave that tree unchanged.
set -euo pipefail
if [[ $# != 4 || ( $1 != range && $1 != width ) ]]; then
    echo "usage: $0 {range|width} BITWUZLA_BUILD DEPENDENCY_PREFIX NEW_OUTPUT_DIR" >&2
    exit 2
fi
mode=$1; build=$(realpath "$2"); prefix=$(realpath "$3"); output=$(realpath -m "$4")
scripts=$(cd "$(dirname "$0")" && pwd)
mkdir "$output"
cp "$build/../src/preprocess/preprocessor.cpp" "$output/preprocessor.cpp"
patch_name=$mode
if [[ $mode == range ]]; then patch_name=memory; fi
patch "$output/preprocessor.cpp" "$scripts/../docs/experiments/typed-$patch_name-bitwuzla.patch"
cd "$build"
c++ -O3 -DNDEBUG -std=c++20 -fPIC -DBZLA_USE_CADICAL -DBZLA_IS_SAT_SOLVER_CONFIGURED -DHAVE_RUSAGE \
    -DMPFR_USE_C99_FEATURE=1 -Isrc -I../src -I../include -I"$prefix/include" -I"$scripts" \
    -isystem ../subprojects/symfpu -c "$output/preprocessor.cpp" -o "$output/preprocessor.o"
objects=(src/main/bitwuzla.p/{main,options,time_limit}.cpp.o "$output/preprocessor.o" -Wl,--as-needed \
    -Wl,--no-undefined -Wl,-O1 -Wl,--start-group src/libbitwuzla.a "$prefix"/lib/{libgmp.a,libmpfr.a,libcadical.a} \
    -Wl,--end-group -pthread)
c++ -o "$output/bitwuzla-$mode" "${objects[@]}"
c++ -O3 -DNDEBUG -std=c++20 -I"$prefix/include" -o "$output/bitwuzla-$mode-count" "$scripts/typed-counters.cpp" \
    -Wl,--wrap=_ZN7CaDiCaL6Solver5solveEv "${objects[@]}"
sha256sum "$output/bitwuzla-$mode" "$output/bitwuzla-$mode-count"
