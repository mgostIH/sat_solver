#!/usr/bin/env bash
# Fetch and build pinned reference solvers and proof checkers into tools/.
# tools/ is gitignored; rerunning is idempotent (existing checkouts are reused).
# Pins are deliberate: change them only together with a note in docs/experiments/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TOOLS="$ROOT/tools"
mkdir -p "$TOOLS/src" "$TOOLS/bin"

KISSAT_REPO=https://github.com/arminbiere/kissat
KISSAT_REF=rel-4.0.4
CADICAL_REPO=https://github.com/arminbiere/cadical
CADICAL_REF=rel-3.1.0
DRAT_TRIM_REPO=https://github.com/marijnheule/drat-trim
DRAT_TRIM_REF=2e3b2dc0ecf938addbd779d42877b6ed69d9a985
SBVA_REPO=https://github.com/hgarrereyn/SBVA
SBVA_REF=35e74d02aa1b0970d53fef1c86171e596d0da453
SATSUMA_REPO=https://github.com/markusa4/satsuma
SATSUMA_REF=bdfd13d1c82ddcbeb56ed47c48b74b6cef4f510b
DEJAVU_REPO=https://github.com/markusa4/dejavu
DEJAVU_REF=f9844859d9f3be5558a8f3957029236a7d26ff65
ROUNDINGSAT_REPO=https://gitlab.com/MIAOresearch/software/roundingsat
ROUNDINGSAT_REF=d4edbf7908a9bb951fd181940919e0f3ac7ab1ee
PRELEARN_REPO=https://github.com/jreeves3/PReLearn
PRELEARN_REF=9b95dc85432f82141e22e7efb7f9e7b0d7436e64
CRYPTOMINISAT_REPO=https://github.com/msoos/cryptominisat
CRYPTOMINISAT_REF=857f5ea37e7b9a83557b2b2322d246669765baf5
IPASIR_REPO=https://github.com/biotomas/ipasir
IPASIR_REF=461a8f4611c41980037723d0e26856fb224ab188
GMP_SHA256=a3c2b80201b89e68616f4ad30bc66aee4927c3ce50e33929ca819d5c43538898
BOOST_SHA256=af57be25cb4c4f4b413ed692fe378affb4352ea50fbe294a11ef548f4d527d89
EIGEN_SHA256=8586084f71f9bde545ee7fa6d00288b264a2b7ac3607b974e54d13e7162c1c72

checkout() { # name repo ref
  local dir="$TOOLS/src/$1"
  if [[ ! -d "$dir/.git" ]]; then
    git clone --quiet "$2" "$dir" || return 1
  fi
  git -C "$dir" fetch --quiet --tags origin || return 1
  git -C "$dir" -c advice.detachedHead=false checkout --quiet "$3" || return 1
}

checkout ipasir "$IPASIR_REPO" "$IPASIR_REF"

checkout kissat "$KISSAT_REPO" "$KISSAT_REF"
(cd "$TOOLS/src/kissat" && ./configure >/dev/null && make -j12 >/dev/null)
cp "$TOOLS/src/kissat/build/kissat" "$TOOLS/bin/kissat"

checkout cadical "$CADICAL_REPO" "$CADICAL_REF"
(cd "$TOOLS/src/cadical" && ./configure >/dev/null && make -j12 >/dev/null)
cp "$TOOLS/src/cadical/build/cadical" "$TOOLS/bin/cadical"

checkout drat-trim "$DRAT_TRIM_REPO" "$DRAT_TRIM_REF"
# Upstream's Makefile uses -std=c99, which hides getc_unlocked on current glibc/GCC;
# _DEFAULT_SOURCE re-exposes the POSIX declarations without changing the language mode.
(cd "$TOOLS/src/drat-trim" &&
  cc drat-trim.c -std=c99 -D_DEFAULT_SOURCE -O2 -o "$TOOLS/bin/drat-trim" &&
  cc lrat-check.c -std=c99 -D_DEFAULT_SOURCE -DLONGTYPE -O2 -o "$TOOLS/bin/lrat-check")

checkout SBVA "$SBVA_REPO" "$SBVA_REF"
if [[ ! -f "$TOOLS/src/SBVA/eigen-3.4.0/Eigen/Core" ]]; then
  archive="$(mktemp)"
  trap 'rm -f "$archive"' EXIT
  curl -fsSL https://gitlab.com/libeigen/eigen/-/archive/3.4.0/eigen-3.4.0.tar.gz -o "$archive"
  echo "$EIGEN_SHA256  $archive" | sha256sum -c -
  tar xzf "$archive" -C "$TOOLS/src/SBVA"
  rm -f "$archive"
  trap - EXIT
fi
(cd "$TOOLS/src/SBVA" && make -j1 >/dev/null)
cp "$TOOLS/src/SBVA/sbva" "$TOOLS/bin/sbva"

checkout satsuma "$SATSUMA_REPO" "$SATSUMA_REF"
checkout dejavu "$DEJAVU_REPO" "$DEJAVU_REF"
# Satsuma includes headers as "dejavu/...", so its source tree needs this link.
if [[ -e "$TOOLS/src/satsuma/src/dejavu" && ! -L "$TOOLS/src/satsuma/src/dejavu" ]]; then
  echo "refusing unpinned Satsuma dejavu directory: $TOOLS/src/satsuma/src/dejavu" >&2
  exit 1
fi
ln -sfn "$TOOLS/src/dejavu" "$TOOLS/src/satsuma/src/dejavu"
[[ "$(readlink -f "$TOOLS/src/satsuma/src/dejavu")" == "$(readlink -f "$TOOLS/src/dejavu")" ]] || {
  echo "Satsuma dejavu include does not resolve to pinned checkout" >&2
  exit 1
}
cmake -S "$TOOLS/src/satsuma" -B "$TOOLS/src/satsuma/build" \
  -DCMAKE_BUILD_TYPE=Release -DFETCHCONTENT_SOURCE_DIR_DEJAVU="$TOOLS/src/dejavu"
cmake --build "$TOOLS/src/satsuma/build" --target satsuma -j4
cp "$TOOLS/src/satsuma/build/satsuma" "$TOOLS/bin/satsuma"

# Optional tools build in isolated /tmp directories.  Failure leaves any
# existing binary untouched and never prevents other optional tools building.
publish_optional() {
  local tmp
  tmp="$(mktemp "$TOOLS/bin/.optional.XXXXXX")" || return 1
  cp "$1" "$tmp" && chmod +x "$tmp" && mv -f "$tmp" "$TOOLS/bin/$2" || {
    rm -f "$tmp"
    return 1
  }
}
build_roundingsat() {
  local work="$1"
  checkout roundingsat "$ROUNDINGSAT_REPO" "$ROUNDINGSAT_REF" || return 1
  curl -fsSL https://archives.boost.io/release/1.87.0/source/boost_1_87_0.tar.bz2 -o "$work/boost.tar.bz2" || return 1
  echo "$BOOST_SHA256  $work/boost.tar.bz2" | sha256sum -c - || return 1
  tar xjf "$work/boost.tar.bz2" -C "$work" || return 1
  mkdir "$work/source" && git -C "$TOOLS/src/roundingsat" archive HEAD | tar xf - -C "$work/source" || return 1
  uvx --from cmake==3.29.6 cmake -S "$work/source" -B "$work/build" \
    -DCMAKE_BUILD_TYPE=Release -Dsoplex=OFF -DBoost_NO_BOOST_CMAKE=ON -DBOOST_ROOT="$work/boost_1_87_0" || return 1
  uvx --from cmake==3.29.6 cmake --build "$work/build" -j4 || return 1
  publish_optional "$work/build/roundingsat" roundingsat
}
build_prelearn() {
  local work="$1"
  checkout PReLearn "$PRELEARN_REPO" "$PRELEARN_REF" || return 1
  mkdir "$work/source" && git -C "$TOOLS/src/PReLearn" archive HEAD PReLearn | tar xf - -C "$work/source" || return 1
  (cd "$work/source/PReLearn" && ./configure.sh && make -j4) || return 1
  publish_optional "$work/source/PReLearn/sadical" prelearn
}
build_cryptominisat() {
  local work="$1"
  checkout cryptominisat "$CRYPTOMINISAT_REPO" "$CRYPTOMINISAT_REF" || return 1
  curl -fsSL https://ftp.gnu.org/gnu/gmp/gmp-6.3.0.tar.xz -o "$work/gmp.tar.xz" || return 1
  echo "$GMP_SHA256  $work/gmp.tar.xz" | sha256sum -c - || return 1
  tar xJf "$work/gmp.tar.xz" -C "$work" || return 1
  (cd "$work/gmp-6.3.0" && CC=gcc CFLAGS='-O2 -std=gnu17' \
    ./configure --prefix="$work/gmp-install" --enable-cxx --disable-shared && make -j4 && make install) || return 1
  mkdir "$work/source" && git -C "$TOOLS/src/cryptominisat" archive HEAD | tar xf - -C "$work/source" || return 1
  PKG_CONFIG_PATH="$work/gmp-install/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
    cmake -S "$work/source" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_SHARED_LIBS=OFF -DSTATIC_BINARY=OFF -DNOCADICAL=ON -DENABLE_TESTING=OFF || return 1
  PKG_CONFIG_PATH="$work/gmp-install/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
    cmake --build "$work/build" -j4 || return 1
  publish_optional "$work/build/cryptominisat5" cryptominisat5
}
for optional in roundingsat prelearn cryptominisat; do
  work="$(mktemp -d /tmp/sat-tool-build.XXXXXX)"
  if ! "build_$optional" "$work"; then
    echo "warning: optional $optional build failed; existing binary unchanged" >&2
  fi
  rm -rf "$work"
done

{
  echo "# Generated by scripts/fetch-tools.sh on $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  for t in kissat cadical drat-trim SBVA satsuma dejavu; do
    echo "$t $(git -C "$TOOLS/src/$t" rev-parse HEAD) $(git -C "$TOOLS/src/$t" describe --tags --always)"
  done
  echo "roundingsat pin:$ROUNDINGSAT_REF"
  echo "PReLearn pin:$PRELEARN_REF"
  echo "cryptominisat pin:$CRYPTOMINISAT_REF"
  echo "ipasir pin:$IPASIR_REF"
  echo "eigen 3.4.0 sha256:$EIGEN_SHA256"
  echo "boost 1.87.0 sha256:$BOOST_SHA256"
  echo "gmp 6.3.0 sha256:$GMP_SHA256"
  echo "cc $(cc --version | head -1)"
} > "$TOOLS/VERSIONS"
cat "$TOOLS/VERSIONS"
