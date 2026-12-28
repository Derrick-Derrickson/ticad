#!/bin/sh
# REQ_UI_297 identity check on real GPUs (T3.135): `ticad bench identity` (DRC, zone fill,
# connectivity, an autoroute and the fabrication outputs, GPU compute off against forced on, byte
# for byte) on each hardware adapter in turn, then on both discrete cards together (the RTX 4070 Ti
# and the RTX 4070 on the GPU machine), each computing at the same time. CI runs the same check on
# lavapipe (apps/ticad/tests/req_gpu_identity.rs).
# Usage: scripts/gpu_identity.sh [BOARD...]
#   BOARD defaults to every board under corpus/boards. Boards are only read.
#   TICAD names the binary (default target/release/ticad).
# Nothing is timed, so it does not wait for a quiet machine; no other process is touched.
# Exit 0 identical; 1 a difference, or a stage that did not run on the GPU; 2 usage or set-up
# error; 77 not measured (no hardware adapter).
set -eu
TICAD="${TICAD:-$(cd "$(dirname "$0")/.." && pwd)/target/release/ticad}"
[ "$#" -gt 0 ] || set -- --corpus "$(cd "$(dirname "$0")/.." && pwd)/corpus/boards"

list="$("$TICAD" bench identity --list-adapters)"
tab="$(printf '\t')"
# The keys of the hardware adapters, of one device type when $1 is given.
keys() {
    printf '%s\n' "$list" | awk -F "$tab" -v ty="$1" '$1 == "hardware" && (ty == "" || $2 == ty) { print $3 }'
}
hardware="$(keys "")"
if [ -z "$hardware" ]; then
    echo "gpu identity: NOT MEASURED (no hardware adapter)" >&2
    exit 77
fi
printf '%s\n' "$list"

# Keys are one per line and may hold spaces.
IFS='
'
set -f
# with_gpus KEYS ARG...: the identity check on the adapters KEYS, in their order.
with_gpus() {
    gpus="$1"
    shift
    for key in $gpus; do
        set -- "$@" --gpu "$key"
    done
    "$TICAD" bench identity "$@"
}
rc=0
echo "== gpu identity: each hardware adapter in turn"
with_gpus "$hardware" "$@" || rc=$?

pair="$(keys DiscreteGpu)"
[ "$(printf '%s\n' "$pair" | grep -c .)" -ge 2 ] || pair="$hardware"
if [ "$(printf '%s\n' "$pair" | grep -c .)" -ge 2 ]; then
    echo "== gpu identity: together"
    with_gpus "$pair" --together "$@" || rc=$?
else
    echo "gpu identity: one hardware adapter; no run with two together"
fi
exit "$rc"
