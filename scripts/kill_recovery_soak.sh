#!/usr/bin/env bash
# Stage 2b gate soak run: 1,000 forced-kill (SIGKILL) recovery iterations (T2.582, REQ_UI_180, REQ_UI_181).
# Not run in CI; run at the stage gate.
set -euo pipefail

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/home/tom/dev/ticad-targets/slot0}"
exec nice -n 10 cargo test --release -j 4 -p ticad --test kill_recovery \
    soak_script_runs_1000_kills_without_loss -- --ignored --nocapture
