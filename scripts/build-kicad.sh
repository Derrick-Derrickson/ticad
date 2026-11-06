#!/usr/bin/env bash
# Configure and build the parts of KiCad that ticad links against.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$ROOT/third_party/kicad-build"
JOBS="${JOBS:-6}"
mkdir -p "$B"
if [ ! -f "$B/build.ninja" ]; then
  cmake -G Ninja -S "$ROOT/third_party/kicad" -B "$B" \
    -DCMAKE_BUILD_TYPE=Release -DKICAD_SCRIPTING_WXPYTHON=OFF -DKICAD_BUILD_QA_TESTS=OFF \
    -DKICAD_BUILD_I18N=OFF -DKICAD_SPICE_QA=OFF -DKICAD_UPDATE_CHECK=OFF -DKICAD_USE_SENTRY=OFF \
    -DKICAD_INSTALL_DEMOS=OFF -DKICAD_IPC_API=ON
fi
ninja -C "$B" -j"$JOBS" "${@:-kicad-cli pcbnew_kiface}"
