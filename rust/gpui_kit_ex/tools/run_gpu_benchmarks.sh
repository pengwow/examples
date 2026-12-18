#!/usr/bin/env bash
# Re-run the GPUI Kit GPU verification and write fresh raw results.
#
# Usage:
#   tools/run_gpu_benchmarks.sh [debug|release] [OUT_DIR]
#
# Defaults to the debug binary (the profile used for the committed results).
# The script builds the Rust binary if needed, builds the Swift Metal benchmark
# if its binary is missing or stale, then runs the cadence and GPU probes
# sequentially so no compile or probe process competes with the window being
# measured. Keep the window in front and avoid other CPU/GPU work while it runs.
#
# On this machine the Cargo registry cache lives outside $HOME, so the caller
# exported CARGO_HOME and CARGO_TARGET_DIR before invoking this script:
#   export CARGO_HOME="$PWD/../../.cargo-home" CARGO_TARGET_DIR="$PWD/target"
set -euo pipefail

cd "$(dirname "$0")/.."
PROFILE="${1:-debug}"
OUT_DIR="${2:-docs/gpu-results}"
case "$PROFILE" in
  debug) BUILD_ARGS=(--bin gpu_lab) ;;
  release) BUILD_ARGS=(--release --bin gpu_lab) ;;
  *) echo "profile must be debug or release, got: $PROFILE" >&2; exit 2 ;;
esac

mkdir -p "$OUT_DIR"
OUT_ABS="$(cd "$OUT_DIR" && pwd)"
cargo build "${BUILD_ARGS[@]}" --locked --offline
GPU_LAB="target/$PROFILE/gpu_lab"
if [[ ! -x "$GPU_LAB" ]]; then
  echo "missing benchmark binary: $GPU_LAB" >&2
  exit 1
fi

if [[ ! -x target/metal_compute_bench || tools/metal_compute_bench.swift -nt target/metal_compute_bench ]]; then
  mkdir -p target/swift-module-cache target/clang-module-cache
  CLANG_MODULE_CACHE_PATH="$PWD/target/clang-module-cache" \
    swiftc -O -swift-version 5 -module-cache-path "$PWD/target/swift-module-cache" \
    tools/metal_compute_bench.swift -o target/metal_compute_bench
fi

# Keep the GPU lab in front and do not compile or run other work concurrently.
for round in 1 2; do
  for shapes in 300 3000 8000; do
    echo "== cadence round=$round shapes=$shapes profile=$PROFILE =="
    result="$OUT_DIR/render-${shapes}-round${round}.json"
    rm -f "$result"
    "$GPU_LAB" --shapes "$shapes" --seconds 4 --warmup 2.5 --out "$result"
    [[ -s "$result" ]] || { echo "gpu_lab produced no result: $result" >&2; exit 1; }
  done
done

for entry in "bg-only:0" "light-300:300" "heavy-3000:3000"; do
  label="${entry%%:*}"
  shapes="${entry##*:}"
  echo "== GPU probe label=$label shapes=$shapes =="
  result="$OUT_DIR/render-${label}-during-probe.json"
  rm -f "$result"
  python3 tools/gpu_probe.py --label "$label" --out-dir "$OUT_DIR" \
    --interval 0.25 --global-util -- "$GPU_LAB" --shapes "$shapes" \
    --seconds 4 --warmup 2.5 --out "$result"
  [[ -s "$result" ]] || { echo "gpu_lab produced no probe result: $result" >&2; exit 1; }
done

echo "== Metal compute vs CPU =="
target/metal_compute_bench --count 4194304 --iterations 32 --trials 5 \
  --out "$OUT_ABS/compute-bench.json" | tee "$OUT_DIR/compute-bench.stdout.txt"
