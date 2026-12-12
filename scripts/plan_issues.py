#!/usr/bin/env python3
"""Mirror the open tasks of docs/plan/PLAN.md as GitHub issues, so contributors can pick one up.

Usage (from the repository root, with an authenticated `gh`):
  scripts/plan_issues.py plan              list what would be created, closed and relabelled
  scripts/plan_issues.py labels            create the labels and stage milestones
  scripts/plan_issues.py create [--max N]  create the missing issues, dependencies first
  scripts/plan_issues.py sync              close issues of merged tasks; refresh the "ready" label
  scripts/plan_issues.py claimed           print the IDs of tasks someone has claimed (assigned, or
                                           an open pull request closes the issue): agents skip them

A task is done when a commit subject on the checked-out branch (or $PLAN_REF) starts with its ID ("T3.101 ..."
or "Merge T3.101"). An issue is found again by the task ID at the start of its title, so every
command can be rerun safely. GitHub limits how fast issues can be created; `create` waits
between issues and can be stopped and rerun.
"""
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "docs/plan/PLAN.md"
STAGES = ROOT / "docs/plan/stages"
BLOB = "https://github.com/{repo}/blob/main/{path}"
CREATE_PAUSE_S = 7.5
MAINTAINER_STAGES = {"2"}  # the agent waves are finishing these

LABELS = {
    "plan task": ("1d76db", "A task from docs/plan/PLAN.md"),
    "ready": ("0e8a16", "Every task this one depends on is merged"),
    "in progress: maintainer": ("fbca04", "Being done by the maintainers; please pick another task"),
    "size S": ("c5def5", "One module, roughly 300 changed lines or fewer"),
    "size M": ("bfd4f2", "One crate, roughly 800 changed lines or fewer"),
}
STAGE_TITLES = {
    "1": "Stage 1: Foundation",
    "2": "Stage 2: Usable editor",
    "3": "Stage 3: Professional layout",
    "4": "Stage 4: Manufacturing, exchange and collaboration",
    "5": "Stage 5: Completion and polish",
}


def sh(*args, input=None):
    r = subprocess.run(args, capture_output=True, text=True, input=input, cwd=ROOT)
    if r.returncode != 0:
        raise RuntimeError(f"{' '.join(args[:4])}...: {r.stderr.strip()}")
    return r.stdout


def gh_json(*args):
    return json.loads(sh("gh", *args))


def repo():
    return gh_json("repo", "view", "--json", "nameWithOwner")["nameWithOwner"]


def parse_plan():
    """Tasks in plan order: id, title, size, stage, wave, depends, fields (raw markdown)."""
    tasks, stage, wave, cur = [], None, None, None
    for line in PLAN.read_text().splitlines():
        m = re.match(r"^## Stage (\d)", line)
        if m:
            stage, wave = m.group(1), None
        m = re.match(r"^### (Wave \d+)", line)
        if m:
            wave = m.group(1)
        m = re.match(r"^#### (T\d\.\d+) (.*?)\s*\[([SM])\]\s*$", line)
        if m:
            cur = {"id": m.group(1), "title": m.group(2), "size": m.group(3), "stage": stage,
                   "wave": wave, "anchor": slug(line[5:]), "lines": []}
            tasks.append(cur)
            continue
        if line.startswith("#"):
            cur = None
        elif cur is not None:
            cur["lines"].append(line)
    # Link each task to its stage file: PLAN.md is too large for GitHub to render.
    where = {}
    for f in sorted(STAGES.glob("*.md")):
        for m in re.finditer(r"^#### (T\d\.\d+) ", f.read_text(), re.M):
            where[m.group(1)] = f.relative_to(ROOT).as_posix()
    for t in tasks:
        t["source"] = where.get(t["id"], PLAN.relative_to(ROOT).as_posix())
        text = "\n".join(t["lines"]).strip()
        t["text"] = text
        dep = re.search(r"^- Depends on:(.*?)(?=^- [A-Z][A-Za-z ]+:|\Z)", text, re.M | re.S)
        t["depends"] = re.findall(r"T\d\.\d+", dep.group(1)) if dep else []
        files = re.search(r"^- Files:(.*?)(?=^- [A-Z][A-Za-z ]+:|\Z)", text, re.M | re.S)
        t["crates"] = sorted(set(re.findall(r"(?:crates|apps)/([\w-]+)", files.group(1)))) if files else []
    return tasks


def slug(heading):
    s = heading.strip().lower()
    s = re.sub(r"[^\w\- ]", "", s)
    return s.replace(" ", "-")


def done_ids():
    # PLAN_REF picks the branch whose history says what is merged (default: the checked-out one).
    subjects = sh("git", "log", "--format=%s", os.environ.get("PLAN_REF", "HEAD"))
    return set(re.findall(r"^(?:Merge )?(T\d\.\d+)\b", subjects, re.M))


def guard_mentions(md):
    """Wrap @words that are outside code spans in backticks, so no GitHub user is notified."""
    out = []
    for line in md.split("\n"):
        parts = line.split("`")
        for i in range(0, len(parts), 2):  # even parts are outside code spans
            parts[i] = re.sub(r"(?<![\w`])@([\w.\-/]+)", r"`@\1`", parts[i])
        out.append("`".join(parts))
    return "\n".join(out)


def body(t, numbers, done, rp):
    def ref(d):
        if d in done:
            return f"{d} (merged)"
        return f"#{numbers[d]}" if d in numbers else d

    text = t["text"]
    dep_line = "- Depends on: " + (", ".join(ref(d) for d in t["depends"]) if t["depends"] else "none")
    text = re.sub(r"^- Depends on:.*?(?=^- [A-Z][A-Za-z ]+:|\Z)", dep_line + "\n", text, count=1, flags=re.M | re.S)
    head = (f"Plan task **{t['id']}**, {STAGE_TITLES[t['stage']]}, {t['wave'] or 'gate'}, size {t['size']}. "
            f"Source: [{t['source']}]({BLOB.format(repo=rp, path=t['source'])}#{t['anchor']}).\n\n")
    foot = ("\n\n---\nTo work on this, comment here to claim it, then open a pull request that says "
            f"`Closes #<this issue>`. See [CONTRIBUTING.md](https://github.com/{rp}/blob/main/CONTRIBUTING.md). "
            "Tasks marked *in progress: maintainer* are being done already.")
    return guard_mentions(head + text + foot)


def labels_for(t, done):
    ls = ["plan task", f"stage {t['stage']}", f"size {t['size']}"] + [f"crate: {c}" for c in t["crates"]]
    if t["stage"] in MAINTAINER_STAGES:
        ls.append("in progress: maintainer")
    elif all(d in done for d in t["depends"]):
        ls.append("ready")
    return ls


def existing_issues():
    issues = gh_json("issue", "list", "--label", "plan task", "--state", "all", "--limit", "5000",
                     "--json", "number,title,state,labels")
    out = {}
    for i in issues:
        m = re.match(r"(T\d\.\d+) ", i["title"])
        if m:
            out[m.group(1)] = i
    return out


CLAIMED_QUERY = """
query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(labels: ["plan task"], states: OPEN, first: 100, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes {
        title
        assignees { totalCount }
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
      }
    }
  }
}"""


def claimed_ids():
    owner, name = repo().split("/")
    out, after = [], None
    while True:
        args = ["api", "graphql", "-f", f"query={CLAIMED_QUERY}", "-F", f"owner={owner}", "-F", f"name={name}"]
        if after:
            args += ["-F", f"after={after}"]
        page = gh_json(*args)["data"]["repository"]["issues"]
        for n in page["nodes"]:
            m = re.match(r"(T\d\.\d+) ", n["title"])
            if m and (n["assignees"]["totalCount"] or n["closedByPullRequestsReferences"]["totalCount"]):
                out.append(m.group(1))
        if not page["pageInfo"]["hasNextPage"]:
            return out
        after = page["pageInfo"]["endCursor"]


def topo(tasks):
    by_id = {t["id"]: t for t in tasks}
    seen, order = set(), []

    def visit(t, stack=()):
        if t["id"] in seen or t["id"] in stack:
            return
        for d in t["depends"]:
            if d in by_id:
                visit(by_id[d], stack + (t["id"],))
        seen.add(t["id"])
        order.append(t)

    for t in tasks:
        visit(t)
    return order


def ensure_labels(tasks):
    have = {l["name"] for l in gh_json("label", "list", "--limit", "500", "--json", "name")}
    want = dict(LABELS)
    for s in STAGE_TITLES:
        want[f"stage {s}"] = ("5319e7", STAGE_TITLES[s])
    for c in sorted({c for t in tasks for c in t["crates"]}):
        want[f"crate: {c}"] = ("ededed", f"Touches {c}")
    for name, (color, desc) in want.items():
        if name not in have:
            sh("gh", "label", "create", name, "--color", color, "--description", desc)
            print("label", name)
    rp = repo()
    have_ms = {m["title"] for m in gh_json("api", f"repos/{rp}/milestones?state=all&per_page=100")}
    for title in STAGE_TITLES.values():
        if title not in have_ms:
            sh("gh", "api", f"repos/{rp}/milestones", "-f", f"title={title}")
            print("milestone", title)


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "plan"
    tasks = parse_plan()
    done = done_ids()
    open_tasks = [t for t in tasks if t["id"] not in done]
    if cmd == "claimed":
        print("\n".join(claimed_ids()))
        return
    if cmd == "labels":
        ensure_labels(open_tasks)
        return
    have = existing_issues()
    to_create = [t for t in topo(open_tasks) if t["id"] not in have]
    to_close = [(tid, i) for tid, i in have.items() if tid in done and i["state"] == "OPEN"]
    if cmd == "plan":
        print(f"{len(tasks)} tasks, {len(done & {t['id'] for t in tasks})} done, {len(open_tasks)} open")
        print(f"{len(have)} issues exist; {len(to_create)} to create; {len(to_close)} to close")
        for t in to_create[:5]:
            print(" ", t["id"], t["title"], labels_for(t, done))
        return
    rp = repo()
    numbers = {tid: i["number"] for tid, i in have.items()}
    if cmd == "create":
        limit = int(sys.argv[sys.argv.index("--max") + 1]) if "--max" in sys.argv else len(to_create)
        for t in to_create[:limit]:
            args = ["gh", "issue", "create", "--title", f"{t['id']} {t['title']} [{t['size']}]",
                    "--body-file", "-", "--milestone", STAGE_TITLES[t["stage"]]]
            for l in labels_for(t, done):
                args += ["--label", l]
            for attempt in range(5):
                try:
                    url = sh(*args, input=body(t, numbers, done, rp)).strip()
                    break
                except RuntimeError as e:
                    if attempt == 4:
                        raise
                    print("retry", t["id"], e, file=sys.stderr)
                    time.sleep(60 * (attempt + 1))
            numbers[t["id"]] = int(url.rsplit("/", 1)[1])
            print(t["id"], url, flush=True)
            time.sleep(CREATE_PAUSE_S)
        return
    if cmd == "sync":
        for tid, i in to_close:
            sh("gh", "issue", "close", str(i["number"]), "--reason", "completed",
               "--comment", f"{tid} is merged.")
            print("closed", tid, i["number"])
        by_id = {t["id"]: t for t in open_tasks}
        for tid, i in have.items():
            t = by_id.get(tid)
            if t is None or i["state"] != "OPEN" or t["stage"] in MAINTAINER_STAGES:
                continue
            ready = all(d in done for d in t["depends"])
            has = any(l["name"] == "ready" for l in i["labels"])
            if ready != has:
                sh("gh", "issue", "edit", str(i["number"]), "--add-label" if ready else "--remove-label", "ready")
                print("ready" if ready else "not ready", tid)
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main()
