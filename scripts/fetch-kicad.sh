#!/usr/bin/env bash
# Fetch the pinned upstream KiCad source and apply ticad patches.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TAG="$(cat "$ROOT/third_party/KICAD_VERSION")"
SRC="$ROOT/third_party/kicad"
if [ ! -d "$SRC/.git" ]; then
  git clone --depth 1 --branch "$TAG" https://gitlab.com/kicad/code/kicad.git "$SRC"
fi
cd "$SRC"
git checkout -q -- . && git clean -qfd -e ticad_bridge
for p in "$ROOT"/third_party/kicad-patches/*.patch; do
  [ -e "$p" ] || continue
  echo "applying $(basename "$p")"
  git apply --whitespace=nowarn "$p"
done
ln -sfn "$ROOT/cpp/ticad_bridge" "$SRC/ticad_bridge"
