#!/usr/bin/env bash
# Regenerate the area pages from the survey notes, then build the HTML.
set -euo pipefail
cd "$(dirname "$0")"
python3 ../../scripts/reqs_to_rst.py areas --merges merges.py \
  UI:"Core UI and navigation":survey/01-core-ui.md \
  BRD:"Board setup and placement":survey/02-board-placement.md \
  RTE:"Routing and copper":survey/03-routing-copper.md \
  RUL:"Rules, verification and analysis":survey/04-rules-verification.md \
  LIB:"Libraries, 3D and data exchange":survey/05-libraries-data.md \
  OUT:"Outputs, documentation and release":survey/06-outputs-docs.md
../../.venv-docs/bin/sphinx-build -q -b html . _build/html
echo "built: $(pwd)/_build/html/index.html"
