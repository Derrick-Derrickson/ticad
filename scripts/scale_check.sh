#!/bin/sh
# REQ_UI_293 scaling check (T1.130, enforced by T1.149): `ticad bench scale` on a reference board
# with 1 to P worker threads, P being this machine's physical core count (at least 4), each worker
# pinned to its own physical core, after waiting for a quiet machine (T1.151). It passes when every
# operation's fitted serial fraction is at most 0.10 and every result equals the one-thread result.
# Used by tests/req_checks.toml and by the scaling job in .github/workflows/scale.yml.
# Usage: scripts/scale_check.sh [BOARD] [OUT_DIR]
#   BOARD defaults to target/refboard.kicad_pcb (generated when missing; never committed).
#   OUT_DIR receives the report and quiet.json (default target/scale-report).
#   SCALE_WAIT_S is the quiet-machine wait in seconds (default 39600 = 11 h). The scaling job's
#   time limit must be longer than this wait plus the build and the measurement (scale.yml).
# Quiet limits, the ones bench/scale-report.txt was measured under: foreign CPU busy below 20 per
# cent of the machine (the default 10 is crossed by one unrelated process that keeps about one core
# busy on the shared measuring machine, so no run could be valid), foreign run queue below 6
# (default 2), GPU load not gated (101: ticad's operations do not use the GPUs), settle 20 s, and
# 5 attempts. These limits apply to every runner the job runs on, the perf-8core runner included:
# it is a shared machine too (it runs CFD jobs), so the same limits are the ones its report is
# measured under. Nothing else is read, signalled or re-prioritised.
# --check is not passed: its speed-up bound (--min-speedup, 5 by default) contradicts a 10 per cent
# serial fraction at 6 cores (about 4.0 times), and --max-serial already fails any result that
# differs from the one-thread result.
# Exit 0 pass; 77 not measured (the machine did not become quiet in time; never a pass or a
# fail); anything else fail. The job reads no other process and signals none.
set -eu
cd "$(dirname "$0")/.."
TICAD="${TICAD:-target/release/ticad}"
BOARD="${1:-target/refboard.kicad_pcb}"
OUT="${2:-target/scale-report}"
WAIT_S="${SCALE_WAIT_S:-39600}"

# Physical cores: distinct (package, core) pairs in sysfs. This is the rule of ticad's
# ticad_platform::physical_cpus, which the pinning uses; if the two ever disagree, pinning fails
# with exit 1 (a failure, never a silent pass), not exit 77.
physical_cores() {
    for d in /sys/devices/system/cpu/cpu[0-9]*; do
        printf '%s:%s\n' "$(cat "$d/topology/physical_package_id" 2>/dev/null)" "$(cat "$d/topology/core_id" 2>/dev/null)"
    done | grep -v '^:$' | sort -u | wc -l
}
P="$(physical_cores)"
if [ "$P" -lt 4 ]; then
    echo "scale check: needs at least 4 physical cores, this machine has $P" >&2
    exit 1
fi

mkdir -p "$(dirname "$BOARD")" "$OUT"
if [ ! -f "$BOARD" ]; then
    "$TICAD" bench refboard "$BOARD"
fi
rc=0
"$TICAD" bench scale "$BOARD" --threads "1..$P" --pin-physical --max-serial 0.10 \
    --wait-quiet "$WAIT_S" --quiet-cpu 20 --quiet-gpu 101 --quiet-run-queue 6 \
    --settle 20 --quiet-attempts 5 --out "$OUT" > "$OUT/report.txt" || rc=$?
cat "$OUT/report.txt"
case "$rc" in
    0) exit 0 ;;
    3) echo "scale check: NOT MEASURED (the machine was not quiet within the wait)" >&2; exit 77 ;;
    *) exit "$rc" ;;
esac
