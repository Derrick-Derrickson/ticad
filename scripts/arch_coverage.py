#!/usr/bin/env python3
"""Check that the architecture covers every requirement.

Parses the requirement sources (docs/requirements/source/*.md) and the architecture items
(``.. arch::`` directives in docs/architecture/**/*.rst) and reports:

* requirements that no architecture item satisfies (uncovered);
* IDs in a ``:satisfies:`` list that are not requirements (unknown);
* malformed items: duplicate or badly formed IDs, a missing or invalid status, no crates,
  no requirements, the same requirement listed twice, or more than --max-links requirements
  (an item that large is a catch-all, not an allocation).

Usage: arch_coverage.py [--rst FILE] [--max-links N] [--list]
  --rst FILE     also write a coverage page (per-area counts, items per requirement) for Sphinx
  --max-links N  largest number of requirements one item may satisfy (default 60)
  --list         print each item with its number of requirements
Exit status is 1 on any gap or malformed item.
"""
import argparse
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REQ_DIR = ROOT / "docs" / "requirements" / "source"
ARCH_DIR = ROOT / "docs" / "architecture"
AREAS = [
    ("UI", "Core UI and navigation"),
    ("BRD", "Board setup and placement"),
    ("RTE", "Routing and copper"),
    ("RUL", "Rules, verification and analysis"),
    ("LIB", "Libraries, 3D and data exchange"),
    ("OUT", "Outputs, documentation and release"),
]
STATUSES = {"exists", "partial", "new"}
REQ_ID = re.compile(r"REQ_[A-Z]+_[0-9]{3,4}")
ARCH_ID = re.compile(r"^ARCH_[A-Z0-9]+_[0-9]{3}$")


def read_requirements():
    """ID -> title, in file order."""
    reqs = {}
    for area, _ in AREAS:
        title = None
        for line in (REQ_DIR / f"{area.lower()}.md").read_text().splitlines():
            if line.startswith("### "):
                title = line[4:].strip()
            elif line.startswith("- ID:"):
                reqs[line.split(":", 1)[1].strip()] = title
    return reqs


def read_items():
    """Architecture items in document order: dicts of id, title, file, line and options."""
    items = []
    for path in sorted(ARCH_DIR.rglob("*.rst")):
        if "_build" in path.parts:
            continue
        lines = path.read_text().splitlines()
        i = 0
        while i < len(lines):
            m = re.match(r"^\.\. arch:: (.+)$", lines[i])
            i += 1
            if not m:
                continue
            item = {"title": m.group(1).strip(), "file": path.relative_to(ROOT), "line": i, "options": {}}
            key = None
            # Options: ":name: value" lines, a value continuing on more deeply indented lines.
            while i < len(lines) and lines[i].strip():
                o = re.match(r"^\s+:([a-z_]+):\s*(.*)$", lines[i])
                if o:
                    key = o.group(1)
                    item["options"][key] = o.group(2).strip()
                elif key:
                    item["options"][key] += " " + lines[i].strip()
                i += 1
            item["id"] = item["options"].get("id", "")
            items.append(item)
    return items


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--rst", type=Path)
    ap.add_argument("--max-links", type=int, default=60)
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args()

    reqs = read_requirements()
    items = read_items()
    errors = []
    covered = defaultdict(list)  # requirement -> item IDs
    seen = Counter(it["id"] for it in items)
    for it in items:
        where = f"{it['file']}:{it['line']}: {it['id'] or it['title']}"
        opt = it["options"]
        if not ARCH_ID.match(it["id"]):
            errors.append(f"{where}: ID is not ARCH_<COMPONENT>_<NNN>")
        if seen[it["id"]] > 1:
            errors.append(f"{where}: duplicate ID")
        if opt.get("status") not in STATUSES:
            errors.append(f"{where}: status must be one of {', '.join(sorted(STATUSES))}")
        if not opt.get("crates"):
            errors.append(f"{where}: no crates")
        raw = [s.strip() for s in opt.get("satisfies", "").split(",") if s.strip()]
        it["reqs"] = raw
        if not raw:
            errors.append(f"{where}: satisfies no requirement")
        if len(raw) > args.max_links:
            errors.append(f"{where}: satisfies {len(raw)} requirements (more than {args.max_links}): split the item")
        for r, n in Counter(raw).items():
            if n > 1:
                errors.append(f"{where}: {r} listed {n} times")
            if not REQ_ID.fullmatch(r) or r not in reqs:
                errors.append(f"{where}: unknown requirement {r}")
            else:
                covered[r].append(it["id"])

    uncovered = [r for r in reqs if r not in covered]
    for r in uncovered:
        errors.append(f"uncovered: {r} ({reqs[r]})")

    if args.list:
        for it in items:
            print(f"{it['id']:<16} {len(it['reqs']):>3}  {it['title']}")
    links = sum(len(v) for v in covered.values())
    print(f"architecture items: {len(items)}; requirements: {len(reqs)}; covered: {len(covered)}; "
          f"uncovered: {len(uncovered)}; links: {links}")
    for area, _ in AREAS:
        ids = [r for r in reqs if r.startswith(f"REQ_{area}_")]
        print(f"  {area:<4} {sum(r in covered for r in ids):>4} / {len(ids)}")
    if args.rst:
        write_rst(args.rst, reqs, items, covered)
    for e in errors:
        print(f"error: {e}", file=sys.stderr)
    return 1 if errors else 0


def write_rst(path, reqs, items, covered):
    out = [
        "Coverage",
        "========",
        "",
        ".. Generated by scripts/arch_coverage.py: do not edit.",
        "",
        "Every requirement must be satisfied by at least one architecture item;",
        "``scripts/arch_coverage.py`` fails the build and CI otherwise.",
        "",
        "By area",
        "-------",
        "",
        ".. list-table::",
        "   :header-rows: 1",
        "",
        "   * - Area",
        "     - Requirements",
        "     - Covered",
        "     - Uncovered",
        "     - Links",
        "     - Items involved",
    ]
    tot = [0, 0, 0, 0]
    for area, name in AREAS + [(None, "Total")]:
        ids = [r for r in reqs if area is None or r.startswith(f"REQ_{area}_")]
        cov = [r for r in ids if r in covered]
        links = sum(len(covered[r]) for r in cov)
        involved = len({a for r in cov for a in covered[r]})
        label = f"**{name}**" if area is None else f"{area}: {name}"
        out += [f"   * - {label}", f"     - {len(ids)}", f"     - {len(cov)}", f"     - {len(ids) - len(cov)}",
                f"     - {links}", f"     - {involved}"]
    by_status = Counter(it["options"].get("status", "?") for it in items)
    out += ["", f"{len(items)} architecture items: " +
            ", ".join(f"{by_status[s]} {s}" for s in ("exists", "partial", "new") if by_status[s]) + ".", ""]
    for area, name in AREAS:
        title = f"{area}: {name}"
        out += [title, "-" * len(title), "", ".. list-table::", "   :header-rows: 1", "   :widths: 18 40 42", "",
                "   * - Requirement", "     - Title", "     - Satisfied by"]
        for r, t in reqs.items():
            if r.startswith(f"REQ_{area}_"):
                by = ", ".join(f":need:`{a}`" for a in covered.get(r, [])) or "**none**"
                out += [f"   * - :need:`{r}`", f"     - {t}", f"     - {by}"]
        out.append("")
    path.write_text("\n".join(out))


if __name__ == "__main__":
    sys.exit(main())
