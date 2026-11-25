#!/bin/sh
# REQ_UI_293 scaling check (T1.130): `ticad bench scale` on a reference board, 1 to 8 threads,
# at least 5 times faster on 8 cores, after waiting for a quiet machine (T1.151).
# Used by tests/req_checks.toml and by the scaling job in .github/workflows/scale.yml.
# Usage: scripts/scale_check.sh [BOARD] [OUT_DIR]
#   BOARD defaults to target/refboard.kicad_pcb (generated when missing; never committed).
#   OUT_DIR receives the report and quiet.json (default target/scale-report).
#   SCALE_WAIT_S is the quiet-machine wait in seconds (default 39600 = 11 h). The scaling job's
#   time limit must be longer than this wait plus the build and the measurement (scale.yml).
# Exit 0 pass; 77 not measured (the machine did not become quiet in time; never a pass or a
# fail); anything else fail. The job reads no other process and signals none.
set -eu
cd "$(dirname "$0")/.."
TICAD="${TICAD:-target/release/ticad}"
BOARD="${1:-target/refboard.kicad_pcb}"
OUT="${2:-target/scale-report}"
WAIT_S="${SCALE_WAIT_S:-39600}"
mkdir -p "$(dirname "$BOARD")" "$OUT"
if [ ! -f "$BOARD" ]; then
    "$TICAD" bench refboard "$BOARD"
fi
rc=0
"$TICAD" bench scale "$BOARD" --threads 1,2,4,8 --check --min-speedup 5 --wait-quiet "$WAIT_S" --out "$OUT" \
    > "$OUT/report.txt" || rc=$?
cat "$OUT/report.txt"
case "$rc" in
    0) exit 0 ;;
    3) echo "scale check: NOT MEASURED (the machine was not quiet within the wait)" >&2; exit 77 ;;
    *) exit "$rc" ;;
esac
