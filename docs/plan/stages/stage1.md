## Stage 1: Foundation

**Goal.** Put today's engine on the target architecture without losing anything it does: one
writer per board on a commit thread, persistent board snapshots, a job scheduler with classes,
supersession and a user thread limit, generic invertible commits with a listable history, the
complete board data model with lossless deterministic files, one rule model with its scope
language and resolver, and a command registry from which tl and the MCP tool list are generated.
Stage 1 also builds the measuring equipment every later stage uses: the requirement-test gate,
the latency probe and `ticad bench scale`.

**Entry condition.** `main` at v0.2.0 with CI green (tests, route-mode replay, DRC parity and
pick-and-place parity with KiCad).

**Exit condition.** `scripts/stage_gate.py 1` reports all 152 requirements of
`docs/plan/parts/stage1.txt` as *pass*; the existing tests and CI parity checks are still green;
tl scripts and MCP tool names that work today work unchanged; the checklist in *Gate* passes.

**How requirements are met here.** Stage 1 has no new GUI. A requirement that says "let the
user …" or "place …" is met in this stage when the data exists in the model, survives a save and
reload byte-identically, is undoable, and can be created and changed by a registry command that
gives the same board through the registry, tl and MCP. A requirement that names something
visible or interactive (palette, context menu, toolbar, tooltip, undo list, a hotkey, a live
update during a move) belongs to stage 2, a requirement whose statement includes a check,
an analysis, an editor or an output of a later stage belongs to that stage, and a requirement
about every command or every screen belongs to stage 5: for those, stage 1 builds the data and the
query as infrastructure tasks that say "Groundwork for REQ_X (stage N)", and the acceptance test
is written where the requirement is fully met. The MCP and tl parity of every command
(REQ_UI_277, REQ_UI_278) is such a case: the generated front ends and the parity sweep are built
and enforced here and at every later gate, and the requirements close in stage 5 over the final
command set. Much of the model already
exists for common cases; where today's code already meets a requirement the task says so, and the
work is the tagged acceptance test plus bringing the code under the registry, snapshots and jobs.

**Conventions for every task in this stage.**

* A model task adds its types in its own module of `ticad-model`, implements `Reflect` (T1.003)
  so the generic object commands, Python and later the properties panel see every field, and adds
  `from_node`/`to_node` for the board file. Data KiCad's format has no place for goes through the
  extension properties of T1.015, never into a private side file.
* Several tasks of one wave add fields to `Pad`, `Footprint` or `Board`, or a line to a `lib.rs`
  module list or the registry's family list. Those merges are mechanical; each task keeps its
  logic in its own file.
* Acceptance tests are named `req_<area>_<nnn>_<what>` and carry `// req: REQ_XXX_NNN` on the line
  above `#[test]` (T1.001). Tests use corpus boards read-only and write to temporary directories.
* Existing public names stay: `Engine` methods, tl short forms and MCP tool names are kept as
  wrappers and aliases.

**Main risks.**

* *Persistent board migration* (T1.002, T1.017, T1.060) touches every crate that reads
  `board.tracks` and friends. It is done kind by kind behind an API that keeps iteration and
  indexing source-compatible, with the corpus round trip and DRC parity as the safety net.
* *5 times on 8 cores* (REQ_UI_293) leaves room for about 8.5 per cent serial time. The harness
  (T1.105) arrives in wave 3 so that two later waves can remove the serial stretches it finds
  (T1.145). The scaling check runs on the 8-core performance machine, which is shared with
  other heavy jobs: it waits for a quiet machine (T1.151) and never touches other processes; the
  identity check runs anywhere.
* *Registry re-basing* (T1.032 to T1.037, T1.067, T1.068) must not change any reply text or tool
  schema agents rely on; the existing tl and MCP tests and the route-mode replay guard this.
* *Python embedding* (T1.049) links the system CPython; CI needs the Python development package,
  and the interpreter must never run on the UI thread, the commit thread or a pool worker.
* *Scope creep in the model.* Checks, outputs, editors and canvas tools that use the new data
  belong to later stages. A stage 1 model task stops at data, file, reflection and command.

### Wave 1

#### T1.001 Requirement-test tags and the stage gate script [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: none
- Files: scripts/stage_gate.py (new); scripts/test_stage_gate.py (new); tests/req_checks.toml (new)
- Do: Write `scripts/stage_gate.py N [--reqs FILE] [--list] [--only REQ_ID] [--no-run]`. It reads
  `docs/plan/stages.csv`, scans `crates/` and `apps/` for `// req: REQ_XXX_NNN[, ...]` on the line
  above `#[test]` (and `# req:` above Python test functions under `scripts/`), runs `cargo test
  --workspace --no-fail-fast` once, parses the per-test result lines, and prints each requirement of
  stages 1..N as pass, fail, missing or not measured with the test names (not measured is what a
  performance check reports, by a reserved exit status, when the quiet-machine wait of T1.151 timed
  out; it is not a pass); exit status 1 unless all pass. `--reqs FILE` restricts the report and the
  exit status to the requirement IDs listed in FILE (one per line, as in `docs/plan/parts/*.txt`),
  which is how the two parts of stage 2 are gated separately; an ID in FILE that is not allocated to
  stages 1..N is an error. `tests/req_checks.toml` maps a requirement to a shell command for checks
  that are not Rust tests (parity scripts, `ticad bench scale --check`). Ignored tests count as
  missing.
- Tests: test_gate_reports_pass_fail_missing (a fixture tree with one passing, one failing and one
  untagged requirement gives the three states and exit 1); test_gate_reads_req_checks (a command
  entry that exits 0 is a pass); test_tag_with_two_ids_counts_for_both;
  test_gate_reqs_file_restricts_report_and_exit_status;
  test_gate_reqs_file_rejects_id_of_a_later_stage.
- Review focus: a test that is filtered out, ignored or not compiled can never count as pass; the
  tag parser rejects IDs that are not in stages.csv; output is stable and sorted.

#### T1.002 Persistent chunked item store [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_MODEL_001
- Depends on: none
- Files: crates/ticad-model/src/store.rs (new); crates/ticad-model/tests/store.rs (new);
  crates/ticad-model/src/lib.rs (module list)
- Do: Add `Store<T>`: items in chunks of 256 behind `Arc`, a dense `ItemId` per item, a UUID to
  `ItemId` index, and copy-on-write mutation (`get_mut` clones only the touched chunk and the
  spine). Give it the surface today's code uses on `Vec`: `len`, `iter`, `iter_mut`, `push`,
  `retain`, `Index<usize>`, `IntoIterator for &Store`, plus `get(ItemId)`, `by_uuid`, `remove`.
  Iteration order is insertion order and is the same after any sequence of clones. Do not change
  `Board` yet.
- Tests: store_clone_shares_untouched_chunks (after one edit of a 100,000-item store all but one
  chunk are pointer-equal); store_iteration_order_is_stable; store_uuid_index_follows_remove_and_push;
  store_old_version_unchanged_after_edit.
- Review focus: no interior mutability; `iter_mut` does not clone chunks it does not write to, or
  documents that it does and offers `for_each_mut` over chosen IDs; memory is freed when the last
  version drops.

#### T1.003 Model skeleton: item kinds, reflection and module layout [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_MODEL_001, ARCH_EDIT_004
- Depends on: none
- Files: crates/ticad-model/src/item.rs (new), reflect.rs (new), pad.rs (new, moved from board.rs),
  footprint.rs (new, moved from board.rs), stack.rs, padstack.rs, padshape.rs, area.rs, variant.rs,
  group.rs, fab.rs, region.rs, annot/mod.rs, annot/text.rs, annot/dimension.rs, annot/table.rs,
  annot/barcode.rs (new, empty types); crates/ticad-model/src/board.rs; crates/ticad-model/src/lib.rs
- Do: Add `ItemKind`, `ItemId` and an `Item` enum with one variant per item kind (existing kinds
  and the new ones as empty structs with a UUID). Add `trait Reflect` giving a static property
  table per kind (name, type, unit, getter, setter taking a typed `Value`) and implement it for
  the existing kinds. Move `Pad` and `Footprint` to their own files unchanged (re-exported, so no
  other crate changes) and add empty `Board` fields for every new kind, so later tasks fill one
  module each without touching `board.rs`.
- Tests: reflect_round_trip_existing_kinds (every property of a track, via, pad, footprint, zone
  and graphic read through `Reflect` and written back gives an equal item); item_enum_covers_every_board_field;
  workspace_builds_unchanged (existing tests of every crate pass).
- Review focus: property names are the ones the rule scope language already uses where both exist;
  lengths are `Nm`, never floats; nothing outside ticad-model had to change.

#### T1.004 Length parsing with unit suffixes, independent of locale [S]
- Requirements: REQ_UI_068, REQ_UI_262
- Architecture: ARCH_UNIT_001
- Depends on: none
- Files: crates/ticad-model/src/numeric.rs (new); crates/ticad-model/tests/numeric.rs (new)
- Do: Add `parse_length(text, default_unit) -> Result<Nm, NumError>` and `parse_angle` accepting
  the suffixes mm, mil, in, um and deg, with exact decimal arithmetic as `parse_mm` has today (no
  float round trip). The decimal separator is always `.`; a comma or a locale-specific digit
  group is an error with the column. `parse_mm` stays and calls the new parser.
- Tests: req_ui_068_unit_suffixes (`10mil` = 254000, `0.1in` = 2540000, `25um` = 25000, `1.5mm`,
  `45deg`); req_ui_262_parse_same_under_any_locale (run with `LC_ALL=de_DE.UTF-8` and `C`: same
  results, and `1,5` rejected in both).
- Review focus: exactness at the nanometre for every suffix; no call to a locale-aware routine
  anywhere in the path; error messages name the position.

#### T1.005 Job scheduler core: pool, classes and co-operative yield [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_004, ARCH_CORE_005
- Depends on: none
- Files: crates/ticad-core/src/jobs/mod.rs (new); crates/ticad-core/tests/jobs.rs (new);
  crates/ticad-core/src/lib.rs (module list)
- Do: Add `Jobs` owning one rayon pool: `spawn(class, key, FnOnce(&JobCtx) -> R) -> JobHandle<R>`
  with the four classes interactive, pipeline, foreground and background. `JobCtx::scope` fans
  work out as tasks; between tasks a job of a lower class checks whether a higher class is
  waiting and stops taking tasks until it is not. Results come back on a channel; nothing blocks
  the caller. Keys, progress and the thread limit come in T1.019 and T1.020.
- Tests: jobs_interactive_waits_at_most_one_task (with the pool saturated by a foreground job of
  1 ms tasks, an interactive job starts within a few task lengths); jobs_classes_run_in_priority_order;
  jobs_result_arrives_on_channel_without_blocking.
- Review focus: no lock is held while a task runs; a lower class cannot starve for ever once the
  higher class is idle; the caller's thread never joins the pool.

#### T1.006 Deterministic parallel helpers [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_009
- Depends on: none
- Files: crates/ticad-geom/src/par.rs (new); crates/ticad-geom/tests/par.rs (new);
  crates/ticad-geom/src/lib.rs (module list)
- Do: Add `par_tiles(region, tile_size, ctx, f)`, `par_items(slice, ctx, f)` and
  `par_reduce(.., fold)`: partition by fixed board-unit tiles or by item, run on the current
  rayon pool, collect outputs by task index and fold in task order. `ctx: &dyn TaskCtx` offers
  `cancelled()` and `yield_point()` so the scheduler can stop or pause between tasks; a no-op
  context serves callers outside a job. Give each worker a reusable scratch arena.
- Tests: par_tiles_same_tasks_at_any_thread_count (task list at 1, 2 and 8 threads is identical);
  par_results_in_task_order (tasks finishing in reverse still merge in order);
  par_cancel_stops_within_one_task.
- Review focus: the partition never reads the thread count; no shared mutable state reachable
  from `f`; a pair-ownership helper assigns a cross-tile pair to the tile of the lower-numbered item.

#### T1.007 Rules crate: move the rule model and resolver out of ticad-drc [M]
- Requirements: REQ_RUL_001
- Architecture: ARCH_RULE_001, ARCH_RULE_002
- Depends on: none
- Files: crates/ticad-rules/ (new crate: lib.rs, model.rs, scope.rs, resolver.rs, file.rs);
  crates/ticad-drc/src/rules.rs (becomes a re-export); crates/ticad-drc/src/lib.rs;
  crates/ticad-route/Cargo.toml, crates/ticad-zone/Cargo.toml; Cargo.toml (members)
- Do: Create `ticad-rules` and move `Rule`, `MinOptMax`, `LayerSel`, the expression parser and
  evaluator, `parse_rules` and `Resolver` (clearance, hole clearance, item limits, GPU encoding)
  into it unchanged in behaviour. `ticad-drc` re-exports the old paths. Make `ticad-route` and
  `ticad-zone` read clearances and widths from `ticad_rules::Resolver`, so the tools, the router,
  the zone filler and DRC all read one model. This code exists; the task is the move and the test.
- Tests: req_rul_001_one_model_for_tools_router_and_drc (change one clearance rule on a corpus
  board: route-mode rejection distance, zone fill clearance and the DRC limit all follow it);
  existing DRC parity and route tests unchanged.
- Review focus: no rule value is read from anywhere but the resolver; ticad-rules depends only on
  the foundation crates; KiCad clearance parity is unchanged.

#### T1.008 Command registry core [M]
- Requirements: REQ_UI_236
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: none
- Files: crates/ticad-edit/ (new crate: lib.rs, registry.rs, params.rs);
  crates/ticad-engine/src/command.rs (new); crates/ticad-edit/tests/registry.rs (new);
  Cargo.toml (members)
- Do: Create `ticad-edit` with the registry: `CommandSpec { id: "<group>.<action>", title,
  description, keywords, menu, icon, bindings, params: [ParamSpec { name, type, unit, default }],
  aliases, tl_short, mcp_name, example }`, `Registry::register(spec, handler)`, `get`, `iter` (sorted
  by ID), `enabled(id, ctx) -> Result<(), reason>` and `invoke(id, Params) -> Reply`. `Params` and a
  `Dispatch` trait live in `ticad-engine/src/command.rs` so that `Engine::invoke(id, params)` exists
  without the engine depending on `ticad-edit`. Parameter values are parsed with T1.004's rules
  when they arrive as text. No commands are registered here beyond a test one.
- Tests: req_ui_236_stable_ids_invoke_commands (a command registered under an ID is invoked by that
  ID and by a declared alias; an unknown ID is an error naming near matches); registry_rejects_duplicate_id;
  params_typed_defaults_and_errors (missing required, wrong type and unknown name each give a clear error).
- Review focus: UIG-063 fields all present; UIG-064 aliases; the spec is plain data that tl, MCP,
  menus and plugins can read; handlers get the engine and return a `Reply`, nothing front-end specific.

#### T1.009 Platform layer and operating-system lint [S]
- Requirements: REQ_UI_258
- Architecture: ARCH_PLAT_001
- Depends on: none
- Files: crates/ticad-platform/ (new crate: lib.rs); scripts/platform_lint.py (new);
  .github/workflows/ci.yml (lint step); Cargo.toml (members)
- Do: Add the `platform` module as a small crate: configuration, cache and data directories,
  the number of cores the process may use (affinity mask and cgroup quota), lowering the
  priority of the calling thread, and system font directories. Move the few existing direct uses
  into it. `scripts/platform_lint.py` fails if any other crate uses `cfg(target_os`, `cfg(unix`,
  `std::os::`, `libc::` or `nix::`.
- Tests: req_ui_258_os_code_only_in_platform_layer (runs the lint over the workspace; a fixture
  file with `cfg(target_os)` outside the crate fails it); platform_allowed_cores_respects_affinity.
- Review focus: the lint's allow-list is only ticad-platform, winit and wgpu; nothing in the
  crate assumes Linux in its public interface.

#### T1.010 GPU device layer and software fallback [S]
- Requirements: REQ_UI_002
- Architecture: ARCH_REND_001
- Depends on: none
- Files: crates/ticad-gpu/src/device.rs (new); crates/ticad-gpu/src/lib.rs;
  crates/ticad-render/src/gpu.rs; crates/ticad-render/tests/fallback.rs (new)
- Do: Gather adapter selection into `ticad_gpu::device`: `select(prefer) -> DeviceInfo { kind:
  Hardware | Software, name }`, choice by name, and a software adapter when no hardware one is
  usable. `Gpu::kind()` reports it and headless commands print it once. Software rendering through
  lavapipe works today and is how CI renders; the task is the single selection path, the kind
  query and the test.
- Tests: req_ui_002_software_renderer_draws_board (force the software adapter, render a corpus
  board offscreen, compare with the golden image within tolerance and assert `kind() == Software`);
  device_select_by_name.
- Review focus: only Vulkan 1.2 guaranteed features requested; no panic when no adapter exists,
  a clear error instead; rendering and compute share the device when there is one GPU.

#### T1.011 Latency probe [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001, ARCH_CORE_010
- Depends on: none
- Files: crates/ticad-ui/src/latency.rs (new); crates/ticad-ui/src/lib.rs (two calls);
  crates/ticad-ui/tests/latency.rs (new)
- Do: Add `LatencyProbe`: `input(event_id)` on receipt and `presented(event_id)` after the present
  call, keeping per-event latency, a histogram and the maximum, and writing a report in the
  format `ticad bench scale` uses. Hook it into today's event loop behind `ticad gui
  --latency-report FILE`. The probe has no egui dependency so the stage 2 shell reuses it as is.
- Tests: latency_probe_records_max_not_percentile; latency_report_format_round_trips;
  latency_probe_overhead_below_one_microsecond_per_event.
- Review focus: UIG-106 (the maximum is what is reported); the probe allocates nothing per event.

#### T1.012 Polygon booleans and offsetting in the geometry kernel [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_GEOM_001
- Depends on: none
- Files: crates/ticad-geom/src/poly.rs (new); crates/ticad-zone/src/lib.rs;
  crates/ticad-geom/tests/poly.rs (new)
- Do: Move the polygon boolean, inflate, deflate and fracture code (Clipper2, integer nanometres)
  from `ticad-zone` into `ticad-geom::poly` with a small typed interface (`union`, `difference`,
  `intersection`, `offset`, `contains`), and make `ticad-zone` call it. Behaviour and vertex
  output must not change.
- Tests: poly_boolean_cases (union, difference, intersection, offset with holes against fixed
  expected vertices); zone_fill_vertices_unchanged_on_corpus (fills before and after the move are
  identical on the corpus boards with zones).
- Review focus: integer inputs and outputs only; deterministic vertex order; no second copy of
  the boolean code left in ticad-zone.

#### T1.013 Project crate: design settings stored with the design [M]
- Requirements: REQ_UI_220
- Architecture: ARCH_IO_002
- Depends on: none
- Files: crates/ticad-project/ (new crate: lib.rs, project.rs, settings.rs);
  crates/ticad-model/src/read.rs (apply_project call site); crates/ticad-project/tests/project.rs (new);
  Cargo.toml (members)
- Do: Add `Project::open(dir_or_board)` with typed read and deterministic write of
  `<name>.kicad_pro` (net classes, board minimums, ignored checks, layer presets, grid choices),
  `<name>.kicad_dru` and `ticad.toml`, gathering today's scattered readers. Unknown keys are kept
  verbatim. Nothing here reads or writes user preferences.
- Tests: req_ui_220_design_settings_travel_with_design (copy a corpus project to a new directory
  with an empty user configuration directory: rules, layer names, net classes, layer presets and
  grids are all as before); project_write_is_byte_identical_when_unchanged; project_unknown_keys_preserved.
- Review focus: design settings and preferences never share a file; key order and number
  formatting are fixed; KiCad still opens a project ticad has written.

#### T1.014 Reference scale board generator [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: none
- Files: crates/ticad-agent/src/refboard.rs (new); apps/ticad/src/main.rs (`bench refboard`);
  crates/ticad-agent/tests/refboard.rs (new)
- Do: Add `ticad bench refboard OUT [--components N --tracks N --layers N --seed S]`, which
  writes a synthetic, DRC-plausible board (default 20,000 components, 200,000 track segments, 50
  layers, zones on plane layers) from a fixed seed. This is the "largest reference board" of the
  performance checks; CI generates it once and caches it.
- Tests: refboard_is_deterministic (two runs give byte-identical files); refboard_small_loads_and_has_requested_counts.
- Review focus: no randomness beyond the seed; the board exercises all four measured operations
  (many nets, filled zones, several drill spans).

#### T1.015 Extension properties in the board file [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_001
- Depends on: none
- Files: crates/ticad-model/src/ext.rs (new); crates/ticad-model/tests/ext.rs (new);
  crates/ticad-model/src/lib.rs (module list)
- Do: Add the one convention by which ticad stores data KiCad's format has no node for:
  `ext::get(node, key)` and `ext::set(node, key, value)` reading and writing
  `(property "ticad:<key>" "<value>")` on an item node or on the board node, with a compact,
  deterministic text encoding for structured values (sorted keys, exact lengths in nanometres).
- Tests: ext_round_trip_structured_value; ext_set_is_idempotent_and_ordered;
  ext_properties_survive_sexpr_prettify.
- Review focus: the encoding has one canonical form; keys are namespaced; nothing ticad writes
  stops KiCad opening the file.

#### T1.151 Quiet-machine wait for performance measurements [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: none
- Files: crates/ticad-agent/src/quiet.rs (new); apps/ticad/src/main.rs (`bench wait-quiet`,
  `--wait-quiet`); scripts/wait_quiet.sh (new); crates/ticad-agent/tests/quiet.rs (new)
- Do: The machine that measures performance is the developer's workstation (8 or more physical
  cores, RTX 4070 Ti and RTX 4070), which also runs other people's long jobs; there is no dedicated
  runner. Add the one mechanism every performance, scaling, latency and GPU measurement of every
  stage uses: `quiet::wait(&QuietSpec) -> Quiet | TimedOut`, which samples, read-only, the CPU busy
  fraction and run-queue length from `/proc` and each GPU's utilisation and memory use from the
  driver's query interface, and returns once all are below their thresholds (defaults: CPU busy
  below 10 per cent, each GPU below 10 per cent utilisation) continuously for a settling period
  (default 60 s), waiting for as long as a timeout allows (default 12 hours). `quiet::guard()` keeps
  sampling during a measurement and marks the run *void* if foreign load rose above the thresholds,
  in which case the caller waits again and repeats. A wait that times out gives the result *not
  measured*, which is neither a pass nor a fail: the stage gate lists the requirement as not
  measured and the measurement is run again later. Every bench command takes `--wait-quiet` (the
  default for `--check` on hardware) and writes the load samples before, during and after into its
  report; `ticad bench wait-quiet` and `scripts/wait_quiet.sh` expose the wait to scripts and CI
  jobs. The helper only reads: it never stops, signals, re-prioritises, pins or otherwise touches a
  process it did not start, and never changes GPU settings. Identity (same result) checks need no
  quiet machine and run anywhere.
- Tests: quiet_wait_returns_only_after_settling_period_below_thresholds (injected samples);
  quiet_wait_times_out_as_not_measured; quiet_guard_voids_run_when_foreign_load_rises;
  own_child_load_is_not_counted_as_foreign; quiet_helper_issues_no_signal_and_no_priority_call
  (source lint over the module).
- Review focus: read-only by construction (no kill, nice, taskset, cgroup or GPU control call
  anywhere in the module); thresholds and periods are settings recorded in every report; ticad's own
  processes are excluded from the foreign load by process tree.

### Wave 2

#### T1.016 Stage gate and existing parity checks wired into CI [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: T1.001
- Files: .github/workflows/ci.yml; tests/req_checks.toml
- Do: Add a CI step that runs `scripts/stage_gate.py 1 --list` on every push (report only until
  the stage ends, then enforcing), and uploads the report. Record the existing route-mode replay,
  DRC parity and pick-and-place parity steps in `tests/req_checks.toml` so the gate can run them.
- Tests: test_gate_ci_report_is_uploaded (workflow lint: the step exists and uses the script);
  test_req_checks_commands_exist (every command in the file resolves to a script or binary).
- Review focus: the gate cannot be skipped by a path filter; the step fails on a malformed tag.

#### T1.017 Tracks and vias on the persistent store [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_MODEL_001
- Depends on: T1.002, T1.003
- Files: crates/ticad-model/src/board.rs; call sites in crates/ticad-core/src/ops.rs,
  crates/ticad-core/src/save.rs, crates/ticad-route/src/*.rs, crates/ticad-engine/src/lib.rs
  (only where the `Vec` API differs)
- Do: Change `Board::tracks` and `Board::vias` to `Store<Track>` and `Store<Via>`. Fix the call
  sites that used a `Vec`-only method; replace scans by UUID with `by_uuid`. Behaviour is unchanged.
- Tests: board_clone_after_track_edit_shares_chunks; existing workspace tests, route-mode replay
  and DRC parity unchanged; ops_find_by_uuid_is_indexed (removing one track on the reference
  board does not scan).
- Review focus: item order in saved files is unchanged; no `to_vec()` hidden on a hot path.

#### T1.018 Layers: user names, user layers with a function, pairing as data, fixed origin [M]
- Requirements: REQ_BRD_031, REQ_BRD_055, REQ_BRD_056, REQ_BRD_063
- Architecture: ARCH_MODEL_001
- Depends on: T1.003
- Files: crates/ticad-model/src/layer.rs; crates/ticad-model/src/board.rs (`LayerDef` only);
  crates/ticad-model/tests/layers.rs (new)
- Do: Give every `LayerDef` a user name used by `Display`, replies and outputs (the canonical name
  still parses). Make the set of mechanical and user layers extensible, each with a
  user-assigned function. Store front/back pairs as data on the board (default pairs as today)
  and make `flipped()` read them. Add the absolute origin as a constant distinct from the grid,
  auxiliary and drill origins, with no operation that moves it. Read and write all of it.
- Tests: req_brd_031_user_layer_names_in_replies_and_outputs; req_brd_055_user_layers_with_function
  (add two mechanical layers with functions, save, reload); req_brd_056_layer_pairs_swap_on_flip
  (a user-defined pair swaps); req_brd_063_absolute_origin_cannot_move (changing the auxiliary
  and grid origins leaves stored coordinates and the absolute origin unchanged).
- Review focus: `LayerSet` capacity; KiCad layer numbering in files is unchanged; no code path
  still hard-codes the front/back mapping.

#### T1.019 Scheduler: keys, supersession, cancellation and progress [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_004
- Depends on: T1.005
- Files: crates/ticad-core/src/jobs/supersede.rs (new); crates/ticad-core/tests/jobs_supersede.rs (new)
- Do: Give jobs a key: spawning a pipeline or interactive job with the key of a running one marks
  the old one cancelled, and it stops at its next task boundary; foreground jobs are not
  superseded. Add `JobCtx::progress(done, total)`, `cancelled()`, user cancel, and `Jobs::list()`
  (class, key, title, progress) for the status bar and the API.
- Tests: jobs_same_key_supersedes_within_one_task; jobs_foreground_not_superseded;
  jobs_cancel_takes_effect_within_one_task; jobs_progress_is_tasks_done_over_known.
- Review focus: a superseded job's result is never delivered; progress is determinate.

#### T1.020 Worker thread limit [S]
- Requirements: REQ_UI_294
- Architecture: ARCH_CORE_004, ARCH_CORE_010
- Depends on: T1.005, T1.009
- Files: crates/ticad-core/src/jobs/limit.rs (new); crates/ticad-core/tests/jobs_limit.rs (new)
- Do: Add `Jobs::set_max_threads(n)`: the pool has that many workers, defaulting to the cores the
  process may use (T1.009), rebuilt at the next idle moment when changed while running. Workers
  run at reduced priority. Read `TICAD_THREADS` at start; the setting is the preference
  `performance.max_threads`. No thread is pinned.
- Tests: req_ui_294_thread_limit_bounds_workers (with the limit at 2, a job that fans out 64 tasks
  never has more than 2 running; raising it to 4 while idle takes effect); thread_limit_default_follows_affinity;
  thread_limit_env_var.
- Review focus: no other pool exists anywhere in the workspace (global rayon pool unused);
  changing the limit never drops a queued job.

#### T1.021 Arithmetic expressions in numeric input [S]
- Requirements: REQ_UI_067
- Architecture: ARCH_UNIT_001
- Depends on: T1.004
- Files: crates/ticad-model/src/expr.rs (new); crates/ticad-model/tests/expr.rs (new)
- Do: Add `eval(expr, current_value, default_unit) -> Nm` (and the angle form): `+ - * /`,
  parentheses, unary minus, unit suffixes on any term, and relative forms (`+0.5`, `*2`) applied
  to the current value. Lengths stay exact where the arithmetic allows; a length times a length is
  an error. The registry uses it for every numeric parameter that arrives as text.
- Tests: req_ui_067_expressions_in_numeric_input (`1+2*3` = 7 mm, `10mil+0.1mm`, `(2+3)/2`, relative
  `+0.5` on 1 mm gives 1.5 mm; the same expressions accepted by a registry numeric parameter);
  expr_errors_have_positions.
- Review focus: one evaluator for fields, tl and the rule language; division rounding is defined
  and documented; no `f64` for sums of exact decimals.

#### T1.022 Display units and precision [S]
- Requirements: REQ_BRD_062, REQ_UI_070
- Architecture: ARCH_UNIT_001
- Depends on: T1.004
- Files: crates/ticad-model/src/numeric.rs (formatting half); crates/ticad-edit/src/units.rs (new);
  crates/ticad-edit/tests/units.rs (new)
- Do: Add `format_length(nm, unit, precision)` for millimetres, mils and inches, and the display
  unit and precision as editor state in `ticad-edit` (`DisplayUnits`). Text replies that show
  coordinates and every text-valued length parameter use it: input without a suffix is read in the
  display unit, output is written in it. Stored geometry never changes.
- Tests: req_brd_062_display_unit_switch_leaves_geometry (switch mm, mil, inch and precision: the
  saved file is byte-identical, replies change); req_ui_070_lengths_accepted_and_shown_in_chosen_unit
  (with mils selected, `place U1 1000 2000` moves to 25.4, 50.8 mm and the reply shows mils).
- Review focus: tl scripts written for agents keep meaning millimetres unless the unit is
  explicitly changed (default stays mm); rounding is for display only.

#### T1.023 Generic invertible operations over every item kind [M]
- Requirements: REQ_UI_174
- Architecture: ARCH_CORE_001
- Depends on: T1.003
- Files: crates/ticad-core/src/ops.rs; crates/ticad-core/src/session.rs (dirty bounds only);
  crates/ticad-core/tests/ops_generic.rs (new)
- Do: Extend `Op` with `Add(Item)`, `Remove(ItemRef)`, `Replace(Item)` (same UUID, new value) and
  `SetSetting { path, value }` for design settings, each returning its inverse from `ops::apply`.
  Keep the existing variants as they are (they stay cheaper and are what agents' routes produce).
  Compute the dirty rectangle of each new op from the item's bounds on its layers.
- Tests: req_ui_174_undo_redo_every_item_kind (for each `ItemKind`: add, replace and remove through
  `Session::apply`, then undo and redo each; the board equals the expected state at every step);
  ops_inverse_of_inverse_is_original; ops_dirty_rect_covers_old_and_new_bounds.
- Review focus: an op carries everything needed to replay it on another peer (no indices, UUIDs
  only); apply is all-or-nothing for a group.

#### T1.024 Typed rules with minimum, preferred and maximum values per layer [M]
- Requirements: REQ_RUL_008, REQ_RUL_009
- Architecture: ARCH_RULE_001
- Depends on: T1.007
- Files: crates/ticad-rules/src/model.rs; crates/ticad-rules/src/resolver.rs;
  crates/ticad-rules/tests/values.rs (new)
- Do: Complete `Rule { name, kind, scope_a, scope_b, values, severity, enabled, priority }` and
  `RuleSet` on the board: `values` holds a `MinOptMax` per layer selector (a named layer, outer,
  inner, or all). Add `Resolver::value(kind, item, layer) -> MinOptMax`. The router and the tools
  take the preferred value, DRC the limits. `MinOptMax` and layer selectors exist; per-layer
  tables and the preferred-value path for every kind are new.
- Tests: req_rul_008_router_uses_preferred_drc_checks_limits (width rule 0.15/0.2/0.3: a new route
  is 0.2 wide; 0.14 and 0.31 tracks are violations, 0.15 and 0.3 are not);
  req_rul_009_value_per_layer_and_layer_group (different widths on outer, inner and one named layer).
- Status: `Rule` keeps one `condition` instead of `scope_a`/`scope_b`, and the `RuleSet` is parsed from
  `Board::custom_rules` text rather than held on the board; file order decides precedence, so
  `priority` is informational.
- Review focus: rule kinds are an enum with a string form, not free strings; KiCad `.kicad_dru`
  rules still load to the same values.

#### T1.025 Net classes: parameters, multiple membership and pattern assignment [S]
- Requirements: REQ_RUL_027, REQ_RUL_028, REQ_RUL_029
- Architecture: ARCH_RULE_001
- Depends on: T1.007
- Files: crates/ticad-rules/src/netclass.rs (new); crates/ticad-model/src/board.rs
  (`NetClass` moves; re-export); crates/ticad-rules/tests/netclass.rs (new)
- Do: Give `NetClass` the full parameter set (clearance, track width, via size and drill,
  microvia size and drill, differential pair width, gap and via gap). Let a net belong to several
  classes, with the effective value taken in the class priority order of KiCad's project format.
  Assign by pattern, wildcard or regular expression. Single membership with wildcard patterns
  exists today; the rest is new.
- Tests: req_rul_027_net_class_parameters_round_trip; req_rul_028_net_in_two_classes_resolves_by_priority;
  req_rul_029_pattern_assignment_wildcard_and_regex.
- Review focus: existing KiCad projects load unchanged; the regular expression engine has no
  catastrophic backtracking; assignment order is deterministic.

#### T1.026 tl generated from the registry: long names and named parameters [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_002, ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-dsl/src/generated.rs (new); crates/ticad-dsl/src/lib.rs (fall-through call);
  crates/ticad-dsl/tests/generated.rs (new)
- Do: Make tl accept every registry ID as a command name, with parameters in declared order or
  as `name=value`, parsed from the `CommandSpec` (no per-command parser code). A line that is not
  a hand-written short form falls through to this parser. Add `format_line(id, params)` giving the
  canonical tl line of an invocation, used later for the console echo.
  Groundwork for REQ_UI_278 (stage 5), whose acceptance test is written there.
- Tests: every_registry_id_is_a_tl_command (for every registered ID the example
  invocation formats to a tl line that parses back to the same ID and parameters);
  tl_positional_and_named_forms_equal; tl_unknown_parameter_reports_command_usage.
- Review focus: UIG-139; quoting rules for strings and paths are one function; short forms keep
  priority so existing scripts parse exactly as before.

#### T1.027 MCP tool list and schemas generated from the registry [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_003, ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-mcp/src/generated.rs (new); crates/ticad-mcp/src/lib.rs (list and call
  fall-through); crates/ticad-mcp/tests/generated.rs (new)
- Do: Generate an MCP tool for every registry command: name is the ID with `.` replaced by `_`
  (or the declared `mcp_name`), description is the registry description, and the JSON schema
  comes from the `ParamSpec` list (types, units, defaults, required). A call to a generated tool
  becomes `invoke(id, params)`. Hand-written tools stay until T1.068.
  Groundwork for REQ_UI_277 (stage 5), whose acceptance test is written there.
- Tests: every_registry_id_is_an_mcp_tool (the tool list contains every ID and each
  schema names exactly the command's parameters with the same defaults); mcp_generated_call_invokes_command;
  mcp_tool_names_unique.
- Review focus: schemas are deterministic (sorted); units appear in parameter descriptions; no
  tool exists that is not a registry command.

#### T1.028 Registry lint and released command IDs [S]
- Requirements: REQ_UI_236
- Architecture: ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-edit/tests/lint.rs (new); docs/commands/released_ids.txt (new);
  .github/workflows/ci.yml (already runs tests)
- Do: Add the lint as a test over the full registry: every entry has a title, a one-sentence
  description, keywords, a menu location, typed parameters with units where they are lengths or
  angles, and an example; IDs match `<group>.<action>`; no ID or alias listed in
  `released_ids.txt` is missing. The file is appended to at each release.
- Tests: req_ui_236_released_ids_never_disappear (removing or renaming a listed ID fails unless
  the old ID remains as an alias); registry_entries_complete.
- Review focus: UIG-063 and UIG-064; the lint runs against the same registry the binary builds.

#### T1.029 Menus and toolbars as data over the registry [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-edit/src/menu.rs (new); crates/ticad-edit/tests/menu.rs (new)
- Do: Add `MenuModel` and `ToolbarModel`: ordered trees of command IDs and separators, built by
  default from each command's menu location, with `add`, `remove` and `move` operations, a
  reset, and a deterministic text form for the preferences store. Any registry ID can be added,
  including commands registered later by plugins. The GUI of stage 2 draws these models.
  Groundwork for REQ_UI_196 (stage 2), whose acceptance test is written there.
  Groundwork for REQ_UI_197 (stage 2), whose acceptance test is written there.
- Tests: toolbar_add_remove_reorder_any_command; menu_add_remove_reorder_any_command
  (both: customise, serialise, reload, compare; an entry whose command no longer exists is kept
  but reported).
- Review focus: the default layout is derived, not duplicated; customisation is stored as a
  difference from the default so new commands still appear.

#### T1.030 Command palette search [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-edit/src/palette.rs (new); crates/ticad-edit/tests/palette.rs (new)
- Do: Add `palette::search(registry, text, ctx) -> Vec<Match>`: fuzzy matching of the typed text
  against command titles, descriptions and keywords, ranked deterministically, each match
  carrying the ID, title, current key binding, enabled state and the reason when disabled; and
  `palette::run(match)` which invokes the command. Search over the whole registry stays under
  1 ms. Groundwork for REQ_UI_198 (stage 2), whose acceptance test is written there.
- Tests: palette_finds_by_name_description_keyword_and_runs (subsequence and typo
  queries find the command; the match shows its binding; running it changes the board);
  palette_ranking_is_deterministic; palette_search_under_one_millisecond.
- Review focus: UIG-067 (a disabled command says why); UIG-107; ties are broken by ID.

#### T1.031 Context commands and command tooltips [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T1.008
- Files: crates/ticad-edit/src/context.rs (new); crates/ticad-edit/tests/context.rs (new)
- Do: Add an optional `context` predicate to `CommandSpec` (item kinds, selection state, active
  tool) and `context_menu(registry, under_cursor, selection, tool) -> MenuModel` listing the
  commands that apply, in a fixed order. Add `tooltip(id) -> { title, description, binding,
  disabled_reason }`. The stage 2 GUI opens the menu on right-click or a hotkey and shows the
  tooltip on hover; here the content is built and tested.
  Groundwork for REQ_UI_195 (stage 2), whose acceptance test is written there.
  Groundwork for REQ_UI_268 (stage 2), whose acceptance test is written there.
- Tests: context_menu_lists_commands_for_object_selection_and_tool (a track under the
  cursor, a footprint selection and an active route each give their commands and not the others);
  tooltip_has_description_and_hotkey.
- Review focus: UIG-067; no command is hard-coded into the menu builder.

#### T1.032 Commands: board and file family [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/board.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_board.rs (new)
- Do: Register the existing board operations as commands whose handlers call today's `Engine`
  methods: `board.open`, `board.save`, `board.info`, `board.new`, `board.outline`,
  `netlist.import`, `rules.reload`, with their present parameters and defaults, the present MCP
  tool names as `mcp_name` and the present tl words as `tl_short`. Reply text is unchanged.
- Tests: commands_board_replies_match_engine_methods (each command's reply equals the direct
  method call on a corpus board); commands_board_specs_complete.
- Review focus: parameter names equal today's MCP argument names; no logic moved or copied out of
  the engine.

#### T1.033 Commands: query and view family [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/query.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_query.rs (new)
- Do: Register `query.footprints`, `query.footprint`, `query.net`, `query.unrouted`, `query.probe`,
  `query.placement_score`, `query.layers` and `view.render` over the existing engine methods,
  marked read-only (they make no commit), with today's names as aliases.
- Tests: commands_query_replies_match_engine_methods; commands_query_make_no_commit (revision is
  unchanged after each).
- Review focus: `view.render` returns the image through `Reply` exactly as today; read-only is a
  declared property the commit thread can rely on later.

#### T1.034 Commands: placement and edit family [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/edit.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_edit.rs (new)
- Do: Register `place.move`, `place.table`, `edit.delete_at`, `edit.rip_net` over the existing
  engine methods with today's parameters and aliases (`mv`, `rot`, `del`, `rip`, `place`,
  `delete_at`, `rip_net`, `place_table`).
- Tests: commands_edit_boards_match_engine_methods (the board after each command equals the board
  after the direct method call); commands_edit_specs_complete.
- Review focus: coordinates are typed lengths with units in the spec; rotation is degrees.

#### T1.035 Commands: routing family [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/route.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_route.rs (new)
- Do: Register `route.begin`, `route.to`, `route.shove`, `route.via`, `route.auto`,
  `route.variants`, `route.pick`, `route.undo`, `route.commit`, `route.abort`, `route.options`,
  `route.finish` and `route.auto_layers` over the existing engine methods, keeping the terse reply
  mode and images, with the tl forms (`@`, `>`, `v`, `u`, `.`, `x`, `fin`, `autolayers`) and MCP
  names as aliases.
- Tests: commands_route_replay_matches_engine (replaying a corpus board's original routing through
  the commands gives the same accepted and rejected steps as through the methods);
  commands_route_terse_reply_unchanged.
- Review focus: the route in progress stays engine state, not registry state; rejections keep
  their text (agents parse it); `route.commit` remains the only step that makes a commit.

#### T1.036 Commands: zones, net classes, checks and outputs family [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/zone.rs (new), commands/check.rs (new);
  crates/ticad-edit/src/commands/mod.rs (family list); crates/ticad-edit/tests/commands_zone_check.rs (new)
- Do: Register `zone.add`, `zone.keepout`, `zone.set`, `zone.list`, `zone.fill_all`,
  `netclass.set`, `check.drc` and `fab.export` over the existing engine methods, with today's
  parameters and aliases (`zone`, `keepout`, `zoneset`, `?z`, `drc`, `zones_fill`, `fab_export`).
- Tests: commands_zone_check_match_engine_methods (boards and DRC reply text equal the direct
  calls on corpus boards); commands_zone_check_specs_complete.
- Review focus: zone settings stay `k=v` compatible in tl; `check.drc` and `fab.export` are marked
  as long operations for the job system.

#### T1.037 Commands: history family [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_CORE_002
- Depends on: T1.008
- Files: crates/ticad-edit/src/commands/history.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_history.rs (new)
- Do: Register `edit.undo`, `edit.redo`, `checkpoint.save`, `checkpoint.restore` and
  `checkpoint.diff` over the existing engine methods, with `undo`, `redo`, `ck`, `rs`, `diff`
  and the MCP names as aliases.
- Tests: commands_history_match_engine_methods; commands_history_specs_complete.
- Review focus: undo and redo are not themselves undo steps; aliases resolve to exactly one ID.

#### T1.038 Layer stack model [M]
- Requirements: REQ_BRD_032, REQ_BRD_048
- Architecture: ARCH_MODEL_002
- Depends on: T1.003, T1.015
- Files: crates/ticad-model/src/stack.rs; crates/ticad-model/src/read.rs (stack call);
  crates/ticad-model/tests/stack.rs (new)
- Do: Make the stack first-class: `LayerStack` as an ordered list of copper, dielectric, solder
  mask, silkscreen, paste and surface-finish layers, each with thickness, material, colour,
  dielectric constant and loss tangent; copper layers also with copper weight and a surface
  roughness model; and the via plating thickness. Parse and write KiCad's `(stackup ...)` node,
  putting what it lacks in extension properties. Board thickness becomes a function of the stack.
- Tests: req_brd_032_stack_layers_with_material_properties (load a corpus board with a stackup:
  every layer's thickness, material, colour, Er and loss tangent read, edited and reloaded);
  req_brd_048_copper_weight_roughness_and_plating; stack_node_unchanged_saves_byte_identical;
  stack_total_thickness_is_derived.
- Review focus: no derived value stored twice; boards without a stackup node get a default stack
  without the file changing on save.

#### T1.039 Pad shapes: standard set and custom shapes from primitives [M]
- Requirements: REQ_LIB_001, REQ_LIB_002
- Architecture: ARCH_MODEL_003
- Depends on: T1.003
- Files: crates/ticad-model/src/padshape.rs; crates/ticad-geom/src/index.rs (`pad_prims`);
  crates/ticad-model/tests/padshape.rs (new)
- Do: Complete `PadShape`: circle, rectangle, oval, rounded rectangle (corner radius as a ratio or
  an absolute value), chamfered rectangle (chamfer size and chosen corners), trapezoid and
  octagon; and a custom shape built from polygons, lines, arcs, circles and rectangles around an
  anchor pad. Give each shape its exact outline as `Prim`s for distance work and a polygon for
  fills. Several shapes exist today; trapezoid, octagon, absolute radius and full custom
  primitives are completed here.
- Tests: req_lib_001_standard_pad_shapes (each shape parses, round-trips and gives the expected
  outline; clearance to a neighbour matches KiCad on a fixture board); req_lib_002_custom_pad_from_primitives
  (a custom pad with an arc and a polygon: outline, anchor and round trip).
- Review focus: geometry in integer nanometres; DRC parity on the corpus is unchanged; arcs are
  kept as arcs, not polylines, in the model.

#### T1.040 Padstack with per-layer shape modes, shared by pads and vias [M]
- Requirements: REQ_LIB_005, REQ_RTE_104
- Architecture: ARCH_MODEL_003
- Depends on: T1.003
- Files: crates/ticad-model/src/padstack.rs; crates/ticad-model/src/pad.rs; crates/ticad-model/src/board.rs
  (`Via`); crates/ticad-geom/src/index.rs (size on layer); crates/ticad-model/tests/padstack.rs (new)
- Do: Add `Padstack` with three modes: the same shape and size on all copper layers; top, inner
  and bottom; and fully per layer. `Pad` and `Via` hold a padstack; `size_on(layer)` and
  `shape_on(layer)` replace direct reads of the single size (which stays as an accessor for the
  common case). Read and write KiCad's `(padstack ...)` node. The index, DRC and rendering use
  the size on each layer.
- Tests: req_lib_005_padstack_three_modes (each mode parses, round-trips and reports the right
  shape per layer); req_rte_104_via_pad_size_per_layer (a via with a smaller inner pad: the
  clearance to an inner-layer track is measured from the inner size).
- Review focus: one definition serves annular ring, anti-pad and unused-layer handling; boards
  without padstack nodes save byte-identically.

#### T1.041 Footprint fields [S]
- Requirements: REQ_LIB_046
- Architecture: ARCH_MODEL_003
- Depends on: T1.003
- Files: crates/ticad-model/src/footprint.rs (`Field`); crates/ticad-model/tests/fields.rs (new)
- Do: Replace the loose `value` and `props` pairs by `Field { name, text, layer, position, size,
  style, visible }` for reference, value and any number of user fields, keeping `prop()` and the
  `reference` and `value` accessors. Read and write the `(property ...)` nodes in full. Reference
  and value text exist today; per-field layer, position, size and visibility are new.
- Tests: req_lib_046_fields_with_layer_position_size_visibility (edit each attribute of a user
  field, save, reload, compare); fields_carried_from_netlist_still_work.
- Review focus: field order in the file is preserved; hidden fields are kept, not dropped.

#### T1.042 Footprint attributes, description and non-electrical footprints [S]
- Requirements: REQ_LIB_051, REQ_LIB_052, REQ_LIB_061
- Architecture: ARCH_MODEL_003
- Depends on: T1.003
- Files: crates/ticad-model/src/footprint.rs (`Attrs`); crates/ticad-model/tests/fp_attrs.rs (new)
- Do: Replace the string list `attrs` by typed attributes: mount type (SMD, through-hole, other),
  exclude from position files, exclude from BOM, board-only (not in netlist), do-not-populate,
  allow missing courtyard, allow solder-mask bridges; keep `has_attr` for callers. Store
  description, keywords and a datasheet link. A board-only footprint (mounting hole, logo,
  drawing format, outline template) is kept by netlist import instead of being removed.
- Tests: req_lib_051_footprint_attributes_round_trip; req_lib_052_description_keywords_datasheet;
  req_lib_061_board_only_footprint_survives_netlist_import.
- Review focus: unknown attribute words in a file are preserved; the placement output still
  honours the exclusion attributes.

#### T1.043 Text and text boxes with style options [M]
- Requirements: REQ_LIB_049, REQ_BRD_230
- Architecture: ARCH_MODEL_006
- Depends on: T1.003
- Files: crates/ticad-model/src/annot/text.rs; crates/ticad-model/src/text.rs (style handling);
  crates/ticad-render/src/text.rs; crates/ticad-model/tests/annot_text.rs (new)
- Do: Add `Text` and `TextBox` items for the board and for footprints, on any layer including
  mechanical and documentation layers, with size, thickness, justification and the options bold,
  italic, mirrored, knockout and keep-upright. Lay text out with the existing stroke font; the
  renderer and the silkscreen checks take outlines from one function. Graphics on these layers
  exist; tables follow in T1.094.
- Tests: req_lib_049_text_style_options (each option changes the laid-out strokes as expected
  and round-trips); req_brd_230_text_and_text_boxes_on_documentation_layers (place on a user
  layer, save, reload, render).
- Review focus: keep-upright is applied at layout from the parent's rotation, not stored as a
  changed angle; knockout produces a polygon with holes through T1.012.

#### T1.044 Groups and the generated-object container [S]
- Requirements: REQ_BRD_160
- Architecture: ARCH_MODEL_007
- Depends on: T1.003
- Files: crates/ticad-model/src/group.rs; crates/ticad-model/tests/group.rs (new)
- Do: Add `Group { name, members }` holding components, tracks, vias, graphics, zones and other
  groups by UUID, with `Board::group_of(item)`, `outermost_group(item)` and `members_deep(group)`,
  and read and write of KiCad's `(group ...)` node. Add the `Generated { kind, params, members }`
  container as data only (regeneration belongs to later stages).
- Tests: req_brd_160_named_nested_groups (nest two levels, save, reload; `members_deep` and
  `outermost_group` answer correctly; a cycle is rejected); generated_container_round_trips.
- Review focus: an item is in at most one group; removing an item removes it from its group in
  the same commit (checked with T1.047's findings later).

#### T1.045 Assembly variants [M]
- Requirements: REQ_BRD_193, REQ_BRD_194, REQ_BRD_195
- Architecture: ARCH_MODEL_005
- Depends on: T1.003, T1.015
- Files: crates/ticad-model/src/variant.rs; crates/ticad-model/tests/variant.rs (new)
- Do: Add the `Variant` table on the board: named variants, each a sparse overlay giving the
  fitted or not-fitted state and field value overrides per component; the active variant; and
  `Board::resolved(component, variant) -> { fitted, fields }`. Store them in extension
  properties so KiCad preserves them.
- Tests: req_brd_193_named_variants_set_fitted_state; req_brd_194_variant_field_overrides;
  req_brd_195_active_variant_selection (changing the active variant changes `resolved` and the
  existing BOM output, and moves no geometry).
- Review focus: a variant never copies component data; deleting a component removes its overlay
  entries.

#### T1.046 Rule areas: forbidden object types and keep-in areas [M]
- Requirements: REQ_BRD_145, REQ_BRD_146, REQ_BRD_147
- Architecture: ARCH_MODEL_004
- Depends on: T1.003
- Files: crates/ticad-model/src/area.rs; crates/ticad-model/src/board.rs (`Zone::keepout`
  accessor); crates/ticad-model/tests/area.rs (new)
- Do: Add `RuleArea { name, outline, layers, forbids, keep_in }` as the general form of today's
  keep-out zones: `forbids` chooses any of track, via, pad, zone and footprint; `keep_in` marks a
  placement keep-in or a routing keep-in. Add `permits(kind, shape, layer)` for each variant.
  Keep-outs exist as flagged zones and stay readable through the old accessor; keep-ins are new
  and are stored in extension properties on the zone node.
- Tests: req_brd_145_rule_area_forbids_chosen_object_types (each type flag on chosen layers;
  the zone filler and existing keep-out DRC still honour it); req_brd_146_placement_keep_in
  (`permits` is false for a footprint outside the boundary); req_brd_147_routing_keep_in.
- Review focus: one object, several variants; existing keep-out behaviour and DRC parity are
  unchanged.

#### T1.047 Board integrity check [M]
- Requirements: REQ_UI_187, REQ_LIB_059
- Architecture: ARCH_CORE_007
- Depends on: T1.003
- Files: crates/ticad-model/src/integrity.rs (new); crates/ticad-model/src/read.rs
  (`dedup_uuids` reports through it); crates/ticad-model/tests/integrity.rs (new)
- Do: Add `check_integrity(board) -> Vec<Finding>` covering duplicate UUIDs, items on layers
  that do not exist, nets used but not defined and defined but unused, group members that do not
  exist, variant entries for missing components, and footprint data that is inconsistent (pads
  with invalid layers or impossible drills). It runs on a board and on a footprint library file.
  Duplicate UUIDs are found at load today; the explicit check and the other cases are new.
- Tests: req_ui_187_integrity_check_finds_duplicates_and_orphans (a fixture with one of each
  fault gives exactly those findings; a clean corpus board gives none);
  req_lib_059_footprint_data_faults_detected_and_repaired (duplicate UUIDs and an invalid layer
  in a footprint are found, and the load-time repair fixes the duplicates and notes it).
- Review focus: findings are sorted and name the object; the check never changes the board.

#### T1.048 Path variables [S]
- Requirements: REQ_UI_223
- Architecture: ARCH_IO_002
- Depends on: T1.013
- Files: crates/ticad-project/src/pathvars.rs (new); crates/ticad-engine/src/structure.rs
  (`FootprintLibs` lookup); crates/ticad-project/tests/pathvars.rs (new)
- Do: Add user-defined path variables: `resolve_path("${VAR}/...")` reading variables from the
  project, then the user configuration, then the environment, with `${KIPRJMOD}` as the project
  directory; and `unresolve_path` which writes a path back in variable form when it lies under a
  variable's value. Library and model paths go through it.
- Tests: req_ui_223_project_portable_between_machines (the same project opened under two
  different roots with different variable values finds its libraries; saved paths contain the
  variable, not the absolute path); pathvars_precedence; pathvars_undefined_is_reported.
- Review focus: no absolute path of the machine is ever written into a design file.

#### T1.049 Python embedding core [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_005, ARCH_CORE_005
- Depends on: T1.008
- Files: crates/ticad-script/ (new crate: lib.rs, interp.rs, module.rs);
  crates/ticad-script/tests/embed.rs (new); Cargo.toml (members); .github/workflows/ci.yml
  (Python development package)
- Do: Embed the system CPython through pyo3. A script runs on its own service thread, never on
  the caller's; `Scripts::run(source) -> ScriptHandle` gives output, errors with tracebacks,
  and cancel (an interrupt raised in the interpreter). Provide the `ticad` module with
  `ticad.invoke(id, **params)` and `ticad.tl("...")`, both of which release the interpreter lock
  while the command runs. ticad still builds and runs without Python present, with the scripting
  commands disabled and saying why.
- Tests: script_invoke_runs_registry_command; script_runs_on_its_own_thread;
  script_cancel_interrupts_loop; script_error_reports_traceback; lock_released_during_invoke
  (a second script makes progress while the first waits in a slow command).
- Review focus: no Python on the commit thread or a pool worker; no global interpreter state
  leaks between scripts beyond what CPython forces; the build finds Python through the platform
  crate, not hard-coded paths.

#### T1.050 Connectivity rebuild on the parallel helpers [S]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_CONN_001
- Depends on: T1.006
- Files: crates/ticad-conn/src/lib.rs; crates/ticad-conn/tests/par_identity.rs (new)
- Do: Restructure `compute` so that a net is the unit of work (clusters, then the spanning tree,
  per net) through `par_items`, with large nets split by layer and joined at vias in a fixed
  order, and with the neighbour lookups prepared before the fan-out. The result must equal
  today's on the corpus.
- Tests: conn_identical_at_1_2_8_threads (clusters and ratsnest edges byte-identical on corpus
  boards); conn_matches_previous_result_on_corpus.
- Review focus: no shared union-find across tasks; merge in net order; no serial pass left that
  grows with the board other than the final concatenation.

#### T1.051 DRC as (check, tile) tasks on the parallel helpers [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_DRC_001
- Depends on: T1.006, T1.007
- Files: crates/ticad-drc/src/lib.rs; crates/ticad-drc/tests/par_identity.rs (new)
- Do: Run each pairwise check over fixed-size tiles of each layer through `par_tiles`, a pair
  belonging to the tile of its lower-numbered item, and per-net checks by net through
  `par_items`. Merge violations in task order and sort by the stable key (check, layer, position,
  item UUIDs). Replace the resolver's area-membership `RwLock` cache by a table computed before
  the fan-out. The checks themselves do not change.
- Tests: drc_identical_at_1_2_8_threads (violation list byte-identical on corpus boards, CPU
  path and GPU broad-phase path); drc_parity_with_kicad_unchanged; drc_no_pair_missed_or_duplicated_across_tiles.
- Review focus: ARCH_CORE_009 rules 1 to 7 one by one; no lock on the hot path; the incremental
  mode still re-checks only dirty rectangles.

#### T1.052 Zone fill as (zone, layer) tasks in priority waves [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_ZONE_001
- Depends on: T1.006, T1.012
- Files: crates/ticad-zone/src/lib.rs; crates/ticad-zone/tests/par_identity.rs (new)
- Do: Make (zone, layer) the unit of work through `par_items`, in priority waves so that a zone
  sees the higher-priority fills it must avoid, and split large zones into strips that are
  unioned in a fixed order. Fill results must equal today's.
- Tests: zone_fill_identical_at_1_2_8_threads (vertices byte-identical on corpus boards);
  zone_fill_matches_previous_result_on_corpus; zone_strip_union_order_fixed.
- Review focus: obstacles are gathered before the fan-out; scratch polygons come from the
  per-worker arena; no floating-point accumulation across strips.
- Deviation (ARCH_CORE_009 rule 6, tracked): zone fill temporaries (Clipper polygon sets and
  point vectors for outlines and smoothing) still use the global allocator. `Scratch` holds
  integer `Point`s, bytes and ints; Clipper paths are `clipper2` values and cannot live there
  until `Scratch` gains a polygon arena. The task closures take `_` for the scratch argument.

#### T1.053 Fabrication output as one task per file [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_OUT_001
- Depends on: T1.006
- Files: crates/ticad-fab/src/lib.rs; crates/ticad-fab/tests/par_identity.rs (new)
- Do: Generate each Gerber layer, drill file and report as its own task through `par_items`
  from an immutable board; within a large layer serialise tiles to text in parallel and
  concatenate in tile order. Files are produced in memory and then written; a file whose content
  hash is unchanged is not rewritten.
- Tests: fab_identical_at_1_2_8_threads (every output byte-identical on corpus boards);
  fab_matches_previous_output_on_corpus; fab_unchanged_file_not_rewritten.
- Review focus: aperture numbering does not depend on task timing; pick-and-place parity with
  KiCad is unchanged.

#### T1.054 Parallel board load [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_IO_001
- Depends on: T1.006
- Files: crates/ticad-sexpr/src/lib.rs (split point finder); crates/ticad-model/src/read.rs
  (top-level fan-out); crates/ticad-model/tests/par_load.rs (new)
- Do: Split parsing at the top-level nodes of the file, parse the nodes and build their items in
  parallel through `par_items`, and number items in file order. Net interning happens before the
  fan-out. The loaded board and the kept source tree must equal today's.
- Tests: load_identical_at_1_2_8_threads (board and tree equal, and the re-saved file
  byte-identical, on every corpus board); load_reference_board_speedup_reported.
- Review focus: no parser state shared between tasks; error positions still refer to the whole
  file; model tasks of this wave add their parsers in their own modules, so merges here are
  mechanical.

#### T1.055 Board fabrication parameters [S]
- Requirements: REQ_OUT_181
- Architecture: ARCH_MODEL_002
- Depends on: T1.003, T1.015
- Files: crates/ticad-model/src/fab.rs; crates/ticad-fab/src/lib.rs (header lines);
  crates/ticad-model/tests/fab_params.rs (new)
- Do: Add `FabParams` on the board: surface finish, mask colour, legend colour, plated board
  edge, castellation, press-fit and edge-connector bevel (with angle). Read and write them from
  the KiCad stackup node where it has them and extension properties otherwise. Make the existing
  fabrication export carry them as attribute comment lines in the outline Gerber, which is the
  only fabrication output of this stage; richer forms belong to the output stage.
  Groundwork for REQ_BRD_018 (stage 4), whose acceptance test is written there.
  Groundwork for REQ_BRD_020 (stage 4), whose acceptance test is written there.
- Tests: req_out_181_fabrication_parameters_stored_with_board (set each, save, reload);
  plated_edge_attribute_in_fab_output; edge_bevel_attribute_in_fab_output.
- Review focus: no vendor-specific vocabulary; an unset parameter writes nothing.

#### T1.056 Change sets [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_003
- Depends on: T1.003
- Files: crates/ticad-core/src/changes.rs (new); crates/ticad-core/src/session.rs (publish on
  apply); crates/ticad-core/tests/changes.rs (new)
- Do: Add `ChangeSet { rev, added, removed, modified (by ItemRef), dirty rectangles per layer,
  nets touched, settings changed }` computed from a commit's operations and published on a
  channel that any number of subscribers read. `Session::dirty_since(rev)` stays and is derived
  from the same data.
- Tests: changeset_lists_items_nets_and_rects_for_each_op_kind; changeset_for_undo_is_the_inverse;
  subscribers_each_see_every_revision_in_order.
- Review focus: a whole-board change is explicit, not an empty rectangle; publishing never
  blocks the writer.

#### T1.057 Rule scope language: full property set and pairwise scopes [M]
- Requirements: REQ_RUL_005, REQ_RUL_006
- Architecture: ARCH_RULE_002
- Depends on: T1.007
- Files: crates/ticad-rules/src/scope.rs; crates/ticad-rules/tests/scope.rs (new)
- Do: Complete the scope expression language so it tests object type, layer, net, net class,
  component, footprint, reference, rule area membership, differential pair membership, via type
  and field values, combined with `&&`, `||`, `!` and parentheses, reading properties through
  `Reflect` so that names match the property table. A spacing rule has a scope for each object
  of the pair (`A.` and `B.`), tried both ways round. The parser, evaluator and most `A.`/`B.`
  properties exist; via type, field values, component and reference tests are completed here.
- Tests: req_rul_005_scope_tests_every_listed_property (one expression per property kind and a
  combined one, evaluated on a fixture board); req_rul_006_separate_scopes_for_each_object_of_a_pair
  (`A.Type == 'via' && B.NetClass == 'HV'` matches in either order and only then).
- Review focus: KiCad custom-rule files evaluate as before; `could_match` pre-filter stays
  correct for the new properties; unknown property is an error with a position.

#### T1.058 Differential pair definitions [S]
- Requirements: REQ_RTE_045, REQ_RUL_034, REQ_RUL_035
- Architecture: ARCH_RULE_001
- Depends on: T1.007
- Files: crates/ticad-rules/src/diffpair.rs (new); crates/ticad-rules/tests/diffpair.rs (new)
- Do: Add `DiffPair { name, positive, negative, source: Inferred | Explicit }` in the rule set.
  Infer pairs from two nets whose names differ only by a positive and negative suffix (`+`/`-`,
  `_P`/`_N`, `P`/`N`), with the suffix list as data; let the user define a pair from any two
  nets, stored with the design. Suffix inference exists as `dp_complement`; the pair object and
  explicit pairs are new.
- Tests: req_rul_034_pair_inferred_from_suffixes; req_rul_035_pair_defined_from_any_two_nets
  (explicit pair survives save and reload and overrides inference);
  req_rte_045_pair_recognised_by_suffix_or_definition (`is_coupled_pair` answers from both sources).
- Review focus: inference is deterministic when names are ambiguous; a net is in at most one pair.

#### T1.059 GPU compute queue per device [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_001, ARCH_REND_006
- Depends on: T1.010
- Files: crates/ticad-gpu/src/queue.rs (new); crates/ticad-gpu/src/lib.rs (`CapsuleBroadphase`
  submit path); crates/ticad-gpu/tests/queue.rs (new)
- Do: Add a compute queue per device: workers submit a pass and receive the read-back through a
  channel when the device signals completion, so no thread blocks on the GPU. Build `GpuPool {
  render, compute }` at start: one device shared when there is one GPU, different devices when
  there are several. `CapsuleBroadphase` submits through the queue; its results do not change.
- Tests: compute_queue_does_not_block_submitter; broadphase_pairs_identical_through_queue;
  gpu_pool_single_device_shared.
- Review focus: results are independent of which device ran the pass; the software adapter's
  threads are accounted for against the thread limit as the architecture says.

### Wave 3

#### T1.060 Footprints, zones, graphics and the new kinds on the persistent store [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_MODEL_001
- Depends on: T1.017
- Files: crates/ticad-model/src/board.rs; call sites across crates where the `Vec` API differs
  (mostly crates/ticad-engine/src/structure.rs, crates/ticad-core/src/save.rs)
- Do: Change `Board::footprints`, `zones`, `graphics` and every item collection added by the
  model tasks to `Store<T>`, and make `Board` cheap to clone (the net table and settings behind
  `Arc`). After this a board version costs in proportion to what changed. Zone fill polygons sit
  behind their own `Arc` so that an unrefilled zone shares its fills between versions.
- Tests: board_clone_is_pointer_copy_per_kind; move_one_footprint_copies_few_chunks (on the
  reference board, the bytes not shared with the previous version are under 64 kB);
  existing workspace tests and CI parity checks unchanged.
- Review focus: no remaining `Vec` of items on `Board`; `find_pad` and footprint lookup by
  reference use an index, not a scan.

#### T1.061 Snapshots and the latest-snapshot pointer [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_CORE_005
- Depends on: T1.017, T1.056
- Files: crates/ticad-core/src/snapshot.rs (new); crates/ticad-core/src/session.rs (publish);
  crates/ticad-core/tests/snapshot.rs (new)
- Do: Add `Snapshot { rev, board: Arc<Board>, index, connectivity, violations }` with each
  derived part optional and tagged with the revision it is valid for; `Session::snapshot() ->
  Arc<Snapshot>`; and a `Latest` handle (an atomically swapped pointer) that readers load without
  blocking and the session stores to after every commit and whenever a derived part arrives.
- Tests: snapshot_unchanged_by_later_commits; latest_load_never_blocks_writer (readers spinning
  on `load` while 10,000 commits apply; all see whole revisions in non-decreasing order);
  derived_part_tagged_with_its_revision.
- Review focus: no lock in `load`; a derived part of an older revision is never presented as
  current; old versions are freed when the last reader drops them.

#### T1.062 Session history: named commits, depth limit, list and jump [M]
- Requirements: REQ_UI_175, REQ_UI_178
- Architecture: ARCH_CORE_001, ARCH_CORE_002
- Depends on: T1.023
- Files: crates/ticad-core/src/history.rs (new); crates/ticad-core/src/session.rs (uses it);
  crates/ticad-core/tests/history.rs (new)
- Do: Move the undo and redo stacks into `History`: each commit has an ID, a title (the command
  that made it), a user ID and its inverse operations. Add `Session::apply_named`, `history()
  -> Vec<Entry>` covering undone entries too, `jump_to(entry)` which undoes or redoes to that
  state, and `set_depth(n)` which drops the oldest entries beyond n. `undo`, `redo` and
  `history() -> Vec<String>` keep working for callers.
  Groundwork for REQ_UI_177 (stage 2), whose acceptance test is written there.
- Tests: req_ui_175_undo_depth_setting (depth 3: after five commits only three can be undone;
  raising the depth affects new commits only); history_list_names_each_operation;
  req_ui_178_jump_to_any_history_entry (jump back four, forward two; boards equal the states
  recorded at those entries).
- Review focus: jumping is the same code as repeated undo or redo; dropped entries free their
  board versions; entry IDs are stable for the life of the session.

#### T1.063 Structural edits as operations [M]
- Requirements: REQ_UI_174
- Architecture: ARCH_CORE_001
- Depends on: T1.023
- Files: crates/ticad-engine/src/structure.rs; crates/ticad-core/src/session.rs (`restructure`
  removed); crates/ticad-engine/tests/structure_ops.rs (new)
- Do: Make netlist import, placement from a table, outline setting, zone add and change, and
  net-class edits produce generic operations (T1.023) applied as one commit each, in place of
  `Session::restructure` and its whole-tree replacement. Their dirty areas become the bounds of
  what they changed, not the whole board. Reply text is unchanged.
- Tests: req_ui_174_structural_edits_undo_and_redo (import a netlist, set an outline, add a zone,
  change a net class; undo each in turn back to the original board, redo forward, and compare
  the saved files at both ends byte for byte); existing structure tests unchanged.
- Review focus: no caller of `restructure` remains; a netlist import is exactly one undo step.

#### T1.064 Board file writers for every item kind [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_001
- Depends on: T1.023, T1.015
- Files: crates/ticad-core/src/save.rs; crates/ticad-core/tests/save_generic.rs (new)
- Do: Generalise `update_tree`: for any item added, removed or replaced since load (found by
  UUID), insert, delete or rewrite just that node using the kind's `to_node`, and leave every
  other node's source text untouched. New nodes go where KiCad would write them. Settings nodes
  (layers, setup, stackup, extension properties) are rewritten only when their value changed.
- Tests: save_edit_one_item_of_each_kind_is_minimal_diff (for each `ItemKind`, change one item:
  only that node's lines differ); save_unchanged_board_is_byte_identical_on_corpus;
  save_then_load_gives_equal_board_for_each_kind; kicad_cli_opens_saved_fixture.
- Review focus: formatting matches KiCad's exactly; node order is deterministic and independent
  of edit order; nothing is written from derived data.

#### T1.065 Generic object commands [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_EDIT_004, ARCH_UI_003
- Depends on: T1.008, T1.023
- Files: crates/ticad-edit/src/commands/object.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_object.rs (new)
- Do: Register `object.add kind [prop=value ...]`, `object.set target prop=value ...`,
  `object.get target [prop]`, `object.remove target` and `object.kinds`/`object.props kind`,
  working on any item kind and on the design settings through `Reflect`. A target is a UUID, a
  reference (`U3`, `U3.7`) or a name. Each invocation is one commit. Values are parsed by type
  with T1.004's rules. These commands are how every model capability of this stage is reachable
  before its dedicated tool exists.
- Tests: object_add_set_get_remove_for_every_kind; object_set_rejects_unknown_property_with_list;
  object_commands_are_single_undo_steps.
- Review focus: no per-kind code in the handlers; error messages list valid properties and
  types; lengths accept units.

#### T1.066 Parity test kit [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_006
- Depends on: T1.026, T1.027
- Files: crates/ticad-testkit/ (new crate, test support only: lib.rs); Cargo.toml (members)
- Do: Add the helper every command test uses: `parity(board, id, params)` runs the command on
  three fresh engines, through `Registry::invoke`, through the tl line from `format_line`, and
  through the MCP tool call, and asserts that the three saved boards are byte-identical, the
  replies equal and the undo history one entry longer in each. Also `corpus(name)`, `fixture(name)`
  and `saved_bytes(engine)`.
- Tests: parity_helper_detects_a_divergent_front_end (a deliberately wrong tl alias fails);
  parity_helper_passes_for_place_move.
- Review focus: UIG-065; the helper compares files, not in-memory structures; it cannot pass
  vacuously when a front-end refuses the command.

#### T1.067 tl dispatch through the registry [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_002, ARCH_UI_003
- Depends on: T1.026, T1.032, T1.033, T1.034, T1.035, T1.036, T1.037
- Files: crates/ticad-dsl/src/lib.rs; crates/ticad-dsl/src/short.rs (new: short forms as a table)
- Do: Replace the hand-written `match` in `run` by a table of short forms, each rewriting its
  tokens to a registry ID and parameters, then `invoke`. Stop-on-attention behaviour, streaming
  execution, the deny filter and reply text stay exactly as they are. After this no tl word
  calls an engine method directly.
  Groundwork for REQ_UI_278 (stage 5), whose acceptance test is written there.
- Tests: short_forms_and_long_names_give_same_board (each short form and its long name
  on a corpus board); existing tl tests, the scripted agent test and the route-mode replay
  unchanged; tl_has_no_direct_engine_calls (source lint).
- Review focus: token-for-token compatibility of existing scripts; the deny list applies to IDs
  and to their aliases alike.

#### T1.069 Named rule sets [S]
- Requirements: REQ_RUL_010
- Architecture: ARCH_RULE_001
- Depends on: T1.024, T1.025
- Files: crates/ticad-rules/src/sets.rs (new); crates/ticad-rules/tests/sets.rs (new)
- Do: Add named rule sets: a set is a named group of rule values that the user assigns to any
  number of nets or net classes; the resolver reads the set by reference, so editing the set
  changes the value for every assignee. Stored with the design settings.
- Tests: req_rul_010_editing_a_set_updates_every_assignee (assign one set to two classes and a
  net; change its width; all three resolve to the new value; save and reload).
- Review focus: assignment is by reference, never a copy; deleting a set in use is refused with
  the list of assignees.

#### T1.070 Object-pair clearance table [S]
- Requirements: REQ_RUL_031
- Architecture: ARCH_RULE_001
- Depends on: T1.024
- Files: crates/ticad-rules/src/pairs.rs (new); crates/ticad-rules/src/resolver.rs (lookup);
  crates/ticad-rules/tests/pairs.rs (new)
- Do: Add the default clearance table by object type pair over track, SMD pad, through-hole pad,
  via, zone, hole, text and board outline, symmetric, with unset cells falling back to the board
  clearance. The resolver consults it at the board-default level of the precedence.
- Tests: req_rul_031_clearance_by_object_type_pair (via-to-track and pad-to-zone cells differ from
  the default; DRC and route-mode use them; unset cells use the default; round trip).
- Review focus: the GPU broad-phase minimum still bounds every table value; KiCad parity is
  unchanged when the table is empty.

#### T1.071 Rule precedence and per-object overrides [S]
- Requirements: REQ_RUL_007, REQ_RUL_011
- Architecture: ARCH_RULE_002
- Depends on: T1.024, T1.057
- Files: crates/ticad-rules/src/resolver.rs; crates/ticad-rules/src/precedence.rs (new);
  crates/ticad-rules/tests/precedence.rs (new)
- Do: Fix the precedence in one place: per-object override, then custom rules in priority order
  (later rule wins on a tie, as KiCad), then net class or rule set, then the pair table and the
  board default; `precedence::describe()` gives the order as text for display. Apply overrides of
  clearance, mask expansion, paste margin and thermal settings set on a pad, footprint, net or
  zone in place of the rule value, for every consumer of the resolver.
- Tests: req_rul_007_overlapping_rules_resolve_in_documented_order (one fixture per adjacent pair
  of precedence levels; the described order matches behaviour);
  req_rul_011_object_overrides_replace_rule_values (pad clearance override used by route-mode and
  DRC; footprint mask and paste overrides returned by the resolver; zone thermal settings).
- Review focus: resolved clearance parity with KiCad through the bridge is unchanged; there is no
  second precedence implementation in the router or the zone filler.

#### T1.072 Differential pairs as scope objects, with width and gap values [S]
- Requirements: REQ_RUL_036, REQ_RUL_123
- Architecture: ARCH_RULE_001, ARCH_RULE_002
- Depends on: T1.024, T1.057, T1.058
- Files: crates/ticad-rules/src/diffpair.rs; crates/ticad-rules/src/scope.rs (two properties);
  crates/ticad-rules/tests/diffpair_rules.rs (new)
- Do: Add differential pair classes and expose pairs and pair classes to scope expressions
  (`A.DiffPair`, `A.DiffPairClass`, `A.inDiffPair('name*')`). Add the rule kinds pair width and
  pair gap with minimum, preferred and maximum values per layer, resolved for a pair on a layer.
- Tests: req_rul_036_scopes_select_pairs_and_pair_classes; req_rul_123_pair_width_and_gap_min_pref_max_per_layer
  (different gap on outer and inner layers resolves per layer; round trip through the rule file).
- Review focus: KiCad's `inDiffPair` semantics are kept; values resolve for the pair, not for
  each net separately.

#### T1.073 Net groups and matched groups [S]
- Requirements: REQ_RTE_069, REQ_RUL_038
- Architecture: ARCH_RULE_001
- Depends on: T1.024
- Files: crates/ticad-rules/src/groups.rs (new); crates/ticad-rules/tests/groups.rs (new)
- Do: Add `NetGroup { name, members: nets, differential pairs or pin pairs }` and the rule kinds
  length, delay and skew that target a group, with a matched group holding a tolerance relative
  to the longest member or to a set target. This task is the definition and resolution
  (`Resolver::group_limits(group)`); measuring lengths against it belongs to the signal stage.
- Tests: req_rul_038_groups_of_nets_or_pin_pairs_targeted_by_rules;
  req_rte_069_matched_group_tolerance_to_longest_or_target (both forms defined, resolved, saved
  and reloaded; given member lengths, `within_tolerance` answers correctly).
- Review focus: a group member that no longer exists is reported by the integrity check, not
  silently dropped; tolerance arithmetic is in integer nanometres or picoseconds.

#### T1.074 Pin-pair rule targets [S]
- Requirements: REQ_RUL_039, REQ_RTE_075
- Architecture: ARCH_RULE_001
- Depends on: T1.024
- Files: crates/ticad-rules/src/pinpair.rs (new); crates/ticad-rules/tests/pinpair.rs (new)
- Do: Add `PinPair { net, from: pad, to: pad }` as a rule target, so that a length or delay rule
  applies between a chosen pin pair of a multi-pin net and not to the whole net. Pads are named
  by reference and pad number and follow reannotation by UUID.
- Tests: req_rul_039_rule_targets_pin_pair_within_net; req_rte_075_length_and_delay_rules_between_pin_pair
  (two pin pairs of one net carry different limits; resolved, saved, reloaded).
- Review focus: a pin pair whose pads are not on its net is an error at definition.

#### T1.075 Extended nets through series components [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_RULE_001
- Depends on: T1.024
- Files: crates/ticad-rules/src/xnet.rs (new); crates/ticad-rules/tests/xnet.rs (new)
- Do: Add extended nets: a signal path made of the nets joined by two-pin series passives,
  derived from the netlist by a rule the user controls (component class or reference pattern),
  or defined explicitly. Length and delay rules can target an extended net; `Resolver` returns
  the member nets and the series components for a target.
  Groundwork for REQ_RTE_074 (stage 3), whose acceptance test is written there.
- Tests: length_rule_applies_through_series_passive (driver, series resistor,
  receiver: one extended net with both nets; a length rule on it resolves for both; explicit
  definition overrides derivation).
- Review focus: derivation is deterministic; components with more than two pins are never
  treated as series elements.

#### T1.076 Component classes, side and rotation restrictions [S]
- Requirements: REQ_RUL_032, REQ_BRD_156, REQ_BRD_158, REQ_LIB_055
- Architecture: ARCH_RULE_001, ARCH_MODEL_003
- Depends on: T1.024, T1.057
- Files: crates/ticad-rules/src/compclass.rs (new); crates/ticad-model/src/footprint.rs
  (`component_class`); crates/ticad-rules/tests/compclass.rs (new)
- Do: Let a footprint carry component classes (stored on the footprint, read from KiCad's
  component class node), and let scopes select them (`A.ComponentClass`). Add the placement rule
  kinds allowed side (top, bottom) and allowed rotations (a list of angles) for a component or a
  component class, with `Resolver::placement_limits(component)`.
- Tests: req_lib_055_footprint_carries_component_class; req_rul_032_scopes_select_component_classes;
  req_brd_156_component_restricted_to_a_side; req_brd_158_class_restricted_to_rotations (the
  resolver returns the limits and `allows(side, angle)` answers).
- Review focus: the limits are rules like any other (precedence, enable, severity); nothing here
  moves or rejects a placement yet beyond the query.

#### T1.077 Stored routing and via rules [S]
- Requirements: REQ_RUL_142, REQ_RUL_143, REQ_RUL_078
- Architecture: ARCH_RULE_001
- Depends on: T1.024
- Files: crates/ticad-rules/src/stored.rs (new); crates/ticad-route/src/auto.rs and finish.rs
  (read priority and corner style); crates/ticad-rules/tests/stored.rs (new)
- Do: Add the rule kinds routing priority and corner style (45 degrees, 90 degrees, rounded, any
  angle) per net or net class, and via protection (tented, plugged or open) by scope. The
  finishing router orders connections by priority and uses the corner style it supports; the
  via rule resolves to the value later written to mask layers.
- Tests: req_rul_142_routing_priority_orders_autorouting (the higher-priority net is routed
  first on a fixture); req_rul_143_corner_style_stored_and_read_by_router;
  req_rul_078_scope_sets_via_tenting (two scopes resolve to different protection).
- Review focus: with no such rules the router's behaviour and results are unchanged.

#### T1.078 Rule file writer and round trip [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_RULE_003
- Depends on: T1.024, T1.057
- Files: crates/ticad-rules/src/file.rs; crates/ticad-rules/tests/file_round_trip.rs (new)
- Do: Add `write_rules(&RuleSet) -> String` beside the existing `parse_rules`, covering
  everything the rule model holds (every rule kind, both scopes, per-layer values, severity,
  enable, priority, and through later tasks the tables, groups and pairs), in KiCad's
  `.kicad_dru` syntax with ticad's additions as constructs KiCad ignores. Writing is
  deterministic; a parsed file is written back byte-identically.
  Groundwork for REQ_RUL_004 (stage 3), whose acceptance test is written there.
- Tests: rules_as_text_round_trip_everything (a rule set using every construct:
  write, parse, compare equal; parse, write, compare bytes); corpus_dru_files_round_trip_byte_identical.
- Review focus: every field of the rule model is written (a field-coverage test fails when a new
  field is added without writer support); comments and layout of user-written files survive.

#### T1.079 Capability profiles [S]
- Requirements: REQ_RUL_023, REQ_OUT_186
- Architecture: ARCH_RULE_003
- Depends on: T1.024
- Files: crates/ticad-rules/src/profile.rs (new); examples/profiles/generic-class2.toml (new);
  crates/ticad-rules/tests/profile.rs (new)
- Do: Add `Profile`: a TOML file of named limits (minimum track, space, drill, annular ring, mask
  web, aspect ratio) and `Profile::to_rules()` giving ordinary rules marked with their source;
  `rules.load_profile FILE` applies them as one commit. A profile is user data: ticad ships only
  a generic example and nothing named after a manufacturer.
- Tests: req_rul_023_named_profile_applies_limits_as_rules (load the example: each limit becomes
  a rule that DRC then enforces); req_out_186_capability_rule_set_import (track, spacing, drill
  and annular ring limits imported and resolved).
- Review focus: no vendor name or vendor-specific field anywhere; loading a profile twice does
  not duplicate rules.

#### T1.080 Via spans [S]
- Requirements: REQ_BRD_040
- Architecture: ARCH_MODEL_002
- Depends on: T1.038
- Files: crates/ticad-model/src/stack.rs (`ViaSpan`); crates/ticad-model/tests/via_span.rs (new)
- Do: Add the permitted via spans to the stack: through, blind, buried, micro, and stacked or
  staggered micro spans, each a named pair of copper layers with a kind. `LayerStack::span_allowed
  (from, to)` and `spans_between(a, b)` answer for the router and the via tool.
- Tests: req_brd_040_permitted_via_spans (define one of each kind on an 8-layer stack; allowed and
  refused spans answer correctly; a span naming a missing layer is rejected; round trip).
- Review focus: spans refer to stack layers by identity, so reordering or renaming a layer keeps
  them valid.

#### T1.081 Materials library [S]
- Requirements: REQ_BRD_033
- Architecture: ARCH_MODEL_002, ARCH_IO_002
- Depends on: T1.038, T1.013
- Files: crates/ticad-project/src/materials.rs (new); examples/materials/generic.toml (new);
  crates/ticad-project/tests/materials.rs (new)
- Do: Add a user-editable materials library file (TOML): dielectrics, copper weights and solder
  masks, each with properties given at one or more frequencies. `Materials::load`, `save` and
  `at(material, frequency)` (interpolated); selecting a material into a stack layer copies its
  name and nominal values.
- Tests: req_brd_033_materials_library_edit_and_select (add a dielectric with two frequency
  points, save, reload, select it into a layer; `at` interpolates between the points).
- Review focus: generic example materials only; the file is written deterministically.

#### T1.082 Board regions with their own stacks, bend lines and flex layer types [M]
- Requirements: REQ_BRD_023, REQ_BRD_024
- Architecture: ARCH_MODEL_002, ARCH_MODEL_004
- Depends on: T1.038, T1.046
- Files: crates/ticad-model/src/region.rs; crates/ticad-fab/src/lib.rs (header lines);
  crates/ticad-model/tests/region.rs (new)
- Do: Add `BoardRegion { name, outline, stack, kind: Rigid | Flex }` dividing the board, each
  region with its own layer stack; `BendLine { region, line, angle, radius, sequence }` in flex
  regions; and the flex layer types coverlay, stiffener, adhesive, bend area and
  pressure-sensitive adhesive in a region's stack. `Board::stack_at(point)` answers which stack
  applies. Stored in extension properties. The existing fabrication export lists the regions
  and their flex layers in its header comments.
  Groundwork for REQ_BRD_026 (stage 4), whose acceptance test is written there.
- Tests: req_brd_023_named_regions_with_own_stacks (two regions, rigid and flex; `stack_at`
  answers for points in each; round trip); req_brd_024_bend_lines_with_angle_radius_sequence;
  flex_layer_types_per_region_in_fab_output.
- Review focus: regions partition the board outline (overlap is an integrity finding); bend
  lines outside a flex region are rejected.

#### T1.083 Padstack anti-pad, thermal relief and route keep-out shapes [S]
- Requirements: REQ_LIB_006, REQ_LIB_007, REQ_LIB_008
- Architecture: ARCH_MODEL_003
- Depends on: T1.040
- Files: crates/ticad-model/src/padstack.rs; crates/ticad-zone/src/lib.rs (reads the shapes);
  crates/ticad-model/tests/padstack_shapes.rs (new)
- Do: Let a padstack carry, per copper layer, an anti-pad shape that overrides the rule-derived
  plane clearance, a thermal relief shape that overrides the rule-derived relief, and a route
  keep-out shape. The zone filler uses the anti-pad and thermal shapes when present; the route
  keep-out is exposed as `keepout_on(layer)` for the router's checks.
- Tests: req_lib_006_anti_pad_overrides_plane_clearance (fill around a via with a square anti-pad
  on one layer only); req_lib_007_thermal_shape_overrides_rule_relief;
  req_lib_008_route_keepout_per_layer (shape stored, round-tripped and returned per layer).
- Review focus: zone fill parity with KiCad is unchanged when no shape is set.

#### T1.084 Pad holes: slots, offset, plating, tolerance and drill symbol [S]
- Requirements: REQ_LIB_011, REQ_LIB_012
- Architecture: ARCH_MODEL_003
- Depends on: T1.040
- Files: crates/ticad-model/src/padstack.rs (`Drill`); crates/ticad-model/tests/drill.rs (new)
- Do: Complete `Drill`: round or slotted with independent X and Y sizes, an offset from the pad
  centre and a plating state, on pads and vias; plus a drill tolerance (plus and minus) and a
  drill-chart symbol. Round and slotted holes with offset exist; tolerance and symbol are new and
  go in extension properties.
- Tests: req_lib_011_round_and_slotted_holes_with_offset_and_plating (hole-to-hole and
  hole-to-copper distances use the slot shape and offset); req_lib_012_drill_tolerance_and_symbol_stored.
- Review focus: the Excellon output and its KiCad parity are unchanged.

#### T1.085 Pad types, fabrication property and castellation [S]
- Requirements: REQ_LIB_010, REQ_LIB_018
- Architecture: ARCH_MODEL_003
- Depends on: T1.039
- Files: crates/ticad-model/src/pad.rs (`PadKind`, `FabProperty`); crates/ticad-fab/src/lib.rs
  (pad attribute); crates/ticad-model/tests/pad_kind.rs (new)
- Do: Complete `PadKind` (plated through-hole, SMD, edge connector, non-plated hole,
  aperture-only with no copper) and add `FabProperty` (none, BGA, global fiducial, local
  fiducial, test point, heatsink, castellated, mechanical, press-fit). The Gerber writer emits
  the matching X2 aperture function attribute, which is how the castellated attribute reaches
  the fabrication output.
  Groundwork for REQ_BRD_019 (stage 4), whose acceptance test is written there.
- Tests: req_lib_010_pad_types_including_aperture_only (an aperture-only pad contributes no
  copper to the index or connectivity); req_lib_018_one_fabrication_property_per_pad;
  castellated_pad_attribute_in_fab_output.
- Review focus: Gerber output is unchanged for pads with no property; X2 attribute values follow
  the Gerber specification.

#### T1.086 Pad number, pin function and pad-to-die length [S]
- Requirements: REQ_LIB_020, REQ_LIB_021
- Architecture: ARCH_MODEL_003
- Depends on: T1.040
- Files: crates/ticad-model/src/pad.rs; crates/ticad-engine/src/structure.rs (netlist pin data);
  crates/ticad-model/tests/pad_identity.rs (new)
- Do: Keep alphanumeric pad numbers that need not be unique in a footprint (`find_pads` returns
  all of them, which exists today); store the pin function name and electrical pin type taken
  from the netlist at import; store a pad-to-die length or delay. Add `Board::net_pad_to_die(net)`
  so that the net length used in matching includes it.
  Groundwork for REQ_LIB_022 (stage 3), whose acceptance test is written there.
- Tests: req_lib_020_duplicate_alphanumeric_pad_numbers; req_lib_021_pin_function_and_type_from_netlist;
  pad_to_die_length_added_to_net_length (the accessor sums the pads of a net and a
  matched-group check of T1.073 includes it).
- Review focus: netlist re-import updates pin function without touching user-set pad data.

#### T1.087 Footprint layers and private layers [S]
- Requirements: REQ_LIB_039
- Architecture: ARCH_MODEL_003
- Depends on: T1.018
- Files: crates/ticad-model/src/footprint.rs (`private_layers`); crates/ticad-model/tests/fp_layers.rs (new)
- Do: Confirm and test footprint graphics on copper, silkscreen, fabrication, courtyard, mask,
  paste, adhesive and user layers (this exists), and add private layers: a footprint lists layers
  whose graphics are kept in the file and in the model but excluded from the board's renderer
  scene, checks and outputs.
  Groundwork for REQ_LIB_054 (stage 3), whose acceptance test is written there.
- Tests: req_lib_039_footprint_graphics_on_every_layer_class (one graphic per class loads,
  renders and round-trips); private_layer_graphics_not_on_board (present in the
  model and file, absent from the board scene, DRC and Gerber).
- Review focus: exclusion happens in one accessor (`board_graphics()`), not at each consumer.

#### T1.088 Footprint courtyards and component heights [S]
- Requirements: REQ_LIB_041, REQ_LIB_043
- Architecture: ARCH_MODEL_003
- Depends on: T1.003
- Files: crates/ticad-model/src/footprint.rs (`courtyard`, `heights`);
  crates/ticad-engine/src/lib.rs (`courtyard` uses the model's); crates/ticad-model/tests/courtyard.rs (new)
- Do: Give `Footprint::courtyard(side) -> Option<Polygon>` built from its courtyard-layer
  graphics on each side (closed outline, arcs kept), replacing the engine's bounding-rectangle
  helper, and store a minimum and maximum component height for the footprint and for each named
  outline region within it (extension properties).
- Tests: req_lib_041_courtyard_outline_per_side (an L-shaped courtyard: the existing overlap
  query uses the outline, not the rectangle); req_lib_043_heights_for_footprint_and_regions.
- Review focus: an open or missing courtyard is reported, not approximated silently; the
  placement score's behaviour on rectangular courtyards is unchanged.

#### T1.089 Flipping a footprint swaps its layer pairs [S]
- Requirements: REQ_LIB_040
- Architecture: ARCH_MODEL_003, ARCH_CORE_001
- Depends on: T1.018, T1.023
- Files: crates/ticad-core/src/ops.rs (`FlipFootprint`); crates/ticad-edit/src/commands/edit.rs
  (`place.flip`); crates/ticad-core/tests/flip.rs (new)
- Do: Add the `FlipFootprint` operation and the `place.flip` command: every pad, graphic, text,
  zone and field of the footprint moves to the paired layer (T1.018's pairs), geometry is
  mirrored about the footprint's axis and the angle adjusted, as KiCad does. The operation is its
  own inverse.
- Tests: req_lib_040_flip_swaps_top_and_bottom_layer_pairs (flip a corpus footprint: the result
  equals the same flip done by KiCad through the bridge; flipping twice restores the file byte
  for byte).
- Review focus: private layers and user pairs follow the pairing data; pad nets are untouched.

#### T1.090 Footprint zones and rule areas [S]
- Requirements: REQ_LIB_045
- Architecture: ARCH_MODEL_003, ARCH_MODEL_004
- Depends on: T1.046
- Files: crates/ticad-model/src/footprint.rs (`zones`, `areas`); crates/ticad-core/src/ops.rs
  (footprint move carries them); crates/ticad-model/tests/fp_zones.rs (new)
- Do: Let a footprint contain zones and rule areas, read from the footprint's zone nodes. They
  are held in footprint coordinates and appear on the board through `Board::areas()` and the zone
  list at the footprint's position, so the filler, the resolver and DRC treat them as board
  objects; moving, rotating or flipping the footprint moves them.
- Tests: req_lib_045_footprint_keepout_moves_with_footprint_and_acts_on_board (a footprint with a
  keep-out: zone fill avoids it; after `place.move` the fill avoids the new position; round trip).
- Review focus: no duplicated storage (the board view is derived); UUIDs of footprint zones are
  stable across moves.
- Limits (follow-ups): only footprint keep-outs act on the board. Copper (non-rule-area) zones in
  a footprint are read and written back but not filled; their fills need a footprint-frame home
  and a write-back in `ticad-zone`. The router's keep-out check (`ticad-route`) and the scene
  renderer (`ticad-render`) still read `Board::zones` only; they move to `Board::areas()` or the
  derived view in a follow-up. Adding or removing a footprint zone on save is not written yet
  (only changes to existing ones).

#### T1.091 Text variables [S]
- Requirements: REQ_BRD_080, REQ_LIB_047, REQ_LIB_101
- Architecture: ARCH_MODEL_006
- Depends on: T1.043
- Files: crates/ticad-model/src/annot/vars.rs (new); crates/ticad-model/tests/text_vars.rs (new)
- Do: Add `resolve_text(board, item) -> String`: board-level variables (title, revision, date,
  board thickness, layer name of the text's layer, and user-defined project variables) and
  footprint-level ones (`${REFERENCE}`, `${VALUE}`, any field or component parameter by name,
  and `${REF:FIELD}` cross-references). Rendering, checks and outputs use the resolved text; the
  file keeps the unresolved text. Showing a component parameter on the board is a text whose
  content is its variable.
- Tests: req_brd_080_board_text_variables_substituted (each listed variable; thickness follows a
  stack change); req_lib_047_footprint_text_variables_resolved; req_lib_101_component_parameter_shown_as_text.
- Review focus: an undefined variable is left visible as written; recursion is bounded; no
  variable reads the clock at save time (the date is a stored value).

#### T1.092 Outline fonts [M]
- Requirements: REQ_LIB_048
- Architecture: ARCH_MODEL_006
- Depends on: T1.043, T1.009
- Files: crates/ticad-model/src/font.rs (new); crates/ticad-model/src/annot/text.rs (font choice);
  crates/ticad-render/src/text.rs; crates/ticad-model/tests/font.rs (new);
  crates/ticad-model/tests/fixtures/test-font.ttf (new, freely licensed)
- Do: Lay out text in system TrueType and OpenType fonts as well as the stroke font: find fonts
  by family name through the platform crate's font directories, shape with a pure-Rust shaper,
  flatten glyph outlines to polygons within the arc tolerance, and cache the tessellation per
  string and size. A missing font falls back to the stroke font with a note. The renderer draws
  the polygons.
- Tests: req_lib_048_text_in_stroke_and_outline_fonts (the same string in the stroke font and in
  the fixture font: outlines as expected, rendered image matches the golden, round trip keeps
  the font name); font_missing_falls_back_with_note; font_tessellation_cached.
- Review focus: layout is deterministic for a given font file; no font file path is written into
  the board; tessellation runs off the UI thread.

#### T1.093 Linear dimensions associated with geometry [M]
- Requirements: REQ_OUT_101, REQ_OUT_102
- Architecture: ARCH_MODEL_006
- Depends on: T1.043
- Files: crates/ticad-model/src/annot/dimension.rs; crates/ticad-model/src/annot/anchor.rs (new);
  crates/ticad-model/tests/dimension_linear.rs (new)
- Do: Add `Dimension` with the aligned, horizontal and vertical linear kinds and baseline
  dimensions sharing one datum, and the `Anchor` type that ties a dimension end to a feature of an
  item (a pad centre, a track end, a graphic vertex, an arc centre, an outline corner) by UUID.
  `Dimension::measure(board)` reads the anchors; `layout()` gives the lines, arrows and text as
  primitives. Read and write KiCad's dimension nodes, with anchors in extension properties.
- Tests: req_out_101_aligned_horizontal_vertical_dimensions_follow_geometry (move the anchored
  footprint: the measured value and layout change with it); req_out_102_baseline_dimensions_update
  (three dimensions from one datum follow a moved feature).
- Review focus: a dimension whose anchor item is deleted keeps its last position and is marked
  unanchored; measured values are exact integers.

#### T1.094 Tables [S]
- Requirements: REQ_BRD_230
- Architecture: ARCH_MODEL_006
- Depends on: T1.043
- Files: crates/ticad-model/src/annot/table.rs; crates/ticad-model/tests/table.rs (new)
- Do: Add `Table`: rows and columns of text cells with column widths, row heights, borders,
  merged cells and a layer, placed on any mechanical or documentation layer; `layout()` gives
  lines and texts as primitives. A table carries an optional `source` (none, layer stack, board
  characteristics, drills) for the generated tables of T1.137. Read and write KiCad's table node.
- Tests: req_brd_230_tables_on_documentation_layers (a 3 by 4 table with a merged cell: layout,
  render and round trip).
- Review focus: cell text goes through the same layout and variable resolution as other text.

#### T1.095 Height-restricted areas [S]
- Requirements: REQ_BRD_148
- Architecture: ARCH_MODEL_004
- Depends on: T1.046
- Files: crates/ticad-model/src/area.rs (`HeightLimit`); crates/ticad-model/tests/area_height.rs (new)
- Do: Add the height variant of `RuleArea`: a minimum and maximum component height per board
  side inside an outline, and `Board::height_limits_at(point, side)`. The check that compares
  component heights with it belongs to the checking stage.
- Tests: req_brd_148_height_limits_per_side_in_area (two overlapping areas: the tighter limit
  applies; top and bottom differ; round trip).
- Review focus: the limit applies by side, not by copper layer.

#### T1.096 Rooms bound to components [S]
- Requirements: REQ_BRD_140
- Architecture: ARCH_MODEL_004
- Depends on: T1.046, T1.044
- Files: crates/ticad-model/src/area.rs (`Room`); crates/ticad-model/tests/room.rs (new)
- Do: Add the room variant of `RuleArea`: a named area bound to a component set given as a
  schematic sheet path, a component class or a group. `Room::components(board)` evaluates the
  binding against the current board, so components added to the sheet or class later belong to
  the room.
- Tests: req_brd_140_room_bound_to_sheet_class_or_group (one room of each binding; membership
  follows a netlist change; round trip).
- Review focus: the binding is stored, never the resolved list.

#### T1.097 Area membership and rules scoped to areas [M]
- Requirements: REQ_BRD_144, REQ_RUL_033
- Architecture: ARCH_MODEL_004, ARCH_RULE_002
- Depends on: T1.046, T1.057
- Files: crates/ticad-rules/src/areas.rs (new); crates/ticad-rules/src/resolver.rs;
  crates/ticad-rules/tests/areas.rs (new)
- Do: Add `Board::areas_at(point, layer)` and item-in-area membership answered through the
  spatial index, and build the membership table once per board version before any fan-out (this
  replaces the lock-guarded cache for good). Make every rule kind, not only clearance, honour
  area scopes: clearance, track width, component height and via style inside a rule area or a
  board region, on all layers or on one.
- Tests: req_brd_144_rules_scoped_to_rule_area (inside a named area the width, clearance, height
  and via rules resolve to the area's values, outside to the board's);
  req_rul_033_region_rules_on_all_layers_or_one (a rule limited to one layer of a region).
- Review focus: membership of an item straddling the boundary follows KiCad's `insideArea` and
  `intersectsArea`; the table is immutable during a parallel run.

#### T1.098 Exclusion from the bill of materials and from placement output [S]
- Requirements: REQ_BRD_198, REQ_BRD_199
- Architecture: ARCH_MODEL_005
- Depends on: T1.045, T1.042
- Files: crates/ticad-model/src/variant.rs (`resolved` flags); crates/ticad-fab/src/outputs.rs
  (reads `resolved`); crates/ticad-model/tests/exclude_flags.rs (new)
- Do: Make exclude-from-BOM and exclude-from-placement independent flags on a component,
  separate from the fitted state of the active variant, and have the existing BOM and placement
  outputs read all three through `Board::resolved`. The flags exist as footprint attributes; the
  independence from the variant state and the single read path are new.
- Tests: req_brd_198_exclude_from_bom_independent_of_fitted (the four combinations of fitted and
  excluded in the BOM output); req_brd_199_exclude_from_placement_independent_of_fitted.
- Review focus: pick-and-place parity with KiCad is unchanged for boards without variants.

#### T1.099 Typed component parameters and alternate parts [S]
- Requirements: REQ_LIB_100, REQ_LIB_105
- Architecture: ARCH_MODEL_005
- Depends on: T1.045
- Files: crates/ticad-model/src/component.rs (new); crates/ticad-model/tests/component_params.rs (new)
- Do: Add typed parameters on a component (value, tolerance, rating, manufacturer, manufacturer
  part number and user-defined ones, each with a type: text, number with unit, or link), layered
  over the existing fields so that fields carried from the netlist appear as parameters. Add a
  list of alternate manufacturer parts for a component, all using the component's footprint.
- Tests: req_lib_100_typed_component_parameters (a tolerance as a number with a unit is rejected
  when given text; round trip; visible to `Reflect`); req_lib_105_alternate_parts_share_footprint.
- Review focus: no supplier-specific field names; parameters and fields are one store seen two
  ways, not two copies.

#### T1.100 Integrity repair [S]
- Requirements: REQ_UI_188
- Architecture: ARCH_CORE_007
- Depends on: T1.047, T1.023
- Files: crates/ticad-core/src/repair.rs (new); crates/ticad-edit/src/commands/check.rs
  (`check.integrity`, `check.repair`); crates/ticad-core/tests/repair.rs (new)
- Do: Add `repair(findings) -> Vec<Op>` giving for each finding the operations that fix it (new
  UUIDs for duplicates, removal of dangling group and variant entries, moving items from a missing
  layer to a chosen one or removing them), and the commands `check.integrity` (lists findings) and
  `check.repair [finding ...]`, which applies them as one commit.
- Tests: req_ui_188_repair_fixes_every_finding_and_is_undoable (the faulty fixture is clean after
  repair; one undo restores the faults exactly).
- Review focus: repair never deletes user geometry without saying so in the reply; it is a
  normal commit through the session.

#### T1.101 Python access to every board object [M]
- Requirements: REQ_UI_224
- Architecture: ARCH_API_005
- Depends on: T1.049, T1.023
- Files: crates/ticad-script/src/board.rs (new); crates/ticad-script/tests/board_access.rs (new)
- Do: Add `ticad.board`: collections for every item kind (`board.tracks`, `board.footprints`,
  ...) and the design settings, giving objects whose attributes are the `Reflect` properties.
  Reading works on a snapshot; assigning an attribute, `board.add(kind, **props)` and
  `obj.delete()` produce operations applied through the session. Lengths are exact (`ticad.mm(…)`
  values convert to nanometres without floats where the text allows).
- Tests: req_ui_224_script_reads_creates_modifies_deletes_any_object (a script that, for every
  item kind, creates one, changes a property, reads it back and deletes it; the board ends
  unchanged and each step was observed).
- Review focus: no per-kind binding code; a script holding an object across a commit sees a
  clear error if the object is gone, never stale memory.

#### T1.102 Unit system toggle command [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UNIT_001, ARCH_UI_003
- Depends on: T1.022, T1.008
- Files: crates/ticad-edit/src/commands/units.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-edit/tests/commands_units.rs (new)
- Do: Register `view.units [mm|mil|in]` and `view.toggle_units`, which cycles the display unit,
  with a single-key default binding declared in the spec. They change editor state only and make
  no commit. Groundwork for REQ_UI_071 (stage 2), whose acceptance test is written there.
- Tests: one_key_cycles_unit_systems (the command has a single-key default binding;
  invoking it three times cycles mm, mil, in and back; the board revision does not change).
- Review focus: the binding does not collide with another default; the command is in the
  palette and has a tooltip.

#### T1.103 Item index over all layers and kinds, tiled [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_GEOM_002, ARCH_CORE_009
- Depends on: T1.017, T1.006
- Files: crates/ticad-geom/src/index.rs; crates/ticad-geom/src/tiles.rs (new);
  crates/ticad-geom/tests/item_index.rs (new)
- Do: Generalise `CopperIndex` to an `ItemIndex` covering every layer and item kind (silkscreen,
  courtyards, graphics, text, areas) and store it as fixed-size tiles per layer behind `Arc`,
  built independently through `par_tiles`. `CopperIndex` stays as the copper view of it, so
  DRC, routing and connectivity are untouched. Zone fill edges remain a separate part.
- Tests: item_index_query_equals_brute_force_on_corpus; item_index_build_identical_at_1_2_8_threads;
  copper_view_equals_previous_copper_index.
- Review focus: tile size is in board units; item numbering is stable and independent of thread
  count; DRC parity is unchanged.

#### T1.104 Incremental connectivity [M]
- Requirements: REQ_RTE_135
- Architecture: ARCH_CONN_001
- Depends on: T1.050, T1.056
- Files: crates/ticad-conn/src/update.rs (new); crates/ticad-conn/src/lib.rs;
  crates/ticad-conn/tests/update.rs (new)
- Do: Add `Connectivity::update(&self, board, index, change_set) -> Connectivity`, which
  recomputes only the nets a commit touched and shares the rest with the previous value. Tag and
  test what exists: overlapping same-net zone fills, tracks and pad copper are one cluster, for
  connectivity and for DRC's unconnected check.
- Tests: req_rte_135_overlapping_same_net_copper_is_connected (a pad joined to a track only
  through a zone fill, and two overlapping same-net zones, are one cluster and give no
  unconnected violation); conn_update_equals_full_rebuild_after_random_edits.
- Review focus: an edit that merges or splits nets (net reassignment) is handled; update is the
  full computation applied to fewer nets, one code path.

#### T1.105 Scaling harness: ticad bench scale [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_010
- Depends on: T1.014, T1.020, T1.050, T1.051, T1.052, T1.053, T1.054, T1.151
- Files: crates/ticad-agent/src/scale.rs (new); apps/ticad/src/main.rs (`bench scale`);
  crates/ticad-agent/tests/scale.rs (new)
- Do: Add `ticad bench scale BOARD [--threads 1,2,4,8] [--check] [--min-speedup 5]
  [--identity-only]`: run full DRC, full zone fill, a connectivity rebuild and fabrication output at
  each thread count through the job system, and print per operation the time, speed-up and implied
  serial fraction. Hash every result (violation list, fill vertices, clusters and ratsnest, every
  output file) and compare with the one-thread result. `--check` exits non-zero below the speed-up
  or on any difference. Timed runs go under the quiet-machine wait (T1.151): the speed-up is
  measured only on a quiet machine, a void run is repeated, and a timed-out wait reports *not
  measured*; `--identity-only` never waits. Also time load and index build, reported but not
  bounded.
- Tests: scale_identity_on_corpus_board_1_2_8 (identity only, small board, runs in CI on any
  machine); scale_report_format_stable; scale_check_fails_on_injected_difference.
- Review focus: timings exclude load unless asked; the one-thread run is the same code on a pool of
  one; the report names the serial fraction so the next fixes are obvious.

#### T1.106 Group commands and group editing state [S]
- Requirements: REQ_UI_171, REQ_UI_173, REQ_BRD_161
- Architecture: ARCH_MODEL_007, ARCH_UI_003
- Depends on: T1.044, T1.023, T1.008
- Files: crates/ticad-edit/src/commands/group.rs (new); crates/ticad-edit/src/group_scope.rs (new);
  crates/ticad-edit/src/commands/mod.rs (family list); crates/ticad-edit/tests/commands_group.rs (new)
- Do: Register `group.create name items...`, `group.dissolve group`, `group.add`, `group.remove`
  and `group.move group dx dy` (moves every member as one commit), and the editor-state commands
  `group.enter group` and `group.leave`: while a group is entered, targets resolve to its
  members; otherwise a member resolves to its outermost group.
- Tests: req_ui_171_grouped_objects_select_and_move_together (targeting one member from outside
  moves all, in one undo step); req_ui_173_dissolve_group_keeps_members;
  req_brd_161_enter_and_leave_group_to_edit_members (inside, one member moves alone).
- Review focus: entering a group is editor state, not a commit; dissolve of a nested group
  re-parents nothing unexpectedly.
- Known gap (open, follow-up): `group.move` refuses a group that holds a zone, text, dimension or
  other kind that no move operation handles yet, so REQ_UI_171 ("move together") is not met for
  groups of those kinds. Group membership accepts components, tracks, vias, zones, board
  graphics, texts and groups only.

#### T1.152 Registry specs match the v0.2.0 MCP tools [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_003, ARCH_UI_003
- Depends on: T1.027, T1.032, T1.033, T1.034, T1.035, T1.036, T1.037
- Files: crates/ticad-mcp/tests/fixtures/tools_v0_2_0.json (new);
  crates/ticad-edit/src/commands/*.rs (specs only); crates/ticad-edit/tests/mcp_names.rs (new)
- Do: Generate the fixture from the hand-written tool list at tag v0.2.0 (tool names, parameter
  names, JSON types, defaults, required flags; check it out in a temp worktree and dump it).
  Then change the command specs so each v0.2.0 tool is the `mcp_name` of one command with the
  same parameter names, types (including array-valued arguments), defaults and required flags.
  Change specs only, not engine behaviour; tl names stay as they are. Split out from T1.068,
  which then only switches dispatch. Added to wave 2 late (2026-11-25).
- Tests: registry_covers_every_v0_2_0_tool (for every fixture tool, the registry's generated
  MCP schema has the same name, parameter names, types and required flags).
- Review focus: the fixture really is v0.2.0's list (not regenerated from the new code); no
  command's tl behaviour changes; descriptions remain good prompts.
- Done when: the named test passes and the stage's earlier tests still pass

### Wave 4

#### T1.108 Derived-data pipeline [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_003, ARCH_CORE_004
- Depends on: T1.019, T1.056, T1.061
- Files: crates/ticad-core/src/pipeline.rs (new); crates/ticad-core/tests/pipeline.rs (new)
- Do: Add the pipeline: `trait Stage { fn key(); fn after() -> &[StageKey]; fn run(&JobCtx,
  &Snapshot, dirty: &ChangeSet, previous) -> Part }`. After each commit the session starts the
  stages as pipeline-class jobs in dependency order, independent stages at the same time; a
  stage's result is published into the latest snapshot tagged with its revision. A newer commit
  supersedes a stage still running, and it restarts from the union of the dirty areas, keeping
  the previous result for tiles and nets whose inputs did not change. Stages are registered by the
  engine (T1.134 to T1.136); this task uses test stages.
- Tests: pipeline_runs_stages_in_dependency_order; pipeline_independent_stages_overlap_in_time;
  pipeline_superseded_stage_restarts_from_union_of_dirty; pipeline_result_tagged_with_revision;
  pipeline_idle_after_last_commit_has_all_parts_current.
- Review focus: the commit thread only starts jobs and stores results, it computes nothing; a
  rapid burst of commits leaves no stale part marked current.

#### T1.109 Checkpoints and branches on shared snapshots [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_002, ARCH_CORE_008
- Depends on: T1.061, T1.062
- Files: crates/ticad-core/src/session.rs (checkpoint functions);
  crates/ticad-core/src/branch.rs (new); crates/ticad-core/tests/branch.rs (new)
- Do: Make a checkpoint an `Arc<Board>` version (it shares storage with the current board), and
  add `Session::branch() -> Branch`, a private line of commits on a snapshot, with
  `Session::accept(branch, title)` landing its net change as a single commit and `discard` dropping
  it. `checkpoint`, `restore`, `checkpoint_board` and the engine's `diff` keep their behaviour.
- Tests: checkpoint_costs_only_changed_chunks; branch_accept_is_one_undo_step;
  branch_discard_leaves_board_unchanged; branch_accept_after_main_moved_is_refused_or_rebased
  (defined: refused with a message when the same objects changed).
- Review focus: restore remains undoable; accepting a branch produces one change set.

#### T1.110 One command, one commit [S]
- Requirements: REQ_UI_176
- Architecture: ARCH_CORE_001, ARCH_UI_003
- Depends on: T1.062, T1.063, T1.067
- Files: crates/ticad-edit/src/registry.rs (`invoke` wraps a commit scope);
  crates/ticad-core/src/session.rs (`begin`/`end` commit scope);
  crates/ticad-edit/tests/one_commit.rs (new)
- Do: Make `Registry::invoke` open a commit scope on the session and close it when the handler
  returns, so every operation a command applies, however many `apply` calls its handler makes,
  becomes one history entry titled with the command's title and tl line; a failed command rolls
  the scope back and leaves no entry. Read-only commands leave no entry.
- Tests: req_ui_176_each_operation_is_one_undo_step (for every registered command that edits the
  board, on a corpus board: history grows by exactly one, and one undo restores the saved bytes);
  failed_command_leaves_no_history_entry.
- Review focus: UIG-065; an interactive route stays one commit at `route.commit`; `route.finish`
  and netlist import are one step each.

#### T1.111 History commands [S]
- Requirements: REQ_UI_175, REQ_UI_178
- Architecture: ARCH_CORE_001, ARCH_UI_003
- Depends on: T1.062, T1.037
- Files: crates/ticad-edit/src/commands/history.rs; crates/ticad-edit/tests/commands_history_list.rs (new)
- Do: Register `history.list [limit]` (entries newest first with ID, title, user and a marker at
  the current position), `history.jump entry` and `history.depth [n]` over T1.062. The list is
  what the stage 2 history panel shows; here it is a text reply and structured data.
  Groundwork for REQ_UI_177 (stage 2), whose acceptance test is written there.
- Tests: history_list_command (after five named commands the list shows their titles in
  order and the current marker moves with undo); req_ui_178_history_jump_command_restores_state;
  req_ui_175_history_depth_command.
- Review focus: `history.depth` is a preference-backed setting, not a design setting; jump is not
  itself a new history entry.

#### T1.112 Per-user undo [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_001
- Depends on: T1.062
- Files: crates/ticad-core/src/history.rs (`undo_for(user)`); crates/ticad-core/tests/undo_per_user.rs (new)
- Do: Give each commit its user ID and add `Session::undo_for(user)`: it finds that user's latest
  commit not yet undone and issues a new commit of its inverse operations. If any object those
  operations touch has since been changed by another user's commit, the undo is refused with an
  error naming that user and the objects. With one user this is exactly today's undo. The
  network session that supplies several users belongs to the co-editing stage; here two user IDs
  apply commits to one session.
  Groundwork for REQ_UI_295 (stage 4), whose acceptance test is written there.
- Tests: undo_only_own_changes_and_refuse_on_conflict (users A and B commit
  alternately on different objects: A's undo removes only A's last change; when B has since moved
  the object A changed, A's undo is refused and the message names B); single_user_undo_unchanged.
- Review focus: the conflict test is by object UUID, not by area; redo follows the same rule; an
  undo is a commit like any other (it has a change set and can be replicated).

#### T1.113 Thermal relief overrides per pad and footprint-level overrides [S]
- Requirements: REQ_LIB_009, REQ_LIB_053
- Architecture: ARCH_MODEL_003
- Depends on: T1.083
- Files: crates/ticad-model/src/footprint.rs (`overrides`); crates/ticad-model/src/pad.rs
  (accessors); crates/ticad-model/tests/pad_overrides.rs (new)
- Do: Tag and complete the per-pad zone connection override (solid, thermal relief, none or
  inherited), thermal spoke width, gap and spoke angle, which exist today. Add footprint-level
  overrides of copper clearance, mask and paste margins and zone connection that apply to all
  its pads unless a pad overrides them, kept on the footprint (not copied onto pads at load) and
  resolved by `Pad::effective(footprint)`.
- Tests: req_lib_009_pad_zone_connection_and_spoke_overrides (each of the four settings changes
  the fill at that pad only); req_lib_053_footprint_overrides_apply_unless_pad_overrides.
- Review focus: zone fill parity with KiCad unchanged; saving writes the override where the user
  set it.

#### T1.114 Solder mask and paste per pad, and independent paste apertures [S]
- Requirements: REQ_LIB_016, REQ_LIB_017, REQ_BRD_078
- Architecture: ARCH_MODEL_003
- Depends on: T1.083
- Files: crates/ticad-model/src/pad.rs (mask and paste fields); crates/ticad-model/src/footprint.rs;
  crates/ticad-fab/src/lib.rs (mask and paste layers read the resolved values);
  crates/ticad-model/tests/mask_paste.rs (new)
- Do: Add per pad: solder-mask expansion, paste expansion as an absolute value or a ratio, and
  mask and paste on or off per outer side, each defaulting to the footprint's value and then the
  board's when unset (`mask_margin` exists; the rest is new). Allow paste apertures that are not
  the copper pad: aperture-only pads on paste layers (T1.085) grouped with a thermal pad carry no
  net and no connectivity. The Gerber mask and paste layers use the resolved values.
- Tests: req_lib_016_mask_and_paste_settings_per_pad_with_defaults (board, footprint and pad
  levels; ratio and absolute paste); req_brd_078_footprint_and_pad_override_board_mask_and_paste;
  req_lib_017_window_pane_paste_apertures_without_connectivity.
- Review focus: one resolution function shared with T1.071's overrides; Gerber parity for
  boards without overrides is unchanged.

#### T1.115 Back-drill, counterbore and countersink [S]
- Requirements: REQ_LIB_013, REQ_LIB_014
- Architecture: ARCH_MODEL_003
- Depends on: T1.084
- Files: crates/ticad-model/src/padstack.rs (`BackDrill`, `PostMachining`);
  crates/ticad-model/tests/backdrill.rs (new)
- Do: Add to the padstack: back-drilling from the top, the bottom or both, each to a drill-stop
  layer or a maximum stub length, with its own diameter; and counterbore or countersink
  post-machining from either side with a diameter, a depth and an angle. Read and write KiCad's
  nodes where they exist, extension properties otherwise. `Padstack::copper_span_after_backdrill`
  answers which layers keep the barrel.
- Tests: req_lib_013_back_drill_from_either_side_to_layer_or_stub (definitions round-trip; the
  remaining barrel span is right for both forms); req_lib_014_counterbore_and_countersink_definition.
- Review focus: a stop layer is referenced by stack identity; impossible combinations (back
  drill deeper than the board) are integrity findings.

#### T1.116 Via protection and test point designation [S]
- Requirements: REQ_LIB_019
- Architecture: ARCH_MODEL_003
- Depends on: T1.084
- Files: crates/ticad-model/src/padstack.rs (`Protection`); crates/ticad-model/src/pad.rs
  (`test_point`); crates/ticad-fab/src/lib.rs (mask openings follow tenting);
  crates/ticad-model/tests/via_protection.rs (new)
- Do: Record on a padstack, per side, tenting, covering, plugging, filling and capping, so that
  each IPC-4761 type can be expressed, and let a pad or via be marked as a fabrication test point
  or an assembly test point on a chosen side. The existing Gerber mask layers open or tent a via
  from the recorded value (or from T1.077's rule when unset), which is the export of this stage.
  Groundwork for REQ_LIB_015 (stage 4), whose acceptance test is written there.
- Tests: via_protection_per_side_and_in_mask_output (a via tented on top and open on
  the bottom gives a mask opening on the bottom only; every IPC-4761 type round-trips);
  req_lib_019_fabrication_and_assembly_test_point_on_a_side.
- Review focus: precedence between the padstack value and the rule is the resolver's, in one
  place; KiCad's tenting nodes are read and written.

#### T1.117 Net-tie and jumper pad groups [S]
- Requirements: REQ_LIB_023, REQ_LIB_024
- Architecture: ARCH_MODEL_003, ARCH_CONN_001
- Depends on: T1.104
- Files: crates/ticad-model/src/footprint.rs (`jumper_groups`); crates/ticad-conn/src/lib.rs
  (jumper edges); crates/ticad-conn/tests/jumper.rs (new); crates/ticad-drc/tests/net_tie.rs (new)
- Do: Tag and test net-tie pad groups, which exist: DRC accepts copper joining the pads of a
  group as deliberate. Add jumper pad groups: a footprint declares groups of pads that are
  connected inside the part, and connectivity treats the members as one cluster, so the ratsnest
  shows no missing connection between them and netlist import does not report them as a conflict.
- Tests: req_lib_023_net_tie_group_not_reported_as_short (a net-tie footprint gives no short;
  the same copper without the group does); req_lib_024_jumper_group_pads_connected_internally.
- Review focus: a jumper joins only same-net pads unless the group says otherwise; DRC parity on
  the corpus is unchanged.

#### T1.118 Dimension units, affixes, tolerances, dual units and styles [S]
- Requirements: REQ_OUT_103, REQ_OUT_104, REQ_OUT_105, REQ_OUT_106
- Architecture: ARCH_MODEL_006
- Depends on: T1.093
- Files: crates/ticad-model/src/annot/dimstyle.rs (new); crates/ticad-model/tests/dimension_format.rs (new)
- Do: Add per dimension: units, precision, prefix and suffix; symmetric and asymmetric
  tolerances shown with the value; a second unit shown beside the first (also offered to tables
  for their length columns); and text and arrow styles (arrow kind and size, text size,
  position and orientation, extension-line offsets). Board-level default styles apply to new
  dimensions and are design settings.
- Tests: req_out_103_dimension_units_precision_prefix_suffix; req_out_104_symmetric_and_asymmetric_tolerances
  (text reads `10.00 ±0.05` and `10.00 +0.10/-0.00`); req_out_105_dimension_and_table_in_two_units;
  req_out_106_default_text_and_arrow_styles_apply_to_new_dimensions.
- Review focus: formatting goes through `format_length` (T1.022); changing a default does not
  alter existing dimensions.

#### T1.119 Angular, radius and diameter dimensions and centre marks [S]
- Requirements: REQ_OUT_108, REQ_OUT_109, REQ_BRD_223, REQ_OUT_110
- Architecture: ARCH_MODEL_006
- Depends on: T1.093
- Files: crates/ticad-model/src/annot/dimension.rs (kinds); crates/ticad-model/src/annot/dim_round.rs
  (new); crates/ticad-model/tests/dimension_round.rs (new)
- Do: Add the angular kind (between two lines or edges, anchored to them), the radius and
  diameter kinds for arcs and circles (anchored to the arc or circle so they follow its size),
  and centre marks on arcs and circles, each with `measure` and `layout`.
- Tests: req_out_108_angular_dimension_between_two_edges; req_out_109_radius_and_diameter_dimensions_follow_arc;
  req_brd_223_place_radius_and_diameter_dimensions (created through `object.add`, saved,
  reloaded, rendered); req_out_110_centre_marks_on_arcs_and_circles.
- Review focus: angles measured exactly from integer geometry; the reflex and acute cases are
  both selectable.

#### T1.120 Leaders and ordinate dimensions [S]
- Requirements: REQ_OUT_111, REQ_BRD_226, REQ_OUT_114
- Architecture: ARCH_MODEL_006
- Depends on: T1.093
- Files: crates/ticad-model/src/annot/leader.rs (new); crates/ticad-model/src/annot/dimension.rs
  (ordinate kind); crates/ticad-model/tests/leader_ordinate.rs (new)
- Do: Add leaders: an arrow anchored to a board object with callout text (which may contain text
  variables) in an optional frame; and ordinate dimensions measured from a chosen datum along the
  X and Y axes, several sharing one datum.
- Tests: req_out_111_leader_points_to_board_object_and_follows_it; req_brd_226_leader_with_callout_text;
  req_out_114_ordinate_dimensions_from_datum (moving the datum updates every value).
- Review focus: the datum is an anchor like any other; leader text uses the common text layout.
- Review fixes: leaders are stored on the board (`Board::leaders`), read and written as KiCad
  `dimension (type leader)` nodes with the callout text, and saved; the callout (frame included)
  and the tip anchor go to the `ticad:leader.<uuid>` extension property, and tips are refreshed on
  load. Not done here, left to the planner to assign: an `Item` kind for leaders (the generic
  object commands, undo of a removal; T1.143's `leader.add` needs it), and drawing leaders in the
  renderer, the silkscreen checks and the outputs.

#### T1.121 Barcodes and QR codes [M]
- Requirements: REQ_BRD_232, REQ_LIB_050, REQ_OUT_126
- Architecture: ARCH_MODEL_006
- Depends on: T1.091
- Files: crates/ticad-model/src/annot/barcode.rs; crates/ticad-model/src/annot/encode.rs (new);
  crates/ticad-model/tests/barcode.rs (new)
- Do: Add `Barcode` items for the board and for footprints: kind (Code 39, Code 128, Data Matrix,
  QR), content as fixed text or text with variables (serial number, revision, any text
  variable), size, module size, quiet zone, error-correction level, an inverted option, and a
  layer that may be silkscreen or copper. Encode with pure-Rust encoders; `layout()` gives
  rectangles merged into polygons, so DRC, fills and outputs treat a barcode as ordinary
  geometry.
- Tests: req_brd_232_barcode_on_silkscreen_and_copper (on copper it takes part in clearance);
  req_lib_050_barcode_content_from_text_variables (content follows a changed revision);
  req_out_126_fixed_text_or_variable_content (each kind decodes back to its content with a
  decoder used only by the test).
- Review focus: module geometry is exact integers on a grid; no network or external tool is
  used; the encoder crates are licence-compatible with GPL-3.0-or-later.
- Scope note: barcodes on copper are not yet in `ticad-geom`'s copper index, so DRC clearance,
  fills and copper outputs ignore them. Follow-up (T1.121b): add a copper-barcode item kind to
  the copper index (inverted symbols need holes) and show a clearance violation against a track.

#### T1.122 Rule resolution trace [M]
- Requirements: REQ_UI_142, REQ_UI_143, REQ_RUL_173, REQ_RUL_174
- Architecture: ARCH_RULE_002
- Depends on: T1.071, T1.097
- Files: crates/ticad-rules/src/trace.rs (new); crates/ticad-rules/src/resolver.rs (explain path);
  crates/ticad-rules/tests/trace.rs (new)
- Do: Add `Resolver::explain_clearance(a, b) -> Trace` giving, for each layer the two objects
  share, the value that applies, the rule or override that produced it, and every rule
  considered with why it was rejected (scope did not match, layer, disabled, lower priority);
  and `explain_item(item) -> Vec<Resolved>` listing every rule kind that applies to the object
  with its resolved value and winning source. The trace is produced by the same code path as
  the value, with recording switched on.
- Tests: req_ui_142_effective_rule_identified_for_two_items; req_ui_143_resolution_steps_listed_in_order;
  req_rul_173_clearance_per_layer_with_source_and_rejected_rules; req_rul_174_every_applicable_rule_for_an_object
  (all four on one fixture with an override, two custom rules, a net class and the default);
  trace_value_always_equals_resolver_value_on_corpus.
- Review focus: no second resolver implementation; recording costs nothing when off.

#### T1.123 Rule set export and import [S]
- Requirements: REQ_RUL_021
- Architecture: ARCH_RULE_003
- Depends on: T1.078
- Files: crates/ticad-rules/src/exchange.rs (new); crates/ticad-edit/src/commands/rules.rs (new);
  crates/ticad-edit/src/commands/mod.rs (family list); crates/ticad-rules/tests/exchange.rs (new)
- Do: Add `rules.export FILE [select...]` writing the complete rule set or a chosen subset (by
  rule name, kind, net class or group) with the definitions the chosen rules depend on, and
  `rules.import FILE [replace|merge]` reading it into another board as one commit, reporting
  name clashes and references the target board cannot satisfy.
- Tests: req_rul_021_export_subset_and_import_into_another_board (export two rules and a net
  class from one corpus board, import into another; they resolve there; one undo removes them);
  req_rul_021_export_and_import_commands_round_trip_one_undo (the same through the registry:
  reply texts, unknown term, repeat import, one undo); req_rul_021_select_follows_b_side_and_
  functions_and_wildcards (`B.NetClass`, `hasNetclass`, wildcard terms); req_rul_021_import_
  reports_component_classes_the_target_lacks.
- Review focus: import never silently overwrites; a subset is self-contained.
- Limitation (deliberate): net groups and component classes are not written to the file. A rule
  naming one carries only its text; `rules.export` reports the groups and component classes the
  file does not carry, and `rules.import` reports each one the target lacks (group members are the
  board's own nets, differential pairs and pin pairs, and pin pairs hold pad UUIDs that do not
  travel). A group-scoped subset therefore
  moves only with the groups defined on the target.

#### T1.124 Board templates and rule templates [S]
- Requirements: REQ_BRD_082, REQ_RUL_022
- Architecture: ARCH_IO_002, ARCH_RULE_003
- Depends on: T1.013, T1.064, T1.078
- Files: crates/ticad-project/src/template.rs (new); crates/ticad-edit/src/commands/board.rs
  (`board.new template=`, `board.save_template`); crates/ticad-project/tests/template.rs (new)
- Do: Add templates: a template is a project directory holding a board with an outline, layer
  stack, layers, design rules, title block and mechanical features. `new_from_template(template,
  dest)` copies it with fresh UUIDs and the new name; `board.new` takes `template=` or
  `rules=FILE` (a saved rule file applied to the default board); `board.save_template` writes the
  current board without components, nets and routing.
- Tests: req_brd_082_new_board_from_template (the new board has the template's outline, stack,
  layers, rules, title block and mounting holes, and no UUID in common with it);
  req_rul_022_new_board_from_rule_template.
- Review focus: template search paths go through path variables; today's `ticad new` behaviour
  is the default template.

#### T1.125 Undoable script transactions [S]
- Requirements: REQ_UI_225
- Architecture: ARCH_API_005, ARCH_CORE_001
- Depends on: T1.101, T1.062
- Files: crates/ticad-script/src/commit.rs (new); crates/ticad-script/tests/transaction.rs (new)
- Do: Add `with ticad.commit("name"):` grouping every change made inside the block, by attribute
  assignment or by `ticad.invoke`, into one commit with that title; an exception in the block
  rolls it back. Outside a block each statement that changes the board is its own commit.
- Tests: req_ui_225_script_transaction_is_one_undo_step (a block that moves ten footprints and
  adds a zone: one history entry; one undo restores the saved bytes);
  script_exception_rolls_back_transaction; script_nested_transactions_join_the_outer.
- Review focus: the scope is the same mechanism as T1.110's, not a second one; a script cancelled
  mid-block leaves no partial commit.

#### T1.126 Plugin commands and reload [M]
- Requirements: REQ_UI_231, REQ_UI_232
- Architecture: ARCH_API_005, ARCH_UI_003
- Depends on: T1.049, T1.029
- Files: crates/ticad-script/src/plugin.rs (new); crates/ticad-edit/src/commands/script.rs (new);
  crates/ticad-edit/src/commands/mod.rs (family list); crates/ticad-script/tests/plugin.rs (new)
- Do: Add `@ticad.command(id, title, description, icon=, shortcut=, toolbar=, menu=, params=)`
  registering a Python function as a registry command under the `plugin.` group, with its menu
  and toolbar entries added to the models of T1.029. The handler runs on a script thread, reads a
  snapshot and its changes are one commit. Plugins are directories found on the plugin path
  (platform directories and the project). Register `plugin.list`, `plugin.reload` (unregisters
  commands of removed or changed plugins, loads new ones, without a restart) and `script.run FILE`.
- Tests: req_ui_231_plugin_registers_command_with_name_icon_hotkey_toolbar_menu (the command is in
  the registry with those fields, in the menu and toolbar models, callable from tl and listed by
  MCP); req_ui_232_plugin_list_reloads_without_restart (add, change and remove a plugin
  directory between reloads).
- Review focus: a plugin cannot take a core command's ID or binding silently; a plugin that
  fails to load is listed with its error; no package download in this task.

#### T1.127 Command line: run any command, thread limit [S]
- Requirements: REQ_UI_235
- Architecture: ARCH_API_007, ARCH_API_002
- Depends on: T1.067, T1.020
- Files: apps/ticad/src/main.rs; apps/ticad/tests/cli.rs (new)
- Do: Add `ticad run BOARD COMMAND_ID [name=value ...] [--save]` invoking any registry command,
  and the global `--threads N` option. `ticad exec BOARD SCRIPT` exists and already runs scripted
  edits without a window; tag it, make both exit non-zero when a command fails, and make sure
  neither opens a display or needs a GPU unless the command renders. Existing subcommands become
  thin calls of their registry commands.
- Tests: req_ui_235_scripted_edits_from_command_line_without_window (with `DISPLAY` and
  `WAYLAND_DISPLAY` unset: `ticad exec` with a tl script and `ticad run` with `place.move` both
  change and save the board; a failing command gives a non-zero status); cli_threads_option_sets_limit.
- Review focus: output formats of existing subcommands are unchanged (scripts and CI parse
  them); no window system library is initialised on the headless path.
- Registry calls (review fixes): `info` is a thin call of `board.info` (same text, tested). `place`
  and `fab` were converted before. `outline`, `netlist`, `new` and `view` keep their direct engine
  calls because their command-line syntax and reply shapes are not the registry parameters:
  `outline` takes positional corners and a `poly` form, `netlist` takes `--lib` and `--config`,
  `new` takes `--outline X0,Y0,X1,Y1[,rR]` and `view` writes the reply's PNG bytes to a file. Each
  would need a translation layer for identical output, so they are left as they are.
- `--threads` is read only before the command; `ticad exec` saves OUT only when every command
  succeeds (as `ticad run`), and a failed exec saves nothing.

#### T1.128 Incremental index update from dirty rectangles [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_GEOM_002, ARCH_CORE_003
- Depends on: T1.103, T1.056
- Files: crates/ticad-geom/src/tiles.rs; crates/ticad-geom/tests/index_update.rs (new)
- Do: Add `ItemIndex::update(&self, board, change_set) -> ItemIndex`, rebuilding only the tiles
  under the commit's dirty rectangles and sharing every other tile with the previous index. A
  full build is the same code applied to every tile.
- Tests: index_update_equals_full_build_after_random_edits; index_update_shares_untouched_tiles;
  index_update_one_track_on_reference_board_under_one_millisecond.
- Review focus: item numbering stays consistent with the board's `ItemId`s, so cached DRC
  results keyed by item remain valid; zone refills replace only the fill part.

#### T1.129 Shortest-length ratsnest and dynamic ratsnest [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CONN_001
- Depends on: T1.104
- Files: crates/ticad-conn/src/dynamic.rs (new); crates/ticad-conn/tests/ratsnest.rs (new)
- Do: Tag and test the ratsnest that exists: per net, a minimum spanning tree over the
  unconnected clusters, so the lines have the shortest total length. Add
  `dynamic_ratsnest(snapshot, moved_items, offset) -> Vec<RatsnestEdge>`: for each pad of the
  moved items, the nearest same-net anchor that is not moving, computed from the snapshot
  without a commit and bounded so that it is cheap enough to call on every pointer event. The
  move tool that calls it per frame is stage 2 work.
  Groundwork for REQ_BRD_106 (stage 2), whose acceptance test is written there.
  Groundwork for REQ_RTE_163 (stage 2), whose acceptance test is written there.
- Tests: ratsnest_is_shortest_total_length_per_net (equals a brute-force minimum
  spanning tree on small nets; updates after a move commit);
  ratsnest_follows_component_during_move (for a sequence of offsets of one footprint
  the dynamic edges equal those of a full recomputation after committing each offset, and each
  call on the reference board is under 1 ms).
- Review focus: UIG-107; the function reads only the snapshot; results are deterministic for
  equal distances.

#### T1.130 Scaling and identity checks in CI [S]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_010
- Depends on: T1.105, T1.016
- Files: .github/workflows/ci.yml; .github/workflows/scale.yml (new); tests/req_checks.toml
- Do: Add two CI jobs. *Identity*, on every push, on any runner: generate the reference board
  (cached) and run `ticad bench scale --identity-only --threads 1,2,8 --check`. *Scaling*, on `main`
  and on request, on the performance machine as a self-hosted runner (it has the 8 physical cores;
  it is not a dedicated machine): `ticad bench scale --threads 1,2,4,8 --check --min-speedup 5
  --wait-quiet`, which waits for a quiet machine (T1.151) before timing, repeats a void run, and
  uploads the report with its load samples. Until T1.149 the scaling job reports without failing.
  Register the scaling check for REQ_UI_293 in `tests/req_checks.toml`.
- Tests: test_scale_jobs_present_in_workflows (workflow lint); the identity job itself passing on
  the pull request.
- Review focus: the scaling job measures only under the quiet-machine wait (T1.151) and reports *not
  measured*, never a false failure, when the machine does not become quiet in time; it touches no
  other process; the job's own time limit is longer than the wait; the reference board is not
  committed to the repository.

#### T1.131 Unicode text in designs [S]
- Requirements: REQ_UI_261
- Architecture: ARCH_MODEL_001, ARCH_IO_001
- Depends on: T1.064, T1.092
- Files: crates/ticad-model/tests/unicode.rs (new); crates/ticad-dsl/tests/unicode.rs (new);
  crates/ticad-sexpr/src/lib.rs (escaping, only if a fault is found)
- Do: Prove and, where it fails, fix UTF-8 handling end to end: net names, references, field
  values, text items, layer names, group and variant names with non-ASCII text (accented Latin,
  Greek, CJK, combining marks, a right-to-left word) through load, every edit path, tl, MCP,
  save and render. The stroke font draws what it has glyphs for and a visible placeholder
  otherwise; an outline font draws the rest.
- Tests: req_ui_261_unicode_text_stored_and_displayed (round trip byte-identical; a text item
  with Greek and CJK renders non-empty glyphs with the fixture font; names with non-ASCII text
  work as tl and MCP arguments).
- Review focus: no byte-index slicing of strings anywhere on these paths; no normalisation is
  applied to stored text.

#### T1.068 MCP dispatch through the registry [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_003, ARCH_UI_003
- Depends on: T1.027, T1.032, T1.033, T1.034, T1.035, T1.036, T1.037, T1.152
- Files: crates/ticad-mcp/src/lib.rs; crates/ticad-mcp/tests/compat.rs (new)
- Do: Remove the hand-written tool functions and serve every tool from the registry; today's tool
  names are the `mcp_name` of their commands and their argument names and defaults are
  unchanged. Keep `exec` (a tl script) and the resources.
  Groundwork for REQ_UI_277 (stage 5), whose acceptance test is written there.
- Tests: existing_tools_keep_names_and_parameters (the generated list contains every
  tool of the v0.2.0 fixture with the same parameter names, types and required flags);
  mcp_call_results_unchanged_on_corpus.
- Review focus: no tool remains that bypasses `invoke`; descriptions still tell an agent what it
  needs (they are prompts); image replies are unchanged.

### Wave 5

#### T1.134 Pipeline stages: index and connectivity [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_003, ARCH_GEOM_002, ARCH_CONN_001
- Depends on: T1.108, T1.128, T1.104
- Files: crates/ticad-engine/src/pipeline/index.rs (new), pipeline/conn.rs (new),
  pipeline/mod.rs (new); crates/ticad-engine/src/lib.rs (reads parts from the snapshot);
  crates/ticad-engine/tests/pipeline_index_conn.rs (new)
- Do: Register the index stage (T1.128's update) and, after it, the connectivity stage (T1.104's
  update) with the pipeline. The engine's `index()`, `unrouted`, `net` and ratsnest queries read
  the parts from the snapshot, waiting for the stage only when the part is not yet current for
  the revision they were asked about.
- Tests: pipeline_index_and_conn_current_after_each_commit_on_corpus (equal to full rebuilds);
  query_after_commit_sees_that_commit; drag_burst_supersedes_intermediate_connectivity (100 rapid
  moves run far fewer than 100 connectivity updates and end current).
- Review focus: a query never returns a part older than the revision it reports; no synchronous
  full rebuild is left in the engine.

#### T1.135 Pipeline stage: online DRC [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_003, ARCH_DRC_001
- Depends on: T1.108, T1.128, T1.051
- Files: crates/ticad-engine/src/pipeline/drc.rs (new); crates/ticad-engine/src/lib.rs (the
  incremental DRC cache moves out); crates/ticad-engine/tests/incremental_drc.rs
- Do: Move the engine's incremental DRC (re-check dirty rectangles, keep cached violations
  elsewhere) into a pipeline stage that publishes the violation list into the snapshot. A
  superseded run keeps the tiles whose inputs did not change. `check.drc` as a foreground job on
  revision n completes for revision n and says so; it reuses the stage's result when current.
- Tests: the existing incremental DRC tests unchanged; online_drc_equals_full_drc_after_random_edits;
  foreground_drc_reports_its_revision_when_board_moved_on.
- Review focus: violation order is the stable key at any thread count; DRC parity with KiCad
  unchanged.

#### T1.136 Pipeline stage: zone staleness [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_003, ARCH_ZONE_001
- Depends on: T1.108
- Files: crates/ticad-engine/src/pipeline/zones.rs (new); crates/ticad-engine/tests/pipeline_zones.rs (new)
- Do: Register a stage that marks as out of date every zone whose area meets a commit's dirty
  rectangles (and all zones of a net whose membership changed), publishing the set in the
  snapshot. `zone.fill_all` refills, and `zone.fill_stale` (new) refills only the marked zones;
  both clear the marks. Automatic refill is a preference left off in this stage.
- Tests: zones_marked_stale_only_where_dirty_rects_meet_them; fill_stale_equals_fill_all_result;
  drc_reply_warns_when_fills_are_stale.
- Review focus: refilling is one commit; the mark is derived data and is never saved.

#### T1.137 Generated tables: layer stack and board characteristics [S]
- Requirements: REQ_BRD_052, REQ_BRD_053
- Architecture: ARCH_CORE_003, ARCH_MODEL_006
- Depends on: T1.108, T1.094, T1.038
- Files: crates/ticad-engine/src/pipeline/tables.rs (new); crates/ticad-model/src/annot/table_gen.rs
  (new); crates/ticad-engine/tests/generated_tables.rs (new)
- Do: Add the two generated table sources: the layer stack (one row per stack layer: name, type,
  material, thickness, copper weight, Er) and board characteristics (size, layer count,
  thickness, minimum track and clearance used, minimum hole, finish, mask colour and the other
  fabrication parameters). A pipeline stage regenerates the cells of every table with a source
  when the change set touches what it depends on, as a commit made by the stage that does not add
  a user undo step of its own (it joins the commit that caused it).
- Tests: req_brd_052_stack_table_updates_when_stack_changes (place the table with `object.add`,
  change a dielectric thickness: the table's cell and the total follow; undo restores both
  together);
  req_brd_053_characteristics_table_updates_when_board_changes (adding a narrower track changes
  the minimum-width cell).
- Review focus: generated cells are not hand-editable (an edit is refused with the reason);
  regeneration is deterministic and does not loop.

#### T1.138 Rule inspector commands [S]
- Requirements: REQ_UI_142, REQ_UI_143, REQ_RUL_173, REQ_RUL_174
- Architecture: ARCH_RULE_002, ARCH_UI_003
- Depends on: T1.122, T1.123
- Files: crates/ticad-edit/src/commands/rules.rs; crates/ticad-edit/tests/commands_rules_explain.rs (new)
- Do: Register `rules.explain_clearance a b [layer]` and `rules.explain_item target [kind]`,
  read-only commands that print T1.122's traces compactly: value per layer, winning rule or
  override, then the rules considered and why each lost, in precedence order; and
  `rules.precedence`, which prints the order itself.
- Tests: req_ui_142_explain_clearance_names_the_winning_rule; req_ui_143_explain_shows_resolution_steps;
  req_rul_173_explain_clearance_command_per_layer; req_rul_174_explain_item_lists_every_rule
  (each through the parity kit, so registry, tl and MCP give the same text).
- Review focus: output is short enough for an agent (a limit parameter); targets accept the
  same forms as `object.get`.

#### T1.139 Native board file acceptance [S]
- Requirements: REQ_UI_242, REQ_UI_243, REQ_UI_259, REQ_LIB_112
- Architecture: ARCH_IO_001, ARCH_CORE_009, ARCH_PLAT_001
- Depends on: T1.060, T1.064, T1.054
- Files: crates/ticad-core/tests/native_file.rs (new); crates/ticad-core/tests/fixtures/all_kinds.kicad_pcb
  (new, built by the test helper from every item kind of this stage)
- Do: Write the acceptance tests of the native format over the corpus and over a fixture board
  holding at least one item of every kind and every extension property introduced in this stage.
  This behaviour exists for today's kinds; the tests extend it to all of them and fix what they
  find in the owning module.
- Tests: req_ui_242_board_file_is_text (the saved file is valid UTF-8 s-expression text that
  kicad-cli loads); req_ui_243_unchanged_board_saves_byte_identical (open and save every corpus
  board and the fixture, twice, at 1 and 8 threads); req_ui_259_board_file_bytes_independent_of_platform_inputs
  (LF line endings only, no absolute path, user name, host name or time in the file, and identical
  bytes under different `LC_ALL`, `TZ` and working directories);
  req_lib_112_board_opens_and_fabricates_without_libraries (with every library path unset, the
  fixture and corpus boards load with complete footprints and padstacks and the fabrication
  export equals the one produced with libraries present).
- Review focus: the fixture really contains every `ItemKind` (the test enumerates the enum);
  only Linux is run, so platform independence is argued from the absence of platform-dependent
  inputs, which the test lists.

#### T1.140 Command acceptance: layer stack, regions and fabrication parameters [S]
- Requirements: REQ_BRD_031, REQ_BRD_032, REQ_BRD_033, REQ_BRD_040, REQ_BRD_048, REQ_BRD_023,
  REQ_BRD_024, REQ_BRD_055, REQ_OUT_181
- Architecture: ARCH_MODEL_002, ARCH_UI_003
- Depends on: T1.065, T1.066, T1.067, T1.068, T1.080, T1.081, T1.082, T1.055
- Files: crates/ticad-edit/src/commands/stack.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-testkit/tests/accept_stack.rs (new)
- Do: Register the stack commands that are more than a property change: `stack.insert_layer`,
  `stack.remove_layer`, `stack.move_layer`, `stack.set_material layer material` (from the
  materials library), `stack.add_span`, `layer.rename`, `layer.add_user name function`,
  `region.add`, `region.bend_line`. Everything else is `object.set` on the stack. Write the
  acceptance tests through the parity kit.
- Tests: req_brd_031_rename_layer_by_command; req_brd_032_edit_stack_layers_by_command;
  req_brd_033_select_material_into_stack; req_brd_040_define_via_spans_by_command;
  req_brd_048_set_copper_weight_and_roughness; req_brd_023_define_regions_by_command;
  req_brd_024_define_bend_line_by_command; req_brd_055_add_user_layer_by_command;
  req_out_181_set_fabrication_parameters_by_command (each: registry, tl and MCP give identical
  saved boards, and one undo restores the original bytes).
- Review focus: removing a layer that carries objects is refused with a count; commands are in
  the lint's complete state.

#### T1.141 Command acceptance: pads, padstacks and footprints [S]
- Requirements: REQ_LIB_005, REQ_LIB_009, REQ_LIB_011, REQ_LIB_013, REQ_LIB_014, REQ_LIB_016,
  REQ_LIB_019, REQ_BRD_078, REQ_RTE_104
- Architecture: ARCH_MODEL_003, ARCH_UI_003
- Depends on: T1.065, T1.066, T1.067, T1.068, T1.113, T1.114, T1.115, T1.116
- Files: crates/ticad-testkit/tests/accept_pads.rs (new)
- Do: Write the acceptance tests showing that every pad, padstack and footprint property of this
  stage is settable through `object.set` on a pad (`U3.7`), a via or a footprint, identically
  from the registry, tl and MCP, with units accepted and one undo step each. Fix any property
  missing from a `Reflect` table in its owning module.
- Tests: req_lib_005_set_padstack_mode_by_command; req_lib_009_set_pad_thermal_overrides_by_command;
  req_lib_011_set_slot_and_offset_by_command; req_lib_013_set_back_drill_by_command;
  req_lib_014_set_counterbore_by_command; req_lib_016_set_pad_mask_and_paste_by_command;
  req_lib_019_mark_test_point_by_command; req_brd_078_override_mask_per_footprint_and_pad_by_command;
  req_rte_104_set_via_pad_size_per_layer_by_command; reflect_covers_every_pad_and_footprint_field
  (a field-coverage test over the structs).
- Review focus: property names are consistent across pad, via and padstack; nothing is settable
  only from one front-end.

#### T1.142 Command acceptance: areas, variants and component data [S]
- Requirements: REQ_BRD_140, REQ_BRD_144, REQ_BRD_145, REQ_BRD_146, REQ_BRD_147, REQ_BRD_148,
  REQ_BRD_193, REQ_BRD_194, REQ_BRD_195, REQ_BRD_198, REQ_BRD_199
- Architecture: ARCH_MODEL_004, ARCH_MODEL_005, ARCH_UI_003
- Depends on: T1.065, T1.066, T1.067, T1.068, T1.095, T1.096, T1.097, T1.098, T1.099
- Files: crates/ticad-edit/src/commands/area.rs (new), commands/variant.rs (new);
  crates/ticad-edit/src/commands/mod.rs (family list); crates/ticad-testkit/tests/accept_areas_variants.rs (new)
- Do: Register `area.add kind layers outline [k=v ...]` for keep-out, keep-in, height and room
  areas (today's `keepout` and `zone.keepout` become aliases of the keep-out form), and
  `variant.add`, `variant.remove`, `variant.set component fitted|field=value`, `variant.select
  name`. Selecting the active variant is a design setting change, one commit, that moves no
  geometry. Write the acceptance tests through the parity kit.
- Tests: req_brd_140_define_room_by_command; req_brd_144_scope_rule_to_area_by_command;
  req_brd_145_define_keepout_object_types_by_command; req_brd_146_define_placement_keep_in_by_command;
  req_brd_147_define_routing_keep_in_by_command; req_brd_148_define_height_area_by_command;
  req_brd_193_define_variant_by_command; req_brd_194_override_field_per_variant_by_command;
  req_brd_195_select_active_variant_by_command; req_brd_198_flag_exclude_from_bom_by_command;
  req_brd_199_flag_exclude_from_placement_by_command.
- Review focus: the existing `keepout` tl form and `zone_add` tool keep their exact behaviour;
  outlines accept the same forms as `outline`.

#### T1.143 Command acceptance: text, dimensions, tables and barcodes [S]
- Requirements: REQ_BRD_223, REQ_BRD_226, REQ_BRD_230, REQ_BRD_232,
  REQ_OUT_101, REQ_OUT_103, REQ_OUT_106, REQ_OUT_110, REQ_OUT_114, REQ_OUT_126
- Architecture: ARCH_MODEL_006, ARCH_UI_003
- Depends on: T1.065, T1.066, T1.067, T1.068, T1.094, T1.118, T1.119, T1.120, T1.121
- Files: crates/ticad-edit/src/commands/annot.rs (new); crates/ticad-edit/src/commands/mod.rs
  (family list); crates/ticad-testkit/tests/accept_annotation.rs (new)
- Do: Register placement commands whose parameters are more than properties: `text.add`,
  `dimension.add kind from to [at]` (ends given as points or as anchors such as `U3.1` or a
  UUID with a feature name), `dimension.centre_mark`, `leader.add`, `table.add rows cols` and
  `table.add_generated stack|characteristics` (creates the table with its source; T1.137 fills
  and refreshes the cells), `barcode.add kind content`. Write the acceptance tests through the
  parity kit. The canvas tools that place these with the mouse are stage 2
  work and will call these commands.
- Tests: req_brd_230_place_text_and_table_by_command; req_out_101_place_linear_dimension_by_command;
  req_brd_223_place_radius_dimension_by_command; req_brd_226_place_leader_by_command;
  req_out_110_place_centre_mark_by_command; req_out_114_place_ordinate_dimensions_by_command;
  req_out_103_set_dimension_units_by_command; req_out_106_set_default_dimension_style_by_command;
  req_brd_232_place_barcode_by_command; req_out_126_place_qr_code_with_variable_by_command;
  table_add_generated_creates_table_with_source.
- Review fixes: `leader.add target text x y [layer size]` places a leader (an `Item` kind for
  leaders, `ItemKind::Leader`, so it has undo and the object commands). Deviation recorded: the
  third end of `dimension.add` is `height` (the offset of the dimension line from the measured
  line, the model's own parameter) rather than `at`, and ends are anchors only: free points are
  not accepted yet (an anchor must name a board feature), a follow-up for the canvas stage.
  Radial dimensions and centre marks take the board's dimension defaults; the default arrow,
  arrow size, text size, text offset and text orientation are design settings.
- Review focus: anchors named in a command are validated at invocation; every command has an
  example the lint accepts.

#### T1.144 Command acceptance: rules, classes, pairs and groups [S]
- Requirements: REQ_RUL_010, REQ_RUL_027, REQ_RUL_028, REQ_RUL_029, REQ_RUL_031, REQ_RUL_035,
  REQ_RUL_038, REQ_RUL_039, REQ_BRD_156, REQ_BRD_158, REQ_RUL_023
- Architecture: ARCH_RULE_001, ARCH_UI_003
- Depends on: T1.065, T1.066, T1.067, T1.068, T1.069, T1.070, T1.072, T1.073, T1.074, T1.075,
  T1.076, T1.077, T1.079, T1.123
- Files: crates/ticad-edit/src/commands/rules.rs; crates/ticad-rules/src/reflect.rs (new: rule
  objects seen through `Reflect`); crates/ticad-testkit/tests/accept_rules.rs (new)
- Do: Make rule objects (rules, net classes, rule sets, the pair table, differential pairs, net
  groups, pin pairs, extended nets, component classes) reachable by the generic object commands
  through `Reflect`, and register `rule.add name kind [scope_a] [scope_b] values`, `rule.remove`,
  `rule.enable`, `netclass.assign pattern class`, `diffpair.define`, `netgroup.define`,
  `pinpair.define`. `netclass.set` keeps its present form. A rule edit is a commit on the design
  settings and writes the rule file on save. Write the acceptance tests through the parity kit.
- Tests: req_rul_010_assign_rule_set_by_command; req_rul_027_set_net_class_parameters_by_command;
  req_rul_028_add_net_to_second_class_by_command; req_rul_029_assign_by_pattern_by_command;
  req_rul_031_set_pair_table_cell_by_command; req_rul_035_define_pair_from_two_nets_by_command;
  req_rul_038_define_net_group_by_command; req_rul_039_define_pin_pair_by_command;
  req_brd_156_restrict_component_side_by_command; req_brd_158_restrict_class_rotations_by_command;
  req_rul_023_load_profile_by_command; rule_edits_undo_and_rewrite_rule_file.
- Review focus: an invalid scope expression is refused at the command with its position; rule
  edits made by command and by editing the text file meet in one model.

#### T1.145 Remove the serial stretches the scaling harness finds [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_CORE_010
- Depends on: T1.105, T1.103, T1.128
- Files: the kernels named by the harness report, expected in crates/ticad-drc/src/lib.rs
  (preparation and final sort), crates/ticad-zone/src/lib.rs (obstacle gathering),
  crates/ticad-conn/src/lib.rs (index neighbour pass), crates/ticad-fab/src/lib.rs (aperture
  table, file writing); bench/scale-report.txt (new, the before and after reports)
- Do: Run `ticad bench scale` on the reference board on the 8-core machine and, for each of the
  four operations whose implied serial fraction is above 8 per cent, parallelise or remove the
  serial part the profile shows: preparation before the fan-out, result merging and sorting,
  resolver table construction, allocation in the hot loop (move to the per-worker arena), and
  file writing. Keep each change inside the rules of ARCH_CORE_009. If one operation needs more
  than this task's size, stop, record the report and split the remainder into a follow-up task
  before the gate.
- Tests: scale_identity_on_corpus_board_1_2_8 still passing; scale_serial_fraction_recorded (the
  committed report shows each operation at or above 5 times on 8 cores, or names what remains);
  all parity checks unchanged.
- Review focus: no speed-up bought with a thread-count-dependent partition, a shared cache or a
  floating-point reduction; measurements were taken on an otherwise idle 8-physical-core
  machine with the thread limit at 1 and at 8.

#### T1.107 Commit thread and engine handle [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005, ARCH_API_001
- Depends on: T1.061, T1.067, T1.068
- Files: crates/ticad-engine/src/handle.rs (new); crates/ticad-engine/src/lib.rs (export);
  crates/ticad-engine/tests/handle.rs (new)
- Do: Add `EngineHandle::spawn(engine) -> EngineHandle`: the engine moves to a commit thread, one
  per open board, which takes `Command { id, params }` messages from a lock-free queue, runs
  `invoke`, and sends the `Reply` back on the caller's channel. `handle.invoke(id, params)` returns
  a future-like receiver, `invoke_wait` blocks for headless callers, `handle.latest()` loads the
  latest snapshot, and `handle.changes()` subscribes to change sets. Read-only commands (T1.033)
  may be answered from a snapshot without entering the queue. `Engine` stays usable directly for
  tests and for today's GUI until the stage 2 shell replaces it.
- Tests: handle_commands_apply_in_send_order; handle_readers_never_block_writer (a reader holding
  a snapshot for one second does not delay 1,000 commits); handle_reply_arrives_as_message;
  handle_two_boards_two_commit_threads.
- Review focus: the commit thread is the only writer; no lock is shared between thread kinds; a
  panic in a handler is reported as an error reply and does not kill the thread or corrupt the
  board.

### Wave 6

#### T1.153 Finish the serial-stretch work of T1.145 on a quiet machine [M]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_CORE_010
- Depends on: T1.145, T1.151
- Files: crates/ticad-zone/src/lib.rs (obstacle gathering), crates/ticad-conn/src/lib.rs (index
  neighbour pass), crates/ticad-drc/src/lib.rs (preparation, final sort), crates/ticad-fab/src/lib.rs
  (aperture table); the `bench scale` command (pinning and fit); bench/scale-report.txt;
  crates/ticad-agent/tests/scale.rs (remove the ignore)
- Do: Add `--pin-physical` to `ticad bench scale` (each worker thread pinned to a different
  physical core, read from the CPU topology; hyperthread siblings unused) and `--max-serial F`
  (fit the serial fraction s by least squares to Amdahl's law T(n) = T(1)(s + (1-s)/n) over all
  measured thread counts; fail if any operation's s exceeds F or any result differs). On the quiet
  machine run `ticad bench scale REF --threads 1..P --pin-physical` before and after, profile each
  operation, and parallelise or remove the serial part the profile shows in the four kernels
  above, inside the rules of ARCH_CORE_009, until every operation's serial fraction is at most
  0.10. Connectivity currently gets slower with more threads: find and remove the cause. Replace
  bench/scale-report.txt with the timed before and after reports and the measurement conditions
  (physical core count, pinning, load samples). Remove the `#[ignore]` on
  scale_serial_fraction_recorded.
- Tests: scale_identity_on_corpus_board_1_2_8 still passing; scale_serial_fraction_recorded
  passing on the timed report; a unit test of the Amdahl fit on synthetic times (s = 0, 0.1, 0.5
  recovered to within 0.01); all parity checks unchanged.
- Review focus: as T1.145; the report is a timed, non-void run with pinned threads; the fit uses
  every measured point.

#### T1.148 Undo sweep [S]
- Requirements: REQ_UI_174, REQ_UI_176
- Architecture: ARCH_CORE_001
- Depends on: T1.110, T1.140, T1.141, T1.142, T1.143, T1.144
- Files: crates/ticad-testkit/tests/undo_sweep.rs (new)
- Do: Write the sweep: for every registry command that changes the board or the design
  settings, run its example on the all-kinds fixture and on a corpus board, then undo once and
  compare the saved bytes with the original, then redo and compare with the edited bytes. Then a
  randomised sequence of 200 commands from a fixed seed, undone to the start and redone to the
  end.
- Tests: req_ui_174_every_design_change_undoes_and_redoes (per command and for the sequence);
  req_ui_176_every_command_is_exactly_one_step (history length rises by one per command in the
  sequence).
- Review focus: settings changes (rules, stack, variants, layer names) are in the sweep, not
  only geometry; derived data after undo equals derived data computed fresh.

#### T1.132 tl server and MCP server on the engine handle [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005, ARCH_API_002, ARCH_API_003
- Depends on: T1.107
- Files: crates/ticad-dsl/src/serve.rs; crates/ticad-dsl/src/lib.rs (`exec_line` over a handle);
  crates/ticad-mcp/src/lib.rs (holds an `EngineHandle`); crates/ticad-mcp/tests/concurrent.rs (new)
- Do: Make `ticad serve` and the MCP server hold an `EngineHandle` instead of a locked engine:
  network I/O runs on service threads, commands go to the commit thread, and read-only tools are
  answered from snapshots. Two clients of one board see each other's commits through the change
  subscription. Long commands (`check.drc`, `zone.fill_all`, `fab.export`, `route.finish`) run
  as foreground jobs and the reply arrives when they finish.
- Tests: mcp_read_tools_answer_during_long_drc (a `board_info` call returns while a full DRC of
  the reference board runs); serve_two_clients_see_one_history; existing tl, MCP and scripted
  agent tests unchanged.
- Review focus: no mutex around the engine remains in either server; replies are in request
  order per client.

#### T1.133 Agent harness on the registry and the engine handle [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_006
- Depends on: T1.107
- Files: crates/ticad-agent/src/lib.rs; crates/ticad-agent/src/toolagent.rs;
  crates/ticad-agent/tests/scripted.rs
- Do: Make the harness an ordinary user of the registry: the tl it streams is executed through
  the handle, the tool-calling variant takes its tool list from the generated MCP list, and the
  deny list names command IDs. An agent run works on a branch (T1.109) and accepting it is one
  commit. The agent has no command of its own and none is hidden from it.
  Groundwork for REQ_UI_277 (stage 5), whose acceptance test is written there.
  Groundwork for REQ_UI_278 (stage 5), whose acceptance test is written there.
- Tests: agent_tool_list_is_the_registry (the tool agent's tools equal the generated
  list minus the deny list); agent_tl_runs_any_registry_command (the scripted model
  issues long names, short forms and a plugin-style test command);
  agent_run_accepts_as_one_undo_step; the existing scripted test unchanged.
- Review focus: the system prompt's command summary is generated from registry descriptions, so
  it cannot fall behind; no API key or network use in tests.

#### T1.146 Interactive response under load at the scheduler level [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_004, ARCH_CORE_010
- Depends on: T1.107, T1.011, T1.019
- Files: crates/ticad-agent/src/scale.rs (`bench latency`); apps/ticad/src/main.rs;
  crates/ticad-agent/tests/latency_under_load.rs (new)
- Do: Add `ticad bench latency BOARD`: with a full DRC and a zone fill running as foreground jobs
  and the pool saturated, issue a stream of read-only snapshot queries (probe, pick) from a thread
  standing in for the UI thread and interactive-class jobs (a short route search), and record with
  `LatencyProbe` the time to each answer. The timed run goes under the quiet-machine wait (T1.151),
  so the only load is the one the bench itself creates. This is the headless half of the latency
  under load check; the GUI half (frame presented within 5 ms) is stage 2 work on the same probe.
- Tests: snapshot_queries_under_one_millisecond_while_drc_and_fill_run;
  interactive_job_starts_within_one_task_under_load; report_uses_latency_format.
- Review focus: UIG-107; the measuring thread is outside the pool; the maximum is reported.

### Wave 7

#### T1.149 Scaling bound enforced [S]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_010
- Depends on: T1.145, T1.130, T1.153
- Files: .github/workflows/scale.yml; tests/req_checks.toml; scripts/scale_check.sh;
  bench/scale-report.txt
- Do: Switch the scaling job from reporting to enforcing: `scripts/scale_check.sh` (which runs
  `ticad bench scale --threads 1..P --pin-physical --max-serial 0.10` with the quiet-machine
  limits; P = the machine's physical core count, at least 4) on the reference board must pass for
  full DRC, full zone fill, connectivity rebuild and fabrication output, with every result
  identical to the one-thread result. The command has no `--check`: its default speed-up bound
  (`--min-speedup 5`) contradicts a 0.10 serial fraction at 6 cores (about 4.0 times), and
  `--max-serial` already fails any result that differs from the one-thread result. Commit the
  passing report. The gate reads this check for REQ_UI_293.
- Tests: req_ui_293_serial_fraction_at_most_10_percent (the `tests/req_checks.toml` entry running
  the command above; pass means every operation's fitted serial fraction is at most 0.10 and
  identity holds).
- Review focus: the run was under the quiet-machine wait (T1.151) with threads pinned to separate
  physical cores, not void (the report records load samples, physical core count and the pinning);
  the one-thread time is not inflated to flatter the fit (it is compared with the pre-stage serial
  time in the report).

#### T1.147 Command parity sweep [S]
- Requirements: REQ_UI_236
- Architecture: ARCH_UI_003, ARCH_API_002, ARCH_API_003, ARCH_API_006
- Depends on: T1.126, T1.132, T1.133, T1.138, T1.140, T1.142, T1.143, T1.144
- Files: crates/ticad-testkit/tests/parity_sweep.rs (new); docs/commands/released_ids.txt
- Do: Write the sweep over the complete registry as it stands at the end of the stage, including
  a command registered by a test plugin: for every ID, run its declared example through the
  parity kit. Add a source lint that no front-end crate (`ticad-dsl`, `ticad-mcp`, `ticad-agent`,
  `apps/ticad`, `ticad-script`) calls a board-changing `Engine` method other than `invoke`.
  Record the stage's command IDs in `released_ids.txt`.
  Groundwork for REQ_UI_277 (stage 5), whose acceptance test is written there.
  Groundwork for REQ_UI_278 (stage 5), whose acceptance test is written there.
- Tests: every_command_has_an_mcp_tool_with_same_parameters_and_effect;
  every_command_has_a_tl_form_with_same_parameters_and_effect (both: identical saved
  boards and replies for every registry ID, and the count of IDs swept equals the registry's);
  req_ui_236_every_command_has_a_stable_released_id; front_ends_only_invoke.
- Review focus: UIG-063, UIG-065, UIG-139; no command is exempted from the sweep without a
  written reason in the test; examples exercise non-default parameters.

#### T1.150 Stage 1 end-to-end scenario [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005, ARCH_UI_003
- Depends on: T1.132, T1.139, T1.127, T1.125
- Files: crates/ticad-testkit/tests/stage1_scenario.rs (new); scripts/stage1-scenario.sh (new);
  .github/workflows/ci.yml
- Do: Write the scenario that exercises the stage as a whole, three times: by tl script through
  `ticad exec`, by MCP calls, and by a Python script. Start a board from a template; define a
  six-layer stack with a material from the library; add a net class by pattern, a differential
  pair, a rule area with its own clearance and a capability profile; import a netlist; place
  from a table; route with the existing route commands and `route.finish`; fill zones; add a
  dimension, a stack table and a QR code; define a variant; run DRC; export fabrication files;
  save. Then undo to the start and redo to the end.
- Tests: stage1_scenario_three_front_ends_give_identical_board_and_outputs (saved board, rule
  file, project file and every fabrication file byte-identical across the three, at 1 and 8
  threads; 0 DRC errors; undo to the start gives the template's bytes).
- Review focus: the scenario uses only registry commands; it runs headless on lavapipe in CI
  within a few minutes.

### Wave 8

Gate fixes. The stage 1 gate review (Fable, 2026-11-26) passed the gate script 152/152 but failed
the gate on the findings below; each task cites its finding. Evidence is in
`/home/tom/dev/ticad-diag/` on the performance machine.

#### T1.154 Silkscreen DRC parity: outline-font text extents [S]
- Requirements: REQ_LIB_049, REQ_BRD_230
- Architecture: ARCH_MODEL_006
- Depends on: T1.043
- Files: crates/ticad-model/src/geom.rs (`graphic_bbox` and text outlines); crates/ticad-model/src/text.rs;
  crates/ticad-drc/tests/par_identity.rs; tests/req_checks.toml; scripts/parity-checks.sh
- Do: Gate finding 1. `python3 scripts/compare-drc.py` exits 1: tinytapeout-demo `silk_over_copper`
  is KiCad 59 / ticad 66 (8 false positives), all from one multi-line `gr_text` in face
  "FreeMono" with a `render_cache`, first bad at 3f80167 (Merge T1.043). Find the cause (likely the
  outline-font text laid out in the stroke font instead of using the cached polygons or the real
  face) and fix it so silk checks use the same outline the file's render cache or face gives.
  Extend `drc_parity_with_kicad_unchanged` to every corpus board, and add `scripts/compare-drc.py`
  (0 missed, 0 false positives) as a gate check in `tests/req_checks.toml` for the DRC parity
  requirement(s) it covers. Re-check the tinytapeout silk Gerber golden against kicad-cli and
  re-record it only if the new output is the correct one (say so in the commit).
- Tests: drc_parity_with_kicad_unchanged (all corpus boards); silk_text_outline_uses_render_cache
  (the tinytapeout text's bbox equals the render cache's polygon bbox); compare-drc.py exit 0.
- Review focus: the fix is the real cause, not a special case for one board; no other board's
  silk count changes; the golden is justified against kicad-cli, not re-recorded blindly.

#### T1.155 Saving a flipped footprint [S]
- Requirements: REQ_LIB_040
- Architecture: ARCH_MODEL_003, ARCH_CORE_001
- Depends on: T1.089
- Files: crates/ticad-core/src/save.rs; crates/ticad-core/tests/flip.rs;
  crates/ticad-testkit/tests/parity_sweep.rs
- Do: Gate finding 2. `ticad run <copy of pic_programmer> place.flip ref=U1 --save` fails with "a
  footprint text changed; its text cannot be written yet" (save.rs:637). Write flipped footprint
  texts (layer, mirror, justification, position) the way KiCad writes them, remove `place.flip`
  from the parity sweep's `EXEMPT`, and cover flip, save, reload.
- Tests: req_lib_040_flip_save_reload_matches (flip once, save, reload: same model; the saved file
  opens in kicad-cli and its DRC matches the flipped board's); parity sweep with place.flip.
- Review focus: kicad-cli reads the saved file; texts mirror correctly on the back.

#### T1.156 Serialised GPU adapter enumeration [S]
- Requirements: REQ_UI_002
- Architecture: ARCH_REND_001
- Depends on: T1.010
- Files: crates/ticad-gpu/src/device.rs; crates/ticad-gpu/tests/queue.rs (or a new tests/concurrent_open.rs)
- Do: Gate finding 3. All 11 SIGSEGV core dumps are in libnvidia-eglcore inside
  `vkGetPhysicalDeviceProperties2` from wgpu `enumerate_adapters`, with other threads of the same
  process enumerating at the same time; one other in `vkCreateDevice` from `open_other_hardware`.
  `device::select` and `open_other_hardware` (device.rs:85-165) use the shared instance
  unsynchronised; only `open_selection` locks. Put every `enumerate_adapters`, `request_adapter`
  and `request_device` behind one process-wide mutex, and cache the selection per `prefer`.
- Tests: gpu_open_from_many_threads_is_safe (16 threads opening devices at once, repeated; passes
  with the default test threads); reproduce with the reviewer's method (12 parallel loops of the
  queue tests, 300 runs, 0 SIGSEGV) and record the result in the commit message.
- Review focus: no driver call outside the lock; no deadlock with `open_selection`; the cache keeps
  software-fallback selection correct.

#### T1.157 One thread limit for the whole process [S]
- Requirements: REQ_UI_294
- Architecture: ARCH_CORE_004, ARCH_CORE_010
- Depends on: T1.020, T1.127
- Files: apps/ticad/src/main.rs; crates/ticad-engine/src/lib.rs; crates/ticad-core (Jobs);
  apps/ticad/tests/cli.rs
- Do: Gate finding 4. `--threads N` sizes only rayon's global pool (main.rs:101); the engine uses
  `Jobs::with_default_threads()` (engine lib.rs:290: `TICAD_THREADS` or all cores), so
  `ticad --threads 1 drc refboard` used 182% CPU. Make one source of the limit: `--threads`,
  `TICAD_THREADS` and the preference all set the engine's `Jobs`, and every `par_iter` runs inside
  that pool. Update the stage 1 scenario's 1- and 8-thread legs if they relied on the old path.
- Tests: req_ui_294_cli_thread_limit_bounds_cpu (`ticad --threads 1 drc` on a generated board:
  process CPU time / wall time at most 1.15, and at most N worker threads seen in /proc); the
  existing jobs_limit test.
- Review focus: no pool is created outside the limit (search for ThreadPoolBuilder, rayon::scope,
  std::thread::spawn in the engine path).

#### T1.158 Interactive jobs start within one tile task [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_004, ARCH_CORE_010
- Depends on: T1.146
- Files: crates/ticad-drc/src/lib.rs, crates/ticad-zone/src/lib.rs (task split); crates/ticad-agent/src/scale.rs
  (`measure_latency`); crates/ticad-agent/tests (latency)
- Do: Gate finding 5. `ticad bench latency refboard` gives interactive job start max 1949 ms,
  because each load job wraps a whole DRC or fill in one `ctx.scope`, so "one task" is 16 s. Give
  DRC and zone fill real yield points per tile (or per zone-layer strip) task on the scheduler, so
  an interactive job waits at most for the longest tile task. Make `measure_latency` report the
  longest tile task and assert interactive start at most that plus 5 ms, and snapshot queries at
  most 1 ms absolute (not 1 ms + 10× idle).
- Tests: interactive_start_bounded_by_longest_tile_task; snapshot_query_under_1ms_during_drc_and_fill
  (on the reference board, under the quiet wait); DRC and fill identity tests unchanged.
- Review focus: results stay identical at every thread count; no tile task over 50 ms on the
  reference board; the bound is absolute.

#### T1.159 Copper barcodes in DRC, fill and connectivity [S]
- Requirements: REQ_OUT_126
- Architecture: ARCH_MODEL_006
- Depends on: T1.121
- Files: crates/ticad-model/src/geom.rs (copper outlines); crates/ticad-drc/src/lib.rs (index);
  crates/ticad-zone/src/lib.rs; crates/ticad-conn/src/lib.rs; crates/ticad-model/tests/barcode.rs
- Do: Gate finding 6. Barcodes on copper are written to Gerber but are invisible to DRC, zone fill
  and connectivity (barcode.rs:97 says so), so they can short nets unseen. Add their outline to the
  copper item index so clearance, fill knock-out and connectivity see them, as KiCad does.
- Tests: copper_barcode_has_clearance_violation_to_track; zone_fill_knocks_out_copper_barcode;
  copper_barcode_shorting_two_nets_is_reported.
- Review focus: the outline used by DRC equals the one written to Gerber.

#### T1.160 Commands for the clearance-pair table and matched groups [S]
- Requirements: REQ_RUL_031, REQ_RTE_069
- Architecture: ARCH_RULE_001
- Depends on: T1.070, T1.073
- Files: crates/ticad-edit/src/commands/rules.rs (or the module holding rule commands);
  crates/ticad-project/src/lib.rs; crates/ticad-edit/tests (new)
- Do: Gate finding 7. `Project::set_clearance_pairs` is test-only and matched groups have no
  command (`within_tolerance` has no caller). Add registry commands to set and clear clearance-pair
  entries and to define, edit and delete matched groups (undoable, in tl and MCP through the
  registry), and call `within_tolerance` from the length/skew report the requirement names.
- Tests: req_rul_031_clearance_pair_set_by_command_changes_drc (set by command, DRC uses it, undo
  restores); req_rte_069_matched_group_by_command_reports_tolerance.
- Review focus: one undo step per command; the project file round-trips the new data.

#### T1.161 Net-tie and jumper groups: reflection and file round trip [S]
- Requirements: REQ_LIB_023
- Architecture: ARCH_MODEL_003, ARCH_CONN_001
- Depends on: T1.117
- Files: crates/ticad-model/src/read.rs, write side; crates/ticad-edit/src/commands/object.rs (Reflect);
  crates/ticad-model/tests/net_tie.rs
- Do: Gate finding 7. Net-tie and jumper pad groups are in memory only: not reflected (no
  property access) and their file read and save are untested. Read and write them as KiCad does
  (`net_tie_pad_groups`, jumper groups), add `Reflect`, and test the round trip on a corpus board
  that has them (temp copy) and on a constructed one.
- Tests: req_lib_023_net_tie_groups_round_trip; req_lib_023_jumper_groups_round_trip;
  net_tie_groups_editable_by_property.
- Review focus: byte-identical round trip where the file had them; KiCad's token names.

#### T1.162 Commands for user layer pairs and origins [S]
- Requirements: REQ_BRD_056, REQ_BRD_063
- Architecture: ARCH_MODEL_001
- Depends on: T1.018
- Files: crates/ticad-edit/src/commands/layers.rs (or board setup module); crates/ticad-edit/tests (new)
- Do: Gate finding 7. User layer pairs and the grid, auxiliary and drill origins have no command,
  and the REQ_BRD_063 test asserts fields it did not touch. Add undoable registry commands to set
  layer pairs and each origin, and replace the weak tests with ones that change the value by
  command, save, reload and check it.
- Tests: req_brd_056_layer_pair_set_by_command_round_trips; req_brd_063_origins_set_by_command_round_trip.
- Review focus: the tests assert the changed values, not untouched defaults.

#### T1.163 Reflection for every item kind [M]
- Requirements: REQ_UI_224
- Architecture: ARCH_API_005
- Depends on: T1.101
- Files: crates/ticad-edit/src/commands/object.rs; crates/ticad-model (Reflect impls);
  crates/ticad-script/tests/board_access.rs
- Do: Gate finding 7. Ten item kinds lack `Reflect` (object.rs:61), and the REQ_UI_224 script
  test modifies only 6 of 18 kinds. Add `Reflect` for every kind in `ItemKind::ALL` and make the
  test read, create, modify and delete every kind from Python, each as one commit.
- Tests: req_ui_224_script_reads_creates_modifies_deletes_any_object (every kind, derived from
  `ItemKind::ALL` so a new kind fails the test until covered).
- Review focus: no hard-coded kind count; each modification is checked by reading the board back.

#### T1.165 Strengthen weak acceptance tests [M]
- Requirements: REQ_BRD_062, REQ_LIB_017, REQ_OUT_104, REQ_UI_262, REQ_RUL_011, REQ_RUL_143
- Architecture: ARCH_UNIT_001, ARCH_MODEL_003, ARCH_MODEL_006, ARCH_RULE_001, ARCH_RULE_002
- Depends on: T1.004, T1.022, T1.071, T1.077, T1.114, T1.118
- Files: the tests tagged with these requirements (crates/ticad-model/tests, crates/ticad-rules/tests,
  crates/ticad-route/tests, crates/ticad-edit/tests); code only where a test exposes a gap
- Do: Gate review section 2 rated these weak: BRD_062 (toy registry, tautological byte compare:
  test through the real registry and display output); LIB_017 (checks file text only: check the
  mask and paste apertures in the Gerber output and DRC); OUT_104 (two strings: set by command,
  save, reload and render the dimension text); UI_262 (sets LC_ALL without `setlocale`: run a
  child process with a real locale such as de_DE.UTF-8 set through setlocale, skip with a clear
  message only if the locale is not installed); RUL_011 (resolver only: show a per-object override
  changes the DRC result and the router's width); RUL_143 (a rounded style is only a log line:
  assert the routed geometry). Fix any product gap the stronger test exposes.
- Tests: the existing tagged tests, rewritten to verify the requirement statement end to end.
- Review focus: each test would fail if the feature were removed.

#### T1.167 Test and gate hygiene [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005
- Depends on: T1.150
- Files: crates/ticad-model/tests/group.rs, integrity.rs; crates/ticad-core/tests/group_save.rs,
  flip.rs; crates/ticad-agent/tests/quiet.rs; scripts/parity-checks.sh; tests leaking /tmp files
- Do: Gate findings 11, 13, 14. Corpus tests that pass silently when the corpus is absent
  (group.rs:146, group_save.rs:57, integrity.rs:118, flip.rs pcbnew half) must panic unless
  `TICAD_NO_CORPUS=1` is set. `own_threads_and_children` (quiet.rs:180) compares two time windows
  and fails on foreign load shifts: test the classification on fixed samples instead. The replay
  check must assert `rej 0` and routed N/N, not only `drc 0`. Find and fix tests that leave files
  in /tmp (`ticad_short_*`, `ticad-layers-*`): run the workspace tests and diff /tmp.
- Tests: the touched tests; a run of the workspace tests leaves no new /tmp entries.
- Review focus: no assertion weakened; skips are explicit.

#### T1.168 CLI front-end bypasses go through the registry [S]
- Requirements: REQ_UI_236
- Architecture: ARCH_API_002, ARCH_API_007
- Depends on: T1.147
- Files: apps/ticad/src/main.rs (`new`, `outline`, `netlist`); crates/ticad-testkit/tests/parity_sweep.rs
- Do: Gate finding 14. `front_ends_only_invoke` lists 13 exemptions; three (`new`, `outline`,
  `netlist`) are real CLI paths that bypass the registry. Route them through registry commands
  and remove their exemptions; justify each remaining exemption in one line.
- Tests: front_ends_only_invoke with the three exemptions removed.
- Review focus: CLI output and exit codes unchanged for existing scripts.

### Wave 9

Run one at a time: T1.164 takes timed measurements and needs the machine to itself.

#### T1.164 Scaling: include the index build, record the trend [S]
- Requirements: REQ_UI_293
- Architecture: ARCH_CORE_009, ARCH_CORE_010
- Depends on: T1.153, T1.157, T1.158
- Files: crates/ticad-agent/src/scale.rs; crates/ticad-drc/src/lib.rs (index build);
  docs/requirements/source/ui.md (REQ_UI_293 detail); docs/requirements/areas/ui.rst; bench/scale-report.txt
- Do: Gate finding 8. The DRC timing excludes the index build (0.26 s, 15% of one-thread DRC) and
  board load (0.83 s). Count the index build as part of DRC; keep board load (file parsing) out and
  say so in REQ_UI_293's detail (one sentence; keep the detail at three sentences). Report the
  per-count serial fraction trend and flag an operation whose per-count fraction rises by more
  than 0.03 from 2 threads to P. Parallelise the index build if needed to stay at or under 0.10.
  Re-measure on the quiet machine after T1.157 and T1.158 and replace the report's latest section.
- Tests: scale_drc_timing_includes_index_build; scale_trend_flag; scripts/scale_check.sh passes
  three runs in a row (record all three).
- Review focus: as T1.153; the bound is not loosened.

#### T1.166 Clippy clean and the gate in CI [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005
- Depends on: T1.154, T1.155, T1.156, T1.157, T1.158, T1.159, T1.160, T1.161, T1.162, T1.163, T1.165, T1.167, T1.168
- Files: .github/workflows/ci.yml; code across the workspace (warnings only)
- Do: Gate finding 9. CI runs the gate with `--list` only and clippy without `-D warnings` (about
  250 warnings, including dead `read_padstack` at read.rs:1140). Fix every clippy warning without
  changing behaviour (remove dead code, or use it if it was meant to be used), make CI run
  `cargo clippy --workspace --all-targets -- -D warnings` and `scripts/stage_gate.py 1` (the
  timed REQ_UI_293 check may report not measured on shared runners, which the gate already treats
  as not a pass and not a fail).
- Tests: clippy exit 0 with -D warnings; the full workspace tests pass; stage_gate.py 1 passes.
- Review focus: no behaviour change; no `#[allow]` blanket attributes to silence warnings.

### Wave 10

Gate review of 2026-12-02 (FAIL): findings 1 to 4. T1.171 and T1.172 both touch the padstack and
footprint property reflection and run one after the other.

#### T1.169 Palette search well inside its 1 ms budget [S]
- Requirements: none (infrastructure; gate item 2)
- Architecture: ARCH_UI_007
- Depends on: T1.166
- Files: crates/ticad-edit/src/palette.rs; crates/ticad-edit/tests/palette.rs
- Do: Gate review 2 finding 1. `search` (palette.rs:77) lowercases title, ID, description and every
  keyword into new Strings for every command on every query, taking about 0.98 ms of the 1 ms
  budget for 400 commands, so CI's test step fails (1216 us) and every later CI step, the stage
  gate included, is skipped. Store the lowercased fields once (at registration or in a palette
  index kept in step with the registry) and reject commands that cannot match before the
  edit-distance pass. Keep the 1000 us budget and the best-of-20; do not add retries. Results
  and their order must not change.
- Tests: palette_search_under_one_millisecond (unchanged budget) passes with a clear margin (aim
  under 300 us in release); the existing ranking tests in palette.rs pass unchanged.
- Review focus: identical results and order; the index cannot go stale when commands are
  registered or reloaded (plugins).

#### T1.170 Locale tests run under a real comma-decimal locale [S]
- Requirements: REQ_UI_262, REQ_UI_259
- Architecture: ARCH_UNIT_001
- Depends on: T1.165
- Files: crates/ticad-model/tests/numeric.rs; crates/ticad-core/tests/native_file.rs;
  .github/workflows/ci.yml
- Do: Gate review 2 finding 2 and note on REQ_UI_259. numeric.rs:48-69 tries only de_DE.UTF-8,
  which is not installed on the gate machine or in CI, so the test prints SKIPPED and passes.
  Try a list of comma-decimal locales (de_DE.UTF-8, en_DK.utf8, fr_FR.UTF-8, ...) and panic if
  none is installed unless TICAD_ALLOW_NO_LOCALE=1 is set. Add `sudo locale-gen de_DE.UTF-8` (and
  update-locale if needed) to the CI jobs that run tests. The REQ_UI_259 child at
  native_file.rs:680 never calls setlocale, so its locale leg does nothing: make it call
  setlocale(LC_ALL, "") under the comma-decimal locale and check the bytes are unchanged.
- Tests: req_ui_262_parse_same_under_any_locale and the REQ_UI_259 test run (not skip) here,
  under en_DK.utf8.
- Review focus: no silent skip remains; the child really runs with the locale applied.

#### T1.171 Anti-pad, thermal and keep-out shapes as padstack properties [S]
- Requirements: REQ_LIB_006, REQ_LIB_007, REQ_LIB_008
- Architecture: ARCH_LIB_002
- Depends on: T1.166
- Files: crates/ticad-model (padstack Reflect); crates/ticad-testkit/tests/accept_pads.rs
- Do: Gate review 2 finding 3. `Padstack.extra` (per-layer anti-pad, thermal and keep-out shapes)
  is exempted at accept_pads.rs:213 ("no property in this stage"), so only hand-editing the file
  can create one. Reflect the per-layer shapes so `object.set` / `object.get` reach them like
  every other model field, remove the exemption, and keep the file format unchanged.
- Tests: set each shape by object.set through tl, MCP and the command API with identical results
  (the three-front-end parity helper), save and reload, undo and redo.
- Review focus: the stage convention that every model field implements Reflect; file round trip.

#### T1.172 Component heights as footprint properties [S]
- Requirements: REQ_LIB_043
- Architecture: ARCH_LIB_003
- Depends on: T1.166
- Files: crates/ticad-model (footprint Reflect); crates/ticad-testkit/tests/accept_pads.rs
- Do: Gate review 2 finding 4. `Footprint.heights` is exempted at accept_pads.rs:381 as "T1.099
  parameters", but T1.099 added no height parameter and the test writes the struct directly.
  Reflect minimum, maximum and per-region heights on Footprint, remove the exemption.
- Tests: as T1.171 (parity across front ends, reload, undo).
- Review focus: as T1.171. Run after T1.171 (same files).


### Gate

Stage 1 ends when every item below holds on `main`.

1. `python3 scripts/stage_gate.py 1` reports all 152 requirements of
   `docs/plan/parts/stage1.txt` as *pass*, none *missing* and none *fail*.
2. `cargo test --workspace` and clippy are green; the pre-existing CI checks are unchanged and
   green: route-mode replay of original routing with no false rejections, item-level DRC parity
   with KiCad, pick-and-place parity with KiCad, corpus round trip byte-identical.
3. Compatibility: every tl script under `bench/` and the tests replays with the same result;
   the MCP tool list contains every v0.2.0 tool with the same parameters
   (`existing_tools_keep_names_and_parameters`).
4. Parity: `parity_sweep` passes for every registry ID; the registry lint passes;
   `docs/commands/released_ids.txt` lists the stage's IDs; no front-end calls a board-changing
   engine method other than `invoke`.
5. Undo: `undo_sweep` passes.
6. Determinism: `ticad bench scale REFBOARD --identity-only --threads 1,2,8 --check` passes
   (violations, fills, connectivity, fabrication files and the saved board byte-identical).
7. Scaling: `scripts/scale_check.sh` (`ticad bench scale REFBOARD --threads 1..P --pin-physical
   --max-serial 0.10`, P = physical cores, at least 4) passes under the quiet-machine wait (T1.151), run not void,
   and the report with its load samples, core count and pinning is committed in
   `bench/scale-report.txt`.
8. Concurrency: `ticad bench latency REFBOARD`, also under the quiet-machine wait, shows snapshot queries answered within 1 ms and
   interactive jobs started within one task while a full DRC and a zone fill run; the thread
   limit test passes; `scripts/platform_lint.py` passes.
9. End to end: `scripts/stage1-scenario.sh` passes (the same board, rule file, project file and
   fabrication outputs from tl, MCP and Python, with 0 DRC errors, and undo back to the start).
10. `python3 scripts/plan_check.py --reqs docs/plan/parts/stage1.txt docs/plan/stages/stage1.md`
    reports 0 problems, and every task of this part is merged or explicitly replaced by a
    follow-up task that is merged.
