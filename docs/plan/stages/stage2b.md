## Stage 2 (part B): editing, routing, checking and fabrication

**Goal.** Everything a user or agent does *to the board* in a simple layout job: set the board
up, draw its outline, import a netlist, place, pour zones, route, check and produce fabrication
files. Part A gives the window, canvas, selection and tool framework; part B gives the
operations those drive. 312 requirements, tasks T2.400 onwards.

**Entry condition.** The stage 1 gate has passed. Part B builds on these stage 1 capabilities
and does not re-plan them: the command registry with tl and MCP generated from it
(ARCH_UI_003), the command families already registered over today's engine methods (`route.*`,
`zone.*`, `place.*`, `check.drc`, `fab.export`, `object.*`), commits, undo and change sets
(ARCH_CORE_001, ARCH_CORE_003), snapshots, the job scheduler and the deterministic parallel
helpers (ARCH_CORE_008, ARCH_CORE_004, ARCH_CORE_009), the rule model and resolver in
`ticad-rules` (ARCH_RULE_001, ARCH_RULE_002), polygon booleans in `ticad-geom::poly`
(ARCH_GEOM_001), the data model (layer stack and regions, padstacks, rule areas, rooms,
variants, groups and generated objects, text variables), reflection over every item kind, the
project crate, the parity test kit (`ticad-testkit`) and `scripts/stage_gate.py`. Part B depends
on six part A tasks only: T2.001 to T2.005 (wave 1) and T2.006 (wave 2).

**What exists today.** Much of this part is working code: `ticad-engine` (placement, outline,
netlist import, zones, net classes), `ticad-drc` (clearance, edge, hole, thermal and silkscreen
checks with KiCad parity in CI), `ticad-zone` (parallel fill), `ticad-route` (route session,
shove, finishing router) and `ticad-fab` (Gerber X2, Excellon, template-driven BOM and placement
with byte parity in CI). Where a task says *exists*, the work is to bring the code under the
target structure and write the tagged acceptance test, not to rebuild it. Command IDs, tl forms
and MCP names released by stage 1 keep working (UIG-064).

**Conventions for every task in this part.**
- A capability is a registry command with ID `<group>.<action>`; its tl long name is the ID and
  its MCP tool is generated. The operation is a function in an engine crate that reads a
  snapshot and returns operations for one commit (one undo step, UIG-065); the command is
  registered in `crates/ticad-edit/src/commands/<area>.rs`.
- Adding a module means adding one line to a module or family list (`commands/mod.rs`,
  `checks/mod.rs`, `gerber/mod.rs`, a `lib.rs`). Those one-line merges are mechanical and
  expected; apart from them, tasks of one wave touch disjoint files.
- Engines read an `Arc<Snapshot>` and never a live board; anything that can take more than
  1 ms on the largest reference board runs as a job (UIG-107), and its result is identical at
  any thread count (ARCH_CORE_009).
- Acceptance tests are named `req_<area>_<number>_<what>` and carry the `// req:` tag. Every
  new command also gets a `parity(board, id, params)` test from `ticad-testkit` (registry, tl and
  MCP give byte-identical boards); the task text does not repeat this.
- Overlay code of part B (`crates/ticad-edit/src/overlays/`) is headless: it builds lists of the
  overlay primitives of T2.005 from a snapshot and editor state, and reaches the screen through
  the tool-preview provider and the provider list of part A (T2.049), with no drawing code and no
  second registration scheme in part B.
- Lengths are integer nanometres. Corpus boards are read, never modified.

**Exit condition.** Every requirement in `docs/plan/parts/stage2b.txt` has a passing tagged
test, KiCad parity in CI covers the ported checks and the new checks that KiCad also has, and
the gate scenario T2.579 passes: one corpus board laid out three ways (GUI commands, tl,
MCP) gives three identical boards with 0 DRC errors.

**Main risks.**
- *Restructuring breaks parity.* The DRC, zone and fabrication code is compared with KiCad
  today. Wave 1 moves it without changing behaviour and keeps the parity jobs green before any
  new check or option is added.
- *The route kernel is the hardest code.* Walkaround, hug, drag and the optimiser share the
  line model of T2.409; each result is verified by a region DRC with the exact rules, and tests
  assert 0 violations after every operation, not exact geometry.
- *Width of wave 2.* It is wide by design (one module per task). The anchors of wave 1
  (T2.411, T2.414, T2.408, T2.405, T2.407) need extra care in review, because every
  later task builds on their interfaces.
- *Requirements that lean on later stages.* A requirement whose statement needs a format,
  service or routing mode of a later stage is allocated to that stage (see the gate section);
  part B builds only the part that later stages keep, as groundwork, and never a throw-away
  substitute (no private PDF, DXF or SVG writer, no second cross-probe socket).
- *Latency.* Interactive tools call only bounded queries on the UI thread (pick, snap, single
  item check); route steps, drags and fills are interactive-class jobs on a preview copy.

### Wave 1

#### T2.400 Part B fixture boards [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_001
- Depends on: none
- Files: crates/ticad-testkit/src/boards.rs (new), crates/ticad-testkit/tests/boards.rs (new)
- Do: Add to the stage 1 test kit a builder for small synthetic boards that part B's tests share: a
  stack of N copper layers, an outline, footprints from a few built-in shapes (two-pad SMD, SOIC,
  through-hole header, BGA), nets, tracks, vias, zones and rule areas, each added in one line. Also
  `assert_drc_clean(engine)` and `assert_undo_restores(engine, bytes)`. Use only public interfaces.
- Tests: fixture_board_passes_integrity_check; fixture_board_is_byte_deterministic;
  assert_drc_clean_fails_on_a_known_violation.
- Review focus: no corpus board is written to; the builder goes through commits, so fixture boards
  are what a user could make.

#### T2.401 Object locking enforced in the commit path [S]
- Requirements: REQ_UI_169, REQ_BRD_110
- Architecture: ARCH_EDIT_004, ARCH_CORE_001
- Depends on: none
- Files: crates/ticad-core/src/lock.rs (new), crates/ticad-edit/src/commands/lock.rs (new),
  crates/ticad-core/tests/lock.rs (new)
- Do: Add `edit.lock` and `edit.unlock` acting on a selection of any item kinds and any count, one
  commit. Enforce the lock in the session: an operation that would move, reshape or delete a locked
  item is rejected with a message naming the item, whichever front-end or engine produced it; an
  explicit override flag exists for commands that are allowed to ask for it (netlist update).
- Tests: req_ui_169_locked_item_rejects_move_and_delete (through tl, MCP and a route shove);
  req_ui_169_unlock_restores_editing; req_brd_110_bulk_lock_is_one_undo_step (50 mixed items).
- Review focus: the check is in the single mutation path and not in each command; the rejection is
  reported, never silent (UIG-115); the shove kernel still treats locked items as fixed.

#### T2.402 Clipboard format and copy as text [S]
- Requirements: REQ_UI_168
- Architecture: ARCH_EDIT_004
- Depends on: none
- Files: crates/ticad-engine/src/clipboard.rs (new), crates/ticad-edit/src/commands/clipboard.rs
  (new), crates/ticad-engine/tests/clipboard_copy.rs (new)
- Do: Implement `clipboard::copy(snapshot, selection) -> String`: board-file text of the selected
  items with the nets and footprint data they need, written by the stage 1 file writers so it is
  deterministic. Register `edit.copy`, which returns the text (front-ends place it on the system
  clipboard), and `edit.copy_data`, which returns the selected objects' properties as tab-separated
  text through reflection.
- Tests: req_ui_168_copy_gives_parseable_board_text (the text parses back to equal items);
  req_ui_168_copy_data_lists_properties_as_text; copy_is_deterministic.
- Review focus: no private format; the text carries no absolute paths or user names; the command
  does not itself touch the system clipboard (headless use).

#### T2.403 Board set-up commands, sheet size and origins [S]
- Requirements: REQ_BRD_061, REQ_BRD_066
- Architecture: ARCH_EDIT_001
- Depends on: none
- Files: crates/ticad-engine/src/setup/mod.rs (new), crates/ticad-edit/src/commands/setup.rs (new),
  crates/ticad-engine/tests/setup_sheet_origin.rs (new)
- Do: Add the `setup` module that set-up operations go into, with `setup.set NAME VALUE` and
  `setup.get NAME` over the reflected design settings, each change one undoable commit whose
  `ChangeSet` names the setting. Add the drawing sheet size and board extents, and `setup.origin
  drill|placement X,Y` for the origin that outputs use. Later set-up tasks add operations in their
  own files of this module.
- Tests: req_brd_061_sheet_size_set_saved_and_reloaded; req_brd_066_origin_set_and_undone;
  setup_change_names_setting_in_change_set.
- Review focus: a set-up change invalidates only the derived data that depends on it
  (ARCH_EDIT_001); values survive a KiCad file round trip where KiCad has the field.

#### T2.404 Outline contour chaining and defect report [S]
- Requirements: REQ_BRD_002, REQ_BRD_005
- Architecture: ARCH_EDIT_002, ARCH_GEOM_001
- Depends on: none
- Files: crates/ticad-geom/src/contour.rs (new), crates/ticad-geom/tests/contour.rs (new),
  crates/ticad-drc/src/lib.rs (call the new function)
- Do: Move the chaining of outline-layer lines, arcs, circles, rectangles, polygons and Bezier
  curves into closed contours from `ticad-drc::board_outline_poly` to `ticad-geom::contour::chain`.
  It returns the board bodies (outer contour with its holes) and a list of defects, each with a
  position: open end, self-intersection, overlapping segments. Every closed contour on the outline
  layer is part of the board outline.
- Tests: req_brd_002_closed_contours_become_outline (two bodies, one with a hole);
  req_brd_005_open_contour_reported_at_gap;
  req_brd_005_self_intersection_and_overlap_reported_with_position; corpus_outlines_chain_as_before.
- Review focus: endpoint matching tolerance is today's, so DRC parity does not move; defect
  positions are exact points a user can zoom to.

#### T2.405 Netlist update as plan and apply [M]
- Requirements: REQ_LIB_157, REQ_LIB_159
- Architecture: ARCH_IO_005
- Depends on: none
- Files: crates/ticad-engine/src/eco/mod.rs (new), crates/ticad-engine/src/eco/plan.rs (new),
  crates/ticad-engine/src/structure.rs, crates/ticad-edit/src/commands/netlist.rs (new),
  docs/reference/netlist.md (new), crates/ticad-engine/tests/eco_plan.rs (new)
- Do: Exists as one step (`import_netlist_with`). Split it into `plan_update(snapshot, netlist,
  options) -> Eco`, a list of typed changes with stable IDs (add, remove or replace footprint;
  change value, field, net, net class), and `Eco::apply`, one commit. Match footprints by the
  persistent symbol path stored on each footprint, falling back to the reference. Register
  `netlist.plan FILE` (prints the change list) and `netlist.apply`; the existing import command
  becomes plan followed by apply. Keep the last imported netlist with the project. Document the
  native netlist format in docs/reference/netlist.md.
- Tests: req_lib_157_native_netlist_imports_documented_format (every construct in the reference);
  req_lib_159_reannotated_reference_keeps_link (R1 becomes R7 in the netlist with the same path: one
  change, no remove and add); eco_plan_then_apply_equals_old_import (corpus netlists, identical
  boards).
- Review focus: `plan_update` does not change the board; the `Eco` is plain data that a panel, tl
  and MCP all show; the existing tl and MCP import behaves as before.

#### T2.406 Local history store [S]
- Requirements: REQ_UI_182
- Architecture: ARCH_IO_006
- Depends on: none
- Files: crates/ticad-project/src/history.rs (new), crates/ticad-project/tests/history.rs (new)
- Do: Implement `History::record(board_text, kind)`, `list()` and `read(id)`: a directory beside the
  board holding compressed board texts and an index with a timestamp and kind (save, autosave) per
  entry. Identical texts are stored once. Every save of the board records an entry. No
  version-control system is involved. Interval versions of unsaved work (kind autosave) are written
  by the recovery journal task when its preference is on; recovery itself uses the journal, not this
  store.
- Tests: req_ui_182_each_save_adds_timestamped_version; history_stores_identical_versions_once;
  history_survives_damaged_index (rebuilt from the entries).
- Review focus: writes are atomic (temporary file then rename); the store never writes over the
  board file; a size or age limit setting keeps the directory bounded; the clock is injected.

#### T2.407 Zone fill as a cancellable job with fill revision stamps [M]
- Requirements: REQ_RTE_146, REQ_RUL_101
- Architecture: ARCH_ZONE_001, ARCH_CORE_009, ARCH_CORE_003
- Depends on: none
- Files: crates/ticad-zone/src/job.rs (new), crates/ticad-zone/src/lib.rs,
  crates/ticad-zone/tests/fill_job.rs (new)
- Do: Exists: fill of (zone, layer) tasks in priority waves on all cores. Add `fill(snapshot, zones,
  &JobCtx)`, which fills a chosen set of zones on a snapshot with progress and cancellation between
  tasks and returns fills for one `SetZoneFills` commit. Record on each zone the revision it was
  filled at and add `out_of_date(snapshot) -> Vec<ZoneId>`, which reads the stale set the stage 1
  zone staleness stage publishes (T1.136) and widens what that stage watches, so that a zone is out
  of date when anything a fill depends on (copper, holes, rule areas, outline, rules, the zone
  itself) changed inside the zone's area after that revision.
- Tests: req_rte_146_fill_uses_several_threads_and_is_identical_at_1_2_4_8 (vertices byte-identical
  on corpus boards); req_rul_101_fill_out_of_date_after_track_added_inside;
  req_rul_101_unrelated_edit_leaves_fill_current; fill_job_cancels_within_one_task.
- Review focus: no change to fill geometry (KiCad comparison stays green); the stamp is derived from
  change sets, not from wall-clock time.

#### T2.408 Route session on snapshots with a settings structure [M]
- Requirements: REQ_RTE_001, REQ_RTE_009, REQ_RTE_022
- Architecture: ARCH_ROUTE_001
- Depends on: none
- Files: crates/ticad-route/src/session.rs (new, from lib.rs), crates/ticad-route/src/settings.rs
  (new), crates/ticad-route/src/lib.rs, crates/ticad-route/tests/session.rs (new)
- Do: Exists: `Route::begin`, `to`, `via`, `undo`, `commit_ops` with 45-degree segments and
  rule-checked steps, registered as `route.*`. Move the session to its own module working on a
  snapshot plus its pending items, and add `RouteSettings` (conflict mode, corner style, posture,
  width and via choice, loop removal, optimiser effort), one field per option; each later task
  implements one branch in its own file. A start may be a pad, via, track end or ratsnest line.
  `route.options` reads and writes the settings.
- Tests: req_rte_001_route_from_pad_via_track_end_and_ratsnest_with_rule_checked_preview (a step
  into an obstacle is rejected with blocker, required and actual clearance and furthest legal
  point); req_rte_009_segments_are_multiples_of_45_degrees_by_default;
  req_rte_022_undo_removes_last_segment_and_session_continues; CI oracle replay still shows no false
  rejection.
- Review focus: no behaviour change for existing tl scripts and terse replies; `RouteSettings` is
  plain data so the tool options bar, tl and MCP set the same fields.

#### T2.409 Line model shared by shove, walkaround, drag and optimise [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_ROUTE_002
- Depends on: none
- Files: crates/ticad-route/src/line.rs (new, from shove.rs), crates/ticad-route/src/shove.rs,
  crates/ticad-route/tests/line.rs (new)
- Do: Extract the *line* (a chain of same-net tracks and arcs between fixed points) with its hull,
  walk-round and reassembly functions from `shove.rs` into `line.rs`, and add `verify(snapshot, ops,
  region) -> Vec<Violation>`, the region check every kernel operation ends with. `shove::push` uses
  it and is otherwise unchanged.
- Tests: line_assembles_and_splits_back_to_same_tracks;
  line_hull_clears_obstacle_by_exact_clearance; existing shove tests pass unchanged.
- Review focus: no behaviour change in shove; locked tracks, vias and pads are fixed points of every
  line.

#### T2.410 Via types, spans and rule-driven via choice [S]
- Requirements: REQ_RTE_101, REQ_BRD_041, REQ_RUL_067
- Architecture: ARCH_ROUTE_007, ARCH_MODEL_003
- Depends on: none
- Files: crates/ticad-route/src/via.rs (new), crates/ticad-route/tests/via.rs (new)
- Do: Implement `via_for(snapshot, net, from_layer, to_layer, position) -> Result<Padstack>`: choose
  a through, blind, buried or micro via with start and end layers from the spans the layer stack
  permits and the via style the resolver gives for the net at that position. A span the stack does
  not permit is refused with the permitted spans in the message. The route session and the
  autorouter make vias through this function only.
- Tests: req_rte_101_all_four_via_types_created_against_stack_spans;
  req_brd_041_via_on_unpermitted_span_refused; req_rul_067_router_via_uses_style_of_net_and_region
  (two net classes and a rule area give three different vias).
- Review focus: spans come from the stack model, never a hard-coded layer count; through-via
  behaviour on two-layer corpus boards unchanged.

#### T2.411 DRC check registry and port of the existing checks [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_001
- Depends on: none
- Files: crates/ticad-drc/src/check.rs (new), crates/ticad-drc/src/checks/mod.rs (new),
  crates/ticad-drc/src/checks/legacy.rs (new), crates/ticad-drc/src/lib.rs,
  crates/ticad-drc/tests/registry.rs (new)
- Do: Stage 1 runs the checks as (check, tile) tasks, but they are still functions called in
  sequence. Add `trait Check { fn id(); fn unit() -> Tile|Net|Board; fn run(&Ctx, scope: Region) ->
  Vec<Violation> }`, a registry of checks and a runner that fans every enabled check out over its
  unit and merges by the stable key. Register today's checks (copper clearance with the GPU broad
  phase, edge, hole clearance, hole to hole, sizes, starved thermals, unconnected items, silkscreen)
  through a thin wrapper without changing their code; later tasks move each into its own file.
- Tests: registry_run_equals_previous_run (corpus boards, identical violation lists);
  drc_violation_order_identical_at_1_and_8_threads;
  region_scope_returns_exactly_the_violations_of_the_full_run_inside_it.
- Review focus: item-level KiCad parity in CI unchanged; `check_item` for route mode still works; a
  new check needs only its own file and one registry line.

#### T2.412 Violation record with rule, values, items and stable key [S]
- Requirements: REQ_RUL_156
- Architecture: ARCH_DRC_008
- Depends on: none
- Files: crates/ticad-drc/src/violation.rs (new, from lib.rs), crates/ticad-drc/tests/violation.rs
  (new)
- Do: Exists in part (`Violation`, the engine's stable keys). Move them to one module and complete
  the record: check ID, rule name, rule value, measured value, item UUIDs, layer, position, severity
  and state (open, waived), with `ViolationKey` (check, item UUIDs, layer) as identity across runs
  and `describe()` giving one line with values and units.
- Tests: req_rul_156_violation_states_rule_name_rule_value_measured_value_objects_and_layer (one
  violation of every ported check); violation_key_stable_across_reload_and_rerun.
- Review focus: every ported check fills every field; text follows UIG-124 and UIG-126.

#### T2.413 Mask and paste opening geometry from the rule resolver [S]
- Requirements: REQ_RUL_077, REQ_RUL_085
- Architecture: ARCH_RULE_002, ARCH_OUT_002
- Depends on: none
- Files: crates/ticad-rules/src/openings.rs (new), crates/ticad-rules/tests/openings.rs (new),
  crates/ticad-fab/src/lib.rs (call the new functions)
- Do: Add `mask_opening(snapshot, item, side)` and `paste_opening(snapshot, pad, side)`, returning
  the opening polygons after the resolved expansion: solder mask expansion per rule scope, pad or
  via, and paste expansion as an absolute margin plus a ratio per rule scope, footprint or pad, with
  the board-level values as defaults. The Gerber writer uses them now and the mask and paste checks
  will, so outputs and checks cannot disagree.
- Tests: req_rul_077_mask_expansion_per_scope_pad_and_via_applied_in_gerber (three overrides, three
  opening sizes in the mask file);
  req_rul_085_paste_margin_absolute_and_ratio_per_scope_footprint_and_pad_applied_in_gerber;
  corpus_gerber_output_unchanged.
- Review focus: precedence is the resolver's documented order; a negative margin that removes the
  opening gives an empty polygon, no panic.

#### T2.414 Output framework: generator interface, settings and sink [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_001
- Depends on: none
- Files: crates/ticad-fab/src/framework.rs (new), crates/ticad-fab/src/legacy.rs (new),
  crates/ticad-fab/src/lib.rs, crates/ticad-fab/tests/framework.rs (new)
- Do: Stage 1 made each file a task; the generators are still fixed functions. Add `trait Generator
  { fn id(); fn settings() -> Schema; fn generate(&Snapshot, &Settings, &mut OutputSink) -> Result
  }`, the `OutputSink` that collects named files, a registry of generators and output definitions
  read from `ticad.toml` (`[[output]]` with a generator ID and its settings). Wrap today's Gerber,
  Excellon, placement and BOM writers as generators without changing a byte; `fab.export` runs the
  defined outputs as a foreground job with progress.
- Tests: framework_output_bytes_equal_previous_fab_output (corpus boards);
  output_bytes_identical_at_1_and_8_threads;
  unknown_generator_or_setting_reported_with_file_and_line.
- Review focus: `generate` receives a snapshot and settings only, so it cannot read view or editor
  state; pick-and-place parity in CI stays byte-identical; existing `ticad.toml` files still load.

#### T2.415 Drill table with tolerances and finished sizes [S]
- Requirements: REQ_OUT_029, REQ_OUT_030
- Architecture: ARCH_OUT_003, ARCH_MODEL_003
- Depends on: none
- Files: crates/ticad-fab/src/drill/mod.rs (new), crates/ticad-fab/src/drill/table.rs (new),
  crates/ticad-fab/tests/drill_table.rs (new)
- Do: Compute a `DrillTable` once per snapshot from padstacks and via spans: one tool per (finished
  size, tolerance, plating, span, shape) with tool number, symbol, tool size, finished size,
  tolerance, quantity and, for back-drilled holes, depth or stop layer. The per-hole tolerance of
  the stage 1 model is read here and settable with `object.set`; tool size is derived from finished
  size by the plating allowance setting. Every drill output reads this table and nothing else.
- Tests: req_out_029_hole_tolerance_stored_reloaded_and_carried_into_table;
  req_out_030_finished_size_reported_separately_from_tool_size;
  drill_table_numbering_is_deterministic.
- Review focus: tool numbering is a stable sort, not hash order; no hole is counted twice (pad and
  via at one place are two holes and the hole-to-hole check's business).

#### T2.416 Violation fixture helpers for check tests [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_001
- Depends on: none
- Files: crates/ticad-testkit/src/drc.rs (new), crates/ticad-testkit/tests/drc.rs (new)
- Do: Add the helpers every check task uses: `expect_one(check_id, board)`, `expect_none(check_id,
  board)`, and `kicad_agrees(board, kind)`, which runs kicad-cli through `ticad-bridge` when it is
  installed and compares item-level results as `scripts/compare-drc.py` does. Each check task writes
  two boards with them: one violation of its kind, and the same board just legal.
- Tests: expect_helpers_fail_on_wrong_count; kicad_agrees_skips_cleanly_without_kicad.
- Review focus: boundary cases use `DRC_EPSILON`; no network and no dependence on the user's KiCad
  configuration.

### Wave 2

#### T2.417 Copper layer count and layer types [S]
- Requirements: REQ_BRD_029, REQ_BRD_030
- Architecture: ARCH_EDIT_001, ARCH_MODEL_002
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/stack.rs (new), crates/ticad-edit/src/commands/stack.rs
  (new), crates/ticad-engine/tests/stack_layers.rs (new)
- Do: Add `stack.set_copper_count N` (1 to 32) and `stack.set_layer_type LAYER
  signal|plane|mixed|jumper`. Raising the count inserts inner layers with dielectric between them;
  lowering it is refused while a removed layer holds items, saying how many, unless the caller names
  the layer to move them to.
- Tests: req_brd_029_copper_count_1_to_32_set_and_saved;
  req_brd_029_reduction_refused_while_layer_has_items; req_brd_030_each_layer_type_set_and_reloaded.
- Review focus: via spans and layer pairs stay valid after a count change; the error says what to do
  (UIG-114).

#### T2.418 Board thickness and target-thickness adjustment [S]
- Requirements: REQ_BRD_034, REQ_BRD_035
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/thickness.rs (new),
  crates/ticad-edit/src/commands/stack_thickness.rs (new),
  crates/ticad-engine/tests/stack_thickness.rs (new)
- Do: Add `stack.thickness`, which reports the total board thickness summed from every layer of the
  stack, and `stack.fit_thickness TARGET`, which scales the dielectric layers not marked fixed so
  that the total meets the target, in one commit.
- Tests: req_brd_034_thickness_is_sum_of_stack_layers (4 and 8 layer stacks, exact nanometres);
  req_brd_035_dielectrics_adjusted_to_target_with_fixed_layers_kept;
  req_brd_035_impossible_target_refused_with_reason.
- Review focus: rounding leaves the total exactly on target (the remainder goes to one named layer);
  copper thicknesses never change.

#### T2.419 Layer stack symmetry check and symmetric editing [S]
- Requirements: REQ_BRD_036, REQ_BRD_037
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/symmetry.rs (new),
  crates/ticad-edit/src/commands/stack_symmetry.rs (new),
  crates/ticad-engine/tests/stack_symmetry.rs (new)
- Do: Add `stack.check_symmetry`, which lists each layer whose type, material or thickness differs
  from its mirror about the stack centre, and the board setting `stack.symmetric`: while it is on,
  every stack edit applies the same edit to the mirror layer in the same commit.
- Tests: req_brd_036_asymmetric_stack_reported_per_layer_and_symmetric_stack_reports_nothing;
  req_brd_037_edit_mirrored_to_symmetric_layer_in_one_undo_step.
- Review focus: odd layer counts (a centre layer) handled; switching symmetric mode on for an
  asymmetric stack says so.

#### T2.420 Layer stack templates [S]
- Requirements: REQ_BRD_049
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/template.rs (new),
  crates/ticad-edit/src/commands/stack_template.rs (new),
  crates/ticad-engine/tests/stack_template.rs (new)
- Do: Add `stack.save_template FILE` and `stack.load_template FILE`: a TOML file holding the layers
  of the stack with type, material, thickness and dielectric constants, and the permitted via spans.
  Loading replaces the stack in one commit and is refused, with the reason, if it would remove a
  copper layer that holds items.
- Tests: req_brd_049_stack_saved_and_loaded_into_another_board_is_equal;
  template_file_is_deterministic; load_refused_when_layers_with_items_would_vanish.
- Review focus: the file has no vendor-specific fields and ticad ships no named manufacturer's
  stack.

#### T2.421 Move and swap layer content [S]
- Requirements: REQ_BRD_057, REQ_BRD_058
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/layer_content.rs (new),
  crates/ticad-edit/src/commands/layer_content.rs (new), crates/ticad-engine/tests/layer_content.rs
  (new)
- Do: Add `layer.move_content FROM TO` and `layer.swap_content A B`: every track, zone, graphic and
  text on the layer changes layer in one commit; vias and pads keep their spans. Zone fills on the
  layers involved become out of date.
- Tests: req_brd_057_all_content_moved_in_one_undo_step;
  req_brd_058_content_swapped_between_two_layers; swap_twice_restores_board_bytes.
- Review focus: locked items are left and reported; nothing is lost when the two layers differ in
  type.

#### T2.422 Predefined sizes and text, graphics and dimension defaults [S]
- Requirements: REQ_BRD_072, REQ_BRD_073, REQ_BRD_074
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/defaults.rs (new), crates/ticad-edit/src/commands/defaults.rs
  (new), crates/ticad-engine/tests/defaults.rs (new)
- Do: Add the board's lists of track widths, via sizes and differential-pair dimensions
  (`setup.sizes add|remove|list`), the per-layer-class defaults for line width, text size, text
  thickness, italic and keep-upright, and the default dimension style (units, precision, prefix,
  suffix, arrow size, text position, extension line offsets). New text, graphics and dimensions take
  these defaults.
- Tests: req_brd_072_size_lists_stored_and_read_by_route_settings;
  req_brd_073_new_text_and_graphics_take_defaults_of_their_layer_class;
  req_brd_074_new_dimension_takes_default_style.
- Review focus: lists are ordered and saved deterministically; a KiCad round trip keeps the fields
  KiCad has.

#### T2.423 Board-level mask, paste and via tenting settings [S]
- Requirements: REQ_BRD_075, REQ_BRD_076, REQ_BRD_077
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.413, T2.400
- Files: crates/ticad-engine/src/setup/mask.rs (new), crates/ticad-engine/tests/mask_settings.rs
  (new)
- Do: Make the board-level solder mask expansion, minimum mask web and mask-to-copper clearance, the
  paste clearance as an absolute and as a relative value, and via tenting for front and back
  separately, settable through `setup.set`, validated, and read as the defaults of
  `ticad-rules::openings`.
- Tests: req_brd_075_board_mask_expansion_web_and_clearance_set_and_used;
  req_brd_076_paste_absolute_and_relative_both_applied;
  req_brd_077_tenting_front_only_leaves_back_of_vias_open.
- Review focus: a per-pad or per-rule override still wins over the board value; these settings dirty
  no copper-derived data.

#### T2.424 Import set-up from another board [S]
- Requirements: REQ_BRD_081
- Architecture: ARCH_EDIT_001
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/import.rs (new),
  crates/ticad-edit/src/commands/setup_import.rs (new), crates/ticad-engine/tests/settings_import.rs
  (new)
- Do: Add `setup.import FILE CATEGORIES` with the categories layers, stack, rules, netclasses and
  defaults: read the other board and copy only the chosen categories into this one as a single
  commit. Without categories it lists what the other board holds in each.
- Tests: req_brd_081_only_selected_categories_imported (net classes imported, stack untouched);
  import_is_one_undo_step; import_from_a_corpus_kicad_board.
- Review focus: the source file is opened read-only; a category that cannot be applied is refused
  whole, not half applied.

#### T2.425 Graphic primitives on any layer [S]
- Requirements: REQ_BRD_001
- Architecture: ARCH_EDIT_002
- Depends on: T2.404, T2.400
- Files: crates/ticad-engine/src/graphics.rs (new), crates/ticad-edit/src/commands/draw.rs (new),
  crates/ticad-engine/tests/graphics.rs (new)
- Do: Add `draw.line`, `draw.arc`, `draw.circle`, `draw.rect`, `draw.polygon` and `draw.bezier` with
  a layer, coordinates and width; on the board outline layer they define the outline. The existing
  outline command stays and is expressed with these.
- Tests: req_brd_001_outline_drawn_from_each_of_six_primitive_kinds (each board has a closed outline
  accepted by `contour::chain`); existing_outline_command_output_unchanged.
- Review focus: arcs are stored as true arcs; default widths come from the layer-class defaults.

#### T2.426 Outline from selection, validation and several outlines [S]
- Requirements: REQ_BRD_003
- Architecture: ARCH_EDIT_002, ARCH_MODEL_001
- Depends on: T2.404, T2.400
- Files: crates/ticad-engine/src/outline.rs (new), crates/ticad-edit/src/commands/outline.rs (new),
  crates/ticad-engine/tests/outline_cmds.rs (new)
- Do: Add `outline.from_selection` (selected graphics that form a closed contour are moved or copied
  to the outline layer; otherwise refused with the defect position) and `outline.validate` (the
  defect list of `contour::chain`). Add `bodies(snapshot)`: each disjoint outline is a separate
  board body; make zone fill, the route session's edge and the fabrication outline iterate over
  bodies. Groundwork for REQ_BRD_017 (stage 4), whose acceptance test is written there.
- Tests: req_brd_003_closed_selection_becomes_outline_and_open_selection_refused_with_position;
  two_outlines_are_two_bodies_in_drc_and_gerber (edge clearance against each, both in
  the outline file, a zone spanning both is clipped to both).
- Review focus: nothing assumes exactly one body any more (search drc, zone, fab and route for
  first-outline assumptions); the 3D view of stage 4 will read the same `bodies`.

#### T2.427 Internal cut-outs and routed slots [S]
- Requirements: REQ_BRD_006, REQ_BRD_007
- Architecture: ARCH_EDIT_002
- Depends on: T2.404, T2.400
- Files: crates/ticad-engine/src/cutout.rs (new), crates/ticad-edit/src/commands/cutout.rs (new),
  crates/ticad-engine/tests/cutout.rs (new)
- Do: Add `outline.cutout` (a closed shape of any form inside a body is a hole in it) and
  `outline.slot START END WIDTH plated|unplated` (a routed slot with a plating attribute and, if
  plated, its copper ring). Zone fill, edge clearance and outputs see both through `bodies()`.
- Tests: req_brd_006_arbitrary_cutout_is_hole_in_body (zone fill avoids it at edge clearance);
  req_brd_007_plated_and_unplated_slot_created_and_reloaded; cutout_outside_every_body_reported.
- Review focus: a slot appears once in fabrication data; the plating attribute survives the KiCad
  round trip in the form KiCad can hold.

#### T2.428 Outline fillets, chamfers and dog-bones [S]
- Requirements: REQ_BRD_008, REQ_BRD_009, REQ_BRD_010
- Architecture: ARCH_EDIT_002
- Depends on: T2.400
- Files: crates/ticad-geom/src/corner.rs (new), crates/ticad-edit/src/commands/corner.rs (new),
  crates/ticad-engine/tests/corner.rs (new)
- Do: Add `outline.fillet RADIUS`, `outline.chamfer DISTANCE` and `outline.dogbone TOOL_DIAMETER` on
  selected outline corners (or all corners of the selected shapes): the two edges are trimmed and a
  tangent arc, a line or a dog-bone relief arc is inserted. Dog-bones apply to internal corners of
  slots and cut-outs. A corner too short for the value is skipped and reported.
- Tests: req_brd_008_fillet_inserts_tangent_arc_of_radius;
  req_brd_009_chamfer_cuts_both_edges_by_distance;
  req_brd_010_dogbone_added_to_internal_slot_corners_only; contour_stays_closed_after_each.
- Review focus: tangency exact to 1 nm; undo restores the original segments, not approximations.

#### T2.429 Boolean operations on closed shapes [S]
- Requirements: REQ_BRD_011
- Architecture: ARCH_EDIT_002, ARCH_GEOM_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/shape_boolean.rs (new), crates/ticad-edit/src/commands/shape.rs
  (new), crates/ticad-engine/tests/shape_boolean.rs (new)
- Do: Add `shape.merge`, `shape.subtract` and `shape.intersect` on selected closed graphics, using
  `ticad-geom::poly`: the result replaces the inputs on the layer of the first selected shape in one
  commit. On the outline layer this builds outlines and cut-outs.
- Tests: req_brd_011_merge_subtract_and_intersect_give_expected_areas;
  req_brd_011_subtract_inside_outline_makes_cutout.
- Review focus: selection order defines the minuend and is the same in GUI, tl and MCP; arcs are
  kept as arcs where an edge is unchanged.

#### T2.430 Vertex and edge editing for outlines and zones [S]
- Requirements: REQ_BRD_004, REQ_RTE_126
- Architecture: ARCH_EDIT_002, ARCH_ZONE_002
- Depends on: T2.400
- Files: crates/ticad-engine/src/vertex.rs (new), crates/ticad-edit/src/commands/vertex.rs (new),
  crates/ticad-engine/tests/vertex.rs (new)
- Do: Add the operations that every polygon-like object shares (outline shapes, zone outlines, rule
  areas, graphic polygons): `vertex.move ITEM INDEX X,Y`, `vertex.add ITEM EDGE X,Y`, `vertex.delete
  ITEM INDEX`, `edge.move ITEM EDGE DX,DY` and `edge.to_arc ITEM EDGE HEIGHT`. A zone edited this
  way becomes out of date.
- Tests: req_brd_004_outline_vertex_moved_added_deleted_edge_moved_and_segment_made_an_arc;
  req_rte_126_zone_outline_edited_vertex_by_vertex; delete_refused_below_three_vertices.
- Review focus: vertex order is documented and stable; a self-intersecting result is allowed and
  reported by validation, never silently repaired.

#### T2.431 Conversion between graphics, zones and rule areas [S]
- Requirements: REQ_BRD_152, REQ_BRD_153, REQ_BRD_154, REQ_RTE_129
- Architecture: ARCH_EDIT_002, ARCH_ZONE_002
- Depends on: T2.404, T2.400
- Files: crates/ticad-engine/src/convert.rs (new), crates/ticad-edit/src/commands/convert.rs (new),
  crates/ticad-engine/tests/convert.rs (new)
- Do: Add `convert.to_zone NET LAYERS`, `convert.to_rule_area LAYERS FLAGS` and `convert.to_graphics
  LAYER` on selected closed graphics, zones or rule areas, with an option to keep or delete the
  source.
- Tests: req_brd_152_closed_graphics_become_rule_areas; req_brd_153_closed_graphics_become_zones;
  req_rte_129_zone_created_from_selected_shapes_and_filled;
  req_brd_154_zone_and_rule_area_back_to_graphics_with_same_outline.
- Review focus: open shapes are refused with the defect position; arcs are approximated only where
  the target cannot hold an arc, with the tolerance stated.

#### T2.432 Property edit across a selection with expressions and patterns [S]
- Requirements: REQ_UI_157, REQ_UI_158
- Architecture: ARCH_EDIT_004, ARCH_UNIT_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/bulk_edit.rs (new), crates/ticad-edit/src/commands/bulk_edit.rs
  (new), crates/ticad-engine/tests/bulk_edit.rs (new)
- Do: Add `edit.set NAME VALUE` on a selection, over the stage 1 reflection: the value may be a
  literal, a relative expression evaluated per item with the current value bound (`+0.1mm`, `*2`,
  `value + 0.1 mm`), or for text properties a find-and-replace pattern (`s/old/new/` with wildcards
  and capture groups). Items without the property are skipped and counted in the reply. One commit.
- Tests: req_ui_157_relative_expression_applied_per_item (three different widths each grow by 0.1
  mm); req_ui_158_pattern_replaces_text_property_across_selection (C1..C9 to CX1..CX9);
  skipped_items_reported; one_undo_step.
- Review focus: expressions use the stage 1 evaluator, no second parser; an expression that fails on
  one item changes nothing at all.

#### T2.433 Global edit of tracks, vias, text and graphics by scope [S]
- Requirements: REQ_UI_159, REQ_UI_160, REQ_RTE_088
- Architecture: ARCH_EDIT_004
- Depends on: T2.400
- Files: crates/ticad-engine/src/global_edit.rs (new), crates/ticad-edit/src/commands/global_edit.rs
  (new), crates/ticad-engine/tests/global_edit.rs (new)
- Do: Add `edit.global KIND SCOPE NAME VALUE`: kind is tracks, vias, text or graphics; the scope
  filters by net, net class, layer or the selection, combined with and. It resolves the scope to
  items and sets the property, with the special value `rule` meaning the net class or rule value
  (width, via size), and layer as a settable property of tracks.
- Tests: req_ui_159_tracks_and_vias_edited_by_net_netclass_layer_and_selection;
  req_ui_160_text_and_graphics_edited_by_layer_and_selection;
  req_rte_088_bulk_width_via_size_layer_and_netclass_values.
- Review focus: the reply states how many items matched and changed; it is undoable, so no
  confirmation dialog (UIG-004); locked items are skipped and counted.

#### T2.434 Text find and replace [S]
- Requirements: REQ_UI_164, REQ_UI_165
- Architecture: ARCH_EDIT_004
- Depends on: T2.002, T2.400
- Files: crates/ticad-engine/src/find_text.rs (new), crates/ticad-edit/src/commands/find_text.rs
  (new), crates/ticad-engine/tests/find_text.rs (new)
- Do: Add `find.text PATTERN [in refs|values|fields|text]`, returning the ordered list of matches
  (item, property, position); `find.next` and `find.previous`, which move a match cursor held in
  editor state and report the match for the view to centre on; and `find.replace TEXT` and
  `find.replace_all TEXT`. A replacement that would duplicate a reference designator is refused.
- Tests: req_ui_164_find_covers_references_values_fields_and_free_text_and_steps_through_matches;
  req_ui_165_replace_current_match_and_all_matches; replace_all_is_one_undo_step.
- Review focus: match order is deterministic (position, then UUID); the cursor is editor state and
  makes no commit.

#### T2.435 Paste, paste special and paste between boards [S]
- Requirements: REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113
- Architecture: ARCH_EDIT_004
- Depends on: T2.402, T2.400
- Files: crates/ticad-engine/src/clipboard_paste.rs (new), crates/ticad-edit/src/commands/paste.rs
  (new), crates/ticad-engine/tests/paste.rs (new)
- Do: Add `edit.paste TEXT [at X,Y] [refs keep|reset] [nets keep|reset] [original_location]`: items
  get new UUIDs; references are kept or renumbered to the next free number; nets are kept by name
  (created if missing) or cleared; the position is the given point or the original coordinates. The
  text may come from another board or another ticad process.
- Tests: req_ui_166_copy_from_one_board_pastes_into_another;
  req_ui_167_paste_keeps_or_resets_references_and_nets (four combinations);
  req_brd_112_paste_keeping_net_names; req_brd_113_paste_at_original_location.
- Review focus: malformed or hostile clipboard text is rejected whole with a message and cannot
  panic; pasted items never share a UUID with existing ones.

#### T2.436 Duplicate with designator increment [S]
- Requirements: REQ_BRD_111
- Architecture: ARCH_EDIT_004
- Depends on: T2.402, T2.400
- Files: crates/ticad-engine/src/duplicate.rs (new), crates/ticad-edit/src/commands/duplicate.rs
  (new), crates/ticad-engine/tests/duplicate.rs (new)
- Do: Add `edit.duplicate [DX,DY]`: copy the selection in place or at an offset; each copied
  footprint takes the next free reference with the same prefix; copied tracks and vias keep their
  nets, copied footprint pads have none.
- Tests: req_brd_111_duplicate_increments_reference_designators (R1 and R2 give R3 and R4, skipping
  numbers that are taken); duplicate_is_one_undo_step.
- Review focus: numbering is deterministic for a given selection; no duplicate reference can result.

#### T2.437 Explode a component and add primitives to a component [S]
- Requirements: REQ_BRD_121, REQ_BRD_122
- Architecture: ARCH_EDIT_004
- Depends on: T2.400
- Files: crates/ticad-engine/src/explode.rs (new), crates/ticad-edit/src/commands/component.rs
  (new), crates/ticad-engine/tests/explode.rs (new)
- Do: Add `component.explode` (the selected footprint is replaced by free pads, graphics and text at
  the same board positions, keeping nets) and `component.absorb REF` (selected free primitives
  become part of the named footprint, stored in its local coordinates).
- Tests: req_brd_121_exploded_component_leaves_identical_copper_and_graphics (rendered layers equal
  before and after); req_brd_122_added_primitives_move_with_the_component.
- Review focus: rotated and flipped footprints handled exactly (no drift after absorb then explode).

#### T2.438 Numeric move and rotate [S]
- Requirements: REQ_BRD_089, REQ_BRD_091, REQ_BRD_092
- Architecture: ARCH_PLACE_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/transform.rs (new), crates/ticad-edit/src/commands/transform.rs
  (new), crates/ticad-engine/tests/transform.rs (new)
- Do: Exists for one footprint (`place.move`). Add `edit.move` for any selection with an absolute
  position or a relative offset, Cartesian (`+DX,+DY`) or polar (`+R<ANGLE`); `edit.rotate cw|ccw`
  by the configured rotation increment; and `edit.rotate_by ANGLE about origin|centre`, rotating
  each component about its own origin or the selection about its centre.
- Tests: req_brd_089_move_absolute_relative_cartesian_and_polar;
  req_brd_091_rotate_by_configured_increment_in_one_command;
  req_brd_092_rotate_by_entered_angle_about_origin_and_about_selection_centre;
  four_quarter_turns_restore_bytes.
- Review focus: angles stored exactly with no accumulated error; locked items reported; `place.move`
  unchanged.

#### T2.439 Flip to the other side and swap components [S]
- Requirements: REQ_BRD_093, REQ_BRD_094
- Architecture: ARCH_PLACE_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/flip.rs (new), crates/ticad-edit/src/commands/flip.rs (new),
  crates/ticad-engine/tests/flip.rs (new)
- Do: Add `edit.flip [axis x|y]`: the component moves to the opposite side, its geometry mirrored
  about the chosen axis and each item moved to its paired layer by the stage 1 layer pairing; free
  items flip the same way. Add `component.swap` for exactly two selected components: positions,
  orientations and sides are exchanged.
- Tests: req_brd_093_flip_mirrors_geometry_and_swaps_paired_layers_about_each_axis;
  flip_twice_restores_bytes; req_brd_094_swap_exchanges_position_orientation_and_side.
- Review focus: result equals KiCad's flip for a corpus footprint (pad positions compared through
  kicad-cli where available).

#### T2.440 Align, distribute and move to grid [S]
- Requirements: REQ_BRD_095, REQ_BRD_096, REQ_BRD_097, REQ_BRD_101
- Architecture: ARCH_PLACE_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/align.rs (new), crates/ticad-edit/src/commands/align.rs (new),
  crates/ticad-engine/tests/align.rs (new)
- Do: Add `align.left`, `right`, `top`, `bottom`, `centre_x` and `centre_y` with an optional anchor
  item (without it, the selection extreme); `distribute.horizontal` and `distribute.vertical` with
  mode centres or gaps for three or more items; and `align.to_grid`, which moves each selected
  component's origin to the nearest point of the placement grid.
- Tests: req_brd_095_align_on_left_right_top_bottom_and_centre_lines;
  req_brd_096_distribute_with_equal_centres_and_equal_gaps;
  req_brd_097_align_to_anchor_item_leaves_anchor_unmoved;
  req_brd_101_origins_snapped_to_placement_grid_in_one_command.
- Review focus: extents are the courtyard where one exists, and the reply says which was used;
  distribution leaves the two end items unmoved.

#### T2.441 Rectangular arrays with renumbering [S]
- Requirements: REQ_BRD_162, REQ_BRD_163, REQ_BRD_164
- Architecture: ARCH_PLACE_001
- Depends on: T2.402, T2.400
- Files: crates/ticad-engine/src/array.rs (new), crates/ticad-edit/src/commands/array.rs (new),
  crates/ticad-engine/tests/array.rs (new)
- Do: Add `array.rect ROWS COLS DX DY [stagger N] [offset X,Y] [duplicate|arrange] [numbering
  SCHEME]`: duplicate the selection into a grid, or arrange the selected items into one. Numbering
  schemes for references and pad numbers: continue, by row, by column, alphanumeric (A1, A2, B1),
  with start and step.
- Tests: req_brd_162_rectangular_array_duplicated_with_counts_spacing_stagger_and_offsets;
  req_brd_163_selection_arranged_into_rectangular_array;
  req_brd_164_copies_renumbered_by_each_scheme.
- Review focus: one commit however large the array; letters skipped in the alphanumeric scheme are a
  parameter, not hard-coded.

#### T2.442 Circular arrays [S]
- Requirements: REQ_BRD_165, REQ_BRD_166
- Architecture: ARCH_PLACE_001
- Depends on: T2.402, T2.400
- Files: crates/ticad-engine/src/array_polar.rs (new), crates/ticad-edit/src/commands/array_polar.rs
  (new), crates/ticad-engine/tests/array_polar.rs (new)
- Do: Add `array.polar CENTRE STEP COUNT [start ANGLE] [duplicate|arrange] [rotate_items yes|no]`: duplicate the selection around a centre, or arrange the selected items around it, each item either
  rotated with its position or kept at its orientation.
- Tests: req_brd_165_circular_array_duplicated_with_angle_step_count_and_start;
  req_brd_166_selection_arranged_on_circle_with_and_without_item_rotation.
- Review focus: each position is computed from the exact angle of its index; a full circle closes
  exactly.

#### T2.443 Component text position, visibility, reset and assembly designators [S]
- Requirements: REQ_BRD_114, REQ_BRD_115, REQ_BRD_116, REQ_BRD_117
- Architecture: ARCH_PLACE_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/component_text.rs (new), crates/ticad-engine/src/silk.rs,
  crates/ticad-edit/src/commands/component_text.rs (new),
  crates/ticad-engine/tests/component_text.rs (new)
- Do: Exists in part (`ref`, `refs`: move, hide and automatic placement of reference text). Add
  `text.move`, `text.rotate`, `text.resize`, `text.show` and `text.hide` for a component's reference
  and value independently of the component, `text.reset` to the library position, and the assembly
  designator: a separate reference text on the fabrication layer kept at the component centre and
  sized to fit, which follows the component and not the silkscreen text.
- Tests: req_brd_114_reference_and_value_moved_rotated_and_resized_independently;
  req_brd_115_reference_and_value_hidden_and_shown; req_brd_116_texts_reset_to_library_positions;
  req_brd_117_assembly_designator_stays_at_centre_when_silk_text_moves.
- Review focus: `ref` and `refs` keep working; reset uses the library position stored with the
  footprint and needs no library file.

#### T2.444 Room moves its contents [S]
- Requirements: REQ_BRD_141
- Architecture: ARCH_PLACE_001, ARCH_MODEL_004
- Depends on: T2.400
- Files: crates/ticad-engine/src/room_move.rs (new), crates/ticad-edit/src/commands/room.rs (new),
  crates/ticad-engine/tests/room_move.rs (new)
- Do: Add `room.move ROOM DX,DY`, and make `edit.move` of a room do the same: the components bound
  to the room, and the tracks and vias wholly inside it, move with it in one commit.
- Tests: req_brd_141_room_move_takes_its_components_with_it;
  items_partly_outside_stay_and_are_reported; undo_restores_all.
- Review focus: membership is the room's binding from the stage 1 model, not a geometric guess.

#### T2.445 Placement across rigid and flex regions and into cavities [S]
- Requirements: REQ_BRD_028, REQ_BRD_046
- Architecture: ARCH_PLACE_001, ARCH_MODEL_002
- Depends on: T2.400
- Files: crates/ticad-engine/src/place_region.rs (new),
  crates/ticad-edit/src/commands/place_region.rs (new), crates/ticad-engine/tests/place_region.rs
  (new)
- Do: Make the placement operation region-aware: a component moved into a region with a different
  stack (rigid to flex) is mapped to the outer copper layer of the destination region on its side,
  with its paired layers. Add `component.embed LAYER up|down`: place a component on an internal
  layer inside a cavity of the height defined for that layer; refused where no cavity of sufficient
  height exists.
- Tests: req_brd_028_component_moved_to_flex_region_lands_on_that_regions_outer_layer;
  req_brd_046_component_embedded_on_inner_layer_in_cavity_with_orientation;
  embed_refused_without_cavity.
- Review focus: pad layer sets stay consistent with the region stack; moving back restores the
  original layers.

#### T2.446 Push and avoid placement resolver [S]
- Requirements: REQ_BRD_102, REQ_BRD_103
- Architecture: ARCH_PLACE_001
- Depends on: T2.400
- Files: crates/ticad-engine/src/place_modes.rs (new), crates/ticad-engine/tests/place_modes.rs
  (new)
- Do: Add `resolve_move(snapshot, component, target, mode) -> Vec<Op>` on a bounded
  courtyard-overlap query over the item index: in *push* mode unlocked neighbours are moved the
  least distance that restores component clearance, in turn; in *avoid* mode the moved component
  stops at the nearest position to the target that meets clearance. `edit.move` takes `mode
  free|push|avoid`. Stage 3's courtyard checks reuse this query.
- Tests: req_brd_102_push_moves_unlocked_neighbours_aside_and_leaves_locked_ones;
  req_brd_103_avoid_stops_at_nearest_position_meeting_clearance;
  both_modes_end_with_0_courtyard_overlaps; resolver_bounded_on_reference_scale_board.
- Review focus: terminates (push chains are bounded, then falls back to avoid); deterministic; cheap
  enough to run per cursor position as an interactive job.

#### T2.447 Netlist update options, exclusions and board-only components [S]
- Requirements: REQ_LIB_155, REQ_LIB_156, REQ_BRD_201
- Architecture: ARCH_IO_005
- Depends on: T2.405, T2.401
- Files: crates/ticad-engine/src/eco/options.rs (new), crates/ticad-engine/tests/eco_options.rs
  (new)
- Do: Add the options of `plan_update` that the requirement lists (match by reference or by
  persistent ID, update or keep footprints, delete or keep extra footprints, override locks, update
  or remove fields, and the rest) and `Eco::exclude(change_ids)`, so that `netlist.apply except IDS`
  leaves individual changes out. Components marked board-only (mechanical parts, fiducials, logos)
  are never proposed for removal.
- Tests: req_lib_155_each_update_option_changes_the_plan_as_documented (one case per option);
  req_lib_156_excluded_change_is_not_applied;
  req_brd_201_board_only_components_survive_update_with_delete_extra.
- Review focus: change IDs are the same in plan and apply; excluding a change that others depend on
  excludes or flags the dependants.

#### T2.448 Third-party netlist readers [S]
- Requirements: REQ_LIB_158
- Architecture: ARCH_IO_005
- Depends on: T2.405
- Files: crates/ticad-engine/src/eco/read_ascii.rs (new),
  crates/ticad-engine/src/eco/read_telesis.rs (new), crates/ticad-engine/tests/netlist_formats.rs
  (new)
- Do: Add readers for a generic keyword ASCII netlist (a parts section and a nets section) and for
  the Telesis format, each giving the same `Netlist` structure as the native reader; `netlist.plan`
  chooses the reader from the content. Stage 4 moves them unchanged into `ticad-interop` (created in
  stage 3) beside the board importers (T4.016); nothing else re-plans them. Test files are written
  by hand.
- Tests: req_lib_158_generic_keyword_ascii_netlist_imported; req_lib_158_telesis_netlist_imported;
  malformed_file_gives_line_numbered_error.
- Review focus: no behaviour beyond the documented formats; truncated input never panics (test with
  files cut at every line).

#### T2.449 Record of applied netlist changes [S]
- Requirements: REQ_RUL_206
- Architecture: ARCH_IO_005
- Depends on: T2.405
- Files: crates/ticad-engine/src/eco/record.rs (new), crates/ticad-engine/tests/eco_record.rs (new)
- Do: When an `Eco` is applied, append a record to the project's ECO log (a text file beside the
  board): time, netlist file and hash, and every change applied or excluded. `netlist.log` prints
  it.
- Tests: req_rul_206_each_applied_change_recorded_with_time_and_source;
  excluded_changes_recorded_as_excluded; undo_of_apply_adds_reversal_entry.
- Review focus: append-only and deterministic apart from the injected timestamp; no user name and no
  path outside the project.

#### T2.450 Rules carried in the netlist and their difference report [S]
- Requirements: REQ_RUL_025, REQ_RUL_026
- Architecture: ARCH_IO_005, ARCH_RULE_003
- Depends on: T2.405
- Files: crates/ticad-engine/src/eco/rules.rs (new), crates/ticad-engine/tests/eco_rules.rs (new)
- Do: Read net classes, differential pairs, rule directives and length groups from the netlist into
  rule changes of the `Eco`, applied to the rule model as schematic-originated rules. Add
  `netlist.rule_diff`: every difference between the rules in the netlist and those on the board
  (only in netlist, only on board, different value).
- Tests: req_rul_025_netclasses_differential_pairs_directives_and_length_groups_imported;
  req_rul_026_rule_differences_reported_in_three_categories; board_originated_rules_not_overwritten.
- Review focus: imported rules carry their origin, so a later update replaces them and nothing else.

#### T2.451 Back-annotation change list [S]
- Requirements: REQ_LIB_160, REQ_BRD_136, REQ_BRD_182
- Architecture: ARCH_IO_005
- Depends on: T2.405
- Files: crates/ticad-engine/src/eco/back_annotation.rs (new),
  crates/ticad-engine/tests/back_annotation.rs (new)
- Do: Add `back_annotation(snapshot) -> ChangeList`: compare the board with the last imported
  netlist and list board-side changes to reference, footprint assignment, value, fields and nets,
  plus logged pin and gate swaps, keyed by symbol path. `netlist.back_annotate` shows the list for
  review; with a file name it writes the documented text form a schematic tool or a person applies.
- Tests: req_lib_160_change_list_covers_reference_footprint_value_fields_nets_and_swaps_and_is_reviewable;
  req_brd_136_reannotated_references_back_annotated; req_brd_182_footprint_change_back_annotated;
  unchanged_board_gives_empty_list.
- Review focus: the swap log interface is defined here for the swap task to write to; the file
  format is added to docs/reference/netlist.md.

#### T2.452 Netlist export from the board [S]
- Requirements: REQ_LIB_168
- Architecture: ARCH_IO_005
- Depends on: T2.405
- Files: crates/ticad-engine/src/eco/export.rs (new), crates/ticad-engine/tests/netlist_export.rs
  (new)
- Do: Add `netlist.export FILE`: write the board's current connectivity (components with footprint,
  value and path; nets with their pads) in the native netlist format, sorted naturally.
- Tests: req_lib_168_exported_netlist_reimports_with_empty_plan; export_is_byte_deterministic.
- Review focus: unconnected pads and single-pad nets are written as the native format documents.

#### T2.454 Recovery journal of commits [M]
- Requirements: REQ_UI_180, REQ_UI_183
- Architecture: ARCH_IO_006
- Depends on: T2.406
- Files: crates/ticad-project/src/journal.rs (new), crates/ticad-core/src/ops_codec.rs (new),
  crates/ticad-engine/src/journal_writer.rs (new), crates/ticad-project/tests/journal.rs (new)
- Do: Replace interval autosave by a commit journal. `Journal` is an append-only file beside the
  board (never the board file): a header naming the board file's content hash and revision it starts
  from, then one checksummed, length-prefixed record per commit holding its title, author and
  operations in a canonical codec of the stage 1 invertible operations (`ops_codec`, also covering
  undo, redo and history jumps, which are commits). A journal writer on its own service thread
  receives every change set from the commit thread over a channel, appends and calls fsync, so that
  each change is durable on disk within 1 second of the commit (target 250 ms, group commit when
  edits come faster); the UI thread and the commit thread never write or wait for the disk.
  `Journal::replay(saved_board) -> Board` applies the records in order and stops cleanly at a torn
  or corrupt last record. A successful save writes the board atomically and then compacts the
  journal (a new journal starting from the saved hash, swapped in by rename); a clean close with
  nothing unsaved removes it. A journal whose header does not match the board file is kept and
  reported, never applied. A preference decides whether a version is added to the local history at
  an interval while there are unsaved changes (the autosaved versions of REQ_UI_183); the journal
  itself has no off switch. The journal also accepts the tool-state records of T2.581.
- Tests: req_ui_180_every_commit_in_journal_on_disk_within_1_second_and_board_file_untouched (a
  commit stream at several rates with an injected clock and a fsync-recording file layer: every
  record is synced within 1 s of its commit; the board file's bytes and modification time do not
  change); journal_replay_equals_live_board (random edit sequences including undo and redo: replay
  on the saved board is byte-identical to the live board when saved);
  journal_torn_last_record_is_dropped_and_the_rest_replayed (the file cut at every byte of the last
  record); journal_compacted_on_save_and_removed_on_clean_close;
  journal_of_other_board_version_is_refused_and_kept;
  req_ui_183_autosaved_versions_added_to_history_only_when_enabled;
  journal_never_written_on_ui_or_commit_thread (thread assertion in the file layer).
- Review focus: fsync is real (file and, on creation and rename, the directory) and goes through the
  platform layer; the codec is canonical and versioned, and is the one stage 4's co-editing messages
  reuse; journal size is bounded by compaction on save and reported in the status bar's details;
  tests do not sleep; nothing here touches the board file.

#### T2.455 Revert to saved and restore from history [S]
- Requirements: REQ_UI_185, REQ_UI_186
- Architecture: ARCH_IO_006
- Depends on: T2.406
- Files: crates/ticad-edit/src/commands/file_history.rs (new),
  crates/ticad-engine/tests/file_history.rs (new)
- Do: Add `file.revert` (discard unsaved changes and reload the last saved file) and
  `file.history_list` and `file.history_restore ID` (replace the board with the chosen version).
  Both replace the board through the session as one step that undo can take back.
- Tests: req_ui_186_revert_reloads_last_saved_file_and_drops_unsaved_changes;
  req_ui_185_board_restored_to_picked_history_version; restore_can_be_undone.
- Review focus: UIG-004 (undoable, so no confirmation dialog); selection and view survive where the
  objects still exist.

#### T2.456 Zone creation, priority and fill over same-net tracks [S]
- Requirements: REQ_RTE_122, REQ_RTE_123, REQ_RTE_136
- Architecture: ARCH_ZONE_001, ARCH_ZONE_002
- Depends on: T2.407, T2.400
- Files: crates/ticad-edit/src/commands/zone_order.rs (new),
  crates/ticad-engine/tests/zone_basics.rs (new)
- Do: Exists: `zone.add` (polygon outline, one or more layers, a net), `zone.set`, `zone.list`, and
  a fill that honours priority and rule clearance. Add `zone.set_priority ZONE N` and `zone.reorder
  ZONE up|down|top|bottom`, make `zone.list` show zones in priority order, and write the acceptance
  tests.
- Tests: req_rte_122_zone_on_two_layers_fills_around_other_net_copper_at_rule_clearance (0 clearance
  violations after fill);
  req_rte_123_higher_priority_zone_wins_overlap_and_reorder_from_list_changes_result;
  req_rte_136_fill_covers_same_net_tracks.
- Review focus: no change to fill geometry; priority ties are broken by a stable key so fills are
  deterministic.

#### T2.457 Pad connection styles, spoke geometry and overrides [M]
- Requirements: REQ_RTE_137, REQ_RTE_138, REQ_RTE_139, REQ_RUL_097
- Architecture: ARCH_ZONE_001, ARCH_RULE_002
- Depends on: T2.407
- Files: crates/ticad-zone/src/thermal.rs (new, from lib.rs), crates/ticad-zone/tests/thermal.rs
  (new)
- Do: Thermal reliefs exist with zone-wide settings. Take the connection for each pad from the
  resolver: style solid, thermal relief, none, or thermal relief for through-hole pads only; spoke
  width, spoke count, spoke angle and gap; with overrides per design rule, pad, footprint and zone
  in the rule model's precedence order.
- Tests: req_rte_137_each_of_four_connection_styles_gives_expected_copper;
  req_rte_138_spoke_width_count_angle_and_gap_honoured (measured on the fill);
  req_rte_139_style_overridden_per_pad_footprint_zone_and_rule;
  req_rul_097_rule_sets_style_spoke_width_gap_and_count_for_matching_pads.
- Review focus: corpus fills do not change (same defaults); spokes that would end in clearance are
  dropped and the remaining count is recorded for the starved thermal check.

#### T2.458 Island removal and minimum width in fills [S]
- Requirements: REQ_RTE_140, REQ_RTE_141
- Architecture: ARCH_ZONE_001
- Depends on: T2.407
- Files: crates/ticad-zone/src/cleanup.rs (new, from lib.rs), crates/ticad-zone/tests/cleanup.rs
  (new)
- Do: Exists in part. Make island removal a per-zone mode: always, never, or below an area
  threshold, an island being a fill region with no connection to the zone's net; and remove fill
  regions narrower than the zone's minimum width by deflating and inflating.
- Tests: req_rte_140_islands_removed_always_never_and_below_area_threshold;
  req_rte_141_no_fill_narrower_than_minimum_width_remains (measured); corpus_fills_unchanged.
- Review focus: `is_island(region)` is exported, so the isolated-island check uses the same test.

#### T2.459 Hatched zone fill [S]
- Requirements: REQ_RTE_142
- Architecture: ARCH_ZONE_001
- Depends on: T2.407
- Files: crates/ticad-zone/src/hatch.rs (new), crates/ticad-zone/tests/hatch.rs (new)
- Do: Add the hatched fill mode: the solid fill intersected with a grid of lines of the set width,
  gap, orientation and offset, with a solid border and solid copper round pad connections.
- Tests: req_rte_142_hatch_has_set_line_width_gap_orientation_and_offset (measured);
  hatched_zone_still_connects_its_pads; hatch_identical_at_1_and_8_threads.
- Review focus: one case compared with KiCad's hatched fill by rasterising both (area difference
  within tolerance).

#### T2.460 Fill and unfill commands [S]
- Requirements: REQ_RTE_144, REQ_RTE_145
- Architecture: ARCH_ZONE_001
- Depends on: T2.407, T2.400
- Files: crates/ticad-edit/src/commands/zone_fill.rs (new),
  crates/ticad-engine/tests/zone_fill_cmds.rs (new)
- Do: `zone.fill_all` exists. Run it as a foreground job with progress and cancellation, and add
  `zone.fill` (the selected zones only), `zone.unfill_all` and `zone.unfill` (remove fills, keep
  outlines, and mark the zones unfilled so that automatic refill leaves them alone until they are
  filled again). Each lands as one commit.
- Tests: req_rte_144_fill_all_and_fill_selected_zones_only;
  req_rte_145_unfill_removes_copper_and_keeps_outlines; unfilled_zone_not_refilled_automatically;
  cancelled_fill_leaves_board_unchanged.
- Review focus: UIG-110 (progress and cancel through the job API); the result is applied for the
  revision the job read, or rebased, never half applied.

#### T2.461 Automatic refill of affected zones [S]
- Requirements: REQ_RTE_143
- Architecture: ARCH_ZONE_001, ARCH_CORE_003
- Depends on: T2.407
- Files: crates/ticad-engine/src/pipeline/zones.rs (exists from stage 1: extend),
  crates/ticad-engine/tests/auto_refill.rs (new)
- Do: Extend the stage 1 zone staleness stage (T1.136), which marks the zones a commit's dirty
  rectangles meet: when the board setting for automatic refill is on (stage 1 left it off), the
  stage refills the marked zones, and lower-priority zones that depended on them, as a
  pipeline-class job that newer commits supersede. The refill is derived data published into the
  snapshot, not a separate undo step.
- Tests: req_rte_143_only_zones_affected_by_edit_are_refilled (count of zones filled);
  auto_refill_equals_full_refill; superseded_refill_keeps_finished_zones.
- Review focus: undoing the edit restores the earlier fill with one undo; no fill work on the UI or
  commit thread.

#### T2.462 Zone cut-outs and copper-excluding rule areas [S]
- Requirements: REQ_RTE_124, REQ_RTE_125
- Architecture: ARCH_ZONE_002, ARCH_MODEL_004
- Depends on: T2.407, T2.400
- Files: crates/ticad-zone/src/exclude.rs (new), crates/ticad-edit/src/commands/zone_cutout.rs
  (new), crates/ticad-engine/tests/zone_cutout.rs (new)
- Do: Add `zone.cutout ZONE LAYER POLYGON` (a hole in one zone on one layer) and make the filler
  subtract cut-outs and rule areas that exclude copper fill. `zone.keepout` exists; complete its
  flags to fill, tracks, vias and pads on selected layers over the stage 1 rule-area model, and make
  the route session's step check refuse tracks and vias in areas that exclude them.
- Tests: req_rte_124_cutout_removes_fill_on_its_layer_only;
  req_rte_125_rule_area_excludes_fill_tracks_vias_or_pads_per_flag_and_layer (a route step into a
  no-tracks area is rejected).
- Review focus: the `keepout` alias is unchanged; cut-outs move with their zone.

#### T2.463 Zone merge and duplication to other layers [S]
- Requirements: REQ_RTE_127, REQ_RTE_128
- Architecture: ARCH_ZONE_002
- Depends on: T2.400
- Files: crates/ticad-engine/src/zone_edit.rs (new), crates/ticad-edit/src/commands/zone_edit.rs
  (new), crates/ticad-engine/tests/zone_edit.rs (new)
- Do: Add `zone.merge` (selected overlapping zones of one net on the same layers become one zone
  with the union outline and the first zone's settings) and `zone.duplicate LAYERS [net NET]` (a
  copy of the zone on other layers).
- Tests: req_rte_127_overlapping_same_net_zones_merged_into_one;
  merge_refused_for_different_nets_or_disjoint_zones; req_rte_128_zone_duplicated_onto_other_layers.
- Review focus: cut-outs are carried through both; one commit each.

#### T2.464 Zone names in rules and zone defaults [S]
- Requirements: REQ_RTE_130, REQ_BRD_079
- Architecture: ARCH_ZONE_002, ARCH_RULE_002
- Depends on: T2.403, T2.400
- Files: crates/ticad-engine/src/setup/zone_defaults.rs (new),
  crates/ticad-engine/tests/zone_defaults.rs (new)
- Do: Add the board's default zone properties (clearance, minimum width, thermal relief, fill mode
  and hatch) as set-up settings applied to every new zone, however it is created. Make a zone's name
  settable and usable in rule scope expressions of the stage 1 scope language.
- Tests: req_brd_079_new_zone_takes_default_clearance_width_thermal_fill_mode_and_hatch;
  req_rte_130_rule_scoped_by_zone_name_changes_clearance_inside_that_zone.
- Review focus: defaults do not change existing zones; duplicate zone names are allowed and
  reported.

#### T2.465 Zone outline corner smoothing [S]
- Requirements: REQ_RTE_132
- Architecture: ARCH_ZONE_002
- Depends on: T2.407
- Files: crates/ticad-zone/src/smooth.rs (new), crates/ticad-zone/tests/smooth.rs (new)
- Do: Add the zone property corner smoothing: none, chamfer or fillet by a set amount, applied to
  the outline before filling; the stored outline keeps its vertices.
- Tests: req_rte_132_zone_corners_chamfered_and_filleted_by_set_amount;
  smoothing_larger_than_edge_is_clamped.
- Review focus: matches KiCad's smoothing for one corpus zone (raster comparison).

#### T2.466 Split planes [S]
- Requirements: REQ_RTE_133
- Architecture: ARCH_ZONE_002
- Depends on: T2.407
- Files: crates/ticad-zone/src/split.rs (new), crates/ticad-edit/src/commands/plane.rs (new),
  crates/ticad-engine/tests/split_plane.rs (new)
- Do: Add `plane.split LAYER GAP LINES NETS`: split lines across a plane layer divide the board area
  into regions; each region becomes a zone of its assigned net, the zones separated by the split
  gap. The zones are a generated object: they regenerate when a line moves.
- Tests: req_rte_133_plane_split_into_regions_of_different_nets_separated_by_gap (measured gap, each
  region filled on its net); moving_split_line_regenerates_zones.
- Review focus: copper is positive zones only; a region with no net assigned is reported, not
  silently filled.

#### T2.467 Copper thieving and degassing patterns [S]
- Requirements: REQ_RTE_147, REQ_RTE_149
- Architecture: ARCH_ZONE_002, ARCH_MODEL_007
- Depends on: T2.407
- Files: crates/ticad-zone/src/pattern.rs (new), crates/ticad-edit/src/commands/pattern.rs (new),
  crates/ticad-engine/tests/thieving.rs (new)
- Do: Add `thieving.add AREA LAYER dots|squares|lines SIZE PITCH CLEARANCE`: a generated object that
  fills the empty parts of the area with unconnected pattern copper, clear of other copper and the
  board edge; and the zone property degassing (void shape, size and pitch), which punches a grid of
  voids in large solid areas of the fill, away from pad connections.
- Tests: req_rte_147_dots_squares_and_lines_generated_within_boundary_and_clearance (0 DRC
  violations); req_rte_149_degassing_voids_added_and_zone_stays_connected.
- Review focus: thieving copper has no net and is exempt from island and dangling checks by its
  generated-object kind, not by a name; it regenerates when copper under it changes.

#### T2.468 Obstacle-ignoring and stop-at-obstacle modes, mode cycling [S]
- Requirements: REQ_RTE_002, REQ_RTE_007, REQ_RTE_008
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/modes.rs (new), crates/ticad-edit/src/commands/route_mode.rs (new),
  crates/ticad-route/tests/modes.rs (new)
- Do: Add two conflict modes: *ignore* places the segment as drawn and returns every clearance
  violation it creates for marking; *stop* ends the segment at the last legal point before the first
  obstacle. Add `route.mode MODE` and `route.next_mode`, which cycles the conflict mode while a
  route is in progress without losing pending segments (one shortcut binds to it).
- Tests: req_rte_002_ignore_mode_places_track_as_drawn_and_marks_each_violation;
  req_rte_007_stop_mode_ends_at_last_legal_point_before_first_obstacle;
  req_rte_008_mode_switched_during_route_with_pending_segments_kept.
- Review focus: violations made in ignore mode equal those DRC reports after commit; the cycle order
  is fixed.

#### T2.469 Walkaround routing mode [M]
- Requirements: REQ_RTE_003
- Architecture: ARCH_ROUTE_002
- Depends on: T2.408, T2.409
- Files: crates/ticad-route/src/walk.rs (new), crates/ticad-route/tests/walk.rs (new)
- Do: Add `walk::around(snapshot, pending, head, target, settings) -> Walked`: the new track goes
  round obstacles along their hulls at the resolved clearance, moving nothing; where no legal path
  exists it stops at the furthest legal point and names what blocks. The session calls it in
  walkaround mode.
- Tests: req_rte_003_route_goes_round_obstacles_without_moving_them (0 violations, obstacles
  byte-identical); req_rte_003_stops_where_no_legal_path_exists;
  walk_step_bounded_on_reference_scale_board.
- Review focus: every result passes `line::verify`; the search is bounded so a step stays
  interactive; the side is chosen deterministically on a tie.

#### T2.470 Push-and-shove mode and via shoving option [S]
- Requirements: REQ_RTE_004, REQ_RTE_005
- Architecture: ARCH_ROUTE_002
- Depends on: T2.408, T2.409
- Files: crates/ticad-route/src/shove.rs, crates/ticad-route/tests/shove_modes.rs (new)
- Do: Exists (`shove::push`, `route.shove`). Make shove a conflict mode of the session, add the
  setting that decides whether vias may be shoved (when off, a via is a fixed obstacle), and write
  the acceptance tests.
- Tests: req_rte_004_pushed_tracks_of_other_nets_end_free_of_violations (a three-deep push);
  req_rte_005_vias_moved_only_when_option_is_on; locked_track_never_moved.
- Review focus: `route.shove` and its aliases behave as before.

#### T2.471 Corner posture toggle and inference from the cursor trail [S]
- Requirements: REQ_RTE_010, REQ_RTE_011
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/posture.rs (new), crates/ticad-route/tests/posture.rs (new)
- Do: Add posture to the two-segment preview: diagonal-first or straight-first, toggled by
  `route.toggle_posture`; and `infer_posture(trail)`, which takes the cursor positions since the
  last fixed point and chooses the posture whose first segment follows the user's initial direction,
  with hysteresis.
- Tests: req_rte_010_toggle_switches_preview_between_diagonal_first_and_straight_first;
  req_rte_011_posture_inferred_from_cursor_trail_without_toggling; inference_stable_under_jitter.
- Review focus: a manual toggle holds until the next fixed point; inference is a pure function of
  the trail.
- Note: Nothing outside tests calls `Route::record_cursor` yet, so no product path feeds Auto
  posture inference; the later interactive GUI route tool should wire cursor moves to
  `Route::record_cursor`.

#### T2.472 Orthogonal and any-angle corner styles [S]
- Requirements: REQ_RTE_012, REQ_RTE_013
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/corner.rs (new), crates/ticad-route/tests/corner_style.rs (new)
- Do: Add the corner styles 90 degrees only and any angle to the session's step planner beside the
  default 45 degrees, selected by `route.options corner=STYLE`.
- Tests: req_rte_012_orthogonal_style_gives_only_0_and_90_degree_segments;
  req_rte_013_any_angle_segment_goes_straight_to_target_and_is_rule_checked.
- Review focus: clearance checks are exact at arbitrary angles (no 45-degree assumption left in
  `check_item` or the hulls).

#### T2.473 Arc corners and radius adjustment [S]
- Requirements: REQ_RTE_014, REQ_RTE_015
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/arc_corner.rs (new), crates/ticad-route/tests/arc_corner.rs (new)
- Do: Add the corner styles 45 degrees with arcs and 90 degrees with arcs: each bend is a true arc
  tangent to both segments. `route.arc_radius VALUE|+|-` changes the radius while routing; it is
  clamped to what the segments allow.
- Tests: req_rte_014_true_arc_inserted_at_45_and_90_degree_bends (tangent, stored as an arc item);
  req_rte_015_radius_adjusted_during_route_applies_to_following_bends.
- Review focus: clearance to an arc is measured exactly, not on a polyline; arcs are saved as arc
  items the KiCad file holds.

#### T2.474 Net class values, width override and via size choice [S]
- Requirements: REQ_RTE_017, REQ_RTE_018
- Architecture: ARCH_ROUTE_001, ARCH_RULE_002
- Depends on: T2.408, T2.410
- Files: crates/ticad-route/src/sizes.rs (new), crates/ticad-edit/src/commands/route_sizes.rs (new),
  crates/ticad-route/tests/sizes.rs (new)
- Do: Exists in part (widths and clearances from the resolver). Make the session take track width,
  clearance, via size and differential-pair width and gap for the routed net from its net class and
  the rules that apply at the head. Add `route.width VALUE|next|previous|rule` (a typed value or a
  step through the board's predefined list) and `route.via_size NAME|next|previous`, offering only
  sizes the rules permit.
  Groundwork for REQ_RTE_016 (stage 3), whose acceptance test is written there.
- Tests: width_clearance_via_size_and_pair_values_come_from_netclass_and_rules;
  req_rte_017_width_overridden_from_list_and_by_typed_value;
  req_rte_018_only_rule_permitted_via_sizes_offered.
- Review focus: a width outside the rule's range is refused with the range; pair values are resolved
  and exposed here only (routing pairs is stage 3).

#### T2.475 Layer change with automatic via, via type choice and layer pairs [S]
- Requirements: REQ_RTE_019, REQ_RTE_020, REQ_RTE_021
- Architecture: ARCH_ROUTE_001, ARCH_ROUTE_007
- Depends on: T2.408, T2.410
- Files: crates/ticad-route/src/layer_change.rs (new),
  crates/ticad-edit/src/commands/route_layers.rs (new), crates/ticad-route/tests/layer_change.rs
  (new)
- Do: Exists for through vias (`route.via`). Use `via_for`, so that a layer-change command at the
  head inserts a rule-compliant via of a permitted type and the route continues on the target layer;
  `route.via_type TYPE|next` offers only permitted types. Add named layer pairs stored with the
  board (`route.layer_pair NAME A B`, `route.use_pair NAME`): with a pair active, the via command
  toggles between its two layers.
- Tests: req_rte_020_layer_change_inserts_compliant_via_and_route_continues_on_target_layer;
  req_rte_019_via_type_chosen_from_permitted_types_only;
  req_rte_021_via_command_toggles_between_layers_of_active_pair.
- Review focus: `route.via LAYER` and tl `v` unchanged; a via that would violate clearance is
  refused with the nearest legal point.

#### T2.476 Route start points, end snapping and remaining ratsnest [S]
- Requirements: REQ_RTE_024, REQ_RTE_025, REQ_RTE_026
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/endpoints.rs (new), crates/ticad-route/tests/endpoints.rs (new)
- Do: Extend `begin`: a start may be a ratsnest line (the route starts at its nearer end), the
  middle or end of an existing track (split there), or free space on an unassigned net. Add
  `snap_end(head, cursor)`, which snaps the end of the route to the nearest unconnected pad or track
  of the same net within the snap radius, and `head_ratsnest()`, the remaining connection from the
  head to the nearest unconnected item of the net, for the canvas to draw.
- Tests: req_rte_026_route_started_from_ratsnest_track_middle_track_end_and_free_space;
  req_rte_024_route_end_snaps_to_nearest_unconnected_same_net_pad_or_track;
  req_rte_025_head_ratsnest_points_at_nearest_remaining_target_and_follows_the_head.
- Review focus: `head_ratsnest` is bounded (one net); splitting a track at a start is part of the
  route's commit.

#### T2.477 Automatic loop removal [S]
- Requirements: REQ_RTE_028
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408, T2.409
- Files: crates/ticad-route/src/loops.rs (new), crates/ticad-route/tests/loops.rs (new)
- Do: When a committed route joins two points of its net that tracks already connected, remove the
  old path (tracks and vias no longer needed) in the same commit, according to the loop-removal
  setting: a session setting that a net class can override.
- Tests: req_rte_028_old_copper_removed_when_new_route_duplicates_connection;
  req_rte_028_setting_per_net_class_keeps_both_paths;
  path_through_zone_or_pad_not_treated_as_redundant.
- Review focus: the net's connectivity is unchanged after removal (asserted with `ticad-conn`);
  locked tracks are kept.

#### T2.478 Automatic neck-down through narrow gaps [S]
- Requirements: REQ_RTE_033
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/neck.rs (new), crates/ticad-route/tests/neck.rs (new)
- Do: Where a step at the preferred width is blocked but the resolved minimum width passes, narrow
  the track for the blocked stretch only and return to the preferred width after it. A setting turns
  this on or off.
- Tests: req_rte_033_track_narrows_to_rule_minimum_through_gap_and_widens_after;
  neck_not_used_when_gap_passes_at_preferred_width.
- Review focus: the board ends with 0 width and clearance violations; a rule's maximum neck length
  is respected.

#### T2.479 Net-tie aware routing [S]
- Requirements: REQ_RTE_034
- Architecture: ARCH_ROUTE_001, ARCH_DRC_006
- Depends on: T2.408
- Files: crates/ticad-route/src/net_tie.rs (new), crates/ticad-route/tests/net_tie.rs (new)
- Do: Make the step check treat the pads of a net-tie footprint that belong to one tie group as
  connectable from either tied net: a route on one net may end on the tie's pad of the other net as
  the footprint defines, with no short reported.
- Tests: req_rte_034_route_into_net_tie_from_either_net_without_short;
  pads_outside_tie_group_still_block.
- Review focus: the tie-group data is the same the DRC short exemption reads, so router and DRC
  agree.

#### T2.480 Region-dependent rules and layer restrictions while routing [S]
- Requirements: REQ_RTE_037, REQ_RTE_038
- Architecture: ARCH_ROUTE_001, ARCH_RULE_002
- Depends on: T2.408
- Files: crates/ticad-route/src/limits_region.rs (new), crates/ticad-route/tests/limits_region.rs
  (new)
- Do: Resolve width and clearance per segment at its position: a segment crossing a rule-area
  boundary is split there and each part takes the values of its side. Refuse a start, a step or a
  layer change onto a copper layer the net or net class is not permitted on, naming the permitted
  layers.
- Tests: req_rte_037_width_and_clearance_change_as_route_crosses_rule_area;
  req_rte_038_routing_restricted_to_layers_permitted_for_net_class.
- Review focus: the split point is exactly on the boundary; values come only from the resolver's
  region query.

#### T2.481 Via count and parallel-length spacing while routing [S]
- Requirements: REQ_RTE_039, REQ_RTE_040
- Architecture: ARCH_ROUTE_001
- Depends on: T2.408
- Files: crates/ticad-route/src/limits_net.rs (new), crates/ticad-route/tests/limits_net.rs (new)
- Do: Refuse a via that would take the net over the maximum via count of its net or net class,
  counting committed and pending vias. Apply parallel-length-dependent spacing in the step check:
  once the route has run parallel to another net for longer than a rule's threshold, the larger
  spacing of that rule applies to the further run.
- Tests: req_rte_039_via_beyond_maximum_count_refused_with_count_and_limit;
  req_rte_040_spacing_enforced_once_parallel_length_exceeds_threshold.
- Review focus: parallel length includes the net's committed copper; the check stays bounded.

#### T2.482 Pad entry optimisation [S]
- Requirements: REQ_RTE_029
- Architecture: ARCH_ROUTE_002
- Depends on: T2.408, T2.409
- Files: crates/ticad-route/src/pad_entry.rs (new), crates/ticad-route/tests/pad_entry.rs (new)
- Do: Add `pad_entry::fix(line, pad, rules)`: reshape the first and last segments of a route so they
  follow the user's pad entry rules: centre-line entry, entry through a side or a corner as
  permitted, and no acute angle between track and pad edge. It runs when a route starts or ends on a
  pad.
- Tests: req_rte_029_centre_line_corner_and_side_entry_rules_followed_and_no_acute_entry_angle.
- Review focus: never creates a violation (`line::verify`); where no legal reshaping exists the
  entry is left and the reply says so.
- Notes: `fix_route` is implemented and DRC-safe; wiring it into route session commit (`ticad-engine`
  / `RouteSettings`) is deferred to a follow-up wiring task.

#### T2.483 Route optimiser kernel and batch optimisation [M]
- Requirements: REQ_RTE_085
- Architecture: ARCH_ROUTE_002
- Depends on: T2.409
- Files: crates/ticad-route/src/optimise.rs (new), crates/ticad-edit/src/commands/route_optimise.rs
  (new), crates/ticad-route/tests/optimise.rs (new)
- Do: Add `optimise(snapshot, lines, effort) -> Vec<Op>`: shorten lines, remove redundant corners,
  merge collinear segments, smooth round obstacles and remove vias no longer needed, never changing
  connectivity. `route.optimise [effort low|medium|high]` runs it on the selected tracks or nets as
  a foreground job, one commit.
- Tests: req_rte_085_selected_routes_shortened_with_corners_joints_and_vias_removed_and_connectivity_unchanged
  (0 new violations); optimise_is_idempotent; optimise_identical_at_1_and_8_threads.
- Review focus: locked items untouched; generated objects (tuning patterns) are not flattened.

#### T2.484 Contour routing along an edge or route [S]
- Requirements: REQ_RTE_032
- Architecture: ARCH_ROUTE_002
- Depends on: T2.408, T2.409
- Files: crates/ticad-route/src/contour.rs (new), crates/ticad-route/tests/contour_route.rs (new)
- Do: Add the follow mode: `route.follow ITEM OFFSET` makes the route track a chosen board edge,
  flex outline or existing route at the set offset (never less than the resolved clearance), between
  the entry point and the cursor's projection onto it, with arcs where the guide has arcs.
- Tests: req_rte_032_route_follows_board_edge_flex_outline_and_existing_route_at_offset.
- Review focus: offset curves come from `ticad-geom::poly`; the result passes `line::verify`.

#### T2.485 Segment and corner drag with shove, and free-angle drag [M]
- Requirements: REQ_RTE_078, REQ_RTE_079
- Architecture: ARCH_ROUTE_002
- Depends on: T2.409
- Files: crates/ticad-route/src/drag.rs (new), crates/ticad-edit/src/commands/route_drag.rs (new),
  crates/ticad-route/tests/drag.rs (new)
- Do: Add `drag(snapshot, items, delta, mode) -> Result<Vec<Op>>` for one segment or corner: neighbours stay attached and keep 45 or 90 degree geometry; other copper is shoved or walked round
  according to the conflict mode; in free-angle mode the corner moves freely. Command `route.drag
  ITEM DX,DY [free]`.
- Tests: req_rte_078_segment_and_corner_dragged_keeping_45_degree_neighbours_with_shove (0
  violations); req_rte_079_free_angle_drag_moves_corner_without_45_degree_geometry;
  drag_into_locked_obstacle_stops_at_last_legal_position.
- Review focus: the line model with the dragged item as pusher; one commit however many items were
  shoved.

#### T2.486 Stacked and staggered microvias [S]
- Requirements: REQ_RTE_102
- Architecture: ARCH_ROUTE_007
- Depends on: T2.410
- Files: crates/ticad-route/src/microvia.rs (new), crates/ticad-route/tests/microvia.rs (new)
- Do: Add `microvia_chain(net, from_layer, to_layer, position, stacked|staggered, offset)`: a
  transition across several build-up layers made of single-span microvias, stacked on one axis or
  staggered by the offset with short link tracks. `via_for` callers use it when the span needs more
  than one microvia.
- Tests: req_rte_102_microvias_placed_stacked_and_staggered_across_buildup_layers (0 violations).
- Review focus: only spans the stack permits; the chain is one group, selected and removed together.

#### T2.487 Unused-layer pad removal [S]
- Requirements: REQ_RTE_105, REQ_LIB_030
- Architecture: ARCH_ROUTE_007, ARCH_MODEL_003
- Depends on: T2.410, T2.400
- Files: crates/ticad-conn/src/unused_layers.rs (new), crates/ticad-edit/src/commands/unused_pads.rs
  (new), crates/ticad-engine/tests/unused_pads.rs (new)
- Do: The file attribute is read today. Add `copper_on(item, layer, connectivity)`, the effective
  padstack: no annulus on a layer where a via or through-hole pad has no connection, according to
  its mode keep all, remove all, or keep start and end layers. The mode is settable per pad or via
  and globally (`pads.unused_layers MODE [selection|all]`). The renderer, the clearance check, zone
  fill and the Gerber writer all call this function.
- Tests: req_rte_105_unconnected_inner_pad_removed_in_each_of_three_modes;
  req_lib_030_mode_selectable_per_pad_and_globally;
  clearance_measured_to_hole_where_annulus_removed.
- Review focus: one function for all four readers (search for direct per-layer padstack reads); a
  connectivity change dirties the dependants.

#### T2.488 Via-in-pad placement and fill flag [S]
- Requirements: REQ_RTE_112, REQ_RTE_113
- Architecture: ARCH_ROUTE_007
- Depends on: T2.410
- Files: crates/ticad-route/src/via_in_pad.rs (new), crates/ticad-route/tests/via_in_pad.rs (new)
- Do: Make the via step check accept a via inside an SMD pad of the same net when the rules that
  apply allow it, and set the via's fabrication attribute to filled or capped (as the rule or the
  board default says) so that outputs and reports list such vias.
- Tests: req_rte_112_via_in_smd_pad_accepted_when_rules_allow_and_refused_otherwise;
  req_rte_113_via_in_pad_flagged_for_fill_or_cap.
- Review focus: the attribute is stored in the board-file field KiCad uses where one exists.

#### T2.489 Free vias take the net of their zone [S]
- Requirements: REQ_RTE_114
- Architecture: ARCH_ROUTE_007, ARCH_CONN_001
- Depends on: T2.410, T2.400
- Files: crates/ticad-engine/src/free_via.rs (new), crates/ticad-edit/src/commands/via.rs (new),
  crates/ticad-engine/tests/free_via.rs (new)
- Do: Add `via.place X,Y [LAYERS] [net NET]` for a free-standing via: with no net given it takes the
  net of the highest-priority zone whose outline contains it on its layers.
- Tests: req_rte_114_free_via_takes_net_of_zone_it_is_placed_in; via_outside_any_zone_has_no_net.
- Review focus: a via touching copper of another net is refused by the normal step check.

#### T2.490 Via anti-pad override on plane layers [S]
- Requirements: REQ_RTE_116
- Architecture: ARCH_ROUTE_007, ARCH_ZONE_001
- Depends on: T2.410, T2.407
- Files: crates/ticad-zone/src/antipad.rs (new), crates/ticad-zone/tests/antipad.rs (new)
- Do: Use the stage 1 padstack anti-pad shapes in the filler: a via's anti-pad on a plane layer,
  round or oblong and larger than the default clearance, is subtracted in place of the default
  clearance; two vias marked as a pair share one void enclosing both.
- Tests: req_rte_116_enlarged_round_and_oblong_antipad_in_fill;
  req_rte_116_via_pair_shares_one_antipad.
- Review focus: an anti-pad smaller than the rule clearance is ignored with a warning, never used.

#### T2.491 Area via stitching and stitching groups [S]
- Requirements: REQ_RTE_118, REQ_RTE_121
- Architecture: ARCH_ROUTE_007, ARCH_MODEL_007
- Depends on: T2.410, T2.400
- Files: crates/ticad-route/src/stitch.rs (new), crates/ticad-edit/src/commands/stitch.rs (new),
  crates/ticad-route/tests/stitch.rs (new)
- Do: Add `stitch(area_or_zone, net, pitch, via) -> group`: candidate points on a grid over the
  area, keeping those the via step check accepts, placed as one generated group; `via.stitch` runs
  it as a job. The group is selected, edited (pitch, via size, regenerate) and removed as a whole
  with the stage 1 group commands.
- Tests: req_rte_118_area_filled_with_stitching_vias_at_pitch_honouring_clearances (0 violations);
  req_rte_121_stitching_vias_selected_edited_and_removed_together.
- Review focus: candidates are checked in deterministic tile order; a rule exempts stitching vias
  from the dangling-via check.

#### T2.492 Via fencing along routes [S]
- Requirements: REQ_RTE_119
- Architecture: ARCH_ROUTE_007, ARCH_MODEL_007
- Depends on: T2.410, T2.400
- Files: crates/ticad-route/src/fence.rs (new), crates/ticad-edit/src/commands/fence.rs (new),
  crates/ticad-route/tests/fence.rs (new)
- Do: Add `fence(route_or_net, net, offset, pitch, via) -> group`: rows of vias of the chosen ground
  net on both sides of the selected route at the offset and pitch, skipping positions the step check
  rejects, as one generated group of the same kind as stitching groups. Command `via.fence`.
- Tests: req_rte_119_rows_of_ground_vias_placed_alongside_route_at_offset_and_pitch (0 violations,
  follows arcs and corners).
- Review focus: offset paths from `ticad-geom::poly`; group commands apply.

#### T2.493 Via arrays [S]
- Requirements: REQ_RTE_120
- Architecture: ARCH_ROUTE_007
- Depends on: T2.410, T2.400
- Files: crates/ticad-engine/src/via_array.rs (new), crates/ticad-edit/src/commands/via_array.rs
  (new), crates/ticad-engine/tests/via_array.rs (new)
- Do: Add `via.array rect ROWS COLS DX DY` and `via.array polar COUNT RADIUS [start ANGLE]` at a
  position with a net and via style: all vias are placed in one commit; positions the step check
  rejects are skipped and counted, or with `strict` the whole array is refused.
- Tests: req_rte_120_rectangular_and_circular_via_arrays_placed_in_one_operation;
  rejected_positions_reported.
- Review focus: one undo step; no clearance violation can result.

#### T2.494 Per-check enables and severities [S]
- Requirements: REQ_RUL_013, REQ_RUL_014
- Architecture: ARCH_DRC_001
- Depends on: T2.411, T2.412
- Files: crates/ticad-drc/src/config.rs (new), crates/ticad-edit/src/commands/check_config.rs (new),
  crates/ticad-drc/tests/config.rs (new)
- Do: Add the DRC configuration stored with the board: for each check type and each design rule an
  enable for online runs and an enable for batch runs, and a severity of error, warning or ignore
  for each violation type and each custom rule. Commands `check.enable NAME online|batch on|off` and
  `check.severity NAME error|warning|ignore`. The runner skips disabled checks entirely and stamps
  the severity on each violation.
- Tests: req_rul_013_rule_and_check_type_enabled_separately_for_online_and_batch;
  req_rul_014_severity_error_warning_and_ignore_per_violation_type_and_custom_rule;
  ignored_violations_not_produced.
- Review focus: defaults reproduce today's behaviour (CI parity unchanged); severities round-trip
  through the board file where KiCad stores them.

#### T2.495 Custom assertion rules [S]
- Requirements: REQ_RUL_015
- Architecture: ARCH_DRC_001
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/assertion.rs (new), crates/ticad-drc/tests/assertion.rs (new)
- Do: Add the check that evaluates each user-defined assertion rule and flags every object that
  matches the rule's expression, with the rule's name and message.
- Tests: req_rul_015_every_object_matching_assertion_rule_is_flagged (three match, two do not);
  rule_with_syntax_error_reported_once.
- Review focus: expressions are evaluated by the stage 1 scope language; cost is linear in the
  objects in scope.

#### T2.496 Batch DRC job with progress, cancellation and first-or-all reporting [S]
- Requirements: REQ_RUL_149, REQ_RUL_152
- Architecture: ARCH_DRC_001, ARCH_CORE_004
- Depends on: T2.411, T2.412, T2.400
- Files: crates/ticad-drc/src/batch.rs (new), crates/ticad-edit/src/commands/check.rs,
  crates/ticad-engine/tests/drc_batch.rs (new)
- Do: `check.drc` exists as a blocking call. Run it as a foreground job on a snapshot: progress by
  tasks done, cancellation within one task, results stamped with the revision they are for; headless
  callers wait for the job. Add the option `report first|all`: only the first violation of a check
  for each object, or every one.
- Tests: req_rul_149_batch_drc_reports_progress_and_can_be_cancelled (cancel keeps the previous
  results); req_rul_152_first_violation_only_or_every_violation_per_object;
  result_is_for_the_revision_the_run_started_on.
- Review focus: UIG-110 and UIG-112 through the job API; "first" is by the stable sort key; the text
  reply of `check.drc` is unchanged for agents.

#### T2.497 Copper clearance and crossing tracks [S]
- Requirements: REQ_RUL_040, REQ_RUL_041
- Architecture: ARCH_DRC_002, ARCH_GEOM_001
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/clearance.rs (new, from lib.rs),
  crates/ticad-drc/tests/clearance.rs (new)
- Do: Exists and parity-tested (copper clearance with the GPU broad phase, shorts). Move it into a
  `Check`, cover every object kind of the requirement (track, via, pad, zone fill, plane anti-pad,
  copper text, copper graphics) and report tracks of different nets that cross on a layer as their
  own type `tracks_crossing`.
- Tests: req_rul_040_clearance_flagged_between_each_pair_of_copper_object_kinds (table-driven, just
  illegal and just legal); req_rul_041_crossing_tracks_reported_separately_from_clearance;
  kicad_agrees on the fixtures.
- Review focus: GPU and CPU paths give identical lists; CI item-level parity unchanged.

#### T2.498 Hole-to-copper and hole-to-hole checks [S]
- Requirements: REQ_RUL_044, REQ_RUL_045
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/holes.rs (new, from lib.rs), crates/ticad-drc/tests/holes.rs
  (new)
- Do: Exists and parity-tested. Move into `Check`s covering plated and non-plated holes and slots
  against other-net copper on every layer, and hole-to-hole spacing including holes at the same
  position.
- Tests: req_rul_044_hole_and_slot_too_close_to_other_net_copper_on_any_layer;
  req_rul_045_holes_below_minimum_spacing_and_coincident_holes_flagged; kicad_agrees on the
  fixtures.
- Review focus: a slot is a stadium, not a bounding circle.

#### T2.499 Board edge, cut-out and slot clearance [S]
- Requirements: REQ_RUL_047, REQ_BRD_021
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416, T2.404
- Files: crates/ticad-drc/src/checks/edge.rs (new, from lib.rs and silk.rs),
  crates/ticad-drc/tests/edge.rs (new)
- Do: Exists and parity-tested for copper and silkscreen against the outline. Move into a `Check`
  over the bodies of `contour::chain`; add holes against the edge, and internal cut-outs and slots
  as edges, with the user-defined clearance from the resolver.
- Tests: req_rul_047_copper_holes_and_silkscreen_too_close_to_outline_cutout_or_slot;
  req_brd_021_user_minimum_copper_to_edge_clearance_checked_against_outline_cutouts_and_slots;
  kicad_agrees on the fixtures.
- Review focus: works with several bodies; outline arcs measured exactly.

#### T2.500 Same-net spacing and net-agnostic physical clearance [S]
- Requirements: REQ_RUL_042, REQ_RUL_043
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/spacing.rs (new), crates/ticad-drc/tests/spacing.rs (new)
- Do: Add two checks: spacing between objects of one net against the separate same-net rule set,
  ignoring items that are joined; and physical clearance between any two objects on any layer,
  copper or not, regardless of net.
- Tests: req_rul_042_same_net_objects_checked_against_same_net_rules_only;
  req_rul_043_physical_clearance_on_non_copper_layer_regardless_of_net.
- Review focus: connected same-net items (a track into its via) are never flagged; both checks use
  the index, not all pairs.

#### T2.501 Disallow rules and keep-out rule areas [S]
- Requirements: REQ_RUL_016
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/disallow.rs (new), crates/ticad-drc/tests/disallow.rs (new)
- Do: Add the check for objects where they are forbidden: tracks, vias, pads, zones, text, graphics,
  holes and footprints within the scope of a disallow rule or inside a rule area that forbids that
  kind, per layer. The same check flags tracks and vias outside a routing keep-in area and
  footprints outside a placement keep-in area that applies to them (the stage 1 `RuleArea` keep-in
  forms and their `permits`), so a keep-in restricts and does not only exist.
- Tests: req_rul_016_each_of_eight_object_kinds_flagged_in_forbidding_area_on_its_layer_only;
  kicad_agrees for the kinds KiCad has;
  track_outside_routing_keep_in_and_footprint_outside_placement_keep_in_flagged.
- Review focus: for a footprint, "inside" means its courtyard or, without one, its pads' bounds, and
  the violation says which.

#### T2.502 Overlapping zones and inter-layer clearance [S]
- Requirements: REQ_RUL_048, REQ_RUL_049
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/zone_overlap.rs (new),
  crates/ticad-drc/src/checks/interlayer.rs (new), crates/ticad-drc/tests/zone_interlayer.rs (new)
- Do: Add two checks: overlapping outlines of zones of different nets on one layer; and clearance
  through the dielectric between copper on adjacent layers against the rule's inter-layer clearance,
  using the dielectric thickness from the stack.
- Tests: req_rul_048_overlapping_outlines_of_different_net_zones_flagged;
  req_rul_049_adjacent_layer_copper_below_interlayer_clearance_flagged.
- Review focus: the inter-layer check costs nothing where no such rule exists.

#### T2.503 Creepage distance [S]
- Requirements: REQ_RUL_050
- Architecture: ARCH_DRC_002
- Depends on: T2.411, T2.416, T2.404
- Files: crates/ticad-drc/src/checks/creepage.rs (new), crates/ticad-drc/tests/creepage.rs (new)
- Do: Add the creepage check for rules that name nets or net classes: the shortest path over the
  board surface between the two conductors, going round slots, cut-outs and outline edges (a
  visibility graph over the body polygons), compared with the rule value.
- Tests: req_rul_050_creepage_below_rule_flagged;
  req_rul_050_slot_between_conductors_lengthens_path_and_clears_violation.
- Review focus: only pairs within the rule distance in a straight line are searched; the path is
  reported in the violation; deterministic.

#### T2.504 Track width and neck-down allowance [S]
- Requirements: REQ_RUL_056, REQ_RUL_057
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/width.rs (new, from lib.rs), crates/ticad-drc/tests/width.rs
  (new)
- Do: Exists for width limits (`sizes`). Move into a `Check` covering tracks and arcs against the
  resolved minimum and maximum for layer and scope, and honour a rule's neck-down width and maximum
  neck length: a narrower stretch is legal while its continuous length is within the limit.
- Tests: req_rul_056_track_and_arc_outside_min_and_max_width_flagged;
  req_rul_057_neck_within_maximum_length_allowed_and_longer_neck_flagged; kicad_agrees on the width
  fixtures.
- Review focus: neck length is summed along connected narrow segments.

#### T2.505 Minimum connection width, slivers and acid traps [S]
- Requirements: REQ_RUL_058, REQ_RUL_059
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/copper_shape.rs (new), crates/ticad-drc/tests/copper_shape.rs
  (new)
- Do: Add two checks on the merged copper of each net per layer: a connection path, including a zone
  neck, narrower than the minimum connection width (deflate and compare connectivity); and slivers
  and acute-angle features narrower than the fabrication minimum.
- Tests: req_rul_058_zone_neck_narrower_than_minimum_connection_width_flagged;
  req_rul_059_sliver_and_acute_angle_feature_flagged; wide_copper_not_flagged.
- Review focus: per-net work fans out deterministically; the measured time on the reference scale
  board is stated in the review.
- Note: `connection_width` reads `rules.min_connection` from `.kicad_pro` into `b.rules.min_connection`
  (and also accepts `.kicad_dru` `connection_width` rules). It checks `(net, layer)` copper containing
  zone fills and flags necks narrower than `min_w - DRC_EPSILON`, reporting the measured width.
  Recorded gaps: (1) interior plane necks between vias/holes that merge holes without splitting the
  outer island (such as `vme-wren` via pairs and `multichannel_mixer` `B.Cu` plane necks) are not yet
  detected; (2) `copper_sliver` is not a KiCad `.kicad_dru` constraint keyword (KiCad's
  `DRCE_COPPER_SLIVER` is an internal DRC provider without a `.kicad_dru` keyword), and
  `b.rules.min_sliver` is an internal `Rules` field (default `0`, not yet read from `.kicad_pro` or
  persisted), so `copper_sliver` runs only with a `copper_sliver` custom rule or when
  `b.rules.min_sliver` is set programmatically. Reference scale board (`jetson-agx-thor-baseboard`)
  release timing: total DRC `929 ms` with `min_connection` active (~`0.7 s` `connection_width`,
  `1.7 s` `copper_sliver` at `0.1 mm`).

#### T2.506 Track angle, segment length and off-centre via entry [S]
- Requirements: REQ_RUL_060, REQ_RUL_061, REQ_RUL_062
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/track_geometry.rs (new),
  crates/ticad-drc/tests/track_geometry.rs (new)
- Do: Add three checks: the angle between connected track segments outside the rule's minimum and
  maximum; a segment whose length is outside the rule's minimum and maximum; a track end inside a
  via pad but off its centre.
- Tests: req_rul_060_angle_between_connected_segments_outside_limits_flagged;
  req_rul_061_segment_length_outside_limits_flagged; req_rul_062_track_end_off_via_centre_flagged;
  kicad_agrees for angle and length.
- Review focus: "connected at a point" uses the same tolerance as connectivity.

#### T2.507 Annular ring, drill size and aspect ratio [S]
- Requirements: REQ_RUL_063, REQ_RUL_064, REQ_RUL_065
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/drill.rs (new, from lib.rs), crates/ticad-drc/tests/drill.rs
  (new)
- Do: Exists in part (`sizes`). Move into `Check`s: annular ring of vias and plated pads per copper
  layer from the per-layer padstack against minimum and maximum; drill and slot size limits set
  separately for through vias, blind and buried vias, microvias and pad holes; aspect ratio (span
  thickness from the stack over hole diameter) for through holes and microvias.
- Tests: req_rul_063_annular_ring_checked_per_layer_with_padstack;
  req_rul_064_drill_and_slot_limits_per_hole_class;
  req_rul_065_aspect_ratio_from_span_thickness_over_diameter; kicad_agrees for ring and drill size.
- Review focus: no ring is checked on a layer where the annulus is removed.

#### T2.508 Via size, via spans and microvia stacks [S]
- Requirements: REQ_RUL_066, REQ_RUL_068, REQ_RTE_103
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416, T2.410
- Files: crates/ticad-drc/src/checks/via.rs (new), crates/ticad-drc/tests/via_checks.rs (new)
- Do: Add three checks: a via whose pad diameter or drill differs from the via style allowed for its
  net or region; a via whose type or layer span is not allowed for its layer pair; and the
  high-density rules for stacked and staggered microvias (maximum stack height, stacking on a buried
  via, minimum stagger).
- Tests: req_rul_066_via_differing_from_allowed_style_flagged;
  req_rul_068_via_type_or_span_not_allowed_for_layer_pair_flagged;
  req_rte_103_stacked_and_staggered_microvia_rules_checked.
- Review focus: the allowed style is the same resolver query `via_for` uses, so router and DRC
  agree.

#### T2.509 Padstack validity and items on disabled layers [S]
- Requirements: REQ_RUL_069, REQ_RUL_074
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/validity.rs (new), crates/ticad-drc/tests/validity.rs (new)
- Do: Add two checks: an invalid padstack (a plated hole without copper, a through-hole pad without
  a hole, a mismatched layer set); and an object on a layer that is not enabled in the board.
- Tests: req_rul_069_each_invalid_padstack_form_flagged;
  req_rul_074_object_on_disabled_layer_flagged; kicad_agrees on the fixtures.
- Review focus: one violation per item, naming the defect.

#### T2.510 Allowed routing layers and vias under SMD pads [S]
- Requirements: REQ_RUL_070, REQ_RUL_071
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/routing_layers.rs (new),
  crates/ticad-drc/tests/routing_layers.rs (new)
- Do: Add two checks: a track on a copper layer outside those permitted for its net or net class;
  and a via inside an SMD pad where the rule scope forbids via-in-pad.
- Tests: req_rul_070_track_on_unpermitted_layer_flagged;
  req_rul_071_via_in_smd_pad_flagged_only_where_forbidden.
- Review focus: the same rule queries as the router's layer and via-in-pad checks.

#### T2.511 SMD pad entry and fanout rules [S]
- Requirements: REQ_RUL_072, REQ_RUL_073
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/smd_entry.rs (new), crates/ticad-drc/tests/smd_entry.rs (new)
- Do: Add two checks: for each track entering an SMD pad, the entry side, the entry angle and the
  distance to the first corner against the pad entry rule; and for each SMD pin under a fanout rule,
  that its fanout (direction, via position, length) matches the rule's style. Checking only;
  generating fanouts is stage 3.
- Tests: req_rul_072_entry_side_angle_and_first_corner_distance_checked;
  req_rul_073_fanout_not_matching_rule_style_flagged.
- Review focus: a pin with no fanout yet is not a fanout violation; rule fields are those of the
  stored routing rules of stage 1.

#### T2.512 Text on the outline layer and invalid outline [S]
- Requirements: REQ_RUL_075, REQ_RUL_076
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416, T2.404
- Files: crates/ticad-drc/src/checks/outline.rs (new), crates/ticad-drc/tests/outline_checks.rs
  (new)
- Do: Add two checks: text or a dimension on the board outline layer; and an outline that is
  missing, unclosed or otherwise invalid, one violation per defect of `contour::chain` at its
  position.
- Tests: req_rul_075_text_and_dimension_on_outline_layer_flagged;
  req_rul_076_invalid_and_unclosed_outline_flagged_at_defect; kicad_agrees on the fixtures.
- Review focus: an invalid outline does not stop the other checks.

#### T2.513 Rigid-flex bend-area checks [S]
- Requirements: REQ_BRD_027
- Architecture: ARCH_DRC_003
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/flex.rs (new), crates/ticad-drc/tests/flex.rs (new)
- Do: Add the rigid-flex checks on the stage 1 region and bend-line model: no via or component in a
  bend area; coverlay-to-pad clearance; stiffener-to-bend clearance; and tracks crossing a bend at
  an angle outside the permitted range.
- Tests: req_brd_027_via_and_component_in_bend_area_flagged;
  req_brd_027_coverlay_to_pad_and_stiffener_to_bend_clearances_checked;
  req_brd_027_track_direction_across_bend_checked.
- Review focus: a board without flex regions pays nothing.

#### T2.514 Solder mask web, bridge and bridge allowance [S]
- Requirements: REQ_RUL_079, REQ_RUL_080, REQ_RUL_081
- Architecture: ARCH_DRC_004
- Depends on: T2.411, T2.416, T2.413
- Files: crates/ticad-drc/src/checks/mask.rs (new), crates/ticad-drc/tests/mask.rs (new)
- Do: Add the mask checks on `ticad-rules::openings`: mask between adjacent openings narrower than
  the minimum web; an opening that exposes copper of two different nets; and the footprint attribute
  that allows mask bridges, which the bridge check honours.
- Tests: req_rul_079_mask_web_below_minimum_flagged; req_rul_080_opening_exposing_two_nets_flagged;
  req_rul_081_footprint_allowing_bridge_not_flagged; kicad_agrees on the bridge fixture.
- Review focus: the openings are exactly those the Gerber writer plots.

#### T2.515 Missing mask and paste openings, through-hole paste [S]
- Requirements: REQ_RUL_082, REQ_RUL_083, REQ_RUL_084
- Architecture: ARCH_DRC_004
- Depends on: T2.411, T2.416, T2.413
- Files: crates/ticad-drc/src/checks/paste.rs (new), crates/ticad-drc/tests/paste.rs (new)
- Do: Add three checks: an SMD pad with no solder mask opening; an SMD pad with no paste opening; a
  paste opening on a through-hole pad that is not marked to receive paste.
- Tests: req_rul_082_smd_pad_without_mask_opening_flagged;
  req_rul_083_smd_pad_without_paste_opening_flagged;
  req_rul_084_paste_on_unmarked_through_hole_pad_flagged.
- Review focus: an opening removed by a negative expansion counts as missing.

#### T2.516 Silkscreen over exposed copper and silk-to-silk clearance [S]
- Requirements: REQ_RUL_086, REQ_RUL_087
- Architecture: ARCH_DRC_004
- Depends on: T2.411, T2.416, T2.413
- Files: crates/ticad-drc/src/checks/silk.rs (new, from silk.rs),
  crates/ticad-drc/tests/silk_checks.rs (new)
- Do: Exists and parity-tested for silkscreen over copper. Move into `Check`s: silkscreen
  overlapping a mask opening or exposed copper; and silkscreen objects, reference designators
  included, closer than the silkscreen clearance.
- Tests: req_rul_086_silkscreen_over_mask_opening_or_exposed_copper_flagged;
  req_rul_087_silkscreen_objects_closer_than_clearance_flagged; kicad_agrees; corpus parity
  unchanged.
- Review focus: text is measured by its rendered shape, not its bounding box.

#### T2.517 Text size, stroke thickness and mirroring [S]
- Requirements: REQ_RUL_088, REQ_RUL_089
- Architecture: ARCH_DRC_004
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/text.rs (new), crates/ticad-drc/tests/text_checks.rs (new)
- Do: Add two checks: silkscreen or copper text whose height or stroke thickness is outside the
  rule's minimum and maximum; and text mirrored on a front layer or not mirrored on a back layer.
- Tests: req_rul_088_text_height_and_stroke_thickness_outside_limits_flagged;
  req_rul_089_mirrored_front_text_and_unmirrored_back_text_flagged; kicad_agrees on the fixtures.
- Review focus: hidden text is not checked; footprint text and free text both are.

#### T2.518 Unrouted connections, shorts and net ties [S]
- Requirements: REQ_RUL_103, REQ_RUL_105, REQ_RUL_106
- Architecture: ARCH_DRC_006, ARCH_CONN_001
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/connectivity.rs (new, from lib.rs),
  crates/ticad-drc/tests/connectivity_checks.rs (new)
- Do: Exists and parity-tested (unconnected items, shorting items, net ties). Move into `Check`s: every unrouted connection with its endpoints and the total count; every copper object that joins
  two nets, naming both nets and the object; and exemption of the designated pads and copper of a
  net-tie component.
- Tests: req_rul_103_each_unrouted_connection_reported_with_endpoints_and_total_count;
  req_rul_105_short_identifies_both_nets_and_shorting_object;
  req_rul_106_net_tie_pads_and_copper_exempt_from_short_check; kicad_agrees; corpus parity
  unchanged.
- Review focus: the total equals `unrouted`; one short is reported once.

#### T2.519 Dangling tracks and vias, unconnected pins [S]
- Requirements: REQ_RUL_107, REQ_RUL_108, REQ_RUL_109
- Architecture: ARCH_DRC_006
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/dangling.rs (new), crates/ticad-drc/tests/dangling.rs (new)
- Do: Add three checks on the connectivity graph: a track with an unconnected end; a via connected
  on fewer than two layers; a pad that belongs to a net and has no connection. A design rule can
  exempt the first two (stitching vias, wanted stubs).
- Tests: req_rul_107_track_with_unconnected_end_flagged_unless_exempt;
  req_rul_108_via_on_fewer_than_two_layers_flagged_unless_exempt;
  req_rul_109_netted_pad_without_connection_flagged; kicad_agrees on the fixtures.
- Review focus: a track ending in a fill of its own net is connected; a single-pad net is not an
  unconnected pin.

#### T2.520 Starved thermals and isolated copper islands [S]
- Requirements: REQ_RUL_098, REQ_RUL_099
- Architecture: ARCH_DRC_006
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/pour.rs (new, from lib.rs), crates/ticad-drc/tests/pour.rs
  (new)
- Do: Starved thermals exist and are parity-tested. Move into a `Check` (a pad whose thermal relief
  connects with fewer spokes than the minimum) and add the check for zone fill islands with no
  electrical connection.
- Tests: req_rul_098_pad_with_fewer_spokes_than_minimum_flagged;
  req_rul_099_unconnected_fill_island_flagged; kicad_agrees on both.
- Review focus: islands are tested as the filler's island removal tests them.

#### T2.521 Overlapping pad nets and footprint type consistency [S]
- Requirements: REQ_RUL_110, REQ_RUL_116
- Architecture: ARCH_DRC_006
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/footprint.rs (new), crates/ticad-drc/tests/footprint_checks.rs
  (new)
- Do: Add two checks: a pad that overlaps a pad of a different net within the same footprint (net
  ties exempt); and a footprint whose SMD or through-hole attribute does not match its pads.
- Tests: req_rul_110_overlapping_pads_of_different_nets_in_one_footprint_flagged;
  req_rul_116_footprint_attribute_not_matching_its_pads_flagged; kicad_agrees on the fixtures.
- Review focus: non-electrical and mixed-technology footprints follow a documented rule.

#### T2.522 Library footprint mismatch and missing library footprint [S]
- Requirements: REQ_RUL_113, REQ_RUL_114
- Architecture: ARCH_DRC_006
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/library.rs (new), crates/ticad-engine/src/library_compare.rs
  (new), crates/ticad-drc/tests/library_checks.rs (new)
- Do: Add two checks using the footprint libraries the engine already resolves for netlist import
  (`FootprintLibs`): a placed footprint whose pads, graphics or attributes differ from its library
  source (position, text positions and nets are not differences), and a placed footprint whose
  library source cannot be found. The engine computes the comparison on a job and passes it to the
  check as data, so `ticad-drc` reads no files. Stage 3's library synchronisation replaces the
  comparison function and keeps the checks.
- Tests: req_rul_113_footprint_differing_from_library_source_flagged_with_first_difference;
  req_rul_114_footprint_whose_library_source_is_missing_flagged;
  unmodified_corpus_footprints_not_flagged.
- Review focus: library files are read once per run and never on the UI thread; batch-only by
  default.

#### T2.523 Unresolved text variables [S]
- Requirements: REQ_RUL_117
- Architecture: ARCH_DRC_006
- Depends on: T2.411, T2.416
- Files: crates/ticad-drc/src/checks/text_vars.rs (new), crates/ticad-drc/tests/text_vars.rs (new)
- Do: Add the check that flags text containing a variable or field reference that does not resolve.
- Tests: req_rul_117_text_with_unresolved_variable_or_field_flagged;
  resolved_and_escaped_text_not_flagged; kicad_agrees on the fixture.
- Review focus: uses the stage 1 text-variable resolver, no second parser.

#### T2.524 Netlist parity and footprint net check [S]
- Requirements: REQ_RUL_112, REQ_BRD_212
- Architecture: ARCH_DRC_006, ARCH_IO_005
- Depends on: T2.411, T2.416, T2.405
- Files: crates/ticad-drc/src/checks/parity.rs (new), crates/ticad-engine/src/eco/parity.rs (new),
  crates/ticad-drc/tests/parity.rs (new)
- Do: Add the parity check against the last imported netlist: `plan_update` with neutral options
  gives the differences, reported as violations: missing, extra and duplicate components, pad net
  mismatches and attribute mismatches. Add the footprint net check: each pad without a net and each
  pad with an unexpected net on placed footprints. The engine computes the differences and hands
  them to the check as data.
- Tests: req_rul_112_missing_extra_duplicate_components_and_pad_net_and_attribute_mismatches_reported;
  req_brd_212_pad_without_net_and_pad_with_unexpected_net_reported;
  board_equal_to_netlist_reports_nothing.
- Review focus: board-only components are not "extra"; with no netlist imported the check reports
  that once, as information.

#### T2.525 Waivers: individual, per rule, persistent [S]
- Requirements: REQ_RUL_158, REQ_RUL_159, REQ_RUL_160
- Architecture: ARCH_DRC_008
- Depends on: T2.412, T2.400
- Files: crates/ticad-drc/src/waiver.rs (new), crates/ticad-edit/src/commands/waiver.rs (new),
  crates/ticad-engine/tests/waiver.rs (new)
- Do: Add `Waiver` (violation key, geometry hash of the items, comment, author, timestamp), stored
  in the board file as KiCad stores exclusions plus the extra fields. Commands `check.waive
  VIOLATION COMMENT` and `check.waive_rule RULE COMMENT` (every current violation of one design
  rule). A waived violation keeps its record in the state waived and does not count as an error.
  Waivers survive unrelated edits, save and reload.
- Tests: req_rul_158_waiver_stores_comment_author_and_timestamp_in_board;
  req_rul_159_all_violations_of_one_rule_waived_at_once;
  req_rul_160_waiver_kept_across_unrelated_edits_and_reload;
  board_with_waivers_keeps_exclusions_readable_by_kicad.
- Review focus: the author comes from the user's profile and may be empty; a waiver is a commit
  (undoable); the clock is injected.

#### T2.526 Marker store: stale clearing and deletion [S]
- Requirements: REQ_RUL_170, REQ_RUL_171
- Architecture: ARCH_DRC_008
- Depends on: T2.412, T2.400
- Files: crates/ticad-engine/src/markers.rs (new), crates/ticad-edit/src/commands/markers.rs (new),
  crates/ticad-engine/tests/markers.rs (new)
- Do: Hold violation markers as derived data on the snapshot, keyed by `ViolationKey`: each DRC run
  replaces the markers of the checks and regions it covered, so stale markers go and none
  accumulate. Add `check.clear_markers keep_waivers|remove_waivers`, which deletes all markers and
  keeps or removes waivers as asked.
- Tests: req_rul_170_stale_marker_cleared_when_drc_runs_again;
  req_rul_171_all_markers_deleted_keeping_or_removing_waivers; region_run_replaces_only_its_region.
- Review focus: markers are not board items and not undo steps; removing waivers is a commit.

#### T2.527 Violation markers on the canvas [S]
- Requirements: REQ_RUL_153
- Architecture: ARCH_DRC_008, ARCH_REND_004
- Depends on: T2.005, T2.003, T2.412
- Files: crates/ticad-edit/src/overlays/markers.rs (new), crates/ticad-edit/tests/marker_overlay.rs
  (new)
- Do: Draw each violation as an overlay marker at its measured location: a glyph by severity (error,
  warning, waived) of constant screen size and, for the selected marker, outlines of the offending
  objects and a dimension line between the closest points with the measured value. Selecting a
  marker puts it in the selection model, so panels follow.
- Tests: req_rul_153_marker_shows_offending_objects_and_measured_location_and_differs_by_severity
  (screenshot comparison; error and warning differ in shape);
  ten_thousand_markers_within_overlay_budget.
- Review focus: UIG-061, UIG-045, UIG-046 (constant 12 to 16 px glyph), UIG-133 (severity not by
  colour alone), UIG-027 (overlay tokens).

#### T2.528 DFM findings import and export [S]
- Requirements: REQ_OUT_188, REQ_OUT_189
- Architecture: ARCH_DRC_008
- Depends on: T2.412, T2.400
- Files: crates/ticad-drc/src/findings.rs (new), crates/ticad-edit/src/commands/findings.rs (new),
  docs/reference/findings.md (new), crates/ticad-engine/tests/findings.rs (new)
- Do: Add a documented JSON findings format (id, severity, title, description, layer, position or
  outline, source) with `check.import_findings FILE`, which shows external manufacturability
  findings as markers of type `external` that the user steps through, and `check.export_findings
  FILE`, which writes ticad's violations in the same format. Imported findings stay until cleared
  and are never mixed into ticad's own results.
- Tests: req_out_188_imported_findings_become_navigable_markers_at_their_positions;
  req_out_189_exported_findings_reimport_as_the_same_markers; malformed_file_rejected_with_reason.
- Review focus: a vendor-neutral format with no fabricator-specific fields; hostile input cannot
  panic.

#### T2.529 Output presets, none built in for manufacturers [S]
- Requirements: REQ_OUT_184, REQ_OUT_185
- Architecture: ARCH_OUT_001
- Depends on: T2.414
- Files: crates/ticad-fab/src/presets.rs (new), crates/ticad-edit/src/commands/fab_preset.rs (new),
  crates/ticad-fab/tests/presets.rs (new)
- Do: Add user-defined presets: `fab.preset_save NAME` writes the current output settings (formats,
  extensions, column layouts, every generator's settings) to a TOML file in the user's configuration
  or the project; `fab.preset_load NAME` and `fab.preset_list` use them. ticad ships generic
  defaults only.
- Tests: req_out_184_settings_saved_as_preset_and_loaded_give_identical_output;
  req_out_185_nothing_shipped_names_a_manufacturer (scans shipped presets, defaults and resources
  against a list of fabricator and assembler names).
- Review focus: nothing in code branches on a preset's name; a preset is a plain file the user can
  share.

#### T2.530 Per-file layer composition [S]
- Requirements: REQ_OUT_010
- Architecture: ARCH_OUT_001
- Depends on: T2.414
- Files: crates/ticad-fab/src/compose.rs (new), crates/ticad-fab/tests/compose.rs (new)
- Do: Add the layer set of an output file as a setting: any set of board layers plotted into one
  file, and a list of layers added to every file of an output (typically the outline). Generators
  receive the composed layer list per file.
- Tests: req_out_010_any_set_of_layers_combined_in_one_file;
  req_out_010_layer_added_to_every_output_file; default_composition_reproduces_current_files.
- Review focus: the draw order within a file is fixed and documented.

#### T2.531 Output origin and top-view coordinates [S]
- Requirements: REQ_OUT_025, REQ_UI_012
- Architecture: ARCH_OUT_001
- Depends on: T2.004, T2.414
- Files: crates/ticad-fab/src/origin.rs (new), crates/ticad-fab/tests/origin.rs (new),
  crates/ticad-edit/tests/output_view_flip.rs (new)
- Do: Add the origin setting read by drill and placement generators: absolute, or the board's
  user-placed drill and placement origin. All generators write coordinates in the top-view
  convention from the snapshot alone.
- Tests: req_out_025_drill_and_placement_coordinates_relative_to_absolute_and_to_user_origin;
  req_ui_012_outputs_byte_identical_with_view_flipped_and_unflipped (flip the view in editor state,
  export, compare).
- Review focus: generators cannot reach view state by type; the Y direction of each format is
  documented.

#### T2.532 Not-fitted components in data outputs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_001, ARCH_MODEL_005
- Depends on: T2.414
- Files: crates/ticad-fab/src/variant.rs (new), crates/ticad-fab/tests/variant.rs (new)
- Do: Add the output settings `variant NAME` and `not_fitted omit|flag`, and the one function
  `components_for_output(snapshot, settings)` that every component-data generator calls: components
  the selected variant marks not fitted are left out, or kept with a not-fitted flag. The stage 2
  generators (placement, BOM, Gerber X3) use it; the stage 4 generators (IPC-2581, ODB++) call the
  same function and add their own tagged tests.
  Groundwork for REQ_OUT_081 (stage 4), whose acceptance test is written there.
- Tests: not_fitted_component_omitted_from_placement_and_bom;
  not_fitted_component_flagged_when_selected; default_variant_output_unchanged.
- Review focus: variant field overrides are applied here too, so no generator reads raw component
  fields.

#### T2.533 Refill out-of-date zones before output [S]
- Requirements: REQ_OUT_015
- Architecture: ARCH_OUT_001, ARCH_ZONE_001
- Depends on: T2.414, T2.407
- Files: crates/ticad-engine/src/fab_refill.rs (new), crates/ticad-engine/tests/fab_refill.rs (new)
- Do: Make `fab.export` ask `out_of_date` first and refill those zones as part of the job, commit
  the new fills and generate from the refilled snapshot; with `refill=no` it generates as is and
  warns for each out-of-date zone.
- Tests: req_out_015_out_of_date_zone_refilled_before_outputs_are_generated (the copper file
  reflects the edit); refill_no_warns_and_leaves_fill; unfilled_zones_reported_not_filled.
- Review focus: all files come from one snapshot, never a mixture.
- Note: Departure from "commit the new fills" — by default `fab.export` keeps the refilled snapshot inside the export job without committing fill ops to the live board, because the MCP compat rule takes precedence (committing during `fab_export` alters subsequent `probe` output on the corpus).

#### T2.534 Gerber generator on the framework with zone fills as regions [M]
- Requirements: REQ_OUT_001, REQ_OUT_008
- Architecture: ARCH_OUT_002
- Depends on: T2.414, T2.413
- Files: crates/ticad-fab/src/gerber/mod.rs (new, from lib.rs),
  crates/ticad-fab/src/gerber/writer.rs (new), crates/ticad-fab/src/gerber/settings.rs (new),
  crates/ticad-fab/tests/gerber.rs (new)
- Do: Exists: X2 Gerber for copper, mask, paste, silkscreen and outline in the 4.6 millimetre
  format. Move it into a `Generator` whose settings structure has one field per option that later
  tasks implement, add documentation layers (fabrication, courtyard, user drawings) to what it
  plots, and write zone fills as regions (G36/G37), every layer in positive polarity with embedded
  apertures.
- Tests: req_out_001_each_copper_mask_paste_legend_outline_and_documentation_layer_exported_with_embedded_apertures
  (each file read back by `gerber_read`); req_out_008_zone_fill_written_as_region; raster comparison
  with KiCad on the corpus unchanged; default_output_byte_identical_to_before.
- Review focus: in 4.6 the integer coordinate equals the nanometre value; large layers are
  serialised by tile and joined in tile order.

#### T2.535 Excellon drill generator [S]
- Requirements: REQ_OUT_018, REQ_OUT_021
- Architecture: ARCH_OUT_003
- Depends on: T2.414, T2.415
- Files: crates/ticad-fab/src/drill/excellon.rs (new, from lib.rs),
  crates/ticad-fab/tests/excellon.rs (new)
- Do: Exists: plated and non-plated Excellon files. Move into a `Generator` reading the
  `DrillTable`, with settings for units (millimetre or inch), zero suppression and coordinate
  format, and for plated and non-plated holes in separate files or merged into one.
- Tests: req_out_018_excellon_in_each_unit_zero_suppression_and_coordinate_format (each read back to
  the same hole positions); req_out_021_plated_and_non_plated_holes_separate_or_merged;
  default_output_byte_identical_to_before.
- Review focus: tool numbers are the drill table's in every file; the header states the format.

#### T2.536 Drill report and back-drill data in drill tables [S]
- Requirements: REQ_OUT_027, REQ_OUT_032
- Architecture: ARCH_OUT_003
- Depends on: T2.414, T2.415
- Files: crates/ticad-fab/src/drill/report.rs (new), crates/ticad-fab/tests/drill_report.rs (new)
- Do: Add the drill report generator: a text and CSV table from the `DrillTable` listing for each
  tool the symbol, finished size, tolerance, plating, quantity and span, and for back-drilled holes
  the depth or stop layer.
- Tests: req_out_027_report_lists_symbol_finished_size_tolerance_plating_quantity_and_span_per_tool;
  req_out_032_backdrill_depth_or_stop_layer_listed_in_drill_table; report_is_deterministic.
- Review focus: numbers and units per UIG-124 and UIG-125, independent of locale.

#### T2.537 Placement file generator with columns and units [S]
- Requirements: REQ_OUT_066, REQ_OUT_067, REQ_OUT_068
- Architecture: ARCH_OUT_006
- Depends on: T2.414
- Files: crates/ticad-fab/src/placement.rs (new, from lib.rs and outputs.rs),
  crates/ticad-fab/tests/placement.rs (new)
- Do: Exists: `position_csv` and template-driven placement outputs, byte-compared with KiCad in CI.
  Move into a `Generator`: reference, value, footprint, X, Y, rotation and side as CSV and as
  fixed-column text; one file per side or both sides in one; columns selected and ordered by the
  user; millimetres or inches.
- Tests: req_out_066_placement_file_as_csv_and_fixed_column_per_side_and_combined;
  req_out_067_columns_selected_and_ordered_by_user; req_out_068_placement_in_millimetres_and_inches;
  CI pick-and-place parity still byte-identical.
- Review focus: today's `ticad.toml` outputs give the same bytes.

#### T2.538 Bill of materials generator with parameters and exclusion [S]
- Requirements: REQ_OUT_073, REQ_OUT_074, REQ_LIB_103
- Architecture: ARCH_OUT_006
- Depends on: T2.414
- Files: crates/ticad-fab/src/bom.rs (new, from outputs.rs), crates/ticad-fab/tests/bom.rs (new)
- Do: Exists: template-driven BOM with grouping, natural sorting and exclusion flags. Move into a
  `Generator` that first builds rows (the table other formats render) with user-defined columns,
  including any component parameter or field, grouping, sorting and filtering, leaving out
  components with exclude-from-BOM set, and then writes CSV.
- Tests: req_out_074_bom_with_user_defined_columns_grouping_sorting_and_filtering;
  req_out_073_component_with_exclude_from_bom_omitted;
  req_lib_103_component_parameters_included_as_bom_columns;
  existing_template_outputs_byte_identical.
- Review focus: rows are a pure function of snapshot and settings; quoting follows the existing
  `Quote` rules.

### Wave 3

#### T2.539 Hug-and-push routing mode [S]
- Requirements: REQ_RTE_006
- Architecture: ARCH_ROUTE_002
- Depends on: T2.469, T2.470
- Files: crates/ticad-route/src/hug.rs (new), crates/ticad-route/tests/hug.rs (new)
- Do: Add the conflict mode that first walks round obstacles, hugging existing copper at minimum
  clearance, and falls back to pushing only for the stretch where walking cannot complete the route.
- Tests: req_rte_006_route_hugs_copper_at_minimum_clearance_and_pushes_only_where_hugging_fails
  (obstacles unmoved in the first case, moved in the second, 0 violations in both).
- Review focus: built from `walk::around` and `shove::push` with no third algorithm; a step stays
  bounded.

#### T2.540 Live optimisation of the route being placed [S]
- Requirements: REQ_RTE_030
- Architecture: ARCH_ROUTE_002
- Depends on: T2.483, T2.408
- Files: crates/ticad-route/src/live_optimise.rs (new), crates/ticad-route/tests/live_optimise.rs
  (new)
- Do: After each accepted step, run the optimiser on the pending route only, at the effort level in
  `RouteSettings` (off, low, medium, high): shorten it, drop unnecessary corners and smooth it round
  obstacles, leaving fixed points (start, vias, the head) alone.
- Tests: req_rte_030_pending_route_shortened_and_corners_removed_at_each_effort_level;
  effort_off_leaves_route_as_drawn; step_time_bounded_at_high_effort.
- Review focus: committed copper of other routes is never touched; the terse tl replies of scripted
  routing do not change at the default effort used by agents.

#### T2.541 Via drag and multi-track drag [S]
- Requirements: REQ_RTE_080, REQ_RTE_081
- Architecture: ARCH_ROUTE_002
- Depends on: T2.485
- Files: crates/ticad-route/src/drag_multi.rs (new), crates/ticad-route/tests/drag_multi.rs (new)
- Do: Extend `drag` to a via (its attached tracks on every layer follow and other copper is shoved
  aside) and to two or more selected tracks dragged together, keeping their spacing, with shove.
- Tests: req_rte_080_via_dragged_with_attached_tracks_following_and_copper_shoved;
  req_rte_081_two_or_more_tracks_dragged_together_with_shove; 0_violations_after_each.
- Review focus: one commit; a via is never dragged off a layer transition it needs.

#### T2.542 Component move with attached tracks: stretch and re-route [S]
- Requirements: REQ_BRD_104, REQ_BRD_105, REQ_RTE_082
- Architecture: ARCH_ROUTE_002, ARCH_PLACE_001
- Depends on: T2.485, T2.438
- Files: crates/ticad-route/src/drag_component.rs (new), crates/ticad-route/tests/drag_component.rs
  (new)
- Do: Add the track handling of a component move to `edit.move` as `tracks leave|stretch|reroute`: *stretch* moves the track ends on the component's pads with it, re-angling only the last segments;
  *reroute* drags the attached lines with the router's drag, so the result is re-legalised against
  the rules.
- Tests: req_brd_104_tracks_stay_attached_by_stretching;
  req_brd_105_tracks_stay_attached_by_rerouting; req_rte_082_component_moved_with_tracks_relegalised
  (0 violations, same connectivity).
- Review focus: where re-routing fails for a track, it is left stretched and reported, never
  deleted.

#### T2.543 Reusable via structures [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_ROUTE_007
- Depends on: T2.475, T2.490
- Files: crates/ticad-route/src/via_structure.rs (new),
  crates/ticad-edit/src/commands/via_structure.rs (new), crates/ticad-route/tests/via_structure.rs
  (new)
- Do: Add the via structure: a named unit of a signal via or via pair with return-path vias, short
  tracks and anti-pad voids, defined once (`via.structure_define NAME` from a selection) and stored
  with the board. With `route.via structure=NAME` the route session places a single-via structure as
  one group on a layer change, checked as a whole. Groundwork for REQ_RTE_115 (stage 3): via-pair
  structures are stored here and placed by pair routing there, where the acceptance test is written.
- Tests: via_structure_with_return_vias_tracks_and_antipads_placed_as_one_unit_on_layer_change;
  structure_refused_whole_when_one_part_violates.
- Review focus: the placed structure is a group (stage 1) and is removed together; pair structures
  are stored now and used by pair routing in stage 3.

#### T2.545 Route tool on the canvas [M]
- Requirements: REQ_RTE_001, REQ_RTE_008, REQ_RTE_025
- Architecture: ARCH_ROUTE_001, ARCH_UI_006, ARCH_REND_004
- Depends on: T2.002, T2.005, T2.006, T2.468, T2.476, T2.471
- Files: crates/ticad-edit/src/tools/route.rs (new), crates/ticad-edit/src/overlays/route.rs (new),
  crates/ticad-edit/tests/route_tool.rs (new)
- Do: Implement the route tool on the tool framework: a click on a pad, via, track end or ratsnest
  line begins a session; each cursor move sends the position to the session on a preview copy as an
  interactive job and shows the returned preview; a click fixes the segment; the tool's keys invoke
  `route.next_mode`, `route.toggle_posture`, `route.via`, `route.undo`. The overlay draws the
  pending route, the clearance outline, the blocker with its reason when a step is rejected, the
  violation marks of ignore mode and the remaining ratsnest from the head.
- Tests: req_rte_001_canvas_route_from_pad_shows_rule_checked_live_preview (headless tool test: preview stops at an obstacle and names it);
  req_rte_008_one_shortcut_cycles_conflict_mode_during_route;
  req_rte_025_remaining_ratsnest_drawn_from_route_head (screenshot);
  canvas_route_equals_same_route_by_tl (identical boards).
- Review focus: UIG-055 to UIG-059 (one active tool, Escape, status hints, rejection shown with
  reason and furthest legal point); no session call on the UI thread beyond bounded queries
  (UIG-107); the tool issues registry commands only, so the result equals tl and MCP.

#### T2.546 Drag tool on the canvas [S]
- Requirements: REQ_RTE_078
- Architecture: ARCH_ROUTE_002, ARCH_UI_006
- Depends on: T2.002, T2.005, T2.485
- Files: crates/ticad-edit/src/tools/drag.rs (new), crates/ticad-edit/tests/drag_tool.rs (new)
- Do: Implement dragging of a track segment, corner or via on the canvas: press on the item, each
  cursor position calls `drag` on a preview copy as an interactive job, release commits through
  `route.drag`; a modifier chosen in the tool options selects free-angle mode.
- Tests: req_rte_078_canvas_drag_of_segment_previews_and_commits_with_shove;
  drag_cancelled_by_escape_leaves_board_unchanged; canvas_drag_equals_route_drag_command.
- Review focus: UIG-056, UIG-060 (offset readout while dragging), UIG-088 (no Alt with drag); only
  the latest cursor position's job survives.

#### T2.547 Drawing tool for graphics, outlines and zone outlines [M]
- Requirements: REQ_BRD_001, REQ_RTE_122
- Architecture: ARCH_EDIT_002, ARCH_ZONE_002, ARCH_UI_006
- Depends on: T2.002, T2.005, T2.425, T2.456
- Files: crates/ticad-edit/src/tools/draw.rs (new), crates/ticad-edit/tests/draw_tool.rs (new)
- Do: Implement one drawing tool with shape modes line, arc, circle, rectangle, polygon and Bezier,
  and a target: graphic on the active layer (the outline layer included), zone or rule area. Clicks
  add points with a live preview; finishing invokes the matching `draw.*`, `zone.add` or
  `zone.keepout` command with the collected coordinates.
- Tests: req_brd_001_outline_drawn_on_canvas_with_each_primitive;
  req_rte_122_zone_polygon_drawn_on_canvas_and_filled; canvas_drawing_equals_same_command_by_tl.
- Review focus: UIG-055 to UIG-058; coordinates typed in the command line are taken as points
  (UIG-083); previews are data, with no drawing code in the tool.

#### T2.548 Vertex and edge handles on the canvas [S]
- Requirements: REQ_BRD_004, REQ_RTE_126
- Architecture: ARCH_EDIT_002, ARCH_ZONE_002, ARCH_UI_006
- Depends on: T2.002, T2.005, T2.430
- Files: crates/ticad-edit/src/tools/vertex.rs (new), crates/ticad-edit/tests/vertex_tool.rs (new)
- Do: Show handles on the vertices and edge midpoints of a selected outline shape, zone, rule area
  or polygon; dragging a vertex or edge previews and then invokes `vertex.move` or `edge.move`;
  dragging an edge midpoint handle with the arc option invokes `edge.to_arc`; context commands add
  and delete vertices.
- Tests: req_brd_004_outline_vertices_and_edges_edited_interactively;
  req_rte_126_zone_vertex_dragged_on_canvas; handle_edit_equals_vertex_command.
- Review focus: handles are overlay glyphs of constant screen size (UIG-046); every handle action is
  also a command reachable without a pointer (UIG-002, UIG-003).

#### T2.549 Move tool: anchor point, one after another, optimal-position vector [M]
- Requirements: REQ_BRD_088, REQ_BRD_090, REQ_BRD_107
- Architecture: ARCH_PLACE_001, ARCH_UI_006, ARCH_REND_004
- Depends on: T2.002, T2.005, T2.006, T2.446, T2.438
- Files: crates/ticad-edit/src/tools/move_tool.rs (new),
  crates/ticad-edit/src/overlays/move_overlay.rs (new), crates/ticad-edit/tests/move_tool.rs (new)
- Do: Implement the move tool: drag a selection by a user-chosen anchor point (a snap point picked
  first, default the grab point); `edit.move_each` attaches each item of a multi-item selection to
  the cursor in turn within one command and one undo step; push and avoid modes call the placement
  resolver per cursor position as an interactive job. While a component moves, the overlay draws the
  optimal-position vector from it to the centroid of its connections' far ends.
- Tests: req_brd_088_selection_dragged_by_chosen_anchor_point;
  req_brd_090_items_moved_one_after_another_in_single_command;
  req_brd_107_vector_points_at_centroid_of_connections_while_moving (headless overlay data and a
  screenshot); tool_move_equals_edit_move_command.
- Review focus: UIG-060 (new outline, courtyard and offset readout while dragging); UIG-045 (the
  vector differs from ratsnest lines by pattern, not colour alone); centroid computation is bounded
  and off the UI thread for large nets.

#### T2.550 Place from the unplaced list and find by reference [S]
- Requirements: REQ_BRD_086, REQ_BRD_087
- Architecture: ARCH_PLACE_001, ARCH_UI_006
- Depends on: T2.002, T2.405, T2.438
- Files: crates/ticad-edit/src/tools/place.rs (new), crates/ticad-edit/src/commands/place_pick.rs
  (new), crates/ticad-edit/tests/place_tool.rs (new)
- Do: Add `place.unplaced`, which lists components not yet placed on the board and the footprint
  additions of a pending netlist plan, and `place.pick REF`, which attaches that component to the
  cursor in the move tool (for a pending addition, after applying that change). Add `place.find
  REF`, which finds a placed component by reference designator and attaches it to the cursor,
  bringing it to the cursor position.
- Tests: req_brd_086_component_from_unplaced_list_or_pending_netlist_change_attached_to_cursor;
  req_brd_087_component_found_by_reference_and_moved_to_cursor; unknown_reference_reported.
- Review focus: both work without a pointer by taking a position parameter (UIG-002, UIG-006);
  UIG-115 for the not-found case.

#### T2.551 Pin and gate swap [S]
- Requirements: REQ_LIB_161, REQ_LIB_162
- Architecture: ARCH_IO_005
- Depends on: T2.451, T2.405
- Files: crates/ticad-engine/src/eco/swap.rs (new), crates/ticad-edit/src/commands/swap.rs (new),
  crates/ticad-engine/tests/swap.rs (new)
- Do: Read swap groups (equivalent pins, equivalent gates) from the netlist or the footprint. Add
  `swap.pins PAD_A PAD_B` and `swap.gates REF GATE_A GATE_B`: allowed only within a swap group; the
  pads exchange nets, copper attached to those pads takes the new nets, and an entry is written to
  the back-annotation swap log. One commit.
- Tests: req_lib_161_equivalent_pins_swapped_and_copper_nets_updated;
  req_lib_162_equivalent_gates_swapped_and_copper_nets_updated; swap_outside_group_refused;
  swap_appears_in_back_annotation.
- Review focus: after a swap the board has no new short (attached copper is re-netted up to the next
  pad or junction, and what cannot be is reported); undo removes the log entry.

#### T2.552 Netlist change review panel [S]
- Requirements: REQ_LIB_154, REQ_RUL_205
- Architecture: ARCH_IO_005, ARCH_UI_010
- Depends on: T2.001, T2.006, T2.447
- Files: crates/ticad-ui/src/panels/eco_review.rs (new), crates/ticad-ui/tests/eco_review.rs (new)
- Do: Add the Netlist Changes panel: after `netlist.plan` it lists the proposed changes in a table
  (kind, reference, what changes, from, to) covering added, removed and replaced footprints and
  changed values, fields, nets and net classes, each row with an include check box, the update
  options above the table, and Apply Changes and Discard buttons that invoke `netlist.apply except
  IDS` or drop the plan. Selecting a row selects the component on the canvas. The same list is the
  text reply of `netlist.plan` for tl and MCP.
- Tests: req_lib_154_proposed_changes_listed_by_kind_for_review_before_apply (UI test with a netlist
  that produces every kind); req_rul_205_changes_presented_and_applied_only_on_accept (discard
  leaves the board byte-identical); unchecked_row_is_excluded.
- Review focus: a panel, not a dialog (UIG-089, UIG-090); table rules UIG-100 to UIG-103; labels
  UIG-118 to UIG-120; an empty plan shows a placeholder (UIG-103).

#### T2.553 Restore from the recovery journal on open and at start [S]
- Requirements: REQ_UI_181
- Architecture: ARCH_IO_006
- Depends on: T2.001, T2.006, T2.454
- Files: crates/ticad-ui/src/recovery.rs (new), crates/ticad-ui/tests/recovery.rs (new)
- Do: When a board is opened, or reopened at start, and a journal with records beyond the saved
  board exists (the previous session ended abnormally: crash, power loss or kill), replay it as a
  job and open the board in the restored state as unsaved changes, with the undo history of the
  replayed commits. A message bar above the canvas says that work up to the journal's last record
  time was restored, with the actions Compare With Saved Board and Discard Recovered Changes (which
  reopens the saved board and keeps the journal as a dated file until the next clean save). ticad
  started after an abnormal exit reopens the boards that had journals, whatever the
  reopen-previous-session setting. Headless open restores the same way, reports it in its reply, and
  takes `--no-recover`. The in-progress edit carried by the journal is resumed by T2.582.
- Tests: req_ui_181_board_restored_from_journal_on_next_open_after_abnormal_exit (a child process
  started by the test edits, is killed by its handle without saving, and is started again: the board
  equals the state at the last journal record and the message bar is shown);
  req_ui_181_restored_at_start_without_open_command; no_restore_and_no_message_after_clean_exit;
  discard_reopens_saved_board_and_keeps_journal_file; recovered_commits_can_be_undone.
- Review focus: UIG-113 and UIG-114 (inline message with actions, no modal dialog); replay runs off
  the UI thread with progress; a journal that cannot be applied is reported with its path and never
  deleted; the test stops only the child process it started, by handle.

#### T2.554 Version history panel [S]
- Requirements: REQ_UI_184
- Architecture: ARCH_IO_006, ARCH_UI_010
- Depends on: T2.001, T2.455
- Files: crates/ticad-ui/src/panels/history_versions.rs (new),
  crates/ticad-ui/tests/history_versions.rs (new)
- Do: Add the Versions panel: a table of the local history sorted by timestamp (time, kind save or
  autosave, size, change summary against the previous version), filterable, with Restore Version
  invoking `file.history_restore` and Show Differences listing the changed items.
- Tests: req_ui_184_history_browsed_by_timestamp_in_panel (UI test: three saves listed newest first,
  filter by date); restore_button_invokes_command; empty_history_shows_placeholder.
- Review focus: UIG-021 (panel title, toggle, palette command), UIG-100 to UIG-103; timestamps in
  the user's locale format, sorting by the stored time.

#### T2.555 External file change detection [S]
- Requirements: REQ_UI_213
- Architecture: ARCH_IO_006
- Depends on: T2.001, T2.006, T2.455
- Files: crates/ticad-ui/src/live.rs, crates/ticad-project/src/watch.rs (new),
  crates/ticad-ui/tests/file_change.rs (new)
- Do: Exists in part: `Live::watch` reloads the board when it changes on disk and there are no local
  edits. Move the watcher to a service thread in `ticad-project` emitting `FileChanged`, and on a
  change to the open board file always offer: a message bar with Reload and Keep My Version, and,
  when there are unsaved edits, the warning that reloading discards them (it goes through
  `file.revert`, so it can be undone). ticad's own saves do not trigger it.
- Tests: req_ui_213_reload_offered_when_board_file_changes_on_disk; own_save_does_not_trigger_offer;
  keep_my_version_then_save_warns_before_overwriting.
- Review focus: UIG-113, UIG-114; the watch-mode indicator of UIG-024 still works; no polling on the
  UI thread.

#### T2.556 Waiver review list, reversal and invalidation [S]
- Requirements: REQ_RUL_161, REQ_RUL_162, REQ_RUL_163
- Architecture: ARCH_DRC_008
- Depends on: T2.525, T2.526
- Files: crates/ticad-drc/src/waiver_state.rs (new), crates/ticad-edit/src/commands/waiver_review.rs
  (new), crates/ticad-engine/tests/waiver_state.rs (new)
- Do: Add `check.waivers`, which lists waived violations separately from open ones with comment,
  author, time and state; `check.unwaive VIOLATION`, which reverses a waiver; and invalidation: on
  each run a waiver whose stored geometry hash no longer matches its items is marked invalidated,
  and its violation is reported as open again with the old comment shown. The list is exposed as
  data for the violation browser.
- Tests: req_rul_161_waived_violations_listed_separately;
  req_rul_162_waiver_reversed_and_violation_open_again;
  req_rul_163_waiver_invalidated_when_waived_geometry_changes_and_kept_when_other_geometry_changes.
- Review focus: "materially" is defined and documented (the items' shapes, positions relative to
  each other and layers; a rigid move of both together keeps the waiver); an invalidated waiver is
  shown, never silently dropped.

#### T2.557 DRC reports in text, HTML and JSON [S]
- Requirements: REQ_RUL_166
- Architecture: ARCH_DRC_008
- Depends on: T2.525, T2.524, T2.518, T2.494
- Files: crates/ticad-drc/src/report.rs (new), crates/ticad-edit/src/commands/check_report.rs (new),
  crates/ticad-drc/tests/report.rs (new)
- Do: Add `report(results, format)` for text, HTML and JSON, each with the sections violations (by
  severity), waivers, unconnected items, parity items and a rule set summary (the rules in force and
  the check configuration). Command `check.report FILE [format]`. The text form extends today's
  `ticad drc` report without changing its existing lines.
- Tests: req_rul_166_report_in_text_html_and_json_with_violations_waivers_unconnected_parity_and_rule_summary
  (the JSON validates against a schema in the test; the three formats list the same items);
  report_is_deterministic.
- Review focus: HTML is one self-contained file with no network references and all text escaped;
  values per UIG-124 to UIG-126.

#### T2.558 Incremental online DRC [M]
- Requirements: REQ_RUL_150
- Architecture: ARCH_DRC_001, ARCH_CORE_003, ARCH_GEOM_002
- Depends on: T2.411, T2.526, T2.494
- Files: crates/ticad-engine/src/pipeline/drc.rs (exists from stage 1: extend),
  crates/ticad-engine/tests/online_drc.rs (new), crates/ticad-engine/tests/incremental_drc.rs
- Do: Exists: stage 1 made the incremental DRC a pipeline stage that re-checks dirty rectangles,
  keeps the tiles whose inputs did not change when a run is superseded, and publishes the violation
  list (T1.135). Extend that stage, not a second one: it runs the checks of the check registry that
  are enabled for online use over the tiles under the commit's dirty rectangles and the nets touched
  (per-net checks), and replaces the markers of those tiles in the marker store. Add a timing test
  on the reference scale board with 50,000 tracks.
- Tests: req_rul_150_edit_checked_and_violations_shown_within_200_ms_on_50000_tracks (time from
  commit to markers published; run on the performance machine under the stage 1 quiet-machine wait
  and recorded, with a relaxed bound in CI); online_result_equals_batch_result_after_every_edit
  (random edit sequence); superseded_run_never_publishes_stale_markers.
- Review focus: equality with batch DRC is the main test; no check runs on the UI or commit thread;
  determinism at any thread count.

#### T2.559 Gerber X2 attributes and net attributes selectable [S]
- Requirements: REQ_OUT_002, REQ_OUT_003
- Architecture: ARCH_OUT_002
- Depends on: T2.534
- Files: crates/ticad-fab/src/gerber/attrs.rs (new), crates/ticad-fab/tests/gerber_attrs.rs (new)
- Do: X2 attributes are always written today. Add the settings `x2 on|off` (file attributes and
  aperture attributes, or plain RS-274X with the same information in comments) and `net_attributes
  on|off` (net, pin and component object attributes on copper layers).
- Tests: req_out_002_gerber_written_with_and_without_x2_file_and_aperture_attributes;
  req_out_003_copper_layers_with_and_without_net_pin_and_component_attributes;
  image_identical_in_all_four_combinations (rasterised).
- Review focus: attribute values are escaped per the Gerber specification; the default equals
  today's output.

#### T2.560 Gerber X3 component files [S]
- Requirements: REQ_OUT_004
- Architecture: ARCH_OUT_002
- Depends on: T2.534, T2.532
- Files: crates/ticad-fab/src/gerber/x3.rs (new), crates/ticad-fab/tests/gerber_x3.rs (new)
- Do: Add the component-layer generator: one Gerber X3 file per board side with, for each component
  from `components_for_output`, reference, location, rotation, footprint, value, manufacturer part
  data from the component's fields, and pin positions with pin numbers and nets.
  Groundwork for REQ_OUT_081 (stage 4), whose acceptance test is written there.
- Tests: req_out_004_x3_component_file_per_side_with_reference_location_rotation_footprint_value_part_data_and_pins;
  not_fitted_component_omitted_from_x3.
- Review focus: follows the published Gerber layer format specification for component layers; part
  data columns are fields the user maps, with no supplier named.

#### T2.561 Gerber job file [S]
- Requirements: REQ_OUT_005
- Architecture: ARCH_OUT_002
- Depends on: T2.534
- Files: crates/ticad-fab/src/gerber/job.rs (new), crates/ticad-fab/tests/gerber_job.rs (new)
- Do: Add the Gerber job file generator: JSON listing every file generated in the run with its
  function and polarity, and the board size, layer count, finish, layer stack and design rule
  summary (minimum track, clearance, annular ring, drill), written after the other generators of the
  run from their `OutputSink` entries.
- Tests: req_out_005_job_file_lists_every_generated_file_with_function_and_polarity_and_board_data;
  job_file_is_valid_json_and_deterministic.
- Review focus: follows the published job file specification; the date is the stored board date, not
  the clock, so output is reproducible.

#### T2.562 Gerber units, coordinate precision and aperture macros [S]
- Requirements: REQ_OUT_006, REQ_OUT_007, REQ_OUT_009
- Architecture: ARCH_OUT_002
- Depends on: T2.534
- Files: crates/ticad-fab/src/gerber/format.rs (new), crates/ticad-fab/tests/gerber_format.rs (new)
- Do: Add the settings units (millimetre or inch), integer and decimal digits (default 4.6 in
  millimetres), and aperture macros on or off; with macros off, shapes that would need a macro
  (rounded rectangles, rotated and custom pads) are written as regions.
- Tests: req_out_006_gerber_in_millimetres_and_inches;
  req_out_007_coordinate_digits_as_selected_with_4_6_default;
  req_out_009_gerber_with_and_without_aperture_macros; same_image_in_every_setting (rasterised,
  within the precision chosen).
- Review focus: rounding is to nearest with a fixed tie rule; a format too small for the board is
  refused, not truncated.

#### T2.563 Gerber file extension convention [S]
- Requirements: REQ_OUT_011
- Architecture: ARCH_OUT_002
- Depends on: T2.534
- Files: crates/ticad-fab/src/gerber/naming.rs (new), crates/ticad-fab/tests/gerber_naming.rs (new)
- Do: Add the naming setting: Protel-style extensions (.GTL, .GBL, .GTS, .GTO, .GKO, .G1 and so on)
  or the standard `.gbr` with the layer function in the name, plus a user pattern with placeholders
  for board name and layer.
- Tests: req_out_011_layer_files_named_with_protel_or_standard_extensions;
  names_unique_for_32_copper_layers.
- Review focus: the job file and reports list the names actually written.

#### T2.564 Mask, legend, via and hole plot options; single-layer boards [S]
- Requirements: REQ_OUT_012, REQ_OUT_013, REQ_OUT_014, REQ_BRD_059
- Architecture: ARCH_OUT_002
- Depends on: T2.534, T2.423
- Files: crates/ticad-fab/src/gerber/options.rs (new), crates/ticad-fab/tests/gerber_options.rs
  (new)
- Do: Add the settings: subtract solder mask openings from legend layers or not; include or exclude
  vias and non-plated holes per plotted layer; and vias on mask layers opened or covered according
  to the tenting setting of the board and of each via. Make sure a board with one copper layer gives
  correct mask and silkscreen files for both sides (through-hole pads open on the side without
  copper; nothing assumes two copper layers).
- Tests: req_out_012_legend_plotted_with_and_without_mask_subtraction;
  req_out_013_vias_and_non_plated_holes_included_or_excluded_per_layer;
  req_out_014_vias_on_mask_layers_follow_tenting_setting;
  req_brd_059_single_copper_layer_board_gives_correct_mask_and_silkscreen_outputs.
- Review focus: mask subtraction uses `ticad-rules::openings`; compared with KiCad's plot of a
  single-layer corpus or fixture board by raster.

#### T2.565 Drill files per span and back-drill data [S]
- Requirements: REQ_OUT_020, REQ_OUT_031
- Architecture: ARCH_OUT_003
- Depends on: T2.535
- Files: crates/ticad-fab/src/drill/spans.rs (new), crates/ticad-fab/tests/drill_spans.rs (new)
- Do: Group the `DrillTable` by span and write one drill file for each: through, each blind and
  buried span, micro vias, and back-drilled holes, named by their layer pair. In back-drill files
  write the depth or the stop layer of each hole (as the tool's depth and in a header comment naming
  the must-not-cut layer).
- Tests: req_out_020_separate_drill_file_for_each_span;
  req_out_031_backdrill_depth_or_stop_layer_written_in_drill_file; two_layer_board_output_unchanged.
- Review focus: no hole appears in two files; span names agree with the drill report and the job
  file.

#### T2.566 Slot output mode and NC route file [S]
- Requirements: REQ_OUT_023, REQ_OUT_024
- Architecture: ARCH_OUT_003
- Depends on: T2.535, T2.427
- Files: crates/ticad-fab/src/drill/route.rs (new), crates/ticad-fab/tests/drill_route.rs (new)
- Do: Add the slot setting: oval holes and slots written as routed paths (G00, M15, G01, M16) or as
  G85 drilled slots. Add the NC route generator: the outline and internal cut-outs of every board
  body as a route file with the tool diameter as a setting and arcs as G02 and G03.
- Tests: req_out_023_oval_holes_as_routed_paths_or_g85_slots;
  req_out_024_outline_and_cutouts_exported_as_nc_route_file (read back, the path matches the outline
  within tolerance).
- Review focus: tool compensation side is stated (path on the outline, or offset by the tool radius,
  as a setting); several bodies handled.

#### T2.567 Gerber X2 drill files [S]
- Requirements: REQ_OUT_019
- Architecture: ARCH_OUT_003
- Depends on: T2.534, T2.415
- Files: crates/ticad-fab/src/drill/gerber_drill.rs (new), crates/ticad-fab/tests/gerber_drill.rs
  (new)
- Do: Add the generator that writes drill and route data as Gerber X2 files from the `DrillTable`,
  one per span and plating, with the file function and the aperture attributes for plated,
  non-plated, via, component and back-drill holes.
- Tests: req_out_019_drill_and_route_data_as_gerber_x2_with_plated_non_plated_via_component_and_backdrill_attributes;
  hole_positions_equal_excellon_output.
- Review focus: attribute names per the Gerber specification; slots written as draws with a round
  aperture.

#### T2.568 Drill map as a Gerber layer [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_003
- Depends on: T2.534, T2.415
- Files: crates/ticad-fab/src/drill/map.rs (new), crates/ticad-fab/tests/drill_map.rs (new)
- Do: Add the drill map generator: the board outline, a symbol per tool size at each hole and a
  legend table from the `DrillTable`, built once as a list of vector primitives and written as a
  Gerber file through the Gerber writer. Groundwork for REQ_OUT_026 (stage 4): the PDF, DXF and SVG
  forms are written there from the same primitive list by the plot back-ends, so no second PDF, DXF
  or SVG writer is built here.
- Tests: drill_map_gerber_marks_each_hole_with_symbol_per_tool (read back with the Gerber reader;
  the symbol count equals the hole count); symbols_match_drill_report.
- Review focus: symbols distinguishable in monochrome; the primitive list is public so the stage 4
  plotters can draw it; output deterministic.

#### T2.569 Placement rotation convention, side handling and filters [S]
- Requirements: REQ_OUT_069, REQ_OUT_070, REQ_OUT_071, REQ_OUT_072
- Architecture: ARCH_OUT_006
- Depends on: T2.537, T2.531
- Files: crates/ticad-fab/src/placement_options.rs (new),
  crates/ticad-fab/tests/placement_options.rs (new)
- Do: Add the placement settings: the rotation convention (counter-clockwise or clockwise positive;
  bottom-side rotation as seen from the top or from the bottom; an offset per footprint from a user
  table); the X coordinate of bottom-side components negated or unchanged; filters to exclude
  through-hole components and components with no pad, or to limit to surface-mount components; and
  omission of components whose exclude-from-placement attribute is set.
- Tests: req_out_069_rotation_written_in_each_selectable_convention;
  req_out_070_bottom_side_x_negated_or_unchanged;
  req_out_071_through_hole_and_padless_components_filtered_or_smd_only;
  req_out_072_component_excluded_from_placement_files_omitted; KiCad parity in CI unchanged with
  default settings.
- Review focus: conventions are named for what they do, not after a tool or an assembler; rotation
  offsets are a user table, none shipped.

#### T2.570 BOM in CSV, XLSX and HTML [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_006
- Depends on: T2.538
- Files: crates/ticad-fab/src/bom_formats.rs (new), crates/ticad-fab/tests/bom_formats.rs (new)
- Do: Render the BOM rows in three formats: CSV (exists), XLSX (a minimal writer: one sheet, typed
  cells, a zip with fixed timestamps) and HTML (one self-contained file with a sortable table).
  Groundwork for REQ_OUT_075 (stage 4): the PDF form is written there by the plot back-end from the
  same rows, so no PDF writer is built here.
- Tests: bom_written_as_csv_xlsx_and_html_with_the_same_rows (XLSX read back in the test by a small
  reader; row and cell counts equal); every_format_is_byte_deterministic.
- Review focus: text escaped in every format (cells starting with `=` are written as text in CSV and
  XLSX); no external files or network references in the HTML.

#### T2.571 Interactive HTML assembly guide [S]
- Requirements: REQ_OUT_091
- Architecture: ARCH_OUT_006
- Depends on: T2.538, T2.532
- Files: crates/ticad-fab/src/assembly_html.rs (new), crates/ticad-fab/resources/assembly.js (new),
  crates/ticad-fab/tests/assembly_html.rs (new)
- Do: Add the assembly guide generator: one self-contained HTML file with the BOM table beside
  drawings of the front and back of the board (outline, pads, silkscreen, component outlines as
  inline SVG); choosing a BOM line highlights its components on the board and choosing a component
  highlights its line.
- Tests: req_out_091_html_guide_highlights_each_bom_line_on_board (the test parses the file: every
  BOM row lists the SVG element IDs of its components, and every component element exists);
  file_has_no_external_references; guide_is_deterministic.
- Review focus: no network access, no fetched script, no tracking; usable from the keyboard;
  highlight is not by colour alone.

#### T2.572 Pluggable neutral-format exporters [S]
- Requirements: REQ_OUT_041
- Architecture: ARCH_OUT_001, ARCH_API_005
- Depends on: T2.414, T2.532
- Files: crates/ticad-fab/src/plugin_export.rs (new), crates/ticad-fab/tests/plugin_export.rs (new)
- Do: Let a user-installed exporter register as a `Generator`: a Python plugin (through the stage 1
  embedding) or an external program declared in `ticad.toml` receives the neutral component, pin and
  net data (components with fields and placement, pins with pad and net, nets with members) as a
  documented JSON document and writes its file through the sink. `fab.exporters` lists what is
  installed; an output definition selects one by ID.
- Tests: req_out_041_installed_exporter_selected_by_user_writes_component_pin_and_net_data (a test
  exporter in Python and one as an external program);
  exporter_failure_reported_and_other_outputs_still_written.
- Review focus: an exporter runs on a script or service thread, never a pool worker or the UI
  thread; it receives data only, with no write access to the board; none is bundled for a named
  vendor format.

#### T2.581 In-progress edits in the recovery journal [S]
- Requirements: REQ_UI_180
- Architecture: ARCH_IO_006, ARCH_UI_006
- Depends on: T2.002, T2.408, T2.454
- Files: crates/ticad-edit/src/tool_state.rs (new), crates/ticad-route/src/session_state.rs (new),
  crates/ticad-edit/tests/tool_state.rs (new)
- Do: Make an edit in progress durable. Add `Tool::persist() -> Option<ToolState>` and
  `Tool::resume(ToolState, &Snapshot)` to the tool framework, where `ToolState` is plain
  serialisable data naming objects by UUID: for a route session its start, fixed segments and vias,
  settings and head; for the drawing tool its placed points; for a move or drag its items, anchor
  and current offset; for a tl or MCP route session the same route state. Whenever the active tool's
  state changes, a tool-state record that supersedes the previous one is sent to the journal writer,
  at most 1 second after the change (pointer-move previews are not state; a fixed segment, a placed
  point or a changed option is); committing or cancelling the tool writes an empty tool-state
  record. Building the record is a bounded copy on the UI thread; encoding and writing are on the
  journal writer's thread.
- Tests: req_ui_180_partly_routed_track_in_journal_within_1_second (route three segments and a via
  without committing: within 1 s of each fixed step the journal's last tool-state record holds
  exactly those steps; the board file is untouched);
  tool_state_round_trips_for_route_draw_move_and_drag; tool_state_cleared_on_commit_and_on_cancel;
  persist_costs_under_budget_on_ui_thread.
- Review focus: UIG-107 (no encoding or I/O on the UI thread); state refers to objects by UUID and
  survives replay of commits written before it; one record supersedes, the journal does not grow per
  pointer event.

### Wave 4

#### T2.573 Automatic pin and gate swap optimisation [S]
- Requirements: REQ_BRD_190
- Architecture: ARCH_IO_005
- Depends on: T2.551
- Files: crates/ticad-engine/src/eco/swap_optimise.rs (new),
  crates/ticad-edit/src/commands/swap_optimise.rs (new), crates/ticad-engine/tests/swap_optimise.rs
  (new)
- Do: Add `swap.optimise [selection|all]`: a search over legal pin and gate swaps of the chosen
  components that shortens the total ratsnest length (greedy improvement with a bounded number of
  passes), run as a foreground job on a branch and landed as one commit with every swap in the
  back-annotation log. Pads with routed copper are left alone unless `routed=yes`.
- Tests: req_brd_190_equivalent_pins_and_gates_swapped_automatically_and_ratsnest_shorter (a fixture
  with crossed connections ends uncrossed; total length strictly lower);
  result_identical_at_1_and_8_threads; cancelled_run_changes_nothing.
- Review focus: only swaps within swap groups; deterministic tie-breaking; the reply states the
  length before and after and the number of swaps.

#### T2.574 Headless DRC command and exit code [S]
- Requirements: REQ_RUL_167, REQ_RUL_168
- Architecture: ARCH_API_007, ARCH_DRC_008
- Depends on: T2.557, T2.496, T2.460, T2.524
- Files: apps/ticad/src/drc_cmd.rs (new), apps/ticad/src/main.rs, apps/ticad/tests/drc_cli.rs (new)
- Do: `ticad drc` exists and prints a text report. Add the options `--severity error|warning|all`,
  `--refill` (refill zones first), `--parity` (run the netlist parity checks), `--format
  text|html|json`, `--output FILE` and `--threads N`, all mapped onto the registry commands; exit
  code 0 when no violation of the selected severities remains (waived ones do not count), 1 when
  some remain, 2 for a usage or file error.
- Tests: req_rul_167_headless_drc_with_severities_refill_and_parity_writes_report;
  req_rul_168_non_zero_exit_code_when_violations_remain_and_zero_when_clean_or_waived;
  existing_invocation_prints_the_same_report.
- Review focus: the default invocation's output is unchanged (CI and scripts parse it); exit codes
  are documented in `--help`.

#### T2.575 Batch DRC performance on 100,000 objects [S]
- Requirements: REQ_RUL_151
- Architecture: ARCH_DRC_001, ARCH_CORE_010
- Depends on: T2.496, T2.497, T2.498, T2.499, T2.518, T2.505, T2.516
- Files: crates/ticad-drc/tests/perf_batch.rs (new), crates/ticad-drc/src/check.rs (tile size and
  scheduling only)
- Do: Add the timing test: a full batch DRC with the default batch checks on the reference scale
  board of 100,000 objects, through the scaling harness, and tune what the measurement shows to be
  slow (tile size, the order of checks, per-net fan-out of the copper-shape check, index reuse
  between checks) without changing any result.
- Tests: req_rul_151_batch_drc_of_100000_objects_within_10_seconds (measured on the performance
  machine and recorded by the gate; CI checks that results are identical and that time is within a
  relaxed bound); results_identical_before_and_after_tuning.
- Review focus: no check is dropped or weakened to meet the time; results identical at any thread
  count; the timed run on the performance machine goes under the stage 1 quiet-machine wait, is not
  void, and touches no other process.

#### T2.576 KiCad parity in CI for the new checks [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_001
- Depends on: T2.497, T2.498, T2.499, T2.504, T2.506, T2.507, T2.509, T2.512, T2.514, T2.516,
  T2.517, T2.518, T2.519, T2.520, T2.521, T2.523, T2.501
- Files: scripts/compare-drc.py, .github/workflows/ci.yml, tests/req_checks.toml
- Do: Extend the item-level DRC comparison with kicad-cli to every violation type that KiCad also
  reports and part B added or moved, with an explicit table mapping ticad check IDs to KiCad's types
  and a short list of documented, deliberate differences. Run it in CI on the corpus and on the
  fixture boards.
- Tests: drc_parity_covers_every_mapped_check (the script fails if a mapped type has no board that
  exercises it); ci_parity_step_green_on_corpus_and_fixtures.
- Review focus: a difference is fixed or documented with its reason, never silently filtered; checks
  KiCad lacks are listed as such.

#### T2.577 Remove the legacy check and output wrappers [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_001, ARCH_OUT_001
- Depends on: T2.497, T2.498, T2.499, T2.504, T2.507, T2.520, T2.518, T2.516, T2.534, T2.535,
  T2.537, T2.538
- Files: crates/ticad-drc/src/checks/legacy.rs (delete), crates/ticad-drc/src/lib.rs,
  crates/ticad-fab/src/legacy.rs (delete), crates/ticad-fab/src/lib.rs
- Do: Every wrapped check and output writer now has its own module. Delete the wrappers and the old
  functions they called, keep the public function names that other crates and the CI scripts use as
  thin calls into the registry, and confirm that nothing changed.
- Tests: violation_lists_identical_before_and_after_on_corpus;
  fab_bytes_identical_before_and_after_on_corpus; no_check_registered_twice.
- Review focus: nothing is left of the sequential call list; `ticad-drc/src/lib.rs` and
  `ticad-fab/src/lib.rs` are module lists and re-exports only.

#### T2.578 Command specifications, menus and options for part B [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.545, T2.549, T2.547, T2.548, T2.546, T2.550, T2.552, T2.554, T2.557, T2.556,
  T2.572, T2.542, T2.551
- Files: crates/ticad-edit/src/commands/menus_part_b.rs (new),
  crates/ticad-edit/tests/specs_part_b.rs (new)
- Do: Go through every command part B registered and complete its registry entry: title,
  one-sentence description, keywords, menu location in the fixed menus (Edit, Place, Route, Inspect,
  Tools, File), icon name, default binding where the ticad preset has one, and the disabled reason.
  Expose the route, drag, move and draw tools' parameters as tool options data for the tool options
  bar. Add each released ID to the released-ID list.
- Tests: every_part_b_command_passes_registry_lint;
  every_part_b_command_has_menu_location_and_description;
  every_part_b_command_runs_through_tl_and_mcp (generated parity run over the whole list with
  fixture parameters); route_tool_options_listed_for_options_bar.
- Review focus: UIG-008 (menus), UIG-063, UIG-064, UIG-067, UIG-118 to UIG-120 (title case, verb
  first, ellipsis only where more input is needed), UIG-012 (routing options present: width, via
  size, layer pair, conflict mode, corner style).

#### T2.582 Crash-proof editing: resume the edit in progress, with forced-kill tests [M]
- Requirements: REQ_UI_180, REQ_UI_181
- Architecture: ARCH_IO_006, ARCH_UI_006, ARCH_CORE_010
- Depends on: T2.545, T2.547, T2.549, T2.553, T2.581
- Files: crates/ticad-ui/src/recovery_resume.rs (new), apps/ticad/tests/kill_recovery.rs (new),
  crates/ticad-testkit/src/kill.rs (new), scripts/kill_recovery_soak.sh (new)
- Do: After the journal's commits are replayed, resume the edit that was in progress: the last
  tool-state record re-activates its tool through `Tool::resume` on the restored board (a partly
  routed track is back as the active route with its fixed segments and settings, ready for the next
  click; a drawing or a move likewise), the message bar names it, and Escape cancels it as usual. A
  tool state that no longer applies (its objects are gone) is dropped with a message and the board
  is still restored. Headless sessions resume a tl or MCP route session the same way, so an agent's
  `route_to` can continue. Add the forced-kill test kit: start ticad as a child process (GUI on
  lavapipe and headless), drive a scripted session that logs each action with its time to a side
  channel, send SIGKILL to that child at a chosen or random instant, start it again and compare.
- Tests: req_ui_180_req_ui_181_kill_9_mid_route_loses_nothing_older_than_1_second (the child is
  killed while routing, between and during steps, at 200 seeded instants: after restart every commit
  and every fixed route step logged more than 1 s before the kill is present, the route is active
  again, and the board file on disk is unchanged from the last save);
  req_ui_181_edit_in_progress_resumed_for_route_draw_and_move;
  kill_during_save_leaves_old_or_new_board_never_a_partial_file;
  kill_during_journal_compaction_loses_nothing; kill_during_replay_then_restart_restores_again;
  headless_tl_route_session_resumed_after_kill; soak_script_runs_1000_kills_without_loss (run at the
  gate, not in CI).
- Review focus: the test kills only the child it started, by handle, never by name or pattern; times
  come from the side channel and the journal, not from sleeps; power loss is argued from fsync
  ordering (data, then rename, then directory) and reviewed line by line, since it cannot be tested
  directly; the 1 s bound holds while a full DRC and zone fill saturate the pool.

### Wave 5

#### T2.579 Gate scenario: one board laid out by GUI, tl and MCP [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_001, ARCH_UI_003
- Depends on: T2.001, T2.002, T2.003, T2.004, T2.005, T2.006, T2.578, T2.574, T2.577, T2.545,
  T2.549, T2.547, T2.461, T2.558, T2.564, T2.565, T2.569
- Files: tests/scenario/stage2_layout.rs (new), tests/scenario/stage2_layout.tl (new),
  tests/scenario/stage2_layout.mcp.json (new), tests/scenario/README.md (new), tests/req_checks.toml
- Do: Write the stage 2 gate scenario. Take a small corpus board's netlist and footprints and lay
  the board out from nothing, three times: (1) in the real application, headless on lavapipe,
  through the UI test harness, using canvas tools and menu commands as a person would (draw the
  outline, set the stack, import the netlist and accept the changes, place by the move tool with
  alignment, draw a ground zone, route every connection with the route tool in walkaround and shove
  modes with layer changes, fill, run DRC, export fabrication files); (2) by one tl script; (3) by
  MCP tool calls. The three use the same commands with the same parameters. Assert that the three
  saved boards are byte-identical, that each has 0 unrouted connections and 0 DRC errors in ticad
  and in kicad-cli, and that the three sets of fabrication files are byte-identical. The scenario
  copies its inputs to a temporary directory.
- Tests: scenario_gui_tl_and_mcp_give_identical_boards;
  scenario_board_has_0_unrouted_and_0_drc_errors; scenario_board_passes_kicad_drc;
  scenario_fab_outputs_identical_three_ways; scenario_gui_run_stays_within_input_latency_budget
  (latency probe attached, reported).
- Review focus: the GUI run goes through real tool input events and not through `Registry::invoke`
  shortcuts (the Console echo of the GUI run, UIG-066, must equal the tl script line for line); no
  corpus file is modified; the run is deterministic and needs no network and no GPU beyond lavapipe.

#### T2.580 Part B requirement-test audit [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: T2.578, T2.575, T2.576, T2.573, T2.574, T2.577, T2.582, T2.541, T2.556, T2.557,
  T2.558, T2.564, T2.566, T2.567, T2.572
- Files: tests/req_checks.toml, bench/stage2b-gate.txt (new)
- Do: Run `scripts/stage_gate.py` restricted to the requirements of `docs/plan/parts/stage2b.txt`
  and bring it to all pass: add the missing `// req:` tags, register the non-Rust checks (kicad
  parity, the performance measurements) in `tests/req_checks.toml`, and for each requirement confirm
  in review that its test asserts the requirement's statement and not only that code runs. Record
  the performance numbers measured on the GPU machine for REQ_RUL_150 and REQ_RUL_151 and the
  requirements met in a reduced form (see Gate).
- Tests: stage_gate_part_b_reports_312_pass; no_part_b_requirement_test_is_ignored_or_empty.
- Review focus: a test that cannot fail does not count; each reduced-form requirement names the
  later-stage task that completes it.

### Wave 6

#### T2.583 Interactive route, draw and move tool UI wiring for stage 2 scenario [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_001, ARCH_UI_003
- Depends on: T2.579
- Files: crates/ticad-edit/src/tools/, crates/ticad-ui/src/, tests/scenario/stage2_layout.rs,
  tests/scenario/README.md
- Do: Provide a real interactive route tool in `ticad-edit`/`ticad-ui` (replacing the test-local
  `RouteCanvasTool` in `tests/scenario/stage2_layout.rs`) and wire UI activation paths
  (toolbar, menu, or hotkey calling `activate_tool`) for the route, draw, and move tools. Update
  `tests/scenario/stage2_layout.rs` so the GUI leg activates tools through the UI rather than
  pushing `RouteCanvasTool`, `DrawTool`, or `MoveTool` onto `editor`, configures `DrawTool`
  through UI controls rather than `on_input(Input::Value)`, selects footprints by canvas click
  rather than constructing a `Selection`, edits stack settings through `BoardSetupDialog` widgets
  rather than `stage_edit`, and positions the view through UI pan/zoom inputs rather than writing
  `view.center` / `nm_per_px` directly. Update `tests/scenario/README.md` to match.
- Tests: interactive_route_tool_activates_from_ui; stage2_layout_gui_uses_real_ui_paths.
- Review focus: `tests/scenario/stage2_layout.rs` contains no test-local `Tool` implementation
  and no direct `editor.push_tool`, `stage_edit`, or `view.center` shortcuts.

### Wave 7 (gate closeout)

These tasks come from the stage 2 gate review of 2026-12-13 (screenshot set from
`crates/ticad-ui/tests/conformance.rs` with `TICAD_UIG_SHOTS_DIR`, reviewed against
`docs/requirements/ui_design_guide.rst`). Each is checked against a regenerated screenshot set:
`<screen>_dark.png`, `<screen>_light.png` (100 %) and `<screen>_200.png`.

#### T2.584 Complete the UI screenshot harness [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.583
- Files: crates/ticad-ui/tests/conformance.rs, crates/ticad-ui/tests/common/,
  crates/ticad-ui/src/app.rs
- Do: The route, draw and move catalogue entries in `conformance.rs` have `activate: |_| {}`, so
  their screenshots are identical to the select screen. Activate each tool through the UI path
  (`ShellState::activate_interactive_tool(tool_id)` in `crates/ticad-ui/src/app.rs`) and leave it
  mid-operation on a board with tracks and a DRC violation. `activate_interactive_tool` accepts
  only select, move, route and draw today: extend it to the drag and vertex tools, and add catalogue
  entries for them, the recovery message bar, the file-change message bar and a canvas showing a
  violation marker. Write 150 % shots (`<screen>_150.png`), pseudo-locale shots
  (`<screen>_qps.png`) and `empty_window_200.png` as well, and extend the completeness check at the
  end of the test (step 7) to every variant: `_dark`, `_light`, `_150`, `_200` and `_qps`. Fail the
  test when two different screens produce byte-identical PNGs in the same variant. `main_window`,
  `main_toolbar`, `tool_options` and `select` also have a no-op `activate` and show the same
  window: either give each its own state (the select tool with a selection; the tool options bar
  of the active tool) or crop each screenshot to the region the screen names (toolbar, tool options
  bar) before comparing, so the rule holds without an exemption list.
- Tests: conformance (layouts_follow_ui_guide); screenshot_set_has_no_duplicate_screens.
- Review focus: `route_dark.png` shows Route checked, a populated tool options bar and a status
  prompt; every new screen exists in every variant; no screen is a copy of another.

### Wave 8 (gate closeout)

#### T2.585 Light theme panel fill [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/app.rs, crates/ticad-ui/src/tokens.rs
- Do: In the light theme the dock panes keep a dark fill while their text turns dark, so titles,
  labels and placeholders cannot be read, and the Layers rows alternate dark and white. Take every
  pane, panel body and table stripe fill from the active theme's tokens (`pane_ui`, `view_fill`).
- Tests: light_theme_panels_use_light_fill (pane title and body text contrast at least 4.5:1 in
  both themes, measured on the rendered screenshot).
- Review focus: every `*_light.png` has light panel backgrounds and readable text; dark is unchanged.

#### T2.586 Dock sizing and panel overflow [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/workspace.rs, crates/ticad-ui/src/app.rs, crates/ticad-ui/src/cmdline.rs,
  crates/ticad-ui/src/panels/, crates/ticad-ui/src/widgets/property_form.rs
- Do: Give the trailing dock a minimum width and the bottom dock a minimum height that keeps
  the command line clear of panel content. Panel bodies wrap or scroll instead of clipping
  (Properties, Netlist Changes, Versions, Nets, Layers, Route Settings, Console, Object List,
  Violations). In Route Settings, lay checkboxes and combos out beside their labels, not over them.
  Property forms put a colon and a gap between label and value ("Footprints: 0", UIG-095). Panel
  titles get the `space.m` inset (UIG-031). Panels with no content show an empty-state
  placeholder (Nets, Search, Object List, Overview; UIG-103).
- Tests: no_panel_text_is_clipped_at_100_and_200_percent (every text shape of every catalogue
  panel lies inside its pane's clip rect, at 1.0 and 2.0 scale); property_form_labels_have_colon_and_gap.
- Review focus: no clipped text in the listed screens at 100 % and 200 %; the console log line and
  table rows are visible.

#### T2.587 Missing glyphs and severity icons [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/locales/en.ftl, crates/ticad-ui/src/icons.rs,
  crates/ticad-ui/src/panels/violations.rs
- Do: The panel menu button (`panel-actions-button = ⋯`), the Errors/Warnings/Ignored chips and
  two Violations toolbar buttons use characters the UI font does not have, so they draw as boxes
  and severity is shown by colour alone (UIG-034, UIG-036, UIG-133). Draw them from the icon set,
  with a distinct icon per severity.
- Tests: every_ui_string_glyph_is_in_the_font (every character of every `en.ftl` value and every
  icon-button label has a glyph in the bundled fonts); severity_chips_have_distinct_icons.
- Review focus: no box glyph in any screenshot.

#### T2.588 Status bar fields [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/status.rs, crates/ticad-ui/src/status_fields.rs, crates/ticad-ui/src/app.rs
- Do: The grid field (`W_GRID = 96`) is too narrow, so it truncates to "Grid: 1.00m…" and the
  zoom value after it is cut ("0%"); with no board the zoom reads 265 % (UIG-015, UIG-126). Size
  the grid and zoom cells from their longest formatted value at the current scale instead of fixed
  widths. Keep the zoom definition (`zoom_percent` in `crates/ticad-edit/src/view_zoom.rs`, relative
  to 1:1, the scale the zoom commands and presets use; do not change that file): the cell shows
  `zoom_percent(&view)` in full, and with no board open `status_fields.rs` and `app.rs` set
  `zoom_pct = None` so the cell is blank.
  The relative-position cell (`W_DELTA`, `format_relative_readout`) exists; check it shows
  dx/dy/distance in the screenshots once a relative origin is set and leave it otherwise unchanged.
- Tests: status_bar_fields_not_truncated; status_zoom_matches_view; status_zoom_blank_without_board.
- Review focus: `main_window_*` shows "Grid: 1.0000 mm" in full and a plausible zoom.

#### T2.589 Dialog placement, buttons and titles [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/dialogs/, crates/ticad-ui/src/documents.rs,
  crates/ticad-ui/src/drc_prefill.rs, crates/ticad-ui/locales/en.ftl, crates/ticad-ui/locales/qps.ftl
- Do: Centre Preferences, Board Setup, Shortcuts and Toolbars on the window clear of the menubar
  and docks (as `drc_prefill.rs` does); fix the clipped Close button in Preferences; title the
  close confirmation with its action, "Save Changes Before Closing?" (UIG-092; key
  `doc-close-confirm-title`); use Fluent plural forms instead of "(s)" in `drc-prefill-body`,
  `recovery-restored-msg`, `recovery-restored-msg-notime` and `board-setup-readonly-reason` and any
  other key with "(s)" (UIG-127), in both `en.ftl` and `qps.ftl`; fill the Shortcuts dialog's
  shortcut column (or show why it is empty) and keep its last row whole.
- Tests: dialogs_open_inside_window_clear_of_chrome; dialog_buttons_not_clipped; counts_use_plural_forms.
- Review focus: all six dialog screens sit inside the window with whole buttons in every variant.

#### T2.590 Text and units polish [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/dialogs/, crates/ticad-ui/src/panels/properties.rs,
  crates/ticad-ui/src/widgets/property_form.rs, crates/ticad-ui/locales/en.ftl,
  crates/ticad-edit/src/ (command titles, for example `view_zoom.rs`)
- Do: Show lengths at fixed precision in the active unit ("1.6000 mm", UIG-124) in Board Setup
  and the Properties panel; title-case command titles given in `CommandSpec::new(..)` across
  `crates/ticad-edit/src/` ("Zoom In", UIG-118) and update tests that assert the old titles;
  capitalise combo values and stack-up layer names ("Dielectric 1"); show the same layer display
  names everywhere the Layers panel does (F.Silkscreen, not F.SilkS) (UIG-126). The short names in
  `crates/ticad-model/src/layer.rs` and `stack.rs` are file-format names: change only the display
  mapping in the UI, never the names written to or read from board files.
- Tests: lengths_display_at_fixed_precision; command_titles_are_title_case; layer_names_consistent_across_ui.
- Review focus: `board_setup_*` and `properties_*` show fixed-precision millimetres and the Layers
  panel's layer names.

#### T2.591 Part A end-to-end UI scenario [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_001
- Depends on: T2.584
- Files: tests/scenario/stage2a_shell.rs (new), tests/scenario/README.md, apps/ticad/Cargo.toml
  (`[[test]]` entry, as for `stage2_layout`), crates/ticad-ui/src/ (wiring fixes only)
- Do: Write the stage 2a gate item 8 scenario as one UI test driving the real app headless on
  lavapipe through input events: start with no board (placeholder shown); open
  `corpus/boards/pic_programmer/pic_programmer.kicad_pcb` and, in a second tab,
  `corpus/boards/ecc83/ecc83-pp.kicad_pcb` (both from temp copies); dock, float
  and tab the Layers, Properties, Nets, Search and Violations panels, restart and find the layout
  and both boards restored; pan, zoom, flip, zoom to fit and step back through the view history;
  hide layers, change opacity, switch to the colour-blind preset and apply a visibility preset; set a
  0.5 mm grid with a polar region and check the snap glyph follows pad centres and the grid; select
  by click, rectangle, lasso, net and the query `type == via and net == GND`, store and recall the
  selection; highlight a net from the Nets panel and check the canvas dims the rest; measure two
  pads edge to edge; edit a property of a mixed selection in Properties and undo it; run DRC from
  the command line, step through violations and open the rule of one; switch to the KiCad shortcut
  preset and run a command by its KiCad key; record all of this as a macro, replay it on a fresh
  copy and get an identical board; check the Console shows every step as a tl line. Document the
  same steps in `tests/scenario/README.md` for the by-hand run on a GPU. When a step cannot be
  driven by input events because a control is missing or not wired, add the wiring under
  `crates/ticad-ui/src/` if it is small (a menu entry, a key binding, a panel button for an
  existing command); if it needs a new feature, stop and report the step in the PR instead of
  working around it.
- Tests: stage2a_shell_scenario_end_to_end; stage2a_macro_replay_gives_identical_board.
- Review focus: input events only, no `Registry::invoke` shortcuts; no corpus file modified.

### Wave 9 (gate closeout, second review)

From the second UI guide review of 2026-12-14 (screenshot set from main 1ab1daa6: `<screen>_dark`,
`_light`, `_150`, `_200` and `_qps` written by `crates/ticad-ui/tests/conformance.rs` with
`TICAD_UIG_SHOTS_DIR`). Check each task against a regenerated set.

#### T2.592 Status bar layout and length format [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.588
- Files: crates/ticad-ui/src/status.rs, crates/ticad-ui/src/status_fields.rs,
  crates/ticad-ui/src/widgets/fields.rs
- Do: The tool hint is drawn over the "Software renderer" and "Journal" cells (drag, move, vertex,
  draw, select screens) or runs off the window edge (route); fields truncate ("Y: 27.00…",
  "D: 36.1…", "Vertex Edi…", "Lasso Sele…"); in the pseudo-locale the DRC cell overlaps the Unrouted
  cell (UIG-015, UIG-058, UIG-132). Lay the status bar out so no two cells overlap: fixed cells
  sized from their longest value at the current scale and locale, the tool hint in the remaining
  space and elided only at its end. Show lengths with the fixed-precision formatter of
  `widgets/fields.rs` with a space before the unit ("X: 24.0000 mm", "Grid: 1.0000 mm") (UIG-124,
  UIG-126).
- Tests: status_bar_cells_never_overlap (every catalogue tool, en and qps, 100 % and 200 %);
  status_lengths_use_fixed_precision. Existing `status_fields.rs` tests that assert the old
  format ("3.00mm") are updated to the new one, not deleted.
- Review focus: `route_*`, `drag_*`, `vertex_*`, `select_*` and every `*_qps` show whole, separate
  status cells.

#### T2.594 Tool options bar labels and controls [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.584
- Files: crates/ticad-ui/src/tool_options.rs, crates/ticad-edit/src/params.rs,
  crates/ticad-edit/src/tools/ (tool option schemas), crates/ticad-ui/locales/en.ftl,
  crates/ticad-ui/locales/qps.ftl
- Do: The tool options bar shows option keys as labels ("mode", "corner", "posture",
  "shove_vias", "free_angle_modifier", "pick_radius", "pick_anchor", "move_each"), untranslated
  in the pseudo-locale, and enumerated options as free-text fields (UIG-012, UIG-118, UIG-127).
  Label every option with a translated title-case string from `en.ftl`/`qps.ftl`. `ParamType` and
  `ParamSpec` in `crates/ticad-edit/src/params.rs` carry no choice list: add one (the allowed
  values of an enumerated option) and fill it in the tool option schemas under
  `crates/ticad-edit/src/tools/`, then show enumerated options as combo boxes with translated choices (the registry, tl and MCP
  keep accepting the same text values), booleans as checkboxes, and add the route tool's
  track width, via size and layer pair (UIG-012), each bound to the existing route option or
  command.
- Tests: tool_options_labels_are_translated (no option key appears as visible text in en or qps);
  tool_options_enums_are_combos; route_tool_options_show_width_via_and_layer_pair.
- Review focus: `route_*`, `move_*`, `select_*` and their `_qps` shots.

#### T2.595 Canvas overlays in the light theme [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.585
- Files: crates/ticad-ui/src/overlays/, crates/ticad-ui/src/canvas.rs, crates/ticad-ui/src/tokens.rs
- Do: In the light theme the canvas stays dark but the cursor glyph, the snap label and the
  violation marker take the chrome foreground colour and nearly vanish (UIG-051). Draw every canvas
  overlay with canvas tokens (contrasting with the canvas background), not chrome tokens. `Tokens`
  has no canvas overlay colours today: add them (per theme) in `tokens.rs`.
- Tests: canvas_overlays_contrast_with_canvas_in_both_themes (overlay colour against canvas
  background at least 3:1, both themes).
- Review focus: `route_light`, `draw_light`, `measure_light`, `select.lasso_light`,
  `violation_marker_light`.

#### T2.597 Second-review polish [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.590
- Files: crates/ticad-ui/src/dialogs/stack_preview.rs, crates/ticad-ui/tests/conformance.rs,
  crates/ticad-ui/src/workspace.rs, crates/ticad-ui/src/panels/, crates/ticad-ui/src/panels/route_settings.rs,
  crates/ticad-ui/src/cmdline.rs, crates/ticad-route/src/drag.rs, crates/ticad-ui/locales/en.ftl,
  crates/ticad-ui/locales/qps.ftl
- Do: Board Setup's cross-section (drawn in `dialogs/stack_preview.rs`, around line 382) still
  shows "F.SilkS", "B.SilkS" and "dielectric 1": use `stack_layer_display_name`
  (`panels/layers.rs`) and "Dielectric 1" (UIG-126). Let dialog fade-in finish before each
  screenshot in `conformance.rs`. Widen the default trailing dock so Layers names and the Nets and
  Versions columns are not elided at 1280 x 800. Inset panel bodies by `space.m` and keep the Query
  expression box off the right edge (UIG-030). Left-align Console lines. Drop the colon after
  checkbox labels in Route Settings (`panels/route_settings.rs`). The drag error ("drag would break
  a required connection or layer transition on [...]", `crates/ticad-route/src/drag.rs` around
  line 815): start it with a capital and add a remedy (UIG-114). Check the drag tool's toolbox button while it is active (UIG-011). Use the catalogue
  titles "Query Builder" and "Route Settings", and title-case Object List kinds. Keep the
  Violations filter field clear of the command line in `main_window_*`.
- Tests: board_setup_cross_section_uses_display_names; screenshots_taken_after_animation;
  console_lines_left_aligned; active_tool_button_checked_for_every_tool; panel_titles_match_catalogue;
  default_trailing_dock_shows_layer_names_whole; panel_bodies_inset_from_dock_edge;
  drag_error_is_capitalised_with_remedy; route_settings_checkbox_labels_have_no_colon;
  violations_filter_clear_of_command_line.
- Review focus: the screens named above in all variants.

#### T2.598 End-to-end scenario on hardware GPUs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.591
- Files: crates/ticad-ui/src/testkit.rs, tests/scenario/stage2a_shell.rs, tests/scenario/README.md
- Do: `UiTestKit::new` and `with_state_dir` (`crates/ticad-ui/src/testkit.rs`) always pass
  `Some("software")`, so the stage 2a scenario runs on lavapipe even with `TICAD_GPU` set. When
  `TICAD_GPU` is set, open that adapter instead (default unchanged: software). In
  `stage2a_shell.rs`, when `TICAD_GPU` is set, assert the opened adapter is not
  `DeviceKind::Software` and print its name. Replace the by-hand instructions in
  `tests/scenario/README.md` with the command that runs the scenario on each hardware GPU.
- Tests: testkit_honours_ticad_gpu (with `TICAD_GPU=software` and unset: software; an unknown name
  fails with a clear error); stage2a_shell_scenario_end_to_end on a hardware adapter when
  `TICAD_GPU` names one.
- Review focus: lavapipe stays the default for CI; nothing else in the test kit changes.

### Wave 10 (gate closeout, second review, after wave 9)

#### T2.593 Drag and move readouts [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.592
- Files: crates/ticad-edit/src/units.rs, crates/ticad-edit/src/tools/drag.rs,
  crates/ticad-edit/src/tools/move_tool.rs, crates/ticad-ui/src/widgets/fields.rs,
  crates/ticad-ui/src/overlays/readout.rs, crates/ticad-ui/src/overlays/cursor.rs
- Do: The drag readout shows "ΔX 0.000000mm, ΔY +5.000000mm" and the move readout
  "Δ +6.00, +4.00 mm"; both are drawn over the cursor glyph and the snap label (UIG-060,
  UIG-124, UIG-126). `ticad-edit` cannot call the UI formatter (`format_length_readout` in
  `ticad-ui`), so put the fixed-precision readout format in `DisplayUnits` in
  `crates/ticad-edit/src/units.rs` (signed and unsigned, a space before the unit) and have
  `widgets/fields.rs` delegate to it, so the status bar and the tool readouts share one format.
  Format both readouts with it ("ΔX 0.0000 mm, ΔY +5.0000 mm"), and place the readout box so it never overlaps the cursor glyph
  or the snap label.
- Tests: drag_and_move_readouts_use_fixed_precision; readout_does_not_overlap_cursor_glyph.
- Review focus: `drag_*` and `move_*` screenshots.

#### T2.596 Pseudo-locale coverage [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.592, T2.597
- Files: crates/ticad-ui/src/panels/, crates/ticad-ui/src/dialogs/, crates/ticad-ui/src/status.rs,
  crates/ticad-ui/src/workspace.rs, crates/ticad-ui/src/i18n.rs, crates/ticad-ui/locales/en.ftl,
  crates/ticad-ui/locales/qps.ftl, scripts/uig_lint.py (the hardcoded strings found in the `_qps` shots)
- Do: In the `_qps` shots the Preferences body, the Properties panel, most panel titles, table
  headers, status tool names and the drag tool's error are still English, so they are hardcoded
  (UIG-121, UIG-127). Route every user-visible string through `tr!` with `en.ftl` and `qps.ftl`
  entries (tool names and errors from `ticad-edit` are translated where the UI shows them). Tab
  titles are cached across a language change (History shows qps text in English shots): rebuild them
  when the locale changes. In qps, Netlist Changes clips "Apply Changes" and loses "Discard": let
  the button row wrap. Extend `scripts/uig_lint.py` so the string literals it misses fail it. The
  pseudo-locale uses characters the bundled UI fonts lack, which draw as boxes: make every
  character `qps.ftl` produces available (choose pseudo-locale characters the fonts have, or
  bundle a font that covers them).
- Tests: qps_screens_have_no_english_words (every visible string in every `_qps` catalogue screen
  is pseudo-localised, except numbers, units and layer names); tab_titles_follow_locale_change;
  every_qps_glyph_is_in_the_font; uig_lint test for the new rule.
- Review focus: every `*_qps` screenshot.

### Wave 11 (gate closeout, latency guard)

From the stage 2 gate GPU runs of 2026-12-14 (`scripts/gpu_bench.sh` per card at main 1eead44b):
`bench latency` was voided 5 of 5 times on both RTX cards. The two `quiet.json` files are kept as
`crates/ticad-agent/tests/data/quiet_latency_rtx4070{,ti}.json`. Even with the GPU readings set to
zero, every attempt is void on CPU busy and run queue: 28-42 % of run-phase samples are over a limit
against 6-20 % of wait-phase samples, and the mean foreign run queue is 1.2-1.6 in the run phase
against 0.6-0.9 while waiting, so ticad's own load leaks into the foreign figures. The GPU
over-limit readings are also ticad's own use (only the card under test shows them): ticad is listed
by `--query-compute-apps` (pmon type `C+G`), but the whole-GPU utilisation and the per-process
`pmon` reading it is reduced by are separate readings over different windows, and `pmon` gives `-`
for the own process at phase edges, which is read as 0.

#### T2.599 Latency quiet guard: own-load attribution and a span rule [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: T2.598
- Files: crates/ticad-agent/src/quiet.rs, crates/ticad-agent/tests/quiet.rs,
  crates/ticad-agent/tests/data/quiet_latency_rtx4070.json,
  crates/ticad-agent/tests/data/quiet_latency_rtx4070ti.json, apps/ticad/src/main.rs,
  crates/ticad-ui/tests/latency.rs, scripts/gpu_bench.sh, docs/architecture/items/concurrency.rst
- Do: Six changes, all in the guard and the bench wiring:
  1. *GPU attribution.* Take the foreign GPU utilisation of each card from one `pmon` reading:
     the sum of `sm` over the processes it lists that are not in ticad's own tree (a `-` for a
     foreign process counts as 0). Do not subtract a per-process figure from the separately read
     whole-GPU utilisation. Query `pmon` on every sample when a card's whole-GPU utilisation is over
     1 %. When the whole-GPU utilisation is over the limit and `pmon` accounts for less than half of
     it, use the whole-GPU figure less the own processes' `sm` and say so in the note, so unattributed
     load still voids. Only when `pmon` is unavailable, fall back to the whole-GPU figure and say so in the note;
     key the note on the `pmon` reading, not on `--query-compute-apps`.
  2. *CPU and run-queue attribution.* Find and fix the leak of ticad's own load into the foreign
     CPU busy and run queue figures. A likely cause, not confirmed: the machine figures
     (`/proc/loadavg`, `/proc/stat`) and the own-tree figures (`own_running_threads`,
     `own_cpu_ticks`) are read at different instants while the pool is saturated, and the ticks of
     own threads or children that exit between samples are lost from the own figure. Read the
     machine and own figures in one pass, e.g. counting runnable threads from one `/proc/*/task/*/stat`
     scan and classifying each as own or foreign. Test on a synthetic process table, and with a
     test that saturates an own thread pool on an otherwise idle machine and checks that the foreign
     run queue mean rises by less than 0.5 over a mean taken just before saturating (ignored by
     default; run it once on the GPU machine). Finding no leak is a finding to report in the PR, not a
     reason to raise the span.
  3. *Span rule.* Add `--quiet-span S`, in seconds of elapsed time, per limit: a guarded run is void
     when any one quantity (foreign CPU busy, foreign run queue, foreign GPU utilisation of any card)
     is over its own limit for S seconds in a row, measured from the first over-limit sample's time
     to the last one's plus one nominal `spec.interval`, or when that quantity's mean over the run is at
     or over its limit (as `Sample::is_quiet` compares). Over-limit samples that do not void are counted and listed in `quiet.json`, and
     `Verdict::summary` gives their count and the largest foreign GPU utilisation. The default is 0,
     which keeps today's rule (any over-limit sample voids), so `bench scale` and every other user of
     `with_quiet` is unchanged. `scripts/gpu_bench.sh` passes `--quiet-span 3` to `bench latency`
     and `bench fps`, and the latency test in `crates/ticad-ui/tests/latency.rs` uses span 3 in its
     `QuietSpec`. The settle wait before a run keeps its current rule.
  4. *Bound misses.* When a run that had tolerated over-limit samples misses its bound (latency over
     5 ms, fps under the target), treat the attempt as void and repeat it; a miss is a failure
     (exit 1) only from a run with no over-limit samples. Since a long run nearly always has some,
     a regression will usually end as not measured (77); say so in `gpu_bench.sh`'s header. Move the
     attempt loop of `with_quiet` into `ticad_agent::quiet` as a function whose closure returns
     whether the bound was met, so this is testable without the binary.
  5. *Flags and outputs.* `bench_latency` in `apps/ticad/src/main.rs` forwards only a fixed list of
     value-taking flags: add `--quiet-run-queue` (missing today, so it is misparsed) and
     `--quiet-span`. In `gpu_bench.sh`, give fps and latency separate `--out` directories so the
     latency `quiet.json` no longer overwrites the fps one.
  6. Update the ARCH_CORE_010 guard sentence in `concurrency.rst`: the run-queue limit, GPU load
     taken from the per-process reading, and the span rule with its default of 0.
- Tests: foreign_gpu_from_one_pmon_reading (own `C+G` process excluded, `-` handled, fallback note
  when pmon is missing); own_load_classified_in_one_scan (synthetic table);
  saturated_own_pool_is_not_foreign (ignored; GPU machine); span_zero_keeps_todays_rule;
  span_counts_elapsed_seconds_per_limit; mean_over_limit_voids; spikes_listed_in_report;
  bound_miss_with_spikes_is_void_and_repeated; bench_latency_forwards_quiet_flags;
  recorded_traces_under_span_3 (replays the two fixture files through the span rule with S=3 and
  pins the expected verdicts, so a later change to the rule is visible: at span 3, RTX 4070 0 of 5
  valid and RTX 4070 Ti attempts 1 and 4 valid, every void on the run queue; at span 5, 10 of 10
  valid). Then run
  `scripts/gpu_bench.sh` once per RTX card and record in the PR whether latency was measured (exit
  other than 77) and its result; a measured result over the bound is a finding, not a test failure.
- Review focus: a busy machine must still void; `bench scale` is unchanged at the default span; own
  load is not dropped by mislabelling foreign processes as own.

### Wave 12 (gate closeout, third review)

From the third UI guide review of 2026-12-14 (screenshot set from main 1eead44b, same variants as
wave 9; review notes in `bench/stage2-uig-review3.md`). Check each task against a regenerated set.
New tests go in their own test files rather than `tests/conformance.rs` unless a task says
otherwise, and new Fluent keys go in their feature's section of `en.ftl`/`qps.ftl`, not at the end.

#### T2.600 Status bar tool hint and cell spacing [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.592
- Files: crates/ticad-ui/src/status.rs, crates/ticad-ui/src/status_fields.rs
- Do: The tool hint gets about 70 px and is cut to "Click to add …" or "Drag to posi…" in every
  tool screen (`route_*`, `drag_*`, `move_*`, `draw_*`, `vertex_*`, `measure_*`, `select_*`,
  `violation_marker_*`), while the fixed cells leave wide empty gaps; in `_qps` the dX/dY/D cell
  is dropped (UIG-058, UIG-015). Design: the fixed cells keep stable reserved widths (UIG-015: no
  shift as values change), sized to their longest value, not wider; the hint takes all the width
  left. When the whole hint does not fit, drop its trailing "·"-separated parts and keep the
  leading ones whole; ellipsis only when the first part alone does not fit; drop a fixed cell
  only after that. Put a
  separator gap between adjacent cells ("Unrouted: 4Click" today), write zoom as "351 %" with the
  space, and draw Grid and zoom in the same mono size as X/Y/dX/dY/D.
- Tests: tool_hint_whole_at_default_size (every catalogue tool, en, 1500 x 950 at 100 %: the
  whole hint shows); tool_hint_first_part_whole_at_1280 (1280 x 800, en and qps: at least the first
  hint part shows unelided);
  delta_cell_kept_in_qps; status_cells_separated; zoom_cell_has_space_before_percent.
- Review focus: status bars of every tool screen, all variants.

#### T2.601 Pseudo-locale: tool hints and panels built once [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.596
- Files: crates/ticad-ui/src/i18n.rs, crates/ticad-edit/src/tools/route.rs,
  crates/ticad-edit/src/tools/drag.rs, crates/ticad-edit/src/tools/move_tool.rs,
  crates/ticad-edit/src/tools/draw.rs, crates/ticad-ui/src/panels/properties.rs,
  crates/ticad-ui/src/panels/nets.rs, crates/ticad-ui/src/panels/search.rs,
  crates/ticad-ui/src/panels/history_versions.rs, crates/ticad-ui/src/panels/violations.rs,
  crates/ticad-ui/src/dialogs/shortcuts.rs, crates/ticad-ui/tests/conformance.rs,
  crates/ticad-ui/locales/en.ftl, crates/ticad-ui/locales/qps.ftl
- Do: `i18n::tool_hint` (`i18n.rs`, around lines 192-195) returns any hint containing "·"
  untranslated, so the route, drag, move and draw hints stay English in `_qps` (literals at
  `tools/route.rs:859`, `drag.rs:558`, `move_tool.rs:745`, `draw.rs:738`). Give each hint part
  its own Fluent key and join the translated parts. The Properties body and the table headers of
  Nets, Search, Versions, Shortcuts and Violations use `tr!` but are built once and kept across a
  language change: rebuild them when the locale changes (UIG-127). `qps_screens_have_no_english_words`
  exempts any string containing "·", which is why this passed: remove the exemption. Also English
  in `_qps`: the Shortcuts command titles, the Violations "Error" severity cell, the select tool's
  hover summary (`select_qps`) and the marker status message (`violation_marker_qps`); find their
  builders with grep and translate them. In `preferences_qps` the strings are bracketed but not
  accented, and the label colon is added in code: give those strings real qps entries and put the
  colon in the Fluent string.
- Tests: qps_screens_have_no_english_words without the "·" exemption (in `tests/conformance.rs`);
  tool_hints_follow_locale; preferences_qps_strings_accented;
  panel_headers_follow_locale_change (each panel named above, switching en → qps → en).
- Review focus: every `*_qps` screenshot; no English left except numbers, units and layer names.

#### T2.602 Violation markers drawn on the canvas [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.595
- Files: crates/ticad-ui/src/canvas.rs, crates/ticad-ui/src/overlays/, crates/ticad-edit/src/overlays/markers.rs
- Do: Design Status reports 6 errors and 7 warnings on the review board, but no violation marker is
  drawn: `build_marker_overlay` (`crates/ticad-edit/src/overlays/markers.rs:104`) is only called
  from its own test, nothing in `crates/ticad-ui/src` uses it, and the error overlay colour appears
  in no pixel of `violation_marker_*`, `violations_*`, `main_window_*` or `design_status_*`
  (UIG-061, UIG-133). Draw the marker overlay on the canvas from the current check results, as a
  constant-size glyph (not scaled with zoom) in the error or warning canvas token, for both themes,
  with a different shape per severity and at least 3:1 contrast against copper on every copper
  layer colour (the error glyph on F.Cu is about 1.7:1 with today's token).
  In `violation_marker_*` the two net labels are drawn on top of each other: offset the second.
- Tests: violation_markers_drawn_for_every_finding (pixel check for the marker colour at each
  finding); marker_glyph_size_constant_across_zoom; marker_net_labels_do_not_overlap;
  marker_shapes_differ_by_severity; marker_contrast_on_copper (a fixture error that sits on F.Cu
  copper; ≥ 3:1 against each copper layer colour, both themes).
- Review focus: `violation_marker_*`, `violations_*`, `main_window_*` in both themes.

#### T2.604 Pseudo-locale layouts that clip controls [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.594
- Files: crates/ticad-ui/src/tool_options.rs, crates/ticad-ui/src/panels/eco_review.rs,
  crates/ticad-ui/src/panels/query_builder.rs, crates/ticad-ui/src/panels/layers.rs,
  crates/ticad-ui/src/panels/object_list.rs
- Do: With qps (about 40 % longer) controls fall off their containers (UIG-121). In `route_qps` and
  `tool_options_qps` "Shove Vias" runs off the right edge and its checkbox is off screen: when the
  tool options bar overflows, move the trailing options into an overflow menu button. In
  `netlist_changes_qps` Apply Changes and Discard fall below the dock (T2.596 meant to fix this):
  keep the action row visible and scroll the list above it. In `query_builder_qps` the Save button
  and Name field are cut at the panel edge: wrap the row. In `layers_qps` the headers shrink to
  "[A…", "[Vi…": size the narrow columns to their translated header. In `object_list_qps` the
  Locked header and Kind cells are elided while the UUID column takes the space: size columns to
  content and let UUID take the rest.
- Tests: no_control_outside_its_container_in_qps (every catalogue screen: each interactive widget
  rect lies inside its panel or bar); headers_not_elided_in_qps (`layers_qps` and
  `object_list_qps`: each column header's text width fits its column);
  tool_options_overflow_menu_holds_trailing_options;
  netlist_changes_actions_visible_in_qps.
- Review focus: `route_qps`, `tool_options_qps`, `netlist_changes_qps`, `query_builder_qps`,
  `layers_qps`, `object_list_qps`.

#### T2.605 Toolbox state for every tool [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.597
- Files: crates/ticad-ui/src/menus.rs, crates/ticad-ui/src/app.rs, crates/ticad-ui/src/icons.rs,
  crates/ticad-ui/tests/conformance.rs
- Do: While the Vertex Editor is active no toolbox button is checked (UIG-011, UIG-055):
  `menus.tools()` has no vertex entry, and `active_tool_button_checked_for_every_tool` loops over
  `menus.tools()`, so it cannot catch a tool that is missing. There is no tool enum: the tools are
  string arms in `ShellState::activate_interactive_tool` (`app.rs`, around lines 1419-1519). Make
  one shared list of interactive tool ids that both `activate_interactive_tool` and the toolbox
  use, add the Vertex Editor to the toolbox (or check its parent tool's button), and make the test
  loop over that list.
  Select and Lasso Select use the same filled arrow icon: give Lasso Select its own.
- Tests: active_tool_button_checked_for_every_tool over the shared id list;
  every_activatable_tool_is_in_the_list;
  toolbox_icons_distinct.
- Review focus: `vertex_*`, `select_*`, `main_toolbar_*`.

### Wave 13 (gate closeout, third review, after wave 12)

#### T2.603 Violations panel contrast and text [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.597, T2.601
- Files: crates/ticad-ui/src/panels/violations.rs, crates/ticad-ui/src/canvas/pick_menu.rs,
  the UI display of the violation row strings (built in `crates/ticad-drc/src/violation.rs`
  around line 213, which also feeds DRC reports and parity tests: format for display in the UI
  and leave the `ticad-drc` string unchanged),
  crates/ticad-ui/locales/en.ftl, crates/ticad-ui/locales/qps.ftl
- Do: The checked severity chips (`draw_severity_chip`, `violations.rs` around line 480) fail text
  contrast: dark Errors 2.57:1, Warnings 2.75:1; light Errors 3.84:1, Warnings about 3.7:1, against
  4.5:1 (UIG-128). Pick chip fills and text tokens that reach 4.5:1 checked and unchecked in both
  themes. The list shows the check id ("shorting_items"), an ASCII "->" and 2-decimal locations:
  show the check's display title, "→", and locations through the shared fixed-precision length
  format (`DisplayUnits`). The last row is cut by the command line: keep a whole last row. The
  marker message starts with "[ERR]" (`pick-menu-sev-error`, `en.ftl` around line 1039, used at
  `canvas/pick_menu.rs:136`): use the severity word. The Group column repeats the group header:
  drop it while the list is grouped.
- Tests: severity_chip_text_contrast (both themes, checked and unchecked, ≥ 4.5:1);
  violation_rows_use_display_titles_and_lengths; violations_last_row_whole;
  marker_status_message_has_no_bracket_code.
- Review focus: `violations_*` in both themes.

#### T2.606 Third-review text and panel polish [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.597, T2.604
- Files: crates/ticad-ui/src/dialogs/, crates/ticad-ui/src/panels/, crates/ticad-ui/src/tool_options.rs,
  crates/ticad-ui/src/documents.rs, crates/ticad-edit/src/commands/view.rs,
  crates/ticad-edit/src/tools/draw.rs, crates/ticad-ui/tests/conformance.rs (the "none"/"rule"
  exemption), crates/ticad-ui/locales/en.ftl, crates/ticad-ui/locales/qps.ftl
- Do: Start after T2.604 is merged (both touch `tool_options.rs` and `panels/`). Fix the minor findings of the third review (UIG-122, UIG-126 and the layout rules they cite):
  Board Setup says "Stackup cross-section" (glossary: "layer stack"); Preferences shows the combo
  value "high" and "Cursor Readout Overlay:" in title case; Properties section headings are
  sentence case; Shortcuts shows "Preset: custom"; the route and tool options fields show the raw
  tokens "rule" and "none" (show translated words and drop their exemption in
  `conformance.rs`); the draw tool options show both "Layer" and
  "Layers", and empty "Net" and "Settings" for a graphic target (hide what does not apply); Versions
  dates are in US order (use the ISO form the recovery bar uses); the Netlist Changes empty-state text is
  justified (left-align); the empty window placeholder card sits against the tool options bar
  (centre it in the canvas); Nets: "Group:" sits apart from its combo, "Groups…" has no button
  frame, and the filter field stops short of the panel width (also in Shortcuts); Preferences shows
  "Display" as both the page and a section heading; Netlist Changes names its command in sentence
  case; the DRC prefill and close confirmation dialogs
  left-align their buttons (right-align as the other dialogs); Board Setup has Cancel, Apply and
  Save, but UIG-093 allows Apply only where a change is expensive (remove it, or record why it
  applies).
- Tests: no_banned_glossary_terms_in_en (scans `en.ftl`); option_values_translated;
  dialog_buttons_right_aligned; empty_window_placeholder_centred; filter_fields_full_width;
  capitalisation_rules_hold_in_en (labels and headings title case, combo values as the guide says);
  draw_options_hide_net_for_graphic_target; versions_dates_iso; nets_group_label_beside_combo.
- Review focus: the screens named above in all variants.

#### T2.607 Canvas readout overlaps, overview and the screenshot harness [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.593, T2.601
- Files: crates/ticad-ui/src/overlays/, crates/ticad-edit/src/tools/measure.rs,
  crates/ticad-ui/src/panels/overview.rs,
  crates/ticad-ui/tests/conformance.rs, docs/plan/checklists/stage2a-uig.md
- Do: In `measure_*` the readout is drawn across the measure line, and in `move_*` the snap label
  is crossed by the move vector: place both clear of the line or vector. The Overview thumbnail is
  blank in `overview_dark`, `_150` and `_200` (drawn in `_light` and `_qps`): it is not ready on
  the first frames, so draw it as soon as the board is open, and have the harness wait for it. The
  `_150` and `_200` shots render the same 1280 x 800 logical layout at a higher density, which does
  not show the UI at 200 % in a fixed-size window (UIG-132): also take `_200w` shots with the
  physical window fixed at 1280 x 800 and the scale at 200 % (640 x 400 logical) for the main
  window, Preferences and Board Setup, and assert that no interactive widget lies outside the
  window (dialogs scroll rather than clip). Start after T2.601 is merged (both edit
  `tests/conformance.rs`). Bring the catalogue in
  `stage2a-uig.md` up to date: "Objects" is "Object List", and add the 12 screens added since
  (design_status, violations, route, draw, move, drag, vertex, measure, select.lasso, recovery_bar,
  file_change_bar, violation_marker); quote each UIG rule line from the guide's text for that number.
- Tests: measure_readout_clear_of_line; move_snap_label_clear_of_vector;
  overview_drawn_in_first_screenshot; conformance writes `_200w` shots; uig checklist catalogue
  matches the conformance catalogue (a test reading both).
- Review focus: `measure_*`, `move_*`, `overview_*` and the new `_200w` shots.

### Wave 14 (gate closeout, fourth review)

From the fourth UI guide review of 2026-12-16 (shots of main 70eeaff3 merged with T2.600, T2.604 and
T2.607; review notes in `bench/stage2-uig-review4.md`). Two blocking findings, both in the
pseudo-locale, plus one canvas overlap. New tests go in their own test files unless a task says
otherwise.

#### T2.608 Status bar in the pseudo-locale and the Grid cell [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.600
- Files: crates/ticad-ui/src/status.rs, crates/ticad-ui/src/status_fields.rs,
  crates/ticad-ui/tests/status.rs, crates/ticad-ui/tests/conformance.rs
- Do: In every `_qps` shot with a cursor position the Grid cell is dropped, and the tool hint gets
  about 40 px ("[Čłīčķ …") in `route_qps`, `drag_qps`, `move_qps`, `draw_qps`, `vertex_qps`,
  `measure_qps`, `select_qps` and `violation_marker_qps`; in English `drag_*` and `measure_*` also drop
  Grid, whose hint is one long part that is elided anyway (UIG-015, UIG-058, UIG-121). Grid has the
  lowest drop priority of the UIG-015 cells (`status.rs`, around lines 354-363) and the drop loops
  (around 493-527) remove it even when the hint stays elided. Make Grid as stable as the other
  UIG-015 cells; drop a fixed cell only when that makes the first hint part fit whole, never to
  gain room for text that is elided regardless; and size reserved widths to the longest value
  actually shown, not wider (`status_fields.rs`). Status cells that are not UIG-015 cells (the
  "Software renderer" and "Journal" indicators, about 310 px in qps, and in `qps` at 1280 px the
  non-UIG-015 DRC indicator at priority 3 when needed to make the first hint part fit whole while
  keeping the fixed-width Mode cell) give way first. The T2.600
  test `tool_hint_first_part_whole_at_1280` (`tests/status.rs`) passed while the shots fail. It
  already sets the indicators; the gaps are that only Route is tested mid-operation (other tools
  are skipped when their idle hint is empty), that it splits parts on every "·" although the qps
  padding uses the same character (U+00B7), and that nothing asserts the Grid cell. First make the
  test fail on today's code: put the assertions on the conformance screenshot sessions themselves
  (every tool screen as captured, en and qps), split hint parts on " · " outside brackets, and
  assert Grid.
- Tests: status_bar_of_every_captured_screen (in `tests/conformance.rs`: for each tool screen as
  captured, en and qps, the first hint part shows unelided and Grid is present; shown failing
  before the fix); no_cell_dropped_for_an_elided_hint.
- Review focus: the status bar of every `_qps` shot and of `drag_*` and `measure_*`.

#### T2.609 Table headers and the overflow button in the pseudo-locale [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.604, T2.606
- Files: crates/ticad-ui/src/widgets/item_table.rs, crates/ticad-ui/tests/i18n.rs,
  crates/ticad-ui/tests/icons.rs, crates/ticad-ui/src/dialogs/shortcuts.rs, crates/ticad-ui/src/tool_options.rs,
  crates/ticad-ui/src/panels/search.rs, crates/ticad-ui/src/panels/violations.rs,
  crates/ticad-ui/src/panels/eco_review.rs, crates/ticad-ui/locales/en.ftl,
  crates/ticad-ui/locales/qps.ftl
- Do: The tool options overflow button reads "[Møřē ▯ ··]" in `route_qps` and `tool_options_qps`:
  the "▾" of `tool-options-more` (`en.ftl` around line 1174, `qps.ftl` around 1176, used at
  `tool_options.rs:174`) is not in the bundled font, so English shows the box too whenever the bar
  overflows. Draw the arrow as an icon, not a text glyph. Table headers are still elided in qps:
  "Reference" in `search_qps` (`panels/search.rs`, fixed width 90), "Waived" in `violations_qps`
  and "Include" in `netlist_changes_qps`, where the empty-state text is also cut by the buttons
  (UIG-121). T2.604 fixed Layers and Object List one panel at a time; fix it once in the shared
  table: `widgets/item_table.rs` uses each column's fixed `default_width` (around lines 310 and
  674), so make a column's minimum width its translated header plus padding. The glyph tests did
  not catch the box: `every_qps_glyph_is_in_the_font` (`tests/i18n.rs`) already scans `qps.ftl`,
  which contains "▾", and the English check (`tests/icons.rs`) uses egui's default fonts, not the
  bundled ones. First make the glyph test fail on "▾" by checking against the fonts the app
  actually installs, then fix the string.
- Tests: no_item_table_header_elided (every panel and dialog that uses `ItemTable`, Shortcuts
  included, en and qps); every_ftl_glyph_is_in_the_bundled_fonts (en and qps, against the installed
  fonts; shown failing on "▾" before the fix);
  netlist_changes_empty_state_whole_in_qps.
- Review focus: `search_qps`, `violations_qps`, `netlist_changes_qps`, `route_qps`,
  `tool_options_qps`.

#### T2.610 Snap label over the drag error, marker label [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: T2.607
- Files: crates/ticad-ui/src/overlays/cursor.rs, crates/ticad-ui/src/overlays/mod.rs,
  crates/ticad-edit/src/overlays/markers.rs
- Do: In `drag_*` the "Grid" snap label is drawn over the first word of the reject reason, so it
  reads "Grid would break a required connection…" (`overlays/cursor.rs` around line 227): place
  the snap label clear of the drag reason. The obstacle placement T2.607 added for move and
  measure (`overlays/mod.rs`) handles line segments only: extend it to text rectangles. In `violation_marker_*` the clearance label "0.000 mm" is partly under the marker glyph
  and has 3 decimals where UIG-126 gives 4 (`overlays/markers.rs` around line 328): offset it
  clear of the glyph and format it with the shared readout format (`DisplayUnits`).
- Tests: drag_snap_label_clear_of_reason; marker_label_clear_of_glyph;
  marker_label_uses_readout_precision.
- Review focus: `drag_*` and `violation_marker_*`.

### Gate

Part B is complete when all of the following hold on `main`:

1. **Plan check.** `python3 scripts/plan_check.py --reqs docs/plan/parts/stage2b.txt docs/plan/stages/stage2a.md docs/plan/stages/stage2b.md`
   reports 0 problems.
2. **Requirement tests.** `python3 scripts/stage_gate.py 2` reports *pass* for every requirement
   of stages 1 and 2 (152 and 553), which includes the 312 of `docs/plan/parts/stage2b.txt`
   (`--reqs docs/plan/parts/stage2b.txt` reports this part alone); T2.580 and the gate closeout
   tasks T2.584-T2.610 are merged.
3. **Workspace tests.** `cargo test --release --workspace` is green, including every
   `parity(...)` command test: each part B command gives byte-identical boards through the
   registry, tl and MCP, and is one undo step.
4. **Oracle parity in CI.** Item-level DRC parity with kicad-cli on the corpus and fixture
   boards for every mapped check (T2.576); pick-and-place byte parity; Gerber raster
   comparison; the route-mode replay of original routing with no false rejection.
5. **Determinism.** Zone fill, DRC, optimiser and fabrication outputs are identical at 1, 2, 4
   and 8 threads (`ticad bench scale --check`).
6. **Performance, measured on the GPU machine and recorded.** Online DRC within 200 ms on
   50,000 tracks (REQ_RUL_150); batch DRC of 100,000 objects within 10 s (REQ_RUL_151). Each
   timed run waits for a quiet machine (the quiet-machine wait of stage 1), is not void, and
   touches no other process; *not measured* is not a pass.
7. **End-to-end scenario.** T2.579 passes: one corpus design laid out by GUI commands, by
   tl and by MCP gives three byte-identical boards with 0 unrouted connections and 0 DRC errors
   (ticad and kicad-cli), and three identical sets of fabrication files. This is the stage 2
   gate scenario; part A's latency and frame-rate gates are measured on the same run.
8. **Crash-proof saving.** T2.582 passes, including the 1,000-kill soak run at the gate: after
   SIGKILL at any instant, restart restores the board and the edit in progress with nothing
   older than 1 second lost (REQ_UI_180, REQ_UI_181), the board file is never touched by the
   journal, and no journal write happens on the UI or commit thread.
9. **Review checks.** For the UI added here (Netlist Changes and Versions panels, recovery and
   file-change message bars, route, drag, draw, vertex and move tools, violation markers), Fable
   reviews screenshots against the UIG rules named in each task.
10. **Standing rules.** No shipped preset, default or resource names a manufacturer
   (REQ_OUT_185); no task added a feature that fetches web pages; corpus boards are unmodified.

**Requirements moved out of this part,** because their statements are fully met only later.
The tasks named keep the groundwork and carry no requirement for it:

| Requirement | Now in | Groundwork left here |
|---|---|---|
| REQ_LIB_166, REQ_LIB_167 | stage 4 (cross-select over the inter-process API, T4.190) | none: the selection model and `select.*` commands |
| REQ_OUT_026 | stage 4 (T4.213) | the drill map primitive list and its Gerber form (T2.568) |
| REQ_OUT_075 | stage 4 (T4.214) | BOM rows as CSV, XLSX and HTML (T2.570) |
| REQ_OUT_081 | stage 4 (T4.215) | `components_for_output`, used by placement, BOM and X3 (T2.532, T2.560) |
| REQ_RTE_115 | stage 3 (T3.192) | via structures defined, stored and placed for single vias (T2.543) |
| REQ_RTE_016 | stage 3 (T3.065) | width, clearance and via size from net class and rules (T2.474) |
| REQ_RTE_174 | stage 3 (T3.191) | none: the task moved whole, to sit on the reference-plane model |
| REQ_BRD_017 | stage 4 (T4.088) | board bodies in DRC, zone fill and fabrication (T2.426) |

**Requirements kept here although a later stage refines the code behind them** (the statement is
fully met and tested in this stage):

| Requirement | Why it is complete here | What a later stage changes |
|---|---|---|
| REQ_RUL_113, REQ_RUL_114 | the checks flag a differing or missing library source against the libraries the engine resolves today (T2.522) | stage 3 replaces the comparison function and keeps the checks (T3.098) |
| REQ_BRD_102, REQ_BRD_103 | push and avoid placement work on stage 1 courtyard polygons with a bounded overlap query (T2.446) | stage 3 puts courtyards in the spatial index and redirects the query (T3.006) |
| REQ_RUL_073 | the statement asks for the check only (T2.511) | stage 3 generates fanouts |
