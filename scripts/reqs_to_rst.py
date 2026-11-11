#!/usr/bin/env python3
"""Turn requirement survey notes (markdown) into sphinx-needs pages.

Usage: reqs_to_rst.py OUTDIR [--merges merges.py] AREA_CODE:TITLE:FILE.md ...

Input format, per requirement, under `## Sub-area` headings:

    ### Title
    - Statement: The editor shall ...
    - Detail: ...
    - Found in: KiCad yes; Altium partial; OrCAD X no; Allegro X unknown
    - Priority: must | should | could
    - Sources: paths and/or URLs

IDs are REQ_<AREA>_<NNN> in file order, so regenerate from the same notes to keep them stable.
"""
import re
import sys
from pathlib import Path

TOOLS = [("kicad", r"kicad"), ("altium", r"altium"), ("orcad", r"orcad"), ("allegro", r"allegro")]
LEVELS = ("yes", "partial", "no", "unknown")


def preamble(md: str) -> str:
    """Text before the first `## ` heading (survey basis, source abbreviations), minus the title."""
    lines = []
    for line in md.splitlines():
        if line.startswith("## "):
            break
        if line.startswith("# "):
            continue
        lines.append(line)
    return "\n".join(lines).strip()


def parse(md: str):
    sub = "General"
    reqs = []
    cur = None
    field = None
    for raw in md.splitlines():
        line = raw.rstrip()
        if line.startswith("## "):
            sub = line[3:].strip()
            continue
        if line.startswith("### "):
            cur = {"title": line[4:].strip(), "subarea": sub, "fields": {}}
            reqs.append(cur)
            field = None
            continue
        if cur is None:
            continue
        m = re.match(r"^\s*[-*]\s*\*{0,2}(ID|Statement|Detail|Found in|Priority|Sources|Was|Rationale|Notes?)\*{0,2}\s*:\s*(.*)$", line)
        if m:
            field = m.group(1).lower()
            cur["fields"][field] = m.group(2).strip()
        elif field and line.strip():
            cur["fields"][field] += " " + line.strip()
    return reqs


def found(text: str):
    out = {}
    t = text.lower()
    for key, pat in TOOLS:
        m = re.search(pat + r"[^;,]*?\b(" + "|".join(LEVELS) + r")\b", t)
        out[key] = m.group(1) if m else "unknown"
    return out


def one_line(s: str) -> str:
    return re.sub(r"\s+", " ", s).strip()


def esc(s: str) -> str:
    # Keep reST from reading stray markup in prose: emphasis, literals, substitutions and
    # trailing-underscore references (`panel_`).
    s = s.replace("*", r"\*").replace("`", "'").replace("|", r"\|")
    return re.sub(r"(\w)_(?=\W|$)", r"\1\\_", s)


def render(code: str, title: str, reqs, intro: str = "", drop=None, related=None) -> str:
    drop = drop or {}
    related = related or {}
    out = [title, "=" * len(title), ""]
    if intro:
        prev_item = False
        for line in intro.splitlines():
            item = line.lstrip().startswith(("-", "*"))
            if item and not prev_item and out[-1] != "":
                out.append("")  # reST needs a blank line before a list
            if not item and prev_item and line.strip():
                out.append("")
            out.append("- " + esc(line.lstrip()[1:].strip()) if item else esc(line))
            prev_item = item
        out.append("")
    out.append(f".. needtable::\n   :filter: area == '{code}'\n   :columns: id, title, priority, kicad, altium, orcad, allegro\n   :style: table\n   :sort: id\n")
    sub = None
    for i, r in enumerate(reqs, 1):
        if r["subarea"] != sub:
            sub = r["subarea"]
            out += [sub, "-" * len(sub), ""]
        f = r["fields"]
        pri = one_line(f.get("priority", "should")).split()[0].lower().strip(".,")
        if pri not in ("must", "should", "could"):
            pri = "should"
        fi = found(f.get("found in", ""))
        key = f"{code}_{i:03d}"
        rid = one_line(f["id"]) if f.get("id") else f"REQ_{key}"
        if f.get("id"):
            key = rid[len("REQ_"):]
        if key in drop:
            continue  # merged into another area's requirement (see merges.py)
        out.append(f".. req:: {one_line(r['title']).replace(chr(10), ' ')}")
        out.append(f"   :id: {rid}")
        out.append("   :status: proposed")
        out.append(f"   :priority: {pri}")
        out.append(f"   :area: {code}")
        out.append(f"   :subarea: {one_line(sub)}")
        for k, _ in TOOLS:
            out.append(f"   :{k}: {fi[k]}")
        out.append("   :ticad: unassessed")
        links = sorted(set(related.get(key, [])))
        if links:
            out.append("   :links: " + ", ".join("REQ_" + l for l in links))
        out.append("")
        merged = [d for d, k in drop.items() if k == key]
        if merged:
            out.append("   Also covers " + ", ".join(merged) + " (the same feature as surveyed in another area).")
            out.append("")
        if f.get("statement"):
            out.append("   " + esc(one_line(f["statement"])))
            out.append("")
        if f.get("detail"):
            out.append("   " + esc(one_line(f["detail"])))
            out.append("")
        for extra in ("rationale", "notes", "note"):
            if f.get(extra):
                out.append("   " + esc(one_line(f[extra])))
                out.append("")
        if f.get("was"):
            out.append("   Surveyed as: " + one_line(f["was"]) + ".")
            out.append("")
        if f.get("sources"):
            srcs = [s.strip() for s in re.split(r"[;,]\s+|\s+(?=https?://)", one_line(f["sources"])) if s.strip()]
            out.append("   Sources:")
            out.append("")
            for s in srcs:
                out.append(f"   - {esc(s)}" if not s.startswith("http") else f"   - {s}")
            out.append("")
    return "\n".join(out) + "\n"


def main():
    outdir = Path(sys.argv[1])
    outdir.mkdir(parents=True, exist_ok=True)
    args = sys.argv[2:]
    drop, related = {}, {}
    if args and args[0] == "--merges":
        ns = {}
        exec(Path(args[1]).read_text(), ns)
        drop = ns.get("DROP", {})
        for a, b in ns.get("RELATED", []):
            related.setdefault(a, []).append(b)
        args = args[2:]
    summary = []
    for spec in args:
        code, title, path = spec.split(":", 2)
        md = Path(path).read_text()
        reqs = parse(md)
        (outdir / f"{code.lower()}.rst").write_text(render(code, title, reqs, preamble(md), drop, related))
        kept_reqs = [r for i, r in enumerate(reqs, 1) if f"{code}_{i:03d}" not in drop]
        pri = lambda r: (one_line(r["fields"].get("priority", "should")).split() or ["should"])[0].lower().strip(".,")
        summary.append((code, title, len(kept_reqs), *(sum(1 for r in kept_reqs if pri(r) == p) for p in ("must", "should", "could"))))
        kept = len(reqs) - sum(1 for d in drop if d.startswith(code + "_"))
        print(f"{code}: {kept} requirements -> {outdir / (code.lower() + '.rst')}")
    # Counts table, regenerated with the pages so it never goes stale.
    rows = ["Area,Requirements,Must,Should,Could"]
    tot = [0, 0, 0, 0]
    for code, title, n, m, sh, c in summary:
        rows.append(f"\"{title} ({code})\",{n},{m},{sh},{c}")
        tot = [tot[0] + n, tot[1] + m, tot[2] + sh, tot[3] + c]
    rows.append(f"**Total**,**{tot[0]}**,**{tot[1]}**,**{tot[2]}**,**{tot[3]}**")
    body = "\n".join("   " + r for r in rows)
    (outdir / "summary.rst").write_text(f".. csv-table::\n   :header-rows: 1\n   :widths: 40, 15, 15, 15, 15\n\n{body}\n")


if __name__ == "__main__":
    main()
