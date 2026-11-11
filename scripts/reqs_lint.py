#!/usr/bin/env python3
"""Check requirement files against docs/requirements/guide.rst (the mechanical rules).

Usage: reqs_lint.py FILE.md ...   (exit 1 on any violation)
"""
import re
import sys
from pathlib import Path

FIELDS = ["ID", "Statement", "Detail", "Found in", "Sources", "Was"]
AREAS = {"UI", "BRD", "RTE", "RUL", "LIB", "OUT"}
VAGUE = [
    "easy", "easily", "user-friendly", "intuitive", "simple", "simply", "fast", "quick", "quickly",
    "efficient", "efficiently", "flexible", "robust", "seamless", "seamlessly", "appropriate",
    "adequate", "sufficient", "etc", "e.g.", "i.e.", "and/or", "as needed", "if possible",
    "where possible", "approximately", "various", "some", "several", "many", "user-definable",
]
# Product names; "PADS" (the Mentor tool) is matched case-sensitively below, as "pads" is a word.
VENDOR = ["kicad", "altium", "orcad", "allegro", "cadence", "mentor", "siemens", "xpedition",
          "eagle", "easyeda", "draftsman", "outjob", "symphony", "presto", "zuken", "pcbnew"]
# A statement may name another tool when the requirement is about interoperating with it:
# its file formats, its shortcut scheme or its colour theme.
INTEROP = re.compile(r"\b(import|export|read|write|open|save|convert|exchange|file|files|format|formats|document|documents|library|libraries|shortcut|shortcuts|colour theme|colour themes)\b", re.I)
FOUND = re.compile(r"^KiCad (yes|partial|no|unknown); Altium (yes|partial|no|unknown); OrCAD X (yes|partial|no|unknown); Allegro X (yes|partial|no|unknown)$")
REQ_ID = re.compile(r"^REQ_([A-Z]+)_([0-9]{3})$")


def lint(path: Path, seen_ids: dict, seen_titles: dict) -> list:
    errs = []
    reqs = []
    cur = None
    for n, line in enumerate(path.read_text().splitlines(), 1):
        if line.startswith("### "):
            cur = {"title": line[4:].strip(), "line": n, "fields": {}, "order": []}
            reqs.append(cur)
        elif cur is not None:
            m = re.match(r"^- ([A-Za-z ]+): (.*)$", line)
            if m and m.group(1) in FIELDS:
                cur["fields"][m.group(1)] = m.group(2).strip()
                cur["order"].append(m.group(1))
            elif line.strip() and not line.startswith("## "):
                errs.append(f"{path}:{n}: stray text in a requirement (every line is a '- Field: value')")
    for r in reqs:
        at = f"{path}:{r['line']}"
        t = r["title"]
        f = r["fields"]
        if r["order"] != FIELDS:
            errs.append(f"{at}: fields must be exactly {', '.join(FIELDS)} in that order (got {', '.join(r['order'])})")
        if len(t.split()) > 8:
            errs.append(f"{at}: title longer than 8 words: {t!r}")
        if t.endswith("."):
            errs.append(f"{at}: title ends with a full stop")
        if t[:1].islower():
            errs.append(f"{at}: title not in sentence case")
        if (any(re.search(rf"\b{v}\b", t, re.I) for v in VENDOR) or re.search(r"\bPADS\b", t)) and not INTEROP.search(t):
            errs.append(f"{at}: vendor/product name in title: {t!r}")
        key = t.lower()
        if key in seen_titles:
            errs.append(f"{at}: duplicate title (also {seen_titles[key]})")
        seen_titles[key] = at
        rid = f.get("ID", "")
        m = REQ_ID.match(rid)
        if not m or m.group(1) not in AREAS:
            errs.append(f"{at}: bad ID {rid!r}")
        elif rid in seen_ids:
            errs.append(f"{at}: duplicate ID {rid} (also {seen_ids[rid]})")
        else:
            seen_ids[rid] = at
        s = f.get("Statement", "")
        if not s.startswith("ticad shall "):
            errs.append(f"{at}: statement must start 'ticad shall '")
        if len(re.findall(r"\bshall\b", s)) != 1:
            errs.append(f"{at}: statement must contain exactly one 'shall'")
        if not s.endswith("."):
            errs.append(f"{at}: statement must end with a full stop")
        body = s[:-1]
        if re.search(r"\.\s+[A-Z]", body):
            errs.append(f"{at}: statement must be one sentence")
        low = s.lower()
        for w in VAGUE:
            if re.search(rf"(?<![\w-]){re.escape(w)}(?![\w-])", low):
                errs.append(f"{at}: vague word {w!r} in statement")
        if (any(re.search(rf"\b{v}\b", low) for v in VENDOR) or re.search(r"\bPADS\b", s)) and not INTEROP.search(s):
            errs.append(f"{at}: vendor/product name in statement (only allowed for file interoperability)")
        if re.search(r"\b(should|must|will|may)\b", low):
            errs.append(f"{at}: use 'shall' only (no should/must/will/may) in the statement")
        if not FOUND.match(f.get("Found in", "")):
            errs.append(f"{at}: 'Found in' must be 'KiCad r; Altium r; OrCAD X r; Allegro X r' (r: yes|partial|no|unknown)")
        d = f.get("Detail", "")
        if len(re.findall(r"[.!?](\s|$)", d)) > 3:
            errs.append(f"{at}: detail longer than three sentences")
        src = f.get("Sources", "")
        if not src:
            errs.append(f"{at}: no sources")
        if src == "unverified":
            pass  # the survey found no source; never cite an unrelated page instead
        else:
          for sp in [x.strip() for x in src.split(";") if x.strip()]:
            if not (sp.startswith("kicad:") or sp.startswith("http://") or sp.startswith("https://") or re.match(r"^request:USR_[0-9]{3}$", sp)):
                  errs.append(f"{at}: source must be 'kicad:<path>' or a URL: {sp!r}")
        was = [w.strip() for w in f.get("Was", "").split(",") if w.strip()]
        if not was or not all(re.match(r"^(SRV_(UI|BRD|RTE|RUL|LIB|OUT)_[0-9]{3}|USR_[0-9]{3})$", w) for w in was):
            errs.append(f"{at}: 'Was' must list survey entries (SRV_<AREA>_<NNN>) or user requests (USR_<NNN>)")
    return errs


def main():
    seen_ids, seen_titles = {}, {}
    errs = []
    for p in sys.argv[1:]:
        errs += lint(Path(p), seen_ids, seen_titles)
    for e in errs:
        print(e)
    print(f"{len(seen_ids)} requirements, {len(errs)} violation(s)", file=sys.stderr)
    sys.exit(1 if errs else 0)


if __name__ == "__main__":
    main()
