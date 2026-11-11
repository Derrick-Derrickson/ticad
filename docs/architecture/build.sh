#!/usr/bin/env bash
# Check requirement coverage, generate the coverage page, build the HTML.
#
# The requirement needs come from docs/requirements: they are exported as needs.json and loaded
# here as external needs, so links from architecture items resolve to the requirements pages
# (build those with docs/requirements/build.sh to follow the links locally).
set -euo pipefail
cd "$(dirname "$0")"
python3 ../../scripts/arch_coverage.py --rst views/coverage.rst
python3 ../../scripts/arch_explorer.py extra/explorer.html
../../.venv-docs/bin/sphinx-build -q -b needs -d _build/requirements/.doctrees ../requirements _build/requirements \
  2> >(grep -v 'needs.deprecated' >&2)
../../.venv-docs/bin/sphinx-build -q -b html . _build/html
echo "built: $(pwd)/_build/html/index.html"
