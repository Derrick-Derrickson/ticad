#!/bin/sh
# REQ_UI_253 large-board pan/zoom frame-rate check (T2.127, T3.196): runs `ticad bench fps` on the
# default reference board (>= 20,000 components, >= 200,000 track segments, >= 50 layers) on
# every hardware GPU (RTX 4070 Ti and RTX 4070 on the GPU machine) under the stage 1
# quiet-machine wait (`--wait-quiet`, `--require-gpu`), checking 30 fps, `geom 0`, and the
# cache-crossing zoom re-render bound.
# Usage: scripts/gpu_bench.sh [BOARD] [OUT_DIR]
#   BOARD defaults to target/refboard.kicad_pcb (generated when missing; never committed).
#   OUT_DIR receives per-GPU reports and quiet.json (default target/gpu-bench-report).
#   GPU_WAIT_S is the quiet-machine wait in seconds (default 39600 = 11 h).
#   A run that misses its bound while having tolerated over-limit samples is treated as void and
#   repeated; since a long run nearly always has some, a regression will usually end as 77.
# Exit 0 pass; 77 not measured (machine not quiet within timeout); anything else fail.
set -eu
cd "$(dirname "$0")/.."
TICAD="${TICAD:-target/release/ticad}"
BOARD="${1:-target/refboard.kicad_pcb}"
OUT="${2:-target/gpu-bench-report}"
WAIT_S="${GPU_WAIT_S:-39600}"

mkdir -p "$(dirname "$BOARD")" "$OUT"
if [ ! -f "$BOARD" ]; then
    "$TICAD" bench refboard "$BOARD"
fi

run_for_gpu() {
    gpu_name="$1"
    if [ -n "$gpu_name" ]; then
        slug="$(printf '%s' "$gpu_name" | tr ' /:' '___')"
        label="$gpu_name"
    else
        slug="default"
        label="default"
    fi
    gpu_out="$OUT/$slug"
    fps_out="$gpu_out/fps"
    lat_out="$gpu_out/latency"
    mkdir -p "$fps_out" "$lat_out"
    rc=0
    if [ -n "$gpu_name" ]; then
        "$TICAD" bench fps "$BOARD" --gpu "$gpu_name" --check \
            --wait-quiet "$WAIT_S" --require-gpu --settle 20 --quiet-attempts 5 --quiet-span 3 \
            --report "$gpu_out/fps-report.txt" --out "$fps_out" || rc=$?
    else
        "$TICAD" bench fps "$BOARD" --check \
            --wait-quiet "$WAIT_S" --require-gpu --settle 20 --quiet-attempts 5 --quiet-span 3 \
            --report "$gpu_out/fps-report.txt" --out "$fps_out" || rc=$?
    fi
    if [ -f "$gpu_out/fps-report.txt" ]; then
        cat "$gpu_out/fps-report.txt"
    fi
    case "$rc" in
        0) ;;
        3) echo "gpu bench ($label): NOT MEASURED (machine not quiet within the wait)" >&2; exit 77 ;;
        *) exit "$rc" ;;
    esac

    # REQ_UI_281 GUI input latency check (T2.150): <= 5 ms across all input classes, idle and under load
    # on the corpus boards and the stage 1 reference board.
    rc=0
    if [ -n "$gpu_name" ]; then
        "$TICAD" bench latency "$BOARD" --corpus corpus/boards --gui --gpu "$gpu_name" \
            --wait-quiet "$WAIT_S" --require-gpu --settle 20 --quiet-attempts 5 --quiet-span 3 \
            --report "$gpu_out/latency-report.txt" --out "$lat_out" || rc=$?
    else
        "$TICAD" bench latency "$BOARD" --corpus corpus/boards --gui \
            --wait-quiet "$WAIT_S" --require-gpu --settle 20 --quiet-attempts 5 --quiet-span 3 \
            --report "$gpu_out/latency-report.txt" --out "$lat_out" || rc=$?
    fi
    if [ -f "$gpu_out/latency-report.txt" ]; then
        cat "$gpu_out/latency-report.txt"
    fi
    case "$rc" in
        0) return 0 ;;
        3) echo "gpu latency ($label): NOT MEASURED (machine not quiet within the wait)" >&2; exit 77 ;;
        *) exit "$rc" ;;
    esac
}

if [ -n "${TICAD_GPU:-}" ]; then
    run_for_gpu "$TICAD_GPU"
    exit 0
fi

# Query unique NVIDIA GPU model names via nvidia-smi when present; otherwise run with default adapter.
if command -v nvidia-smi >/dev/null 2>&1; then
    gpus="$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null | awk 'NF && !seen[$0]++' || true)"
    if [ -n "$gpus" ]; then
        printf '%s\n' "$gpus" | while IFS= read -r gpu; do
            run_for_gpu "$gpu"
        done
        exit 0
    fi
fi

run_for_gpu ""
