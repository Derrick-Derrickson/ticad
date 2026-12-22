#!/usr/bin/env python3
"""Fail if OS-specific code appears outside the platform layer (REQ_UI_258).

OS-specific code is: cfg on the operating system, OS APIs, and, outside test code, hard-coded
directories and path separators.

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
    r"\bconsts::(OS|FAMILY)\b",
)]
# Hard-coded directories and separators. Not applied to test code (tests/, benches/ and
# #[cfg(test)] items), where made-up paths are data.
PATH_PATTERNS = [re.compile(p) for p in (
    # A string literal that starts with a system directory or a Windows drive.
    r'"/(usr|etc|tmp|var|home|opt|proc|sys|dev|run|bin|sbin|mnt|Library|System|Applications|Users|Volumes)(/|")',
    r'"[A-Za-z]:(\\\\|/)',
    r'\br#*"[A-Za-z]:[\\\\/]',
    # Per-user directories and the variables that name them.
    r'"\.(config|cache|local/share)(/|")',
    r'"(XDG_[A-Z_]+|APPDATA|LOCALAPPDATA|USERPROFILE)"',
    r'\bvar(_os)?\(\s*"HOME"',
    # A path turned into text and then split or joined at "/" only (not also at "\").
    r"""^(?!.*'\\\\').*(\.display\(\)|to_string_lossy\(\)|\.to_str\(\)).*('/'|"/"|\}/)""",
    r"""^(?!.*'\\\\').*\}/.*\.display\(\)""",
)]
TEST_DIRS = {"tests", "benches"}
STATEMENT = re.compile(r"(pub(\([^)]*\))?\s+)?(const(?!\s+fn\b)|static|use|type|let)\b")
CLOSER = re.compile(r"[}\])]+[;,]?")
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


def without_test_items(lines):
    """Blanks every #[cfg(test)] item, keeping line numbers. An item ends on its first line
    (`;`, `}` or a field's `,`), at a closing bracket with the same indentation, or, for a
    declaration without a body (`const`, `static`, ...), on the first line ending in `;`."""
    out, indent, started, statement = [], None, False, False
    for line in lines:
        text = line.strip()
        if indent is None:
            if text == "#[cfg(test)]":
                indent, started = line[: len(line) - len(line.lstrip())], False
                out.append("")
            else:
                out.append(line)
            continue
        out.append("")
        if not started:
            if text.startswith("#["):
                continue
            started = True
            statement = bool(STATEMENT.match(text))
            balanced = all(text.count(a) == text.count(b) for a, b in ("()", "[]", "{}"))
            if balanced and text.endswith((";", "}", ",")):
                indent = None
        elif (statement and text.endswith(";")) or (
            line.startswith(indent) and CLOSER.fullmatch(line[len(indent):].rstrip())
        ):
            indent = None
    return out


def code_of(line: str) -> str:
    """The line without a `//` comment; `//` inside a string (a URL) is not one."""
    return re.match(r"""(?:"(?:\\.|[^"\\])*"|'"'|[^"/]|/(?!/))*""", line).group(0)


def scan(root: Path):
    bad = []
    files = sorted(list(root.rglob("*.rs")) + list(root.rglob("Cargo.toml")))
    for f in files:
        rel = f.relative_to(root)
        if skipped(rel):
            continue
        lines = f.read_text(errors="replace").splitlines()
        if f.suffix == ".toml":
            checks = [(TOML_PATTERNS, [line.split("#", 1)[0] for line in lines])]
        else:
            checks = [(PATTERNS, [line.split("//", 1)[0] for line in lines])]
            if not set(rel.parts) & TEST_DIRS:
                checks.append((PATH_PATTERNS, [code_of(line) for line in without_test_items(lines)]))
        found = {n for pats, code in checks for n, text in enumerate(code, 1) if any(p.search(text) for p in pats)}
        bad.extend(f"{rel}:{n}: {lines[n - 1].strip()}" for n in sorted(found))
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
