#!/usr/bin/env python3
"""Write the inventory of user-visible strings: one CSV file for each review area (T5.021).

The script reads the Rust sources under `crates` and `apps`, the English catalogue, and the MCP
instructions. It writes `engine.csv`, `files.csv`, `api.csv`, and `ui.csv` with an empty `review`
column. It also marks and prints each string that the UI shows without a `tr!` call. The script
reads source text only and builds nothing. See docs/release/text/README.md.

Usage: text_inventory.py [--root DIR] [--out DIR]
"""
import argparse
import bisect
import csv
import re
import sys
from collections import namedtuple
from pathlib import Path

COLUMNS = ("kind", "id", "file", "line", "text", "bypasses_tr", "review")

# The areas are those of the wave 4 text review tasks: T5.081 to T5.084.
AREA_CRATES = {
    "engine": "core drc rules route zone conn engine model geom signal gpu",
    "files": "project interop fab plot doc lib 3d sexpr",
    "api": "dsl mcp api script agent bridge collab fetch",
    "ui": "ui edit render platform",
}
CRATE_AREA = {f"ticad-{c}": area for area, names in AREA_CRATES.items() for c in names.split()}
CRATE_AREA["ticad"] = "api"  # apps/ticad, the command line
# Test support only: nothing in it reaches a user.
SKIPPED_CRATES = {"ticad-testkit"}
UI_CRATES = {"ticad-ui", "ticad-edit"}
API_CRATES = {"ticad-dsl", "ticad-mcp", "ticad-api", "ticad-script"}

CATALOGUE = "crates/ticad-ui/locales/en.ftl"
MCP_INSTRUCTIONS = "crates/ticad-mcp/src/instructions.md"

# Macros and calls whose strings no user reads.
SILENT_HEADS = re.compile(
    r"^(?:(?:debug_)?assert(?:_eq|_ne)?!|(?:log::|tracing::)?(?:debug|trace)!|unreachable!|panic!|"
    r"include(?:_str|_bytes)?!|env!|option_env!|compile_error!|cfg!|\.expect|\.expect_err)$"
)
WARNING_HEADS = re.compile(r"warn", re.IGNORECASE)
ERROR_HEADS = re.compile(
    r"^(?:Err|bail!|anyhow!|ensure!|eprint!|eprintln!|\.ok_or|\.ok_or_else|\.map_err|\.context|\.with_context)$"
    r"|(?:^|::|\.)(?:\w*Error(?:::\w+)?|error|fail|set_error)!?$"
)
REPLY_HEADS = re.compile(r"(?:^|::|\.)(?:Ok|Reply::\w+|\w*_reply)$")
UI_HEADS = re.compile(
    r"^\.(?:label|heading|small|strong|monospace|code|button|small_button|menu_button|collapsing|"
    r"hyperlink_to|hyperlink|selectable_label|selectable_value|checkbox|radio|radio_value|toggle_value|"
    r"on_hover_text|on_disabled_hover_text|with_title|hint_text|selected_text)$"
    r"|(?:^|::)(?:Label|Button|RichText|Window|MenuButton|CollapsingHeader|FormSection|FormField)::new$"
    r"|(?:^|::)ComboBox::from_label$"
)
# Dotted or underscored names, markup, s-expression templates, and embedded Python are not prose.
CODE_RE = re.compile(r"^(?:[\w.:-]*[_.]\w[\w.:-]*|\s*<.*|\s*\(\w+[\s\S]*|def [\s\S]*)$")
PRINT_HEADS = {"print!", "println!", "say!", "sayln!", "say"}
TEXT_PARAMS = {"title", "label", "description", "desc", "help", "tooltip", "message", "msg", "hint"}

Token = namedtuple("Token", "type value line")

TOKEN_RE = re.compile(
    r"(?P<space>\s+)"
    r"|(?P<line_comment>//[^\n]*)"
    r"|(?P<block_comment>/\*)"
    r'|(?P<raw>[bc]?r(?P<hashes>#*)"(?P<rawbody>.*?)"(?P=hashes))'
    r'|(?P<string>[bc]?"(?P<body>(?:\\.|[^"\\])*)")'
    r"|(?P<char>b?'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])')"
    r"|(?P<ident>(?:r#|')?\w+)"
    r"|(?P<punct>::|->|=>|.)",
    re.DOTALL,
)
ESCAPE_RE = re.compile(r"\\(u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|\n\s*|.)", re.DOTALL)


def unescape(body):
    def replace(m):
        e = m.group(1)
        if e[0] == "\n":
            return ""
        if e[0] in "ux" and len(e) > 1:
            return chr(int(e[1:].strip("{}").replace("_", ""), 16))
        return {"n": "\n", "t": "\t", "r": "\r", "0": "\0"}.get(e, e)

    return ESCAPE_RE.sub(replace, body)


def tokenize(source):
    newlines = [i for i, c in enumerate(source) if c == "\n"]
    tokens, pos = [], 0
    while pos < len(source):
        m = TOKEN_RE.match(source, pos)
        kind, pos = m.lastgroup, m.end()
        if kind == "block_comment":
            depth = 1
            while depth:
                n = re.compile(r"/\*|\*/").search(source, pos)
                if not n:
                    return tokens
                depth += 1 if n.group() == "/*" else -1
                pos = n.end()
            continue
        if kind in ("space", "line_comment", "char"):
            continue
        line = bisect.bisect_left(newlines, m.start()) + 1
        if kind == "string":
            tokens.append(Token("str", unescape(m.group("body")), line))
        elif kind == "raw":
            tokens.append(Token("str", m.group("rawbody"), line))
        else:
            tokens.append(Token(kind, m.group(), line))
    return tokens


def matching_bracket(tokens, start):
    """Return the index of the closing bracket that matches the bracket at `start`."""
    depth = 0
    for i in range(start, len(tokens)):
        t = tokens[i]
        if t.type == "punct" and t.value in "([{":
            depth += 1
        elif t.type == "punct" and t.value in ")]}":
            depth -= 1
            if not depth:
                return i
    return len(tokens) - 1


def strip_tests(tokens):
    """Drop `#[test]` and `#[cfg(test)]` items; also return the names of test-only modules."""
    out, test_modules, i = [], set(), 0
    while i < len(tokens):
        if tokens[i].value == "#" and i + 1 < len(tokens) and tokens[i + 1].value == "[":
            end = matching_bracket(tokens, i + 1)
            words = [t.value for t in tokens[i + 2 : end]]
            if words == ["test"] or (words[:1] == ["cfg"] and "test" in words and "not" not in words):
                i = end + 1
                while i < len(tokens) and tokens[i].value not in (";", "{", ",", "}"):
                    if tokens[i].value == "mod" and i + 2 < len(tokens) and tokens[i + 2].value == ";":
                        test_modules.add(tokens[i + 1].value)
                    i = matching_bracket(tokens, i) + 1 if tokens[i].value in ("(", "[") else i + 1
                if i < len(tokens) and tokens[i].value != "}":
                    i = matching_bracket(tokens, i) + 1 if tokens[i].value == "{" else i + 1
                continue
        out.append(tokens[i])
        i += 1
    return out, test_modules


def split_args(tokens):
    """Split a token list at each top-level comma."""
    args, depth, angle = [[]], 0, 0
    for t in tokens:
        if t.type == "punct":
            depth += (t.value in "([{") - (t.value in ")]}")
            angle += (t.value == "<") - (t.value == ">")
            if t.value == "," and not depth and angle <= 0:
                args.append([])
                continue
        args[-1].append(t)
    return args


def signatures(tokens):
    """Yield the name, parameters, and return type of each function that takes user text."""
    impl_type = None
    for i, t in enumerate(tokens):
        if t.value == "impl":
            for u in tokens[i + 1 : i + 12]:
                if u.value == "{":
                    break
                if u.type == "ident" and u.value[0].isupper():
                    impl_type = u.value
        if t.value != "fn" or i + 2 >= len(tokens):
            continue
        name, j = tokens[i + 1].value, i + 2
        while j < len(tokens) and tokens[j].value not in ("(", "{", ";"):
            j += 1
        if j >= len(tokens) or tokens[j].value != "(":
            continue
        end = matching_bracket(tokens, j)
        params = []
        for arg in split_args(tokens[j + 1 : end]):
            words = [u.value for u in arg]
            if ":" in words and words[words.index(":") - 1] != "self":
                params.append(words[words.index(":") - 1])
        if not TEXT_PARAMS.intersection(params):
            continue
        returns = []
        for u in tokens[end + 1 : end + 12]:
            if u.value in ("{", ";", "where"):
                break
            returns.append(u.value)
        if name == "new" and impl_type:
            name = f"{impl_type}::new"
        yield name, params, returns


class Frame:
    def __init__(self, bracket, head="", name=""):
        self.bracket, self.head, self.name = bracket, head, name
        self.arg = 0
        self.variant = ""  # in a `Display` match block, the variant of the current arm


def call_head(tokens, i):
    """Return the call that opens the bracket at `i`, for example `name!` or `.method`."""
    j = i - 1
    bang = j >= 0 and tokens[j].value == "!"
    if bang:
        j -= 1
    if j < 0 or tokens[j].type != "ident":
        return ""
    head = tokens[j].value + ("!" if bang else "")
    while j >= 2 and tokens[j - 1].value == "::" and tokens[j - 2].type == "ident":
        head = f"{tokens[j - 2].value}::{head}"
        j -= 2
    if j >= 1 and tokens[j - 1].value == ".":
        head = "." + head
        # `warnings.push(..)` is a warning; keep the name of the list in the head.
        if head in (".push", ".extend") and j >= 2 and WARNING_HEADS.search(tokens[j - 2].value):
            head = tokens[j - 2].value + head
    return head


def block_frame(tokens, i, statement):
    """Return the frame for the `{` at `i`. The current statement starts at `statement`."""
    words = [t.value for t in tokens[statement:i]]
    if "fn" in words and words.index("fn") + 1 < len(words):
        return Frame("{", "fn", words[words.index("fn") + 1])
    if "impl" in words:
        if "Display" in words and "for" in words:
            # The type name is the last path segment after `for`, before any generic arguments.
            name = ""
            for word in words[words.index("for") + 1 :]:
                if word in ("<", "where"):
                    break
                name = word
            return Frame("{", "display", name)
        return Frame("{", "impl")
    if "enum" in words:
        return Frame("{", "enum", words[words.index("enum") + 1])
    return Frame("{", call_head(tokens, i))


def arm_variant(tokens, arrow, enum):
    """Return `Enum::Variant` for the match arm that ends in the `=>` at `arrow`, or "".

    The pattern must name `enum` or `Self`. For an or-pattern, this is the last alternative.
    """
    i = arrow - 1
    while i >= 2:
        v = tokens[i].value if tokens[i].type == "punct" else ""
        if v in (",", "=>", "(", "[", "{"):
            break
        if v in (")", "]", "}"):
            depth = 0
            while i >= 0:
                if tokens[i].type == "punct":
                    depth += (tokens[i].value in ")]}") - (tokens[i].value in "([{")
                if not depth:
                    break
                i -= 1
            if tokens[i - 1].value == "=>":
                break  # the block body of the arm before this one
        elif tokens[i - 1].value == "::" and tokens[i - 2].value in (enum, "Self"):
            return f"{enum}::{tokens[i].value}"
        i -= 1
    return ""


def words_of(text):
    """Remove the format placeholders from `text`."""
    return re.sub(r"\{[^{}]*\}", " ", text)


def slug(text):
    """Make a catalogue key part from an English text, as `ticad-ui` does for tool hints."""
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


def tool_title_key(title):
    special = {"Vertex Editor": "vertex", "Lasso Select": "lasso"}
    return f"tool-{special.get(title) or slug(title)}"


def is_prose(text):
    return bool(re.search(r"[A-Za-z]{2,}[,.:;'\")]*[ \n]+['\"(]*(?:[A-Za-z]{2,}|a\b)", words_of(text)))


class Scanner:
    def __init__(self, crate, rel, signatures_by_name):
        self.crate, self.rel, self.signatures = crate, rel, signatures_by_name
        self.rows, self.tr_keys = [], set()
        self.command_id = ""

    def add(self, kind, ident, line, text, bypass=False):
        self.rows.append(
            {"kind": kind, "id": ident, "file": self.rel, "line": line, "text": text, "bypasses_tr": "yes" if bypass else ""}
        )

    def scan(self, tokens):
        stack, statement, pending_variant, const_name = [], 0, "", ""
        for i, t in enumerate(tokens):
            v = t.value
            if t.type == "str":
                self.literal(tokens, i, stack, pending_variant, const_name)
            elif t.type == "punct" and v in "([{":
                if v == "{":
                    stack.append(block_frame(tokens, i, statement))
                    if stack[-1].head == "fn":
                        self.command_id = ""  # an ID does not carry over between functions
                    statement = i + 1
                elif v == "[" and i and tokens[i - 1].value == "#":
                    name = tokens[i + 1].value
                    stack.append(Frame("[", "#" + name))
                    if name == "error":
                        pending_variant = self.variant_after(tokens, matching_bracket(tokens, i))
                else:
                    stack.append(Frame(v, call_head(tokens, i)))
            elif t.type == "punct" and v in ")]}":
                if stack:
                    stack.pop()
                if v == "}" or (v == "]" and tokens[statement].value == "#"):
                    statement = i + 1
            elif v == ",":
                if stack:
                    stack[-1].arg += 1
                    if stack[-1].bracket == "{":
                        statement = i + 1
            elif v == "=>" and stack:
                display = next((f.name for f in reversed(stack) if f.head == "display"), "")
                if display:
                    stack[-1].variant = arm_variant(tokens, i, display)
            elif v == ";":
                statement, const_name = i + 1, ""
            elif v in ("const", "static") and i + 1 < len(tokens):
                const_name = tokens[i + 1].value

    @staticmethod
    def variant_after(tokens, i):
        i += 1
        while i + 1 < len(tokens) and tokens[i].value == "#":
            i = matching_bracket(tokens, i + 1) + 1
        return tokens[i].value if i < len(tokens) else ""

    def literal(self, tokens, i, stack, variant, const_name):
        text, line = tokens[i].value, tokens[i].line
        inner = stack[-1] if stack else Frame("")
        heads = []  # enclosing calls, innermost first, up to the enclosing function
        for frame in reversed(stack):
            if frame.head == "fn":
                break
            heads.append(frame.head)
        if any(SILENT_HEADS.search(h) for h in heads):
            return
        attribute = next((h for h in heads if h.startswith("#")), "")
        if attribute and attribute != "#error":
            return
        if (inner.head == "tr!" or inner.head.endswith("::tr!")) and inner.arg == 0:
            self.tr_keys.add(text)
            self.add("tr", text, line, text)
            return
        if len(heads) and inner.head in ("CommandSpec::new", ".CommandSpec::new") and inner.arg == 0:
            self.command_id = text
            return
        if any(h.endswith("tr!") for h in heads[:1]) and tokens[i - 2].value == "context":
            return  # a note for translators
        if not re.search(r"[A-Za-z]", words_of(text)):
            return
        if attribute == "#error":
            enum = next((f.name for f in reversed(stack) if f.head == "enum"), "")
            self.add("error", f"{enum}::{variant}" if enum else variant, line, text, self.crate == "ticad-ui")
            return
        if self.command_text(tokens, i, inner):
            return
        if self.editor_text(tokens, i, stack):
            return
        if CODE_RE.match(text):
            return
        kind = self.classify(stack, heads, const_name)
        if re.match(r"\s*warning:", text, re.IGNORECASE):
            kind = "warning"
        if kind is None:
            if not is_prose(text):
                return
            kind = "reply" if self.crate in API_CRATES else "message"
        # A literal in a UI widget call, or any message of the UI crate, never met `tr!`.
        shown = kind == "label" or (self.crate == "ticad-ui" and kind in ("message", "warning", "error"))
        bypass = shown and self.crate in UI_CRATES and not any(h.endswith("tr!") for h in heads)
        ident = next((f.variant for f in reversed(stack) if f.variant), "") if kind == "error" else ""
        self.add(kind, ident, line, text, bypass)

    def editor_text(self, tokens, i, stack):
        """Menu paths, tool titles, tool hints, and property names, which can be single words."""
        if self.crate not in UI_CRATES:
            return False
        text, line = tokens[i].value, tokens[i].line
        following = tokens[i + 1].value if i + 1 < len(tokens) else ""
        if following in ("=>", "|", "="):
            return False  # a match pattern
        head = stack[-1].head if stack else ""
        function = next((f.name for f in reversed(stack) if f.head == "fn"), "")

        def add(kind, ident, keys):
            self.add(kind, ident, line, text, True)
            if keys:
                self.rows[-1]["keys"] = keys

        if head == ".menu":
            add("command-label", self.command_id, None)
        elif head == ".with_hint" or function in ("hint", "status_hint"):
            parts = [part.strip() for part in text.split("\u00b7") if part.strip()]
            add("label", "", [f"tool-hint-{slug(part)}" for part in parts])
        elif function == "title" and self.crate == "ticad-edit":
            add("label", "", [tool_title_key(text)])
        elif function.endswith("presentation") and following == "," and head in ("", "Some"):
            # A property title or a section name in the Properties panel.
            key = f"prop-{slug(text)}-title" if stack[-1].arg == 0 else f"prop-section-{slug(text)}"
            add("label", "", [key])
        else:
            return False
        return True

    def command_text(self, tokens, i, inner):
        """Command labels and descriptions, and other texts passed by parameter name."""
        text, line = tokens[i].value, tokens[i].line
        before = [t.value for t in tokens[max(0, i - 6) : i]]
        head = inner.head

        def label(kind, ident):
            self.add(kind, ident, line, text, self.crate in UI_CRATES)

        if head in ("CommandSpec::new", ".CommandSpec::new"):
            label("command-label", self.command_id)
            return True
        if before[-4:] == [".", "menu", "=", "Some"] or before[-5:] == [".", "menu", "=", "Some", "("]:
            label("command-label", self.command_id)
            return True
        if before[-3:-1] in (["title", "="], ["description", "="]) or before[-2:] in (["title", "="], ["description", "="]):
            field = "title" if "title" in before[-3:] else "description"
            label("command-label" if field == "title" else "command-description", self.command_id)
            return True
        if head == ".doc":
            label("command-description", self.command_id)
            return True
        signature = self.signatures.get(head) or self.signatures.get(head.split("::")[-1])
        if head.startswith(".") or not signature:
            return False
        params, returns, ids = signature
        if inner.arg >= len(params):
            return False
        param = params[inner.arg]
        if param == "id":
            self.command_id = text
            return True
        if param not in TEXT_PARAMS:
            return False
        if not ids and "CommandSpec" not in returns and self.crate not in UI_CRATES:
            return False  # below the UI, a `label` is a GPU or file-format name
        command = "CommandSpec" in returns or ids
        if not command and "Result" in returns:
            return False  # a parser's `label` names the argument in its error message
        if command and ids:
            # The scanner reads the ID argument before the label arguments.
            ident = self.command_id
        else:
            ident = ""
        if param in ("message", "msg"):
            return False
        if command:
            label("command-label" if param in ("title", "label") else "command-description", ident)
        else:
            label("label", ident)
        return True

    def classify(self, stack, heads, const_name):
        if const_name and re.search(r"USAGE|HELP", const_name):
            return "cli-help"
        for head in heads:
            if not head or head.startswith("#"):
                continue
            if WARNING_HEADS.search(head) or head in ("warnings::push", ".warnings"):
                return "warning"
            if head in PRINT_HEADS:
                return "cli-help" if self.crate == "ticad" else "message"
            if ERROR_HEADS.search(head):
                return "error"
            if UI_HEADS.search(head):
                return "label"
            if REPLY_HEADS.search(head):
                return "reply"
        for frame in reversed(stack):
            if frame.head == "display":
                return "error" if frame.name.endswith("Error") else None
        return None


def catalogue_rows(path):
    """Read the key, line, and English text of each message in a Fluent catalogue."""
    rows = []
    if not path.is_file():
        return rows
    current = None
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        m = re.match(r"([A-Za-z][A-Za-z0-9_-]*)\s*=\s*(.*)$", raw)
        if m:
            current = {"id": m.group(1), "line": lineno, "text": m.group(2)}
            rows.append(current)
        elif current and raw.startswith((" ", "\t", "}")) and raw.strip():
            current["text"] = f"{current['text']}\n{raw.strip()}".lstrip("\n")
        else:
            current = None
    return rows


def paragraphs(path):
    """Yield the line number and text of each paragraph in a Markdown file."""
    if not path.is_file():
        return
    start, block = 0, []
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines() + [""], 1):
        if raw.strip():
            start = start if block else lineno
            block.append(raw)
        elif block:
            yield start, "\n".join(block)
            block = []


def translated(row, keys, english):
    """Report whether the UI finds a catalogue entry for a string of `ticad-edit`.

    The UI looks up a command title or description by a key made from the command ID. It looks up
    menu segments and other editor texts by keys with the same English text.
    """
    text = row["text"]
    if "keys" in row:  # the UI looks these up by key only
        return all(key in keys for key in row["keys"])
    if row["kind"].startswith("command-") and row["id"]:
        suffix = "title" if row["kind"] == "command-label" else "desc"
        if f"cmd-{row['id'].replace('.', '-')}-{suffix}" in keys:
            return True
    if row["kind"] == "command-label" and "/" in text:
        return all(part in english for part in text.split("/"))
    return text in english


def collect(root):
    """Scan `root` and return the rows for each review area."""
    root = Path(root)
    sources, test_only = [], set()
    for path in sorted([*root.glob("crates/*/src/**/*.rs"), *root.glob("apps/*/src/**/*.rs")]):
        rel = path.relative_to(root)
        crate = rel.parts[1]
        if crate in SKIPPED_CRATES:
            continue
        tokens, modules = strip_tests(tokenize(path.read_text(encoding="utf-8")))
        base = path.parent if path.name in ("lib.rs", "main.rs", "mod.rs") else path.with_suffix("")
        for name in modules:
            test_only.update({base / f"{name}.rs", base / name})
        sources.append((path, rel.as_posix(), crate, tokens))

    by_crate = {}
    for _, _, crate, tokens in sources:
        for name, params, returns in signatures(tokens):
            by_crate.setdefault(crate, {})[name] = (params, returns, "id" in params)
    shared = {name: sig for names in by_crate.values() for name, sig in names.items() if "::" in name}

    areas = {area: [] for area in AREA_CRATES}
    used_keys = {}
    for path, rel, crate, tokens in sources:
        if path in test_only or test_only.intersection(path.parents):
            continue
        scanner = Scanner(crate, rel, {**shared, **by_crate.get(crate, {})})
        scanner.scan(tokens)
        for row in scanner.rows:
            if row["kind"] == "tr":
                used_keys.setdefault(row["id"], row)
                continue
            # T5.084 reviews all command texts, so they go to the UI area from every crate.
            area = "ui" if row["kind"].startswith("command-") else CRATE_AREA.get(crate, "engine")
            areas[area].append(row)

    catalogue = catalogue_rows(root / CATALOGUE)
    keys = {entry["id"] for entry in catalogue}
    english = {entry["text"] for entry in catalogue}
    for row in areas["ui"]:
        if row["bypasses_tr"] and row["file"].startswith("crates/ticad-edit/") and translated(row, keys, english):
            row["bypasses_tr"] = ""
    # Report each message once, at the first `tr!` call. Report unused keys at the catalogue line.
    for entry in catalogue:
        use = used_keys.pop(entry["id"], None)
        areas["ui"].append(
            {
                "kind": "tr",
                "id": entry["id"],
                "file": use["file"] if use else CATALOGUE,
                "line": use["line"] if use else entry["line"],
                "text": entry["text"],
                "bypasses_tr": "",
            }
        )
    areas["ui"].extend(used_keys.values())  # keys the catalogue lacks
    for line, text in paragraphs(root / MCP_INSTRUCTIONS):
        areas["api"].append(
            {"kind": "reply", "id": "", "file": MCP_INSTRUCTIONS, "line": line, "text": text, "bypasses_tr": ""}
        )
    for rows in areas.values():
        rows.sort(key=lambda r: (r["file"], r["line"], r["kind"], r["text"]))
    return areas


def review_key(row):
    return row["file"], row["kind"], row["id"], row["text"]


def write(areas, out):
    """Write one CSV file for each area and keep the review marks for unchanged strings.

    The function returns the number of dropped review marks.
    """
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    lost = 0
    for area, rows in areas.items():
        path = out / f"{area}.csv"
        reviews = {}
        if path.is_file():
            with path.open(newline="", encoding="utf-8") as f:
                for old in csv.DictReader(f):
                    if old.get("review"):
                        reviews.setdefault(review_key(old), []).append(old["review"])
        with path.open("w", newline="", encoding="utf-8") as f:
            writer = csv.DictWriter(f, COLUMNS, extrasaction="ignore", lineterminator="\n")
            writer.writeheader()
            for row in rows:
                marks = reviews.get(review_key(row))
                writer.writerow({**row, "review": marks.pop(0) if marks else ""})
        lost += sum(len(marks) for marks in reviews.values())
    return lost


def main(argv=None):
    parser = argparse.ArgumentParser(description="List every user-visible string, one CSV per review area.")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent, help="workspace root")
    parser.add_argument("--out", type=Path, help="output directory (default: ROOT/docs/release/text)")
    args = parser.parse_args(argv)

    areas = collect(args.root)
    out = args.out or args.root / "docs/release/text"
    lost = write(areas, out)
    bypasses = [r for rows in areas.values() for r in rows if r["bypasses_tr"]]
    for r in bypasses:
        print(f"{r['file']}:{r['line']}: bypasses tr!: {r['text']!r}")
    for area, rows in areas.items():
        print(f"{area}.csv: {len(rows)} strings")
    print(f"{len(bypasses)} strings bypass tr!")
    if lost:
        print(f"{lost} review marks dropped: their strings changed or are gone", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
