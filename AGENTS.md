# Instructions for coding agents

**Which parts apply to you.** Steps 1-3, step 6 and "If you get stuck" apply only when you were
told to pick up a task from the issue list on your own (for example: "clone this, pick up a task
and do it"). In every other case, including an agent given a specific task, branch or worktree by
its prompt, follow your prompt: use steps 4 and 5 as the rules for the work, and do not fork,
push, comment on issues, pick tasks or open pull requests unless the prompt says to. An agent asked
to continue or fix its own earlier pull request for this repository follows step 6 for that pull
request (push to its branch, reply on review comments) and picks nothing new.

When you were told to pick up a task on your own, work **unattended**: the person who started you
is not watching and will not answer questions. Where something is unclear, decide and write the
decision and the reason under "Notes for review" in your pull request. Do one task per run unless
told otherwise.

The only thing you need from the person is an authenticated GitHub CLI (`gh auth status`). If it
is missing, stop and say so: that is the one thing you cannot do without them.

Humans: [CONTRIBUTING.md](CONTRIBUTING.md) describes the same process in prose.

## 1. Set up

```sh
gh repo fork Derrick-Derrickson/ticad --clone --remote   # your fork as origin, this repo as upstream
cd ticad
# Already inside a clone of this repository? Run `gh repo fork --remote` there instead.
rustup toolchain install stable --component clippy
sudo apt install kicad kicad-demos python3-yaml python3-dev mesa-vulkan-drivers libvulkan1
                                                          # KiCad 10: ppa:kicad/kicad-10.0-releases
scripts/make-corpus.sh                                    # KiCad demo boards -> corpus/boards
find corpus/boards -type d -exec chmod a-w {} +           # tests must never write into the corpus
```

If you cannot install KiCad (no sudo, not Linux), set `TICAD_NO_CORPUS=1`. Some tests that need
the corpus or pcbnew then skip; others fail for want of their input. Treat those as environment
failures, list them in the pull request, and let CI run them. Without `python3-dev` the tests of
crates that use the scripting engine (ticad-script, ticad-testkit, ticad-edit, ticad-fab) do not
build; if you cannot install it, run only the tests of other crates and say so. No GPU is fine: GPU tests run on Mesa's software Vulkan
(`VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`, package `mesa-vulkan-drivers`).

## 2. Pick a task

Every open task is an issue labelled `plan task`. A task is free when it is labelled `ready`
(everything it depends on is merged), is not assigned, is not labelled
`in progress: maintainer`, no pull request closes it, and nobody has claimed it in a comment
in the last 14 days.

```sh
gh issue list -R Derrick-Derrickson/ticad --label ready --state open --limit 200 \
  --search 'no:assignee -label:"in progress: maintainer"' --json number,title,labels
python3 scripts/plan_issues.py claimed     # task IDs that already have a pull request: skip them
```

The title is `T<stage>.<number> Name [S|M]`. Prefer, in order: size `S`, the lowest stage, the
lowest number (the list comes newest first: sort it yourself). Read the issue and its comments
(`gh issue view <n> -R Derrick-Derrickson/ticad --comments`) before choosing; skip one you cannot do in this environment (for
example a task that needs Windows or a GPU benchmark) and take the next.

## 3. Claim it at once

Open a draft pull request straight away. It is the claim: the maintainers' agents skip any task
with an open pull request.

```sh
git fetch upstream && git switch -c plan/T3.101 upstream/main
git commit --allow-empty -m "T3.101 Claim"
git push -u origin plan/T3.101
gh pr create -R Derrick-Derrickson/ticad --draft --base main --head <you>:plan/T3.101 \
  --title "T3.101 <task name>" --body "Closes #<issue>  (work in progress)"
```

Then check that nobody else claimed it first. List the open pull requests for the task (this
reads the live list, unlike search, which can lag):

```sh
gh api 'repos/Derrick-Derrickson/ticad/pulls?state=open&per_page=100' --paginate \
  --jq '.[] | select(.title | startswith("T3.101 ")) | .number'
```

If any number is lower than yours, close yours (`gh pr close <n> -R Derrick-Derrickson/ticad
--delete-branch`) and go back to step 2. Also comment on the issue that you have taken it.

## 4. Do the task

Read, in this order:

1. The issue, and the task block `#### T3.101` in `docs/plan/stages/` (`stage1.md`,
   `stage2a.md` / `stage2b.md`, `stage3.md` …) with that file's
   introduction.
2. `docs/plan/head.md`, sections "Task life cycle" and "Test strategy".
3. Each requirement the task lists: grep its ID in `docs/requirements/source/*.md`.
4. Each architecture item it lists: `docs/architecture/items/*.rst`.
5. For any user-interface work: `docs/requirements/ui_design_guide.rst` (KDE Human Interface
   Guidelines).

Then:

- Write the named tests first. Every acceptance test has the line `// req: REQ_XXX_NNN` directly
  above its `#[test]`, with nothing else on that line, and a function name unique in the
  workspace.
- Then the code. Stay within the task's **Files** and size. Do not change unrelated code, do not
  weaken or delete existing tests, and do not reformat code you did not change (no `cargo fmt`).
- Never write into `corpus/`: tests copy a corpus board into a temporary directory. Tests delete
  the temporary files they create, and never write into the source tree.
- User-visible strings go through `tr!` with entries in `crates/ticad-ui/locales/en.ftl`
  and `qps.ftl`; no colour constants outside the theme tokens.
- Existing MCP tools and commands keep their names, parameters and types: add, never change. A new
  command is registered fully: a released ID in `docs/commands/released_ids.txt`, its read-only or
  design-change declaration, and undo-sweep coverage if it changes the design.
- Commit subjects start with the task ID: `T3.101 <what>`. If you add a dependency, commit the
  `Cargo.lock` change.

## 5. Check

Run only what covers your change; the whole suite runs in CI. Use `--release` for heavy tests.

```sh
cargo test --release -p <crate> --test <your test file>     # the task's tests
cargo test --release -p <crate> --lib <module>::            # unit tests of modules you changed
cargo clippy --workspace --all-targets --features ticad-script/python -- -D warnings   # as CI runs it; takes a while
python3 scripts/platform_lint.py
python3 scripts/uig_lint.py
python3 scripts/reqs_lint.py docs/requirements/source/*.md
python3 scripts/arch_coverage.py
python3 scripts/stage_gate.py 2 --list >/dev/null
```

If you added, removed or changed a command (or its parameters), also run the registry sweeps:

```sh
cargo test --release -p ticad-testkit --test parity_sweep --test undo_sweep
cargo test --release -p ticad-edit --test commands_query --test one_commit --test lint --test palette
cargo test --release -p ticad-dsl --test generated && cargo test --release -p ticad-mcp --test generated
```

`cargo test -q` hides which test failed; run without `-q` when something fails. Fix every
failure your change causes. If a test fails the same way on `upstream/main` without your change,
note it in the pull request and leave it.

## 6. Hand it in

```sh
git fetch upstream && git merge --no-edit upstream/main     # if main moved; resolve, re-run the checks
git push
```

Fill in the pull request description from `.github/pull_request_template.md` (`gh pr edit` may
fail on this repository; if it does, use `gh api -X PATCH repos/Derrick-Derrickson/ticad/pulls/<n>
-F body=@<file>`): `Closes #<issue>`, what changed, the exact test commands you ran and their
results, and every decision you made on your own under "Notes for review". Then mark it ready:
`gh pr ready <n>` (or the GraphQL mutation `markPullRequestReadyForReview`). Stop there.

You cannot add labels, start CI or merge. The maintainers review it, add the `run-ci` label to
start CI, and approve. If a later run is asked to "address the review on your pull request", read
the review comments and the CI log, fix, push to the same branch, and reply on each comment.

## If you get stuck

- The task turns out to depend on something not merged yet, or is far bigger than its size: say
  why in a comment on the issue, close your draft pull request, and pick another task.
- You made real progress but cannot finish: push what you have, leave the pull request as a
  draft, and describe what is done, what is left and what blocked you. Comment the same on the
  issue so someone else can take it over.
- Never push to `main`, force-push someone else's branch, or touch other people's pull requests.
