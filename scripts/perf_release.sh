#!/bin/sh
# Release performance run (T5.019, ARCH_CORE_010): the existing measurements, in release builds,
# written to one dated directory under bench/release/ and judged by scripts/perf_report.py.
# See bench/release/README.md.
# Usage: scripts/perf_release.sh [--dry-run] [--board FILE]... [--out-root DIR]
# Every measurement waits for a quiet machine (`ticad bench wait-quiet`), so a run may take hours.
# The script stops, signals and re-prioritises no process. Exit status is perf_report.py's:
# 0 pass, 1 fail, 77 void or not measured. A dry run exits 0 when it completes.
set -eu
cd "$(dirname "$0")/.."

DRY=0
OUT_ROOT=bench/release
BOARDS=""
NL='
'
while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY=1 ;;
        --board) BOARDS="$BOARDS${BOARDS:+$NL}${2:?--board needs a file}"; shift ;;
        --out-root) OUT_ROOT="${2:?--out-root needs a directory}"; shift ;;
        *) echo "usage: scripts/perf_release.sh [--dry-run] [--board FILE]... [--out-root DIR]" >&2; exit 2 ;;
    esac
    shift
done

# A missing board is found now, not after hours of waiting, and each board has its own directories.
STEMS="$NL"
IFS_WAS="$IFS"
IFS="$NL"
for board in $BOARDS; do
    [ -f "$board" ] || { echo "perf release: no such board: $board" >&2; exit 2; }
    stem=$(basename "$board" .kicad_pcb)
    case "$STEMS" in
        *"$NL$stem$NL"*) echo "perf release: two boards are named $stem" >&2; exit 2 ;;
    esac
    STEMS="$STEMS$stem$NL"
done
IFS="$IFS_WAS"

# Physical cores: distinct (package, core) pairs in sysfs, as scripts/scale_check.sh counts them.
CORES=$(for d in /sys/devices/system/cpu/cpu[0-9]*; do
    printf '%s:%s\n' "$(cat "$d/topology/physical_package_id" 2>/dev/null)" "$(cat "$d/topology/core_id" 2>/dev/null)"
done | grep -v '^:$' | sort -u | wc -l | tr -d ' ')
# A measured run pins its workers to physical cores. Stop now rather than after the quiet waits.
if [ "$DRY" = 0 ] && [ "$CORES" -eq 0 ]; then
    echo "perf release: cannot read the CPU topology in /sys/devices/system/cpu, so the physical cores are unknown" >&2
    exit 2
fi

CARGO_CMD="${PERF_CARGO:-cargo}"
TARGET="${CARGO_TARGET_DIR:-target}"
if [ -z "${TICAD:-}" ]; then
    "$CARGO_CMD" build --release -p ticad
    TICAD="$TARGET/release/ticad"
fi

RUN="$OUT_ROOT/$(date -u +%Y-%m-%dT%H%M%SZ)"
mkdir -p "$OUT_ROOT"
mkdir "$RUN"
echo "perf release: writing $RUN"

# Quiet limits. Latency and frame rate use those of scripts/gpu_bench.sh, scaling those of
# scripts/scale_check.sh. A dry run only proves that the script works: its limits let any machine
# pass, and perf_report.py reports none of its timings.
WAIT_S="${PERF_WAIT_S:-39600}"
if [ "$DRY" = 1 ]; then
    LOOSE="--wait-quiet 60 --quiet-cpu 101 --quiet-gpu 101 --quiet-run-queue 1000000 --settle 0"
    GPU_QUIET="$LOOSE"
    SCALE_QUIET="$LOOSE"
else
    # The guard reads GPU load with nvidia-smi only. PERF_GPU_UNGUARDED=1 measures a GPU it cannot
    # read, and the report says that GPU load was not guarded.
    REQUIRE_GPU=--require-gpu
    [ "${PERF_GPU_UNGUARDED:-0}" != 1 ] || REQUIRE_GPU=""
    GPU_QUIET="--wait-quiet $WAIT_S $REQUIRE_GPU --settle 20 --quiet-attempts 5 --quiet-span 3"
    SCALE_QUIET="--wait-quiet $WAIT_S --quiet-cpu 20 --quiet-gpu 101 --quiet-run-queue 6 --settle 20 --quiet-attempts 5"
fi

GPU_NAMES=""
if command -v nvidia-smi >/dev/null 2>&1; then
    if rows=$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null); then
        GPU_NAMES=$(printf '%s\n' "$rows" | awk 'NF && !seen[$0]++')
    fi
fi

{
    echo "date $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "kernel $(uname -sr)"
    echo "cpu $(sed -n 's/^model name[^:]*: //p' /proc/cpuinfo | head -n 1)"
    echo "physical_cores $CORES"
    echo "logical_cpus $(getconf _NPROCESSORS_ONLN)"
    if command -v nvidia-smi >/dev/null 2>&1; then
        if rows=$(nvidia-smi --query-gpu=index,name,driver_version --format=csv,noheader 2>/dev/null); then
            printf '%s\n' "$rows" | sed 's/^/gpu /'
        else
            echo "nvidia-smi failed: no driver reading"
        fi
    fi
    if command -v lspci >/dev/null 2>&1; then
        lspci -k 2>/dev/null | grep -A3 -E 'VGA|3D controller|Display controller' | sed 's/^/pci /' || true
    fi
} > "$RUN/machine.txt"

{
    echo "dry_run $DRY"
    echo "commit $(git rev-parse HEAD 2>/dev/null || echo unknown)"
    [ "${PERF_GPU_UNGUARDED:-0}" != 1 ] || echo "gpu_load unguarded"
} > "$RUN/run.txt"

# The boards. Generated boards are large and never go into the run directory or the repository.
TMP=""
cleanup() {
    if [ -n "$TMP" ]; then
        rm -rf "$TMP"
    fi
}
trap cleanup EXIT
if [ -z "$BOARDS" ]; then
    if [ "$DRY" = 1 ]; then
        TMP=$(mktemp -d)
        BOARDS="$TMP/board.kicad_pcb"
        "$TICAD" bench refboard "$BOARDS" --components 100 --tracks 500 --layers 4
    else
        BOARDS="$TARGET/perf-release/refboard.kicad_pcb"
        mkdir -p "$TARGET/perf-release"
        "$TICAD" bench refboard "$BOARDS"
        # The largest corpus board, when the corpus is present: real geometry for the latency probe.
        if [ -d corpus/boards ]; then
            largest=$(find -H corpus/boards -name '*.kicad_pcb' -exec wc -c {} + | grep -v ' total$' | sort -rn | head -n 1 | sed 's/^ *[0-9]* //')
            [ -z "$largest" ] || BOARDS="$BOARDS$NL$largest"
        fi
    fi
fi
REF=$(printf '%s\n' "$BOARDS" | head -n 1)

# Waits for a quiet machine and records the samples in DIR/before. Returns ticad's status.
wait_before() {
    dir="$1"
    shift
    rc=0
    "$TICAD" bench wait-quiet "$@" --out "$dir/before" > "$dir/wait.log" 2>&1 || rc=$?
    return "$rc"
}

# One load reading after the measurement. A busy reading (exit 3) is recorded all the same. ticad
# takes the first of a repeated flag, so the zero wait and settle given here win over the limits.
sample_after() {
    dir="$1"
    shift
    "$TICAD" bench wait-quiet --wait-quiet 0 --settle 0 "$@" --out "$dir/after" > "$dir/after.log" 2>&1 || true
}

# measure NAME KIND BOARD QUIET_ARGS COMMAND...: waits, runs COMMAND, samples, records its status.
# COMMAND writes DIR/report.txt and DIR/quiet/quiet.json where it can; its output goes to
# DIR/output.log.
measure() {
    name="$1" kind="$2" board="$3" quiet="$4"
    shift 4
    dir="$RUN/$name"
    mkdir -p "$dir"
    echo "perf release: $name"
    rc=0
    # shellcheck disable=SC2086 # the quiet arguments are a word list
    wait_before "$dir" $quiet || rc=$?
    if [ "$rc" = 0 ]; then
        "$@" > "$dir/output.log" 2>&1 || rc=$?
        # shellcheck disable=SC2086
        sample_after "$dir" $quiet
    fi
    printf 'kind %s\nboard %s\nexit %s\n' "$kind" "$(basename "$board")" "$rc" > "$dir/meta.txt"
}

# An adapter's name as part of a directory name (empty: the default adapter).
slug() {
    printf '%s' "${1:-default}" | tr ' /:()' '______'
}

# The GUI latency probe and the frame-rate tour of BOARD on one GPU (empty: the default).
gpu_measurements() {
    board="$1" gpu="$2"
    stem=$(basename "$board" .kicad_pcb)
    name="latency-$stem-$(slug "$gpu")"
    # shellcheck disable=SC2086
    measure "$name" latency "$board" "$GPU_QUIET" \
        "$TICAD" bench latency "$board" --gui ${gpu:+--gpu "$gpu"} $GPU_QUIET \
        --report "$RUN/$name/report.txt" --out "$RUN/$name/quiet"
    # REQ_UI_253 is about a large board: only the reference board is toured.
    if [ "$board" = "$REF" ]; then
        name="fps-$stem-$(slug "$gpu")"
        # shellcheck disable=SC2086
        measure "$name" fps "$board" "$GPU_QUIET" \
            "$TICAD" bench fps "$board" ${gpu:+--gpu "$gpu"} $GPU_QUIET \
            --report "$RUN/$name/report.txt" --out "$RUN/$name/quiet"
    fi
}

if [ "$DRY" = 1 ]; then
    GPUS=software
else
    GPUS="${TICAD_GPU:-$GPU_NAMES}"
fi

# Thread counts 1, 2, 4 and 8. Workers are pinned to physical cores, so on a smaller machine the
# counts above its cores are replaced by its core count. A dry run is not pinned.
THREADS=1,2,4,8
PIN=""
if [ "$DRY" = 0 ]; then
    PIN=--pin-physical
    THREADS=$({ for n in 1 2 4 8; do [ "$n" -gt "$CORES" ] || echo "$n"; done
        [ "$CORES" -ge 8 ] || echo "$CORES"; } | sort -nu | paste -sd, -)
fi

IFS="$NL"
for board in $BOARDS; do
    IFS="$IFS_WAS"
    if [ -z "$GPUS" ]; then
        gpu_measurements "$board" ""
    else
        IFS="$NL"
        for gpu in $GPUS; do
            IFS="$IFS_WAS"
            gpu_measurements "$board" "$gpu"
        done
        IFS="$IFS_WAS"
    fi
done
IFS="$IFS_WAS"

# REQ_UI_293 is about the largest reference board: only that board is scaled.
name="scale-$(basename "$REF" .kicad_pcb)"
# `bench scale` has no --report: its output is the report.
# shellcheck disable=SC2086
measure "$name" scale "$REF" "$SCALE_QUIET" \
    "$TICAD" bench scale "$REF" --threads "$THREADS" $PIN $SCALE_QUIET --out "$RUN/$name/quiet"
if [ -f "$RUN/$name/output.log" ]; then
    cp "$RUN/$name/output.log" "$RUN/$name/report.txt"
fi

# Each GPU compute stage on and off with a result comparison, on each GPU: the stages' own
# identity tests, recorded under the test target because they open the corpus boards they name, and
# the DRC clearance comparison on every board. TICAD_STAGE_GPU names the adapter
# to the tests and TICAD_COMPUTE_GPU to the example; empty is the best hardware one. Identity does
# not depend on timing, so these wait for a quiet machine but cannot be voided by load.
gpu_stage() {
    stage="$1" board="$2" gpu="$3"
    shift 3
    measure "gpu-$stage-$(slug "$gpu")" gpu "$board" "$SCALE_QUIET" env -u TICAD_ALLOW_NO_ADAPTER \
        "TICAD_STAGE_GPU=$gpu" "TICAD_COMPUTE_GPU=$gpu" "$CARGO_CMD" "$@"
}

gpu_stages() {
    gpu="$1"
    for spec in conn.touch:ticad-conn:req_gpu_conn zone.cull-spoke-island:ticad-zone:req_gpu_zone \
        route.raster-field:ticad-route:req_gpu_route place.score:ticad-engine:req_gpu_place \
        fab.layer_raster:ticad-fab:req_gpu_output; do
        stage=${spec%%:*}
        spec=${spec#*:}
        gpu_stage "$stage" "${spec#*:}" "$gpu" test --release -p "${spec%:*}" --test "${spec#*:}" -- --nocapture
    done
    # The generated reference board has no clearance violations: the corpus board gives the
    # comparison something to differ in.
    IFS="$NL"
    for drc_board in $BOARDS; do
        IFS="$IFS_WAS"
        gpu_stage "drc.clearance-$(basename "$drc_board" .kicad_pcb)" "$drc_board" "$gpu" \
            run --release -p ticad-drc --example gpu_drc -- "$drc_board"
    done
    IFS="$IFS_WAS"
}

if [ -z "$GPUS" ]; then
    gpu_stages ""
else
    IFS="$NL"
    for adapter in $GPUS; do
        IFS="$IFS_WAS"
        gpu_stages "$adapter"
    done
    IFS="$IFS_WAS"
fi

echo "complete yes" >> "$RUN/run.txt"
rc=0
python3 scripts/perf_report.py "$RUN" > "$RUN/report.txt" || rc=$?
cat "$RUN/report.txt"
if [ "$DRY" = 1 ] && [ "$rc" = 77 ]; then
    rc=0
fi
exit "$rc"
