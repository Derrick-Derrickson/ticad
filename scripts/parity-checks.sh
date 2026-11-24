#!/usr/bin/env bash
# The existing parity checks, runnable from CI and from scripts/stage_gate.py (tests/req_checks.toml).
# Usage: parity-checks.sh replay|drc|pos     Run from the repository root, after a release build.
# Exit status: 0 pass, anything else fail.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TICAD="${TICAD:-target/release/ticad}"
case "${1:-}" in
  replay) # route mode accepts the original routing of the corpus boards (no false rejections)
    out="$(mktemp)"; trap 'rm -f "$out"' EXIT
    "$TICAD" bench --oracle --nets 8 | tee "$out"
    grep -q " drc 0 " "$out" ;;
  drc) # item-level DRC parity with kicad-cli
    scripts/make-goldens.sh
    python3 scripts/compare-drc.py ;;
  pos) # pick-and-place parity with kicad-cli
    for b in pic_programmer/pic_programmer ecc83/ecc83-pp interf_u/interf_u; do
      n=$(basename "$b")
      kicad-cli pcb export pos --format csv --units mm --side both -o "/tmp/$n-k.csv" "corpus/boards/$b.kicad_pcb"
      "$TICAD" fab "corpus/boards/$b.kicad_pcb" "/tmp/fab-$n" >/dev/null
      cmp "/tmp/$n-k.csv" "/tmp/fab-$n/$n-pos.csv"
    done ;;
  *) echo "usage: $0 replay|drc|pos" >&2; exit 2 ;;
esac
