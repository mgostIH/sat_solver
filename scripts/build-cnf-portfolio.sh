#!/usr/bin/env bash
# Assemble the optional Linux router in a new directory. Never modifies the host binary or a dependency checkout.
set -euo pipefail
umask 077
export GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1
if [[ $# != 4 ]]; then
    echo "usage: $0 DENSE_0.0.4_SOURCE.zip PGPBS_GIT_CHECKOUT HOST_SOLVER NEW_OUTPUT_DIR" >&2
    exit 2
fi
archive=$(realpath -- "$1")
pgpbs=$(realpath -- "$2")
host=$(realpath -- "$3")
root=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
rev=15e66b90873061e80cbb1c908a38b511c49f71e8
[[ -x "$host" ]] || { echo 'host solver must be executable' >&2; exit 2; }
command -v uv >/dev/null
git -C "$pgpbs" cat-file -e "$rev^{commit}"
mkdir -- "$4"
out=$(cd -- "$4" && pwd -P)
mkdir -p -- "$out/lib" "$out/pgpbs/src"
# Hash the actual bytes to be extracted; the path supplied by the caller is not a provenance assertion.
cp -- "$archive" "$out/source.zip"
(cd -- "$out" && printf '%s  source.zip\n' ff10830ab00b0be338747d199eeaf0e704cc462404c91ea0e04cb33b1335422f | sha256sum -c -)
unzip -q "$out/source.zip" -d "$out"
dense="$out/dense-solver-v0.0.4"
# Materialize blobs, not the checkout or `git archive` (local export attributes
# and replacement refs must not change the selected program).
git -C "$pgpbs" ls-tree -r --name-only "$rev" -- src LICENSE.txt > "$out/pgpbs-tree"
while IFS= read -r path; do
    case "$path" in LICENSE.txt|src/*.py)
        mkdir -p -- "$(dirname -- "$out/pgpbs/$path")"
        git -C "$pgpbs" cat-file blob "$rev:$path" > "$out/pgpbs/$path"
    esac
done < "$out/pgpbs-tree"
make -C "$dense" build/libdense-solver.a
"${CC:-cc}" -O3 -std=c11 -Wall -Wextra -I"$dense/include" "$root/scripts/cnf-hour-dense-route.c" \
    "$dense/build/libdense-solver.a" -lm -o "$out/router"
install -m 0700 -- "$host" "$out/sat-solver"
cp -- "$root/scripts/"{cnf-hint.py,cnf-xor.py,cnf_capacity.py,cnf_cutting.py,cnf_domains.py,cnf_evidence.py,cnf_hint.py,cnf_modular.py,cnf_linear.py,cnf_chain.py} "$out/lib/"
cp -- "$root/docs/experiments/2026-11-24-algebra-probe.py" "$out/lib/algebra-probe.py"
cat > "$out/sat-portfolio" <<'LAUNCH'
#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 2 || $1 == - ]]; then echo 'usage: sat-portfolio REGULAR_INPUT.cnf FRESH_PROOF.drat' >&2; exit 2; fi
root=$(dirname -- "$(realpath -- "$0")")
uv=$(type -P uv) || { echo 'uv executable required for portfolio experts' >&2; exit 2; }
uv=$(realpath -- "$uv")
# Do not normalize '..' across symlinks, or resolve a dangling proof symlink.
input=$1; proof=$2
[[ $input == /* ]] || input="$PWD/$input"
[[ $proof == /* ]] || proof="$PWD/$proof"
exec "$root/router" --portfolio "$uv" "$root/lib/cnf-hint.py" "$root/lib/cnf-xor.py" \
    "$root/lib/algebra-probe.py" "$root/pgpbs/src" "$root/sat-solver" "$input" "$proof"
LAUNCH
chmod +x "$out/sat-portfolio"
printf 'Ready: %s/sat-portfolio INPUT.cnf FRESH_PROOF.drat\n' "$out"
