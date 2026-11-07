#!/usr/bin/env bash
# Populate corpus/boards from KiCad's demo projects (installed or from the fetched source tree).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC=""
for c in "${1:-}" /usr/share/kicad/demos /usr/local/share/kicad/demos "$ROOT/third_party/kicad/demos"; do
  if [ -n "$c" ] && [ -d "$c" ]; then SRC="$c"; break; fi
done
if [ -z "$SRC" ]; then
  echo "make-corpus: no KiCad demos found (install kicad-demos, or pass the demos directory)" >&2
  exit 1
fi
OUT="$ROOT/corpus/boards"
mkdir -p "$OUT"
find "$SRC" -name '*.kicad_pcb' -print0 | while IFS= read -r -d '' f; do
  base="${f%.kicad_pcb}"
  d="$OUT/$(basename "$(dirname "$f")" | tr ' ' '_')"
  mkdir -p "$d"
  cp "$f" "$d/"
  for ext in kicad_pro kicad_dru; do
    if [ -f "$base.$ext" ]; then cp "$base.$ext" "$d/"; fi
  done
done
echo "corpus: $(find "$OUT" -name '*.kicad_pcb' | wc -l) boards from $SRC"
