#!/usr/bin/env bash
# The GUI watching other sessions live, on a virtual display (Xvfb):
#   1. `ticad gui BOARD --serve PORT`: `ticad send` edits the board shown;
#   2. `ticad gui --attach PORT`: follows a separate `ticad serve PORT`;
#   3. `ticad gui BOARD`: reloads the file when it changes on disk.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$ROOT/target/release/ticad"
W=$(mktemp -d)
cp "$ROOT"/corpus/boards/pic_programmer/pic_programmer.kicad_p* "$W"/
B="$W/pic_programmer.kicad_pcb"
D=:78
pgrep -f "Xvfb $D" >/dev/null || (Xvfb $D -screen 0 1600x1000x24 >/dev/null 2>&1 &)
sleep 2
export DISPLAY=$D TICAD_UI_TRACE=1
PIDS=()
cleanup() { for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done; rm -rf "$W"; }
trap cleanup EXIT
wait_for() { # LOG PATTERN SECONDS
  for _ in $(seq "$3"); do grep -q "$2" "$1" && return 0; sleep 1; done
  echo "timed out waiting for '$2' in $1:"; tail -5 "$1"; return 1
}
fail=0

# 1. GUI hosts the engine.
L1="$W/serve.log"
"$T" gui "$B" --serve 7791 >"$L1" 2>&1 & PIDS+=($!)
for _ in $(seq 30); do "$T" send 7791 <<<'?i' >/dev/null 2>&1 && break; sleep 1; done
R=$(printf 'mv U1 150,80\n' | "$T" send 7791)
echo "send -> $R"
if grep -q "placed U1 @150,80" <<<"$R" && wait_for "$L1" "LIVE \[:7791\] mv U1 150,80" 10; then echo "1. gui --serve: PASS"; else echo "1. gui --serve: FAIL"; fail=1; fi
sleep 2; import -window root "$W/../ticad-ui-live-serve.png" 2>/dev/null || true
kill "${PIDS[-1]}" 2>/dev/null || true

# 2. GUI follows a separate serve.
L2="$W/attach.log"
"$T" serve 7792 "$B" >"$W/serve2.log" 2>&1 & PIDS+=($!)
for _ in $(seq 30); do "$T" send 7792 <<<'?i' >/dev/null 2>&1 && break; sleep 1; done
"$T" gui --attach 7792 >"$L2" 2>&1 & PIDS+=($!)
wait_for "$L2" "attached :7792\] board updated" 30 || true
printf 'mv U1 140,70\n' | "$T" send 7792 >/dev/null
ok=0
for _ in $(seq 30); do [ "$(grep -c 'attached :7792\] board updated' "$L2")" -ge 2 ] && { ok=1; break; }; sleep 1; done
if [ $ok = 1 ]; then echo "2. gui --attach: PASS"; else echo "2. gui --attach: FAIL"; fail=1; fi
kill "${PIDS[-1]}" "${PIDS[-2]}" 2>/dev/null || true

# 3. GUI reloads the file when it changes.
L3="$W/watch.log"
"$T" gui "$B" >"$L3" 2>&1 & PIDS+=($!)
sleep 6
printf 'mv U1 130,60\n' | "$T" exec "$B" - "$B" >/dev/null
if wait_for "$L3" "LIVE reloaded" 15; then echo "3. gui file watch: PASS"; else echo "3. gui file watch: FAIL"; fail=1; fi
exit $fail
