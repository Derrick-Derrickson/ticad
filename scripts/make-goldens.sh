#!/usr/bin/env bash
# Generate KiCad oracle outputs (DRC JSON) for every corpus board.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CLI="${KICAD_CLI:-kicad-cli}"
OUT="$ROOT/corpus/golden"
mkdir -p "$OUT"
find "$ROOT/corpus/boards" -name '*.kicad_pcb' | sort | while read -r f; do
  name="$(basename "${f%.kicad_pcb}")"
  [ -f "$OUT/$name.drc.json" ] && continue
  echo "drc: $name"
  timeout 900 "$CLI" pcb drc --format json --units mm -o "$OUT/$name.drc.json" "$f" >/dev/null 2>&1 || echo "  failed: $name"
done
