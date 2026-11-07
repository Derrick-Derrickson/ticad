#!/usr/bin/env bash
# Drive the windowed UI's editing features on a virtual display: inspect a pad (its net gets
# highlighted), drag RV3 with the move tool (M), create a checkpoint, undo the move.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$ROOT/corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb"
D=:78
LOG=$(mktemp)
pgrep -f "Xvfb $D" >/dev/null || (Xvfb $D -screen 0 1600x1000x24 >/dev/null 2>&1 &)
sleep 2
export DISPLAY=$D
for attempt in 1 2 3; do
  TICAD_UI_TRACE=1 timeout 60 "$ROOT/target/release/ticad" gui "$B" >"$LOG" 2>&1 &
  for _ in $(seq 20); do xdotool search --name '^ticad$' >/dev/null 2>&1 && break 2; sleep 1; done
  echo "window did not appear (attempt $attempt): $(tail -1 "$LOG")"
done
xdotool search --name '^ticad$' >/dev/null 2>&1 || { echo "UI EDIT SMOKE: FAIL (no window)"; exit 1; }
sleep 4
W=$(xdotool search --name '^ticad$' | head -1)
xdotool windowfocus --sync "$W" || true
xdotool mousemove 868 601 click 1; sleep 1                 # inspect RV3.2
xdotool windowfocus "$W"; xdotool key m; sleep 0.5         # move tool
xdotool mousemove 868 601 mousedown 1; sleep 0.3
for dx in 10 20 30 40 50 60; do xdotool mousemove $((868 + dx)) $((601 - dx / 2)); sleep 0.1; done
import -window root /tmp/ticad-ui-edit-drag.png
xdotool mouseup 1; sleep 1
xdotool mousemove 133 518 click 1; sleep 1                 # Create checkpoint "ck1"
import -window root /tmp/ticad-ui-edit.png
xdotool mousemove 31 334 click 1; sleep 1                  # Undo the move
grep -E "SAY" "$LOG" | cut -c1-160
ok=1
grep -q "SAY pad RV3.2" "$LOG" || { echo "missing inspect"; ok=0; }
grep -q "SAY placed RV3 " "$LOG" || { echo "missing move"; ok=0; }
grep -qi "SAY checkpoint" "$LOG" || { echo "missing checkpoint"; ok=0; }
grep -qi "SAY undo" "$LOG" || { echo "missing undo"; ok=0; }
[ $ok = 1 ] && echo "UI EDIT SMOKE: PASS (screenshots /tmp/ticad-ui-edit-drag.png /tmp/ticad-ui-edit.png)" || { echo "UI EDIT SMOKE: FAIL"; exit 1; }
