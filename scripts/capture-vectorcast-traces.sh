#!/usr/bin/env bash
# Build the pinned capture frontend and regenerate both VectorCAST ICNF sessions.
set -euo pipefail
if (( $# > 1 )); then echo "usage: $0 [SCRATCH_DIR]" >&2; exit 2; fi
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(realpath -m "${1:-/tmp/ConcolicTrace}")
mkdir -p "$scratch/downloads"
cache=$scratch/downloads
work=$(mktemp -d "$scratch/capture.XXXXXXXX")
prefix=$work/prefix
printf 'Capture directory: %s\n' "$work"

check_sha() {
    printf '%s  %s\n' "$2" "$1" | sha256sum -c -
}

fetch() {
    local file=$1 url=$2 sha=$3 tmp
    if [[ ! -f $cache/$file ]]; then
        tmp=$work/$file.download
        curl -fLSs --retry 2 "$url" -o "$tmp"
        check_sha "$tmp" "$sha"
        mv "$tmp" "$cache/$file"
    else
        check_sha "$cache/$file" "$sha"
    fi
}

bw=381547632149ad52998f8ef202823d67fa694895
cdcl=6b3d70b9ce00ecbce3f829bab76d185f0e92618c
fetch bitwuzla.tar.gz "https://codeload.github.com/bitwuzla/bitwuzla/tar.gz/$bw" \
    92fcbe9b04dac451ae795d83934c3aef9e1746a4cf7c56425fa17c6a6a4edf63
fetch cadical.tar.gz "https://codeload.github.com/arminbiere/cadical/tar.gz/$cdcl" \
    b531bb4fef82f7fd6c8741491d06e2ab085b2c725f38dee84b492632a617cc47
fetch gmp-6.3.0.tar.xz https://ftp.gnu.org/gnu/gmp/gmp-6.3.0.tar.xz \
    a3c2b80201b89e68616f4ad30bc66aee4927c3ce50e33929ca819d5c43538898
fetch mpfr-4.2.2.tar.xz https://ftp.gnu.org/gnu/mpfr/mpfr-4.2.2.tar.xz \
    b67ba0383ef7e8a8563734e2e889ef5ec3c3b898a01d00fa0a6869ad81c6ce01
fetch QF_ABVFP.tar.zst 'https://zenodo.org/records/15493096/files/QF_ABVFP.tar.zst?download=1' \
    fbaf0ecff381bcaa6a6ed7c0df29913bbbc4c437f4daaaac8223d5bcad9888e9

cd "$work"
for archive in bitwuzla.tar.gz cadical.tar.gz gmp-6.3.0.tar.xz mpfr-4.2.2.tar.xz; do
    tar -xf "$cache/$archive"
done
(
    cd gmp-6.3.0
    CC='cc -std=gnu11' ./configure --prefix="$prefix" --disable-shared --enable-cxx --with-pic
    make -j4
    make install
) > gmp.build.log 2>&1
(
    cd mpfr-4.2.2
    ./configure --prefix="$prefix" --with-gmp="$prefix" --disable-shared --with-pic
    make -j4
    make install
) > mpfr.build.log 2>&1
(
    cd "cadical-$cdcl"
    ./configure
    make -j4 -C build libcadical.a
    mkdir -p "$prefix/include/cadical" "$prefix/lib"
    cp src/{cadical,tracer}.hpp "$prefix/include/cadical/"
    cp build/libcadical.a "$prefix/lib/"
) > cadical.build.log 2>&1
(
    cd "bitwuzla-$bw"
    patch -p1 < "$root/docs/experiments/concolictrace-bitwuzla.patch"
    export CC=cc CXX=c++
    export PKG_CONFIG_PATH="$prefix/lib/pkgconfig" CPATH="$prefix/include" LIBRARY_PATH="$prefix/lib"
    # Also fetches the SymFPU revision pinned by Bitwuzla's subprojects/symfpu.wrap.
    uvx --from meson==1.10.1 meson setup build -Dmimalloc=disabled -Dtesting=disabled -Db_lto=false
    ninja -j4 -C build src/main/bitwuzla
) > bitwuzla.build.log 2>&1
bitwuzla=$work/bitwuzla-$bw/build/src/main/bitwuzla

family=incremental/QF_ABVFP/20210211-Vector
robotics=$family/Robotics_C/3e581fa3.smt2
automotive=$family/Automotive_C/a99526ab.smt2
tar -xf "$cache/QF_ABVFP.tar.zst" "$robotics" "$automotive"

capture() {
    local name=$1 input=$2 checks=$3 input_sha=$4 trace_sha=$5 stats_sha=$6
    local out=$work/concolictrace-$name
    check_sha "$input" "$input_sha"
    BITWUZLA_SAT_TRACE="$out" timeout 120 env -u CADICAL_API_TRACE -u CADICALAPITRACE \
        "$bitwuzla" --sat-solver cadical --bv-solver bitblast --bv-cnf-scope adaptive --seed 27644437 \
        "$input" > "$out.smt-status" 2> "$out.frontend.log"
    awk -v expected="$checks" '
        $0 == "sat" || $0 == "unsat" { ++n; next }
        { exit 1 }
        END { if (n != expected) exit 1 }
    ' "$out.smt-status"
    local files=("$out".*.api)
    if [[ ${#files[@]} != 1 || ! -s ${files[0]} ]]; then
        echo "$name: expected exactly one native API stream; see $work" >&2
        return 1
    fi
    uv run --no-project python "$root/scripts/cadical-api-to-icnf.py" "${files[0]}" "$out"
    check_sha "$out.icnf" "$trace_sha"
    check_sha "$out.csv" "$stats_sha"
}

capture robotics "$robotics" 100 \
    1e7ebe06dd38af5545b0cc1fc33f1db1cc6fa70dd6518eccc64d7631620dc23c \
    3b8f8c1f21e50a55496715e4a123fc0f459cb635081c61e29843ce9609265e87 \
    b4d7226ae6178869566ded50281f2aef48e14bb410fa00b724a96f58b8fa008b
capture automotive "$automotive" 119 \
    24fa8fc357ad61d953faaf699dd2df63537b7a69a160ebc9e70d4899ae92bc73 \
    f18d330db500882c9a2bda4f0de18c5a3b2ece3b6fea7df0e3aeb50c5912332e \
    56b7a4dc14348e202031a13d7bd1191ef6a1105ad7555c813797b2392b622c8c
