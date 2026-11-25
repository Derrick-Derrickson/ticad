#!/usr/bin/env bash
# The stage 1 end-to-end scenario (T1.150): one set of steps run through the tl script, the MCP
# tools and a Python script, each at 1 and at 8 worker threads. The saved board, the rule and
# project files and every fabrication file must be byte-identical across the six runs, DRC must
# report 0 violations, and undo to the start and redo to the end must give the same bytes again.
# Headless: runs on lavapipe or without a GPU. Extra arguments go to the test harness.
set -euo pipefail
cd "$(dirname "$0")/.."
exec cargo test --release -p ticad-testkit --test stage1_scenario -- --nocapture "$@"
