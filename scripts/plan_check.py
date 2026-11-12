#!/usr/bin/env python3
"""Check the project plan (docs/plan) against the stage allocation.

Usage: plan_check.py [FILE.md ...]   (default: docs/plan/PLAN.md)
       plan_check.py --reqs LIST.txt docs/plan/stages/stage2a.md   (check one part: coverage of the
                                                                    requirement IDs listed in LIST.txt)

Checks: every task has the required fields in order; sizes are S or M; every requirement named
exists and belongs to the task's stage; dependencies name existing tasks of the same stage that
come earlier (an earlier wave), so there are no cycles; every requirement of the checked stages is
covered by at least one task. Exit 1 on any problem.

Task format (see docs/plan/PLAN.md, "Task format"):

    #### T2.114 Grid snapping to pads and track ends [S]
    - Requirements: REQ_UI_041, REQ_UI_043        (or "none (infrastructure)")
    - Architecture: ARCH_UI_007
    - Depends on: T2.101, T2.102                  (or "none")
    - Files: ...
    - Do: ...
    - Tests: ...
    - Review focus: ...
"""
import csv
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIELDS = ["Requirements", "Architecture", "Depends on", "Files", "Do", "Tests", "Review focus"]
HEAD = re.compile(r"^#### (T(\d)\.(\d{3})) (.+?) \[(S|M)\]\s*$")
WAVE = re.compile(r"^### Wave (\d+)\b")


def load_alloc():
    alloc = {}
    with open(ROOT / "docs/plan/stages.csv") as f:
        for row in csv.DictReader(f):
            alloc[row["requirement"]] = (int(row["stage"]), row["architecture_items"].split(","))
    return alloc


def arch_ids():
    ids = set()
    for f in (ROOT / "docs/architecture/items").glob("*.rst"):
        ids |= set(re.findall(r":id: (ARCH_[A-Z0-9]+_\d{3})", f.read_text()))
    return ids


def parse(path):
    tasks, errs, cur, wave, fence = [], [], None, 0, False
    for n, line in enumerate(path.read_text().splitlines(), 1):
        if line.lstrip().startswith("```"):
            fence = not fence
            continue
        if fence:
            continue
        m = WAVE.match(line)
        if m:
            wave = int(m.group(1))
            cur = None
            continue
        if line.startswith("#### "):
            m = HEAD.match(line)
            if not m:
                errs.append(f"{path}:{n}: bad task heading (want '#### T<stage>.<NNN> Title [S|M]'): {line!r}")
                cur = None
                continue
            cur = {"id": m.group(1), "stage": int(m.group(2)), "title": m.group(4), "size": m.group(5),
                   "wave": wave, "line": n, "file": path, "f": {}, "order": []}
            tasks.append(cur)
            continue
        if line.startswith("#"):
            cur = None
            continue
        if cur is not None:
            m = re.match(r"^- ([A-Za-z ]+): (.*)$", line)
            if m and m.group(1) in FIELDS:
                cur["f"][m.group(1)] = m.group(2).strip()
                cur["order"].append(m.group(1))
            elif line.startswith("  ") and cur["order"]:
                cur["f"][cur["order"][-1]] += " " + line.strip()
    return tasks, errs


def main():
    args = sys.argv[1:]
    only = None
    if args[:1] == ["--reqs"]:
        only = set(Path(args[1]).read_text().split())
        args = args[2:]
    files = [Path(a) for a in args] or [ROOT / "docs/plan/PLAN.md"]
    alloc, archs = load_alloc(), arch_ids()
    tasks, errs = [], []
    for f in files:
        t, e = parse(f)
        tasks += t
        errs += e
    byid = {}
    for t in tasks:
        at = f"{t['file']}:{t['line']} {t['id']}"
        if t["id"] in byid:
            errs.append(f"{at}: duplicate task ID")
        byid[t["id"]] = t
        if t["order"] != FIELDS:
            errs.append(f"{at}: fields must be {', '.join(FIELDS)} in order (got {', '.join(t['order'])})")
        if t["wave"] < 1:
            errs.append(f"{at}: task outside a '### Wave N' section")
        req = t["f"].get("Requirements", "")
        t["reqs"] = re.findall(r"REQ_[A-Z]+_\d{3}", req)
        if not t["reqs"] and "infrastructure" not in req:
            errs.append(f"{at}: no requirements and not marked 'none (infrastructure)'")
        for r in t["reqs"]:
            if r not in alloc:
                errs.append(f"{at}: unknown requirement {r}")
            elif alloc[r][0] != t["stage"]:
                errs.append(f"{at}: {r} belongs to stage {alloc[r][0]}, not {t['stage']}")
        for a in re.findall(r"ARCH_[A-Z0-9]+_\d{3}", t["f"].get("Architecture", "")):
            if a not in archs:
                errs.append(f"{at}: unknown architecture item {a}")
        if not t["f"].get("Tests", "").strip():
            errs.append(f"{at}: no tests named")
    for t in tasks:
        at = f"{t['file']}:{t['line']} {t['id']}"
        for d in re.findall(r"T\d\.\d{3}", t["f"].get("Depends on", "")):
            if d not in byid:
                errs.append(f"{at}: depends on unknown task {d}")
                continue
            dt = byid[d]
            if dt["stage"] != t["stage"]:
                errs.append(f"{at}: depends on {d} in another stage (earlier stages are complete by entry)")
            elif dt["wave"] >= t["wave"]:
                errs.append(f"{at}: depends on {d} in wave {dt['wave']}, not an earlier wave than {t['wave']}")
    covered = {r for t in tasks for r in t["reqs"]}
    want = only if only is not None else set(alloc)
    for r in sorted(want):
        if r not in covered:
            errs.append(f"uncovered: {r} (stage {alloc[r][0]})")
    for e in errs:
        print(e)
    by = {}
    for t in tasks:
        k = t["stage"]
        by.setdefault(k, {"S": 0, "M": 0, "waves": {}})
        by[k][t["size"]] += 1
        by[k]["waves"][t["wave"]] = by[k]["waves"].get(t["wave"], 0) + 1
    for k, v in sorted(by.items()):
        w = v["waves"]
        print(f"stage {k}: {v['S'] + v['M']} tasks (S {v['S']}, M {v['M']}), {len(w)} waves, widest {max(w.values())}",
              file=sys.stderr)
    print(f"{len(tasks)} tasks; requirements covered {len(covered & want)}/{len(want)}; "
          f"{len(errs)} problem(s)", file=sys.stderr)
    sys.exit(1 if errs else 0)


if __name__ == "__main__":
    main()
