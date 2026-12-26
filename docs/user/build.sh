#!/usr/bin/env bash
# Build the user documentation as self-contained HTML. Any warning fails the build.
#   ./build.sh [output folder]      default: _build/html
# SPHINXBUILD overrides the sphinx-build of ../../.venv-docs.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$(realpath -m "${1:-$here/_build/html}")"
sphinx="${SPHINXBUILD:-$here/../../.venv-docs/bin/sphinx-build}"
# Sphinx's cache goes to a temporary folder, not beside the output, which may be an install tree.
doctrees="$(mktemp -d)"
trap 'rm -rf "$doctrees"' EXIT
"$sphinx" -q -E -W --keep-going -b html -d "$doctrees" "$here" "$out"
echo "built: $out/index.html"
