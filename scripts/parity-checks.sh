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
    # Every task row must route all its connections (N/N), with no DRC error and no rejected edit.
    python3 -I - "$out" <<'PY'
import re, sys
# One row per task; the summary lines have no "rej" field and are not checked on their own.
rows = [l for l in open(sys.argv[1]) if re.search(r"\brej\s+\d+\s", l)]
bad = []
for l in rows:
    m = re.search(r"routed\s+(\d+)/(\d+)\s+drc\s+(\d+)\s", l)
    r = re.search(r"\brej\s+(\d+)\s", l)
    if not m or not r or m.group(1) != m.group(2) or m.group(3) != "0" or r.group(1) != "0":
        bad.append(l.rstrip())
if not rows or bad:
    sys.exit("replay: rows must show routed N/N, drc 0 and rej 0; got: " + ("; ".join(bad) or "no rows"))
PY
    ;;
  drc) # item-level DRC parity with kicad-cli
    scripts/make-goldens.sh
    python3 scripts/compare-drc.py ;;
  pos) # pick-and-place parity with kicad-cli
    work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
    for b in pic_programmer/pic_programmer ecc83/ecc83-pp interf_u/interf_u; do
      n=$(basename "$b")
      kicad-cli pcb export pos --format csv --units mm --side both -o "$work/$n-k.csv" "corpus/boards/$b.kicad_pcb"
      "$TICAD" fab "corpus/boards/$b.kicad_pcb" "$work/fab-$n" >/dev/null
      cmp "$work/$n-k.csv" "$work/fab-$n/$n-pos.csv"
    done ;;
  *) echo "usage: $0 replay|drc|pos" >&2; exit 2 ;;
esac
