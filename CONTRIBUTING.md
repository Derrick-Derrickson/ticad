# Contributing to ticad

Thanks for helping. ticad is built from a written plan: every piece of work is a small task in
[docs/plan](docs/plan), and every open task is a GitHub issue labelled
[`plan task`](../../issues?q=is%3Aissue+is%3Aopen+label%3A%22plan+task%22). Pick one, claim it, and
open a pull request.

Using a coding agent? Point it at this repository and tell it to read [AGENTS.md](AGENTS.md):
it has step-by-step instructions to pick, claim, do and hand in a task without asking you
anything.

## Picking a task

1. Browse the [ready tasks](../../issues?q=is%3Aissue+is%3Aopen+label%3Aready): every task they
   depend on is merged, so they can start now. Filter further by `stage N`, `size S` / `size M`
   or `crate: …`. Size S is one module and roughly 300 changed lines or fewer; size M is one
   crate and roughly 800 lines or fewer.
2. Skip issues labelled `in progress: maintainer`, assigned to someone, or with a linked pull
   request: someone is already on them. The
   [project board](https://github.com/users/Derrick-Derrickson/projects/1) shows the same: only
   tasks in **Todo** are free. The maintainers refresh it after changes, so it can lag the issues
   by a little; the issue is the source of truth.
3. Comment on the issue to claim it. A maintainer assigns it to you, and the task moves to
   **In progress** on the board's next refresh. If you stop, say so in a comment so someone else can take it.

Questions about a task are welcome on its issue before you start.

## Doing the task

Each issue holds the task as the plan writes it:

- **Requirements** and **Architecture**: the IDs the task meets, defined in
  [docs/requirements/source](docs/requirements/source) and
  [docs/architecture/items](docs/architecture/items).
- **Files**: where the work goes. Keep to them where you can; say why in the pull request if you
  cannot.
- **Do**: what to build, and what not to change.
- **Tests**: the acceptance tests to write. Name them after the requirement and tag them with a
  `// req: REQ_…` comment, as the existing tests do.
- **Review focus**: what the review will check. Read it before you start.

User interface work follows the [UI design guide](docs/requirements/ui_design_guide.rst) (KDE
Human Interface Guidelines). Existing MCP tools keep their names, parameters and types: add, do
not change.

## Building and testing

```sh
cargo build --release
sudo apt install kicad kicad-demos      # KiCad 10: demo boards for the corpus and kicad-cli as the oracle
sudo apt install libxml2-utils          # xmllint, for the IPC-2581 schema test
scripts/make-corpus.sh                  # demo boards -> corpus/boards
find corpus/boards -type d -exec chmod a-w {} +   # as CI does: tests must not write into the corpus
```

Before opening a pull request, run the tests of the crates you touched and the linters:

```sh
cargo test --release -p <crate>
cargo clippy --workspace --all-targets -- -D warnings
python3 scripts/reqs_lint.py docs/requirements/source/*.md
python3 scripts/platform_lint.py
python3 scripts/uig_lint.py
```

Tests that change a corpus board work on a temporary copy of it.

## Pull requests and review

- One task per pull request, from a branch named after the task (`plan/T3.101`). Title it like the
  issue, e.g. `T3.101 Eagle library reader`, and put `Closes #<issue>` in the description (the
  template has the fields). The task then shows as **In review**.
- Start commit subjects with the task ID (`T3.101 …`): the plan tooling reads them to see what is
  merged.
- Fixture files must be written for the test or freely licensed; say which.
- By contributing you agree that your work is licensed under the project's licence,
  GPL-3.0-or-later.

The maintainer's own work goes through the same path:

1. **Review.** A review checks the change against the task's **Review focus**, the linked
   requirements and the UI guide, and asks for fixes in the pull request.
2. **CI.** CI does not start by itself: once the review is happy, the maintainer adds the
   `run-ci` label. It runs the whole suite (GPU tests on software Vulkan), the parity checks
   against KiCad, clippy and the stage gate. To run it again after fixes, the label is removed
   and added back.
3. **Approval and merge.** Only the maintainer approves (see `.github/CODEOWNERS`), and only
   with CI green. Merging closes the issue and the task moves to **Done**.

Keep the branch up to date with `main` if it falls behind; push fixes to the same branch.
