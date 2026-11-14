#!/usr/bin/env python3
"""Fail if OS-specific code appears outside the platform layer (REQ_UI_258).

Usage: platform_lint.py [ROOT ...]   (default: the workspace root of this script)
Allowed: crates/ticad-platform (winit and wgpu are external crates, not scanned).
"""
import re
import sys
from pathlib import Path

PATTERNS = [re.compile(p) for p in (
    r"cfg(!)?\s*\([^\n]*\btarget_os\b",
    r"cfg(!)?\s*\([^\n]*\bunix\b",
    r"\bstd::os::",
    r"\blibc::",
    r"\bnix::",
)]
ALLOWED = {"ticad-platform"}
SKIP_DIRS = {"target", ".git", "third_party", "corpus", "node_modules"}


def scan(root: Path):
    bad = []
    for f in sorted(root.rglob("*.rs")):
        rel = f.relative_to(root)
        parts = set(rel.parts)
        if parts & SKIP_DIRS or parts & ALLOWED:
            continue
        for n, line in enumerate(f.read_text(errors="replace").splitlines(), 1):
            code = line.split("//", 1)[0]
            if any(p.search(code) for p in PATTERNS):
                bad.append(f"{rel}:{n}: {line.strip()}")
    return bad


def main(argv):
    roots = [Path(a) for a in argv] or [Path(__file__).resolve().parent.parent]
    bad = [b for r in roots for b in scan(r)]
    for b in bad:
        print(b)
    if bad:
        print(f"platform_lint: {len(bad)} OS-specific use(s) outside ticad-platform", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
