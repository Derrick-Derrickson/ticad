#!/usr/bin/env python3
"""Keep and check the UI design guide conformance matrix (T5.017).

Reads the rules and their check kinds from the design guide and the screens from the screen
catalogue, and keeps one matrix row per rule and screen. See docs/release/uig/README.md.

Usage: uig_matrix.py [--root DIR]          add missing rows, keeping what is filled in
       uig_matrix.py [--root DIR] --check  fail on any empty or failing cell; writes nothing
"""
import argparse
import csv
import re
import sys
from pathlib import Path

GUIDE = "docs/requirements/ui_design_guide.rst"
SCREENS = "docs/release/uig/screens.csv"
MATRIX = "docs/release/uig/matrix.csv"
COLUMNS = ("rule", "check", "screen", "status", "reason", "evidence", "task")
KINDS = ("review", "test", "lint", "measure")
STATUSES = ("pass", "fail", "not applicable")


class MatrixError(Exception):
    pass


def read_rules(path):
    """Returns {rule ID: check kinds joined by "+"} in ID order."""
    rules = {}
    # A rule is its ID on a line of its own followed by an indented block.
    for match in re.finditer(r"^(UIG-\d{3})\n((?:(?:[ \t].*)?\n)+)",
                             path.read_text(encoding="utf-8") + "\n", re.MULTILINE):
        rule, body = match.group(1), " ".join(match.group(2).split())
        # Drop the parenthesised examples, innermost first: kinds may follow them.
        check, dropped = body.partition("*Check*")[2], 1
        while dropped:
            check, dropped = re.subn(r"\([^()]*\)", "", check)
        words = re.match(r"[\s,]*((?:(?:%s)\b[\s,]*)*)" % "|".join(KINDS), check).group(1)
        kinds = re.findall(r"\w+", words)
        if not kinds:
            raise MatrixError(f"{rule}: no check kind in the guide")
        if rule in rules:
            raise MatrixError(f"{rule}: defined twice in the guide")
        rules[rule] = "+".join(kinds)
    if not rules:
        raise MatrixError(f"no rules found in {path}")
    return dict(sorted(rules.items()))


def read_screens(path):
    """Returns {screen ID: owning task}. The ID is the first column of the catalogue."""
    if not path.exists():
        return {}
    with open(path, newline="", encoding="utf-8-sig") as f:
        rows = [row for row in csv.reader(f) if any(cell.strip() for cell in row)]
    if not rows:
        return {}
    task = next((i for i, name in enumerate(rows[0]) if "task" in name.lower()), None)
    screens = {}
    for row in rows[1:]:
        screen = row[0].strip()
        if not screen or screen in screens:
            raise MatrixError(f"{path}: empty or repeated screen ID {screen!r}")
        screens[screen] = row[task].strip() if task is not None and task < len(row) else ""
    return screens


def read_matrix(path):
    # A spreadsheet may save the file with a byte order mark.
    with open(path, newline="", encoding="utf-8-sig") as f:
        reader = csv.DictReader(f)
        if tuple(reader.fieldnames or ()) != COLUMNS:
            raise MatrixError(f"{path}: the header must be {','.join(COLUMNS)}")
        rows = list(reader)
    for number, row in enumerate(rows, start=2):
        if None in row or None in row.values():
            raise MatrixError(f"{path}: row {number} does not have {len(COLUMNS)} cells")
    return rows


def expected_keys(rules, screens):
    """The (screen, rule) pairs the matrix must hold, grouped by screen. With no catalogue yet,
    each rule gets one row with an empty screen, which --check rejects."""
    return [(screen, rule) for screen in (screens or [""]) for rule in rules]


def update(rules, screens, path):
    old = {}
    for row in read_matrix(path) if path.exists() else []:
        key = (row["screen"], row["rule"])
        if key in old:
            raise MatrixError(f"{row['rule']} {row['screen']}: duplicate row; remove one")
        old[key] = row
    if not screens and any(screen for screen, _ in old):
        raise MatrixError(f"the matrix has screen rows but {SCREENS} lists no screen")
    rows = []
    for screen, rule in expected_keys(rules, screens):
        row = old.pop((screen, rule), None) or dict.fromkeys(COLUMNS, "")
        row.update(rule=rule, check=rules[rule], screen=screen)
        row["task"] = row["task"] or screens.get(screen, "")
        rows.append(row)
    for row in old.values():
        filled = [row[c] for c in ("status", "reason", "evidence") if row[c].strip()]
        if filled:
            print(f"dropped {row['rule']} {row['screen']} ({'; '.join(filled)}): "
                  "no such rule or screen", file=sys.stderr)
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, COLUMNS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    return len(rows)


def problems_in_row(row):
    status = row["status"].strip()
    if not row["screen"].strip():
        yield "screen is empty"
    if not status:
        yield "status is empty"
    elif status not in STATUSES:
        yield f"unknown status {status!r}"
    elif status == "fail":
        yield "fail"
    elif status == "pass" and not row["evidence"].strip():
        yield "pass without evidence"
    elif status == "not applicable" and not row["reason"].strip():
        yield "not applicable without a reason"
    if not row["task"].strip():
        yield "task is empty"


def check(rules, screens, path):
    """Returns one line per problem."""
    if not path.exists():
        return [f"{MATRIX} does not exist; run uig_matrix.py to create it"]
    missing = dict.fromkeys(expected_keys(rules, screens))
    seen, problems = set(), []
    for row in read_matrix(path):
        key = (row["screen"], row["rule"])
        found = []
        if key in seen:
            found.append("duplicate row")
        elif key not in missing:
            found.append("no such rule or screen")
        elif row["check"] != rules[row["rule"]]:
            found.append(f"check kind is {row['check']!r}, the guide says {rules[row['rule']]!r}")
        seen.add(key)
        missing.pop(key, None)
        found.extend(problems_in_row(row))
        problems.extend(f"{row['rule']} {row['screen']}: {problem}" for problem in found)
    problems.extend(f"{rule} {screen}: row is missing" for screen, rule in missing)
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args(argv)
    try:
        rules = read_rules(args.root / GUIDE)
        screens = read_screens(args.root / SCREENS)
        if not args.check:
            count = update(rules, screens, args.root / MATRIX)
            print(f"{MATRIX}: {count} rows, {len(rules)} rules, {len(screens)} screens")
            return 0
        problems = check(rules, screens, args.root / MATRIX)
    except (MatrixError, OSError, UnicodeError, csv.Error) as error:
        print(f"uig_matrix: {error}", file=sys.stderr)
        return 1
    for problem in problems:
        print(problem)
    print(f"uig_matrix: {len(problems)} problem(s), {len(rules)} rules, {len(screens)} screens")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
