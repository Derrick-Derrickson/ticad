#!/usr/bin/env bash
# Put the IPC-2581 revision B1 schema in third_party/ipc2581 and print its path. The tests
# validate revision B exports against it. The file carries no licence, so ticad does not
# redistribute it: it comes from the KiCad source tree (this checkout's, the main checkout's
# when this is a worktree, or else the pinned KiCad release on GitLab).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/third_party/ipc2581/IPC-2581B1.xsd"
SHA=8c88219f0bfeb40901b7fcb1eb99cf646b3ecce6ebb6738ee15390e54aa96718
UPSTREAM=qa/data/pcbnew/ipc2581/IPC-2581B1.xsd

good() { [ -f "$1" ] && echo "$SHA  $1" | sha256sum --check --status; }

if ! good "$OUT"; then
  mkdir -p "$(dirname "$OUT")"
  tmp="$(mktemp "$OUT.XXXXXX")"
  trap 'rm -f "$tmp"' EXIT
  main="$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir 2>/dev/null || true)"
  for src in "$ROOT/third_party/kicad" ${main:+"$(dirname "$main")/third_party/kicad"}; do
    if good "$src/$UPSTREAM"; then
      cp "$src/$UPSTREAM" "$tmp"
      break
    fi
  done
  if ! good "$tmp"; then
    tag="$(cat "$ROOT/third_party/KICAD_VERSION")"
    curl -fsSL --retry 3 -o "$tmp" "https://gitlab.com/kicad/code/kicad/-/raw/$tag/$UPSTREAM"
  fi
  if ! good "$tmp"; then
    echo "fetch-ipc2581-xsd: the schema does not have the expected checksum" >&2
    exit 1
  fi
  mv "$tmp" "$OUT"
fi
echo "$OUT"
