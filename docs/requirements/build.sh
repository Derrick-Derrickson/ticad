#!/usr/bin/env bash
# Lint the requirement sources against the writing guide, generate the pages, build the HTML.
set -euo pipefail
cd "$(dirname "$0")"
python3 ../../scripts/reqs_lint.py source/*.md
python3 ../../scripts/reqs_to_rst.py areas \
  UI:"Core UI and navigation":source/ui.md \
  BRD:"Board setup and placement":source/brd.md \
  RTE:"Routing and copper":source/rte.md \
  RUL:"Rules, verification and analysis":source/rul.md \
  LIB:"Libraries, 3D and data exchange":source/lib.md \
  OUT:"Outputs, documentation and release":source/out.md
../../.venv-docs/bin/sphinx-build -q -b html . _build/html
echo "built: $(pwd)/_build/html/index.html"
