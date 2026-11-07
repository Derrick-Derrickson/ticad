#!/usr/bin/env bash
# Drive the real windowed UI on a virtual display (Xvfb + xdotool): inspect a pad, route
# RV3.2 -> C10.1 with the route tool, commit, zoom; asserts on the UI trace log.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$ROOT/corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb"
D=:77
LOG=$(mktemp)
pgrep -f "Xvfb $D" >/dev/null || (Xvfb $D -screen 0 1600x1000x24 >/dev/null 2>&1 &)
sleep 2
export DISPLAY=$D
for attempt in 1 2 3; do
  TICAD_UI_TRACE=1 timeout 60 "$ROOT/target/release/ticad" gui "$B" >"$LOG" 2>&1 &
  for _ in $(seq 20); do xdotool search --name '^ticad$' >/dev/null 2>&1 && break 2; sleep 1; done
  echo "window did not appear (attempt $attempt): $(tail -1 "$LOG")"
done
xdotool search --name '^ticad$' >/dev/null 2>&1 || { echo "UI SMOKE: FAIL (no window)"; exit 1; }
sleep 4
W=$(xdotool search --name '^ticad$' | head -1)
xdotool windowfocus --sync "$W" || true
xdotool mousemove 868 601 click 1; sleep 1
xdotool windowfocus "$W"; xdotool key r; sleep 0.5
xdotool mousemove 868 601 click 1; sleep 1
xdotool mousemove 868 583 click 1; sleep 1
xdotool windowfocus "$W"; xdotool key Return; sleep 1
xdotool mousemove 868 592; for i in 1 2 3 4 5 6 7 8; do xdotool click 4; sleep 0.15; done; sleep 1
import -window root /tmp/ticad-ui-smoke.png
grep -E "CLICK|SAY" "$LOG"
grep -q "committed 1 step(s) on \[Net-(C10-Pad1)\]; net unrouted: 0" "$LOG" && echo "UI SMOKE: PASS (screenshot /tmp/ticad-ui-smoke.png)"
