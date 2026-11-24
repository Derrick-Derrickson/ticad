# ticad project plan

From today's code to a polished, tested package that meets every requirement in
`docs/requirements` (1,221), built to the architecture in `docs/architecture` (127 items) and
the UI design guide (`docs/requirements/ui_design_guide.rst`, UIG-001..140).

## How the plan works

### Five stages

Every requirement belongs to exactly one stage: the stage in which it becomes fully met and its
acceptance test goes green. The allocation is `docs/plan/stages.csv` (requirement, stage,
architecture items, title); the appendix lists it per stage.

| Stage | Name | Requirements | Ends when |
|---|---|---|---|
| 1 | Foundation | 152 | the engine, data model, files, commits, concurrency, command registry and measurement requirements pass |
| 2 | Usable editor | 553 | a person can lay out a simple board end to end in the GUI, and the same layout by tl and MCP gives an identical board with 0 DRC errors; 5 ms and 30 fps pass on a GPU |
| 3 | Professional layout | 247 | every advanced routing, full-DRC, signal, placement-automation, library and GPU-compute requirement passes |
| 4 | Manufacturing, exchange and collaboration | 246 | every output, import/export, 3D, Git and co-editing requirement passes |
| 5 | Completion and polish | 23 | the full requirement suite passes, every UIG rule is checked, and the release installs on a clean machine |

**Stage gate.** A stage ends when `scripts/stage_gate.py N` reports every requirement of stages
1..N as *pass*: each has at least one acceptance test tagged with its ID and all of them pass.
Tests of earlier stages stay in CI and must stay green; a later task that breaks one is not
merged.

**Build-on rule.** A stage starts only when the previous gate has passed, so a task may assume
everything in earlier stages exists. Dependencies written in a task (`Depends on`) therefore
name only tasks of the same stage, in earlier waves.

**Capabilities through the registry.** A requirement that says "ticad shall let the user …" is
met when the capability exists as a registry command (UIG-063): the command is reachable from
the GUI (menu, palette, shortcut), tl and MCP by construction (REQ_UI_277/278). Generic panels
(properties, lists, palette) expose new object properties without new UI code. A requirement
that names a specific panel, dialog or canvas behaviour needs that UI as well.

### Waves and parallel tasks

Each stage is a sequence of **waves**. Every task in a wave depends only on tasks in earlier waves
of the same stage, so all tasks of a wave can run at the same time. Tasks in one wave touch
disjoint files where possible; where two must touch one file (a registry list, a `lib.rs`
module list), the task says so and the merge is mechanical.

Sizes: **S** one module, roughly up to 300 changed lines including tests, one agent session;
**M** one crate, roughly up to 800 lines. Nothing larger: bigger work is split.

### Task life cycle

1. **Implement** (Haiku 5.5): in its own git worktree off `main`, following the task text,
   the linked requirements, the architecture item and the UI guide. Writes the named tests
   first, then the code, then runs `cargo test` for the touched crates and the stage's earlier
   tests.
2. **Review** (Opus 5.5): reads the diff, the task, the linked requirement statements and the
   architecture item. Checks the *Review focus* items, that the tests really test the
   requirement (not just the code), determinism and threading rules (ARCH_CORE_009), that no
   UI-thread work exceeds 1 ms (UIG-107), the UIG rules for any UI, and that tl and MCP see the
   command. Verdict: merge, or return with findings.
3. **Fix and merge**: the implementer fixes findings (Sonnet 5.5 takes the last of three fix
   rounds); the reviewer re-checks only those findings; each approved task merges to `main` at
   once, so later tasks start from it, and CI runs.
4. **Stage gate review** (Fable 5.2): at each stage gate, Fable reviews the stage's tests and
   results before the next stage starts.

Agents never run `pkill -f`, never touch the user's CFD jobs, never commit `api_key.txt`, and
leave corpus boards unmodified.

### Test strategy

Every requirement gets at least one **acceptance test** tagged with its ID:

| Kind | How | Used for |
|---|---|---|
| Rust integration test | `#[test]` with a `// req: REQ_XXX_NNN` comment on the line above; corpus boards in `corpus/` | model, engines, commands, files |
| Parity test | compare with kicad-cli as in `scripts/compare-drc.py` and the pick-and-place check in CI | DRC, outputs, file round trip |
| Command parity test | run the command through the registry, tl and MCP; boards must be identical | REQ_UI_277/278 and every command |
| UI test | egui test harness driving the real app headless on lavapipe, with screenshot assertions | panels, dialogs, canvas behaviour |
| Performance test | latency probe (UIG-106), `ticad bench scale`, frame-rate bench; GPU numbers on the RTX 4070 Ti/4070 machine, identity checks in CI | REQ_UI_253/281/293/296, DRC timing |
| Multi-process test | several `ticad` processes on loopback with injected latency and loss | co-editing |
| Review check | Fable reviews screenshots against a written checklist | subjective UIG rules, visual quality |

`scripts/stage_gate.py N` (a stage 1 task) collects tests by tag, runs them, and prints per
requirement: pass, fail, or missing.

## Task format

```
#### T2.114 Grid snapping to pads and track ends [S]
- Requirements: REQ_UI_041, REQ_UI_043
- Architecture: ARCH_UI_007
- Depends on: T2.101, T2.102
- Files: crates/ticad-edit/src/snap.rs (new); crates/ticad-edit/tests/snap.rs (new)
- Do: what to build in two to six sentences: the interface to add or use, the behaviour,
  what not to change.
- Tests: the acceptance tests to write, named after the requirements, and what each asserts.
- Review focus: what the reviewer must check beyond the tests.
```

`Requirements` may be `none (infrastructure)` for enabling work. `Depends on` may be `none`.
`scripts/plan_check.py` checks the format, the stage of every requirement, dependencies
(same stage, earlier wave) and coverage.
