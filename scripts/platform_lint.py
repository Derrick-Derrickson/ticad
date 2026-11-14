#!/usr/bin/env python3
"""Fail if OS-specific code appears outside the platform layer (REQ_UI_258).

Usage: platform_lint.py [ROOT ...]   (default: the workspace root of this script)
Allowed: <root>/crates/ticad-platform (winit and wgpu are external crates, not scanned).
"""
import re
import sys
from pathlib import Path

OS_CFG = r"(\bwindows\b|\bunix\b|\btarget_(os|family|vendor|env)\b)"
PATTERNS = [re.compile(p) for p in (
    r"\bcfg(_attr)?(!)?\s*\([^\n]*" + OS_CFG,
    r"\bos::(unix|linux|windows|fd|macos)\b",
    r"\blibc::",
    r"\bextern\s+crate\s+libc\b",
    r"\buse\s+libc\b",
    r"\bnix::",
)]
# Cargo.toml: target-specific tables or OS-specific crates outside the platform crate.
TOML_PATTERNS = [re.compile(p) for p in (
    r"^\s*\[\s*(\w[\w-]*\.)?target\b",
    r"^\s*(libc|nix|winapi|windows|windows-sys|core-foundation)\s*=",
)]
ALLOWED = ("crates", "ticad-platform")  # anchored: <root>/crates/ticad-platform
SKIP_TOP = {"target", ".git", "third_party", "corpus", "node_modules", ".claude"}
SKIP_ANY = {".git", "node_modules"}


def skipped(rel: Path) -> bool:
    parts = rel.parts
    if parts[0] in SKIP_TOP or set(parts) & SKIP_ANY:
        return True
    return parts[:2] == ALLOWED


def scan(root: Path):
    bad = []
    files = sorted(list(root.rglob("*.rs")) + list(root.rglob("Cargo.toml")))
    for f in files:
        rel = f.relative_to(root)
        if skipped(rel):
            continue
        pats = TOML_PATTERNS if f.suffix == ".toml" else PATTERNS
        comment = "#" if f.suffix == ".toml" else "//"
        for n, line in enumerate(f.read_text(errors="replace").splitlines(), 1):
            code = line.split(comment, 1)[0]
            if any(p.search(code) for p in pats):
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
