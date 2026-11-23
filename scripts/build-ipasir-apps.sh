#!/usr/bin/env bash
# Build upstream applications against each backend, with trace wrappers.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release -p sat-ipasir
mkdir -p tools/bin/ipasir-apps
cc -O2 -c scripts/ipasir-trace.c -o tools/bin/ipasir-apps/trace.o
cc -O2 -fPIC -shared -DTRACE_SHARED scripts/ipasir-trace.c -ldl -o tools/bin/ipasir-apps/libipasir-trace.so
wrap=()
for symbol in signature init release add assume solve val failed set_terminate set_learn; do
  wrap+=("-Wl,--wrap=ipasir_$symbol")
done
for app in genipabones genipaessentials genipalsp; do
  for backend in ours cadical; do
    case "$backend" in
      ours) lib=target/release/libsat_ipasir.a ;;
      cadical) lib=tools/src/cadical/build/libcadical.a ;;
    esac
    if ! c++ -O3 -DNDEBUG "tools/src/ipasir/app/$app/$app.cpp" tools/bin/ipasir-apps/trace.o "${wrap[@]}" "$lib" -lpthread -ldl -lm -o "tools/bin/ipasir-apps/$app-$backend"; then
      echo "warning: failed to build $app with $backend" >&2
    fi
  done
done
