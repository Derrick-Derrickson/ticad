#!/usr/bin/env python3
"""Mirror the open tasks of docs/plan/PLAN.md as GitHub issues, so contributors can pick one up.

Usage (from the repository root, with an authenticated `gh`):
  scripts/plan_issues.py plan              list what would be created, closed and relabelled
  scripts/plan_issues.py labels            create the labels and stage milestones
  scripts/plan_issues.py create [--max N]  create the missing issues, dependencies first
  scripts/plan_issues.py sync              close issues of merged tasks; refresh the "ready" label
  scripts/plan_issues.py claimed           print the IDs of tasks someone has claimed (assigned, or
                                           an open pull request closes the issue): agents skip them
  scripts/plan_issues.py project           create the "ticad plan" project board if needed, add every
                                           open task to it and set its Status: Todo, In progress
                                           (assigned or maintainer-owned), In review (an open pull
                                           request closes it), Done (closed). The board is made
                                           public. Run it after merges: it is not automatic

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


UPSTREAM = "Derrick-Derrickson/ticad"


def repo():
    """The upstream repository, also from a fork's clone (set $PLAN_REPO to use another)."""
    return os.environ.get("PLAN_REPO", UPSTREAM)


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


PROJECT_TITLE = "ticad plan"
STATUS_OPTIONS = [  # (name, colour, description); GitHub's default Status field, plus In review
    ("Todo", "GRAY", "Free to pick up"),
    ("In progress", "YELLOW", "Claimed: assigned, or being done by the maintainers"),
    ("In review", "BLUE", "A pull request is open"),
    ("Done", "GREEN", "Merged"),
]
PROJECT_PAUSE_S = 1.0


def gql(query, **variables):
    args = ["api", "graphql", "-f", f"query={query}"]
    for k, v in variables.items():
        args += ["-F" if isinstance(v, int) else "-f", f"{k}={v}"]
    return gh_json(*args)["data"]


def ensure_project(rp):
    owner, name = rp.split("/")
    d = gql("""query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) {
        id owner { id ... on User { projectsV2(first: 100) { nodes { id title url public } } }
                       ... on Organization { projectsV2(first: 100) { nodes { id title url public } } } } } }""",
            owner=owner, name=name)["repository"]
    for p in d["owner"]["projectsV2"]["nodes"]:
        if p["title"] == PROJECT_TITLE:
            return make_public(p)
    p = gql("""mutation($owner: ID!, $repo: ID!, $title: String!) { createProjectV2(input: {
        ownerId: $owner, repositoryId: $repo, title: $title }) { projectV2 { id title url } } }""",
            owner=d["owner"]["id"], repo=d["id"], title=PROJECT_TITLE)["createProjectV2"]["projectV2"]
    print("created project", p["url"])
    return make_public(p)


def make_public(p):
    """Contributors are sent to the board to find a free task, so it must be visible to them."""
    if not p.get("public"):
        gql("""mutation($p: ID!) { updateProjectV2(input: { projectId: $p, public: true }) {
            projectV2 { id } } }""", p=p["id"])
        print("made project public", p["url"])
    return p


def status_field(project_id):
    fields = gql("""query($id: ID!) { node(id: $id) { ... on ProjectV2 { fields(first: 50) { nodes {
        ... on ProjectV2SingleSelectField { id name options { id name } } } } } } }""",
                 id=project_id)["node"]["fields"]["nodes"]
    f = next(f for f in fields if f and f.get("name") == "Status")
    if [o["name"] for o in f["options"]] != [n for n, _, _ in STATUS_OPTIONS]:
        opts = ", ".join(f'{{name: {json.dumps(n)}, color: {c}, description: {json.dumps(d)}}}'
                         for n, c, d in STATUS_OPTIONS)
        f = gql(f"""mutation($field: ID!) {{ updateProjectV2Field(input: {{ fieldId: $field,
            singleSelectOptions: [{opts}] }}) {{ projectV2Field {{ ... on ProjectV2SingleSelectField {{
            id name options {{ id name }} }} }} }} }}""", field=f["id"])["updateProjectV2Field"]["projectV2Field"]
        print("status options", [o["name"] for o in f["options"]])
    return f["id"], {o["name"]: o["id"] for o in f["options"]}


PROJECT_ISSUES_QUERY = """
query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(labels: ["plan task"], states: [OPEN, CLOSED], first: 100, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes {
        id number title state
        assignees { totalCount }
        labels(first: 30) { nodes { name } }
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
        projectItems(first: 10) { nodes { id project { id } fieldValueByName(name: "Status") {
          ... on ProjectV2ItemFieldSingleSelectValue { name } } } }
      }
    }
  }
}"""


def wanted_status(n):
    if n["state"] == "CLOSED":
        return "Done"
    if n["closedByPullRequestsReferences"]["totalCount"]:
        return "In review"
    if n["assignees"]["totalCount"] or any(l["name"] == "in progress: maintainer" for l in n["labels"]["nodes"]):
        return "In progress"
    return "Todo"


def sync_project(rp):
    p = ensure_project(rp)
    field, options = status_field(p["id"])
    owner, name = rp.split("/")
    after, added, moved = None, 0, 0
    while True:
        v = {"owner": owner, "name": name}
        if after:
            v["after"] = after
        page = gql(PROJECT_ISSUES_QUERY, **v)["repository"]["issues"]
        for n in page["nodes"]:
            item = next((i for i in n["projectItems"]["nodes"] if i["project"]["id"] == p["id"]), None)
            if item is None and n["state"] == "CLOSED":
                continue  # a task closed before it reached the board stays off it
            if item is None:
                item_id = gql("""mutation($p: ID!, $c: ID!) { addProjectV2ItemById(input: {
                    projectId: $p, contentId: $c }) { item { id } } }""", p=p["id"], c=n["id"])["addProjectV2ItemById"]["item"]["id"]
                have, added = None, added + 1
                time.sleep(PROJECT_PAUSE_S)
            else:
                item_id, have = item["id"], (item["fieldValueByName"] or {}).get("name")
            want = wanted_status(n)
            if have != want:
                gql("""mutation($p: ID!, $i: ID!, $f: ID!, $o: String!) { updateProjectV2ItemFieldValue(
                    input: { projectId: $p, itemId: $i, fieldId: $f, value: { singleSelectOptionId: $o } }) {
                    projectV2Item { id } } }""", p=p["id"], i=item_id, f=field, o=options[want])
                moved += 1
                time.sleep(PROJECT_PAUSE_S)
        if not page["pageInfo"]["hasNextPage"]:
            break
        after = page["pageInfo"]["endCursor"]
    print(f"project {p['url']}: {added} added, {moved} status changes")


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
    if cmd == "project":
        sync_project(repo())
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
                if ready:
                    sh("gh", "api", "-X", "POST", f"repos/{rp}/issues/{i['number']}/labels", "-f", "labels[]=ready")
                else:
                    sh("gh", "api", "-X", "DELETE", f"repos/{rp}/issues/{i['number']}/labels/ready")
                print("ready" if ready else "not ready", tid)
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main()
