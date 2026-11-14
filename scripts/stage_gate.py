#!/usr/bin/env python3
"""Stage gate: report pass / fail / missing / not measured for every requirement of stages 1..N.

Usage: stage_gate.py N [--reqs FILE] [--list] [--only REQ_ID] [--no-run]

Requirements come from docs/plan/stages.csv. Tests are found by tag: `// req: REQ_XXX_NNN[, ...]`
on the line directly above `#[test]` under crates/ and apps/, and `# req: REQ_XXX_NNN` directly
above `def test_...` under scripts/. `cargo test --workspace --no-fail-fast` runs once (and the
Python unittest files under scripts/, if any tagged test needs them); a requirement passes only
when every test tagged with it ran and passed. Ignored, filtered-out and not-compiled tests count
as missing.

tests/req_checks.toml maps a requirement to a shell command for checks that are not Rust tests:
exit 0 pass, exit 77 not measured (reported, never a pass), anything else fail.

--reqs FILE   restrict report and exit status to the IDs in FILE (one per line); an ID that is not
              allocated to stages 1..N is an error
--list        print the tagged tests per requirement and exit 0, without running anything
--only ID     report only this requirement
--no-run      do not run tests; tagged requirements show "not run" and the exit status is 1

A `// req:` line that attaches to no test, an ambiguous tagged test name, an empty requirement set
and --only with an ID outside the set are errors.

Exit status: 0 all pass, 1 otherwise, 2 for usage, tag or empty-set errors.
Test hooks: --root DIR, --stages-csv FILE, --test-cmd CMD (replaces the cargo command; must print
cargo-style result lines), --python-test-cmd CMD.
"""
import argparse
import csv
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOT_MEASURED_STATUS = 77
RS_TAG = re.compile(r"^\s*//\s*req:\s*(.*?)\s*$")
PY_TAG = re.compile(r"^\s*#\s*req:\s*(.*?)\s*$")
RS_ATTR = re.compile(r"^\s*#\[test\]\s*$")
RS_FN = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)")
PY_FN = re.compile(r"^\s*def\s+(test_\w+)")
CARGO_LINE = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)\b")
UNITTEST_HEAD = re.compile(r"^(test_\w+) \(([\w.]+)\)(.*)$")
UNITTEST_RESULT = re.compile(r" \.\.\. (.*?)\s*$")


class GateError(Exception):
    pass


def load_stages(path):
    with open(path, newline="") as f:
        return {r["requirement"]: int(r["stage"]) for r in csv.DictReader(f)}


def parse_ids(text, where, known):
    ids = [t for t in re.split(r"[,\s]+", text) if t]
    if not ids:
        raise GateError(f"{where}: empty req tag")
    for i in ids:
        if i not in known:
            raise GateError(f"{where}: unknown requirement {i!r} (not in stages.csv)")
    return ids


def scan_file(path, tag_re, attr_re, fn_re, known, rel):
    """Return (tagged, fn_names): [(test_name, [ids])] for each tag directly above a test, and every
    function name defined in the file. A tag that attaches to no test is a GateError."""
    lines = path.read_text(errors="replace").splitlines()
    tagged = []
    for n, line in enumerate(lines):
        m = tag_re.match(line)
        if not m:
            continue
        where = f"{rel}:{n + 1}"
        nxt = n + 1
        fm = None
        if nxt < len(lines):
            if attr_re is None:
                fm = fn_re.match(lines[nxt])
            elif attr_re.match(lines[nxt]):
                nxt += 1
                while nxt < len(lines) and lines[nxt].lstrip().startswith("#["):
                    nxt += 1
                fm = fn_re.match(lines[nxt]) if nxt < len(lines) else None
        if not fm:
            raise GateError(f"{where}: req tag is not directly above a test (a blank line, another "
                            "comment or attribute in between, or no test follows)")
        tagged.append((fm.group(1), parse_ids(m.group(1), where, known)))
    names = [fm.group(1) for fm in (fn_re.match(x) for x in lines) if fm]
    return tagged, names


def scan_tags(root, known):
    """Return (rust, python): dict test name -> set of ids, per language. Results are keyed by bare
    function name, so a tagged name that is defined more than once in the scanned files is
    ambiguous and is a GateError."""
    out = []
    for lang, tops, glob, tag_re, attr_re, fn_re in (
            ("rust", ("crates", "apps"), "*.rs", RS_TAG, RS_ATTR, RS_FN),
            ("python", ("scripts",), "*.py", PY_TAG, None, PY_FN)):
        tags, defs, files = {}, {}, {}
        for top in tops:
            base = root / top
            for p in sorted(base.rglob(glob)) if base.is_dir() else []:
                rel = str(p.relative_to(root))
                tagged, names = scan_file(p, tag_re, attr_re, fn_re, known, rel)
                for name, ids in tagged:
                    tags.setdefault(name, set()).update(ids)
                    files.setdefault(name, set()).add(rel)
                for name in names:
                    defs[name] = defs.get(name, 0) + 1
        for name in tags:
            if defs.get(name, 0) > 1:
                raise GateError(f"{lang} test name {name!r} is ambiguous: defined {defs[name]} times "
                                f"(tagged in {', '.join(sorted(files[name]))}); results are matched by "
                                "bare function name, so rename it to be unique")
        out.append(tags)
    return out[0], out[1]


def run(cmd, root):
    return subprocess.run(cmd, shell=True, cwd=root, capture_output=True, text=True, errors="replace")


def parse_cargo(output):
    """name (last path component) -> list of outcomes (ok / FAILED / ignored)."""
    res = {}
    for line in output.splitlines():
        m = CARGO_LINE.match(line)
        if m:
            res.setdefault(m.group(1).rsplit("::", 1)[-1], []).append(m.group(2))
    return res


def parse_unittest(output):
    """name -> outcomes. Handles `test_x (m.C.test_x) ... ok` and the two-line form unittest prints
    when the test has a docstring (`test_x (m.C.test_x)` then `First doc line ... ok`)."""
    res = {}
    pending = None
    for line in output.splitlines():
        h = UNITTEST_HEAD.match(line)
        if h:
            pending, rest = h.group(1), h.group(3)
            line = rest if UNITTEST_RESULT.search(rest) else ""
        if pending is None:
            continue
        m = UNITTEST_RESULT.search(line)
        if m:
            word = m.group(1)
            out = "ok" if word == "ok" else ("ignored" if word.startswith("skipped") else "FAILED")
            res.setdefault(pending, []).append(out)
            pending = None
    return res


def report_command_failure(label, cmd, proc, results):
    """A failing run that produced no result line is a broken build or command, not failing tests."""
    if proc.returncode != 0 and not results:
        tail = "\n".join(proc.stderr.strip().splitlines()[-15:])
        print(f"stage_gate: {label} `{cmd}` exited with status {proc.returncode} and reported no "
              f"test results; stderr tail:\n{tail}", file=sys.stderr)


def test_state(name, results):
    """pass only if the test ran at least once and every run passed."""
    outs = results.get(name)
    if not outs or "ignored" in outs:
        return "missing"
    return "pass" if all(o == "ok" for o in outs) else "fail"


test_state.__test__ = False  # not a test, whatever its name says


def combine(states):
    for s in ("fail", "missing", "not measured", "not run"):
        if s in states:
            return s
    return "pass" if states else "missing"


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("stage", type=int)
    ap.add_argument("--reqs")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--only")
    ap.add_argument("--no-run", action="store_true")
    ap.add_argument("--root", default=str(ROOT))
    ap.add_argument("--stages-csv")
    ap.add_argument("--test-cmd", default="cargo test --workspace --no-fail-fast")
    ap.add_argument("--python-test-cmd", default="python3 -m unittest discover -s scripts -p 'test_*.py' -v")
    a = ap.parse_args(argv)
    root = Path(a.root)
    try:
        stages = load_stages(a.stages_csv or root / "docs/plan/stages.csv")
        wanted = sorted(r for r, s in stages.items() if s <= a.stage)
        if a.reqs:
            lines = Path(a.reqs).read_text().splitlines()
            listed = [x.strip() for x in lines if x.strip() and not x.strip().startswith("#")]
            for r in listed:
                if r not in stages:
                    raise GateError(f"{a.reqs}: unknown requirement {r}")
                if stages[r] > a.stage:
                    raise GateError(f"{a.reqs}: {r} is allocated to stage {stages[r]}, after stage {a.stage}")
            wanted = sorted(set(listed))
        if a.only:
            if a.only not in stages:
                raise GateError(f"--only: unknown requirement {a.only}")
            if a.only not in wanted:
                raise GateError(f"--only: {a.only} is not in the requirement set "
                                f"(stages 1..{a.stage}{', restricted by --reqs' if a.reqs else ''})")
            wanted = [a.only]
        if not wanted:
            raise GateError(f"no requirements to check (stage {a.stage}"
                            f"{', ' + a.reqs if a.reqs else ''}): a gate that checked nothing cannot pass")
        rust, python = scan_tags(root, stages)
        checks = {}
        ck = root / "tests/req_checks.toml"
        if ck.is_file():
            for rid, ent in tomllib.loads(ck.read_text()).items():
                if rid not in stages:
                    raise GateError(f"tests/req_checks.toml: unknown requirement {rid} (not in stages.csv)")
                if not isinstance(ent, dict) or not isinstance(ent.get("command"), str):
                    raise GateError(f"tests/req_checks.toml: [{rid}] needs a command string")
                checks[rid] = ent["command"]
    except (GateError, OSError, tomllib.TOMLDecodeError) as e:
        print(f"stage_gate: {e}", file=sys.stderr)
        return 2

    tests_of = {}  # req -> set of (kind, name)
    for kind, table in (("rust", rust), ("python", python)):
        for name, ids in table.items():
            for i in ids:
                tests_of.setdefault(i, set()).add((kind, name))

    if a.list:
        for r in wanted:
            names = sorted(n for _, n in tests_of.get(r, ()))
            extra = f" [check: {checks[r]}]" if r in checks else ""
            print(f"{r}  {', '.join(names) if names else '-'}{extra}")
        return 0

    kinds = {k for r in wanted for k, _ in tests_of.get(r, ())}
    rres, pres = {}, {}
    if not a.no_run:
        if "rust" in kinds:
            p = run(a.test_cmd, root)
            rres = parse_cargo(p.stdout + "\n" + p.stderr)
            report_command_failure("test command", a.test_cmd, p, rres)
        if "python" in kinds:
            p = run(a.python_test_cmd, root)
            pres = parse_unittest(p.stdout + "\n" + p.stderr)
            report_command_failure("python test command", a.python_test_cmd, p, pres)

    ok_all = True
    counts = {}
    for r in wanted:
        states, names = [], []
        for kind, name in sorted(tests_of.get(r, ()), key=lambda t: t[1]):
            names.append(name)
            if a.no_run:
                states.append("not run")
            else:
                states.append(test_state(name, rres if kind == "rust" else pres))
        if r in checks:
            names.append("check")
            if a.no_run:
                states.append("not run")
            else:
                rc = run(checks[r], root).returncode
                states.append("pass" if rc == 0 else "not measured" if rc == NOT_MEASURED_STATUS else "fail")
        state = combine(states)
        counts[state] = counts.get(state, 0) + 1
        ok_all &= state == "pass"
        print(f"{r:<16}{state:<13}{', '.join(names) if names else '-'}")
    print("summary: " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())) + f" of {len(wanted)}")
    return 0 if ok_all else 1


if __name__ == "__main__":
    sys.exit(main())
