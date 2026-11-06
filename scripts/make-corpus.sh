#!/usr/bin/env bash
# Populate corpus/boards from KiCad's demo projects (installed or from the fetched source tree).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:-}"
for c in "$SRC" /usr/share/kicad/demos "$ROOT/third_party/kicad/demos"; do
  [ -n "$c" ] && [ -d "$c" ] && SRC="$c" && break
done
OUT="$ROOT/corpus/boards"
mkdir -p "$OUT"
find "$SRC" -name '*.kicad_pcb' -print0 | while IFS= read -r -d '' f; do
  base="${f%.kicad_pcb}"
  d="$OUT/$(basename "$(dirname "$f")" | tr ' ' '_')"
  mkdir -p "$d"
  cp "$f" "$d/"
  for ext in kicad_pro kicad_dru; do [ -f "$base.$ext" ] && cp "$base.$ext" "$d/"; done
done
echo "corpus: $(find "$OUT" -name '*.kicad_pcb' | wc -l) boards from $SRC"
