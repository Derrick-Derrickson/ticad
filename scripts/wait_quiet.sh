#!/bin/sh
# Wait until this machine is quiet (CPU and GPUs idle) before a performance measurement.
# Read-only: it never signals, re-prioritises or pins any process, and never changes GPU settings.
# Usage: scripts/wait_quiet.sh [--quiet-cpu PCT] [--quiet-gpu PCT] [--quiet-settle S] [--quiet-timeout S] [--out DIR]
# Exit 0 = quiet; exit 3 = timed out, result "not measured" (neither pass nor fail).
set -e
cd "$(dirname "$0")/.."
if command -v ticad >/dev/null 2>&1; then
    exec ticad bench wait-quiet "$@"
fi
exec cargo run -q --release -p ticad -- bench wait-quiet "$@"
