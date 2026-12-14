#!/usr/bin/env python3
"""Lint crates/ticad-ui and crates/ticad-edit against UI design guide rules.

Checked rules:
  UIG-027  No colour literals outside token and theme files.
  UIG-104  No label named "Advanced".
  UIG-120  Menu and button labels follow ellipsis rules ('…', not '...'; no '…' on menu buttons;
           whether a CommandSpec menu label needs '…' from its params is not checked).
  UIG-121  Interactive labels are at most 4 words and 30 characters in English.
  UIG-127  No user-visible string literals outside tr!.

False positives can be waived only with a comment naming the rule (e.g. `// UIG-027`).
Usage: uig_lint.py [--root DIR ...] [--selftest]
"""
import argparse
import bisect
import re
import sys
import tempfile
from pathlib import Path

CRATES = ("crates/ticad-ui", "crates/ticad-edit")
TOKEN_THEME_FILES = {"tokens.rs", "theme.rs", "themes.rs"}

# UIG-027: colour literals in code
COLOUR_PATTERNS = (
    re.compile(r"\b(?:Color32|Rgba)::(?:from_\w+\s*\(|[A-Z][A-Z0-9_]*\b)"),
    re.compile(r'"#[0-9a-fA-F]{6}(?:[0-9a-fA-F]{2})?"'),
)

# UIG-127 / UIG-104 / UIG-120 / UIG-121: UI widget calls taking user-visible text.
# Each entry is (compiled_regex, is_interactive, is_menu_button).
TEXT_CALL_SPECS = [
    # 1st arg is text
    (re.compile(r'\bui\.(?:label|heading|small|strong|monospace|code)\s*\(\s*"([^"]*)"'), False, False),
    (re.compile(r'\bui\.(?:button|small_button|collapsing|hyperlink_to)\s*\(\s*"([^"]*)"'), True, False),
    (re.compile(r'\bui\.hyperlink\s*\(\s*"([^"]+)"'), True, False),
    (re.compile(r'\bui\.menu_button\s*\(\s*"([^"]*)"'), True, True),
    (re.compile(r'\b(?:egui::)?(?:Label|RichText|Window)::new\s*\(\s*"([^"]*)"'), False, False),
    (re.compile(r'\b(?:egui::)?(?:Button|CollapsingHeader)::new\s*\(\s*"([^"]*)"'), True, False),
    (re.compile(r'\b(?:egui::)?MenuButton::new\s*\(\s*"([^"]*)"'), True, True),
    (re.compile(r'\b(?:egui::)?ComboBox::from_label\s*\(\s*"([^"]+)"'), True, False),
    (re.compile(r'\.(?:on_hover_text|on_disabled_hover_text|with_title)\s*\(\s*"([^"]*)"'), False, False),
    (re.compile(r'\.(?:hint_text|selected_text)\s*\(\s*"([^"]+)"'), False, False),
    (re.compile(r'\bTableColumn\s*\{[^}]*\btitle\s*:\s*(?:String::from\s*\(\s*)?"([^"]+)"'), False, False),
    (re.compile(r'\bFormSection::new\s*\(\s*"([^"]+)"'), False, False),
    # 2nd arg is text
    (re.compile(r'\bui\.(?:selectable_label|checkbox|toggle_value|radio)\s*\([^,]+,\s*"([^"]*)"'), True, False),
    (re.compile(r'\bFormField::new\s*\((?:[^,()]|\([^()]*\))+,\s*"([^"]+)"'), False, False),
    # 3rd arg is text
    (re.compile(r'\bui\.(?:selectable_value|radio_value)\s*\([^,]+,\s*[^,]+,\s*"([^"]*)"'), True, False),
]

FORMAT_CALL_RE = re.compile(
    r'(?:\bui\.(?:label|heading|small|strong|monospace|code|button|small_button|menu_button|collapsing|hyperlink_to|hyperlink)'
    r'|\b(?:egui::)?(?:Label|Button|RichText|CollapsingHeader|Window|MenuButton)::new'
    r'|\b(?:egui::)?ComboBox::from_label'
    r'|\bFormSection::new'
    r'|\.(?:on_hover_text|on_disabled_hover_text|with_title|hint_text|selected_text))\s*\(\s*format!\s*\('
)

SPEC_MENU_RE = re.compile(r'\.menu\s*=\s*Some\(\s*"([^"]*)"')
ADVANCED_RE = re.compile(r'^\s*advanced\s*[….:]*\s*$', re.IGNORECASE)
RULE_TAG_RE = re.compile(r'\bUIG-\d{3}\b')
FTL_INTERACTIVE_KEY_RE = re.compile(r'^(?:cmd-[a-z0-9-]+-title|menu-[a-z0-9-]+|btn-[a-z0-9-]+)$')


def split_rust_comment(line: str) -> tuple[str, str]:
    """Split a Rust line into (code, comment) without splitting inside string literals."""
    in_str = False
    escaped = False
    i = 0
    while i < len(line):
        ch = line[i]
        if in_str:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_str = False
        else:
            if ch == '"':
                in_str = True
            elif ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
                return line[:i], line[i + 2 :]
        i += 1
    return line, ""


def is_token_or_theme_file(rel: Path) -> bool:
    return rel.name in TOKEN_THEME_FILES


def check_interactive_label(
    rel: Path,
    lineno: int,
    label: str,
    waived: set[str],
    is_menu_button: bool = False,
) -> list[str]:
    errs = []
    if "..." in label and "UIG-120" not in waived:
        errs.append(f"{rel}:{lineno}: UIG-120: use Unicode ellipsis '…' instead of '...' in {label!r}")
    if is_menu_button and (label.endswith("…") or label.endswith("...")) and "UIG-120" not in waived:
        errs.append(f"{rel}:{lineno}: UIG-120: menu button {label!r} must not end with ellipsis")
    words = len(label.split())
    chars = len(label)
    if (words > 4 or chars > 30) and "UIG-121" not in waived:
        errs.append(
            f"{rel}:{lineno}: UIG-121: interactive label {label!r} exceeds 4 words or 30 chars "
            f"({words} words, {chars} chars)"
        )
    return errs


def scan_rust_file(path: Path, rel: Path) -> list[str]:
    errs = []
    token_file = is_token_or_theme_file(rel)
    lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    code_lines: list[str] = []
    waived_by_line: dict[int, set[str]] = {}
    prev_comment_waivers: set[str] = set()
    in_cfg_test = False
    pending_cfg_test = False
    test_brace_depth = 0

    for lineno, raw in enumerate(lines, 1):
        code, comment = split_rust_comment(raw)
        stripped = code.strip()

        # Skip #[cfg(test)] items in src/ files.
        if not in_cfg_test:
            if stripped.startswith("#[cfg(test)]"):
                pending_cfg_test = True
            if pending_cfg_test:
                opens = code.count("{")
                closes = code.count("}")
                if opens > 0:
                    in_cfg_test = True
                    pending_cfg_test = False
                    test_brace_depth = opens - closes
                    if test_brace_depth <= 0:
                        in_cfg_test = False
                elif stripped.endswith(";"):
                    pending_cfg_test = False
                code_lines.append("")
                waived_by_line[lineno] = set()
                prev_comment_waivers = set()
                continue
        else:
            test_brace_depth += code.count("{") - code.count("}")
            if test_brace_depth <= 0:
                in_cfg_test = False
            code_lines.append("")
            waived_by_line[lineno] = set()
            prev_comment_waivers = set()
            continue

        line_waivers = set(RULE_TAG_RE.findall(comment))
        waived_by_line[lineno] = prev_comment_waivers | line_waivers
        prev_comment_waivers = line_waivers if not stripped else set()
        code_lines.append(code)

    clean_text = "\n".join(code_lines)
    line_starts: list[int] = [0]
    for ln in code_lines[:-1]:
        line_starts.append(line_starts[-1] + len(ln) + 1)

    def offset_to_line(offset: int) -> int:
        return bisect.bisect_right(line_starts, offset)

    def match_waivers(m: re.Match[str]) -> set[str]:
        start_line = offset_to_line(m.start())
        end_line = offset_to_line(max(m.start(), m.end() - 1))
        waived: set[str] = set()
        for ln in range(start_line, end_line + 1):
            waived |= waived_by_line.get(ln, set())
        return waived

    # UIG-027: colour literals outside token and theme files
    if not token_file:
        reported_027_lines: set[int] = set()
        for pat in COLOUR_PATTERNS:
            for m in pat.finditer(clean_text):
                lineno = offset_to_line(m.start())
                if lineno in reported_027_lines:
                    continue
                if "UIG-027" not in match_waivers(m):
                    reported_027_lines.add(lineno)
                    errs.append(f"{rel}:{lineno}: UIG-027: colour literal outside token/theme file")

    # UIG-127: format! passed directly to a UI text widget
    for m in FORMAT_CALL_RE.finditer(clean_text):
        if "UIG-127" not in match_waivers(m):
            lineno = offset_to_line(m.start())
            errs.append(f"{rel}:{lineno}: UIG-127: user-visible formatted string outside tr!")

    # Widget text calls: UIG-127, UIG-104, UIG-120, UIG-121
    for regex, is_interactive, is_menu_button in TEXT_CALL_SPECS:
        for m in regex.finditer(clean_text):
            lineno = offset_to_line(m.start())
            waived = match_waivers(m)
            label = m.group(1)
            if "UIG-127" not in waived:
                errs.append(f"{rel}:{lineno}: UIG-127: user-visible string literal {label!r} outside tr!")
            if ADVANCED_RE.search(label) and "UIG-104" not in waived:
                errs.append(f"{rel}:{lineno}: UIG-104: label must not be named 'Advanced' ({label!r})")
            if is_interactive:
                errs.extend(check_interactive_label(rel, lineno, label, waived, is_menu_button))

    # CommandSpec menu paths: UIG-104, UIG-120, UIG-121
    for m in SPEC_MENU_RE.finditer(clean_text):
        lineno = offset_to_line(m.start())
        waived = match_waivers(m)
        menu_path = m.group(1)
        for seg in menu_path.split("/"):
            seg = seg.strip()
            if not seg:
                continue
            if ADVANCED_RE.search(seg) and "UIG-104" not in waived:
                errs.append(f"{rel}:{lineno}: UIG-104: menu label must not be named 'Advanced' ({seg!r})")
            errs.extend(check_interactive_label(rel, lineno, seg, waived))

    return errs


def scan_ftl_file(path: Path, rel: Path) -> list[str]:
    errs = []
    prev_comment_waivers: set[str] = set()
    for lineno, raw in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
        s = raw.strip()
        if not s:
            prev_comment_waivers = set()
            continue
        if s.startswith("#"):
            prev_comment_waivers = set(RULE_TAG_RE.findall(s))
            continue
        m = re.match(r"^([A-Za-z0-9_-]+)\s*=\s*(.+)$", s)
        if not m:
            prev_comment_waivers = set()
            continue
        key, val = m.group(1), m.group(2).strip()
        waived = prev_comment_waivers
        prev_comment_waivers = set()
        if ADVANCED_RE.search(val) and "UIG-104" not in waived:
            errs.append(f"{rel}:{lineno}: UIG-104: label must not be named 'Advanced' ({val!r})")
        if FTL_INTERACTIVE_KEY_RE.match(key):
            errs.extend(check_interactive_label(rel, lineno, val, waived))
    return errs


def scan_root(root: Path) -> list[str]:
    errs = []
    for crate_rel in CRATES:
        crate_dir = root / crate_rel
        src_dir = crate_dir / "src"
        if src_dir.is_dir():
            for rs in sorted(src_dir.rglob("*.rs")):
                errs.extend(scan_rust_file(rs, rs.relative_to(root)))
        locales_dir = crate_dir / "locales"
        if locales_dir.is_dir():
            for ftl in sorted(locales_dir.glob("en.ftl")):
                errs.extend(scan_ftl_file(ftl, ftl.relative_to(root)))
    return errs


def uig_lint_selftest() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        bad = Path(tmp) / "bad"
        widget = bad / "crates/ticad-ui/src/widget.rs"
        widget.parent.mkdir(parents=True, exist_ok=True)
        widget.write_text(
            "\n".join(
                [
                    "use egui::Color32;",
                    "fn draw(ui: &mut egui::Ui) {",
                    "    let _c = Color32::from_rgb(10, 20, 30);",
                    '    ui.label("Hardcoded status");',
                    '    ui.collapsing("Advanced", |_| {}); // UIG-127',
                    '    ui.button("Save As..."); // UIG-127',
                    '    ui.button("Export all fabrication files now"); // UIG-127',
                    '    let _col = TableColumn { id: "c".into(), title: "Header".into() };',
                    '    let _sec = FormSection::new("General", vec![]);',
                    '    let _fld = FormField::new("f", "Field", kind, val);',
                    '    ui.add(egui::TextEdit::singleline(&mut s).hint_text("Type here"));',
                    "}",
                ]
            )
            + "\n",
            encoding="utf-8",
        )
        bad_errs = scan_root(bad)
        joined = "\n".join(bad_errs)
        for rule in ("UIG-027", "UIG-104", "UIG-120", "UIG-121", "UIG-127"):
            if rule not in joined:
                print(f"selftest failed: missing {rule} in:\n{joined}", file=sys.stderr)
                return 1
        for expected in ("'Header'", "'General'", "'Field'", "'Type here'"):
            if expected not in joined:
                print(f"selftest failed: missing {expected} in:\n{joined}", file=sys.stderr)
                return 1

        clean = Path(tmp) / "clean"
        (clean / "crates/ticad-ui/src").mkdir(parents=True, exist_ok=True)
        (clean / "crates/ticad-ui/src/tokens.rs").write_text(
            "pub const BG: Color32 = Color32::from_rgb(0x20, 0x23, 0x26);\n",
            encoding="utf-8",
        )
        (clean / "crates/ticad-ui/src/widget.rs").write_text(
            'fn draw(ui: &mut egui::Ui) { ui.button(crate::tr!("save-as", context: "Btn")); }\n',
            encoding="utf-8",
        )
        clean_errs = scan_root(clean)
        if clean_errs:
            print(f"selftest failed: clean fixture reported:\n" + "\n".join(clean_errs), file=sys.stderr)
            return 1
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description="Lint ticad-ui and ticad-edit against UI design guide rules.")
    parser.add_argument("--root", action="append", default=[], help="Workspace root to scan (repeatable)")
    parser.add_argument("--selftest", action="store_true", help="Run built-in self-test")
    args = parser.parse_args(argv)

    if args.selftest:
        return uig_lint_selftest()

    roots = [Path(r) for r in args.root] or [Path(__file__).resolve().parent.parent]
    errs = [e for r in roots for e in scan_root(r)]
    for e in errs:
        print(e)
    if errs:
        print(f"uig_lint: {len(errs)} violation(s)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
