## Stage 3: Professional layout

**Goal.** Everything a professional layout needs beyond the usable editor of stage 2: track
editing, cleanup and teardrops; differential pair and bus routing; length and delay tuning;
fanout, escape and route planning; automated routing as a tool the agent calls (the agent is the
router); the full DRC set (placement and assembly, high-speed and electrical, manufacturability
and testability); rule validation and the rule and constraint editors; the length, delay and
impedance models, screening analyses and calculators; placement automation, rooms, layout reuse
and design blocks; mechanical items and test points; libraries, the footprint and padstack
editors, generators, library-to-board synchronisation and foreign formats; graphics and image
import; and GPU compute on every GPU present. 247 requirements.

**Entry condition.** `scripts/stage_gate.py 2` passes. The tasks below assume what stages 1 and 2
delivered and do not re-plan it: the command registry (ARCH_UI_003), sessions, snapshots, jobs and
branches (ARCH_CORE_001 to ARCH_CORE_005), the rules crate with scope language and resolver
(ARCH_RULE_001, ARCH_RULE_002), the DRC engine with its check registry and violation browser
(ARCH_DRC_001, ARCH_DRC_008, ARCH_UI_017), the interactive router with shove, walkaround and drag
(ARCH_ROUTE_001, ARCH_ROUTE_002), groups and generated objects (ARCH_MODEL_007), the tool
framework, overlay renderer and generic property and table panels (ARCH_UI_006, ARCH_REND_004,
ARCH_UI_010), pin swaps and the placement file writer (ARCH_IO_005, ARCH_OUT_006).

**Conventions used in the tasks.** A capability is a registry command. As in stages 1 and 2, the
operation is a function in the crate that owns the logic (it reads a snapshot and returns the
operations of one commit) and the command is registered in `crates/ticad-edit/src/commands/<area>.rs`
with one line in `commands/mod.rs`; a task that names only the logic file still adds that
registration. The tl long name is the command ID (UIG-139) and the MCP tool is generated; the
task checks both. Properties are edited with stage 1's `object.set` and stage 2's `edit.set`. Unless a task says otherwise, every command task ends with a
command parity assertion (registry, tl and MCP give the same board, one undo step, UIG-065).
New modules are marked *(new)*; adding the `mod` line or the registration line to an existing
list file is a mechanical merge and is not repeated in each task. New DRC checks go in
`crates/ticad-drc/src/checks/`, new canvas tools in `crates/ticad-edit/src/tools/`, new panels in
`crates/ticad-ui/src/panels/`, new dialogs in `crates/ticad-ui/src/dialogs/`. Acceptance tests
carry `// req: REQ_XXX_NNN` on the line above and are named after the requirement. These are
the layouts of stages 1 and 2 (`ticad-edit` for the registry, commands, tools and headless editor
state; `ticad-rules`; `ticad-project`; `ticad-script`; `ticad-testkit` for the parity kit). New
crates of this stage are `ticad-signal` (T3.001), `ticad-lib` (T3.002) and `ticad-interop`
(T3.003).

**Exit condition.** `scripts/stage_gate.py 3` reports every requirement of stages 1 to 3 as pass,
and the end-to-end scenario of the Gate section runs clean by GUI test, tl and MCP.

**Main risks.**

- *The signal model is a single point of dependence.* Tuning, the gauge, the net panel, the
  constraint editor and 20 checks read `NetMetrics`. It is built in waves 1 and 2 and its
  interface is frozen at the end of wave 2; a late change there touches three waves.
- *Coupled routing in the shove kernel.* Differential pairs through push-and-shove
  (REQ_RTE_047, REQ_RTE_051) reuse the stage 2 line model; if that model cannot move two lines as
  one set, T3.008 exposes it in wave 1, before the pair tasks start.
- *GPU identity.* A GPU stage may only widen a candidate set; the CPU decides. Every offload task
  carries an identity test (GPU on, off, lavapipe, the other card) and the reviewer rejects any
  stage where floating point decides a result (REQ_UI_297).
- *GPU measurements on a shared machine.* Speed and frame-isolation numbers are taken on the
  machine with the RTX 4070 Ti and the RTX 4070, which also runs the owner's CFD jobs. Every
  timed bench uses the quiet-machine wait of stage 1: it waits until CPU load and GPU utilisation
  have stayed below the thresholds for the settling period, repeats a void run, and reports *not
  measured* (neither pass nor fail) if the machine never becomes quiet; no task stops, signals or
  re-prioritises any other process.
- *Foreign library formats.* Altium, PADS and Allegro library files are binary or loosely
  documented. Each reader is its own task with fixture files made for the test, reads only what
  the footprint model holds, and logs what it drops (REQ_LIB_085). The stage 4 board importers
  reuse these parsers.
- *Requirements that lean on stage 4.* A requirement whose statement needs the 3D viewer, panel
  outputs or managed libraries is allocated to stage 4; the stage 3 task keeps the groundwork
  and says so. The list is in the Gate section.

### Wave 1

#### T3.001 Signal crate and net metrics core [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_001, ARCH_CORE_003
- Depends on: none
- Files: crates/ticad-signal/ (new crate: Cargo.toml, src/lib.rs, src/metrics.rs, tests/metrics.rs);
  Cargo.toml (workspace member)
- Do: Create ticad-signal with `NetMetrics::of(snapshot, net)`: a graph walk over the connectivity
  clusters of one net giving routed length per layer, total length, pad count, via count and
  unrouted connection count, in integer nanometres. `path(pin_a, pin_b)` returns the length along
  the copper between two pins. Add `MetricsCache`, a derived-data consumer that recomputes only the
  nets a ChangeSet touched, parallel per net on the worker pool. No delay, package length or
  extended nets yet: later tasks add them as fields with defaults.
- Tests: metrics_length_matches_segment_sum (corpus board, every net: total equals the sum of its
  track and arc lengths); metrics_path_between_pins (branching net: the copper path, not the net
  total); metrics_cache_recomputes_only_touched_nets; metrics_identical_at_1_and_8_threads.
- Review focus: integer arithmetic for segments, arcs rounded once per arc in a fixed way;
  determinism (ARCH_CORE_009); the struct leaves room for delay and per-pad length without a
  breaking change; no dependency on ticad-drc or ticad-route.

#### T3.002 Library crate, Library trait and native directory library [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_001
- Depends on: none
- Files: crates/ticad-lib/ (new crate: Cargo.toml, src/lib.rs, src/library.rs, src/pretty.rs,
  tests/pretty.rs); crates/ticad-engine/src/structure.rs (FootprintLibs becomes a thin call into
  ticad-lib); Cargo.toml
- Do: Create ticad-lib with `trait Library { list, load, save, delete }` (generic over the item
  kind), the `LibId` (nickname:name) type and `PrettyLibrary`, the native `.pretty` directory of
  `.kicad_mod` files read and written through the lossless s-expression writer. Move the resolution
  logic of `ticad-engine::FootprintLibs` (search directories, `Lib:Name` to file) here with
  unchanged behaviour, so netlist import keeps working; the engine keeps a wrapper with the old
  signature.
- Tests: pretty_library_list_load_save_delete (temporary directory); pretty_save_round_trips_bytes
  (load then save of a KiCad footprint is byte-identical); netlist_import_still_resolves_footprints
  (the existing structure tests pass through the new crate).
- Review focus: the trait suits read-only foreign libraries and design-block and padstack libraries;
  no behaviour change for `ticad netlist`; no I/O on the UI thread.

#### T3.003 Interop crate with graphics import types and options [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_004
- Depends on: none
- Files: crates/ticad-interop/ (new crate: Cargo.toml, src/lib.rs, src/graphics/mod.rs); Cargo.toml
  (workspace member line)
- Do: Create `ticad-interop`, the crate for foreign formats (the foreign library readers of this
  stage, and in stage 4 the board importers and exporters and the stage 2 netlist readers, which
  stay in `ticad-engine/src/eco/` until then), with its graphics module: `ParsedDrawing { units,
  layers: Vec<SourceLayer> }` holding lines, arcs, circles, polylines, Béziers, closed regions and
  text in source units; `GraphicsOptions { unit, scale, origin, layer_map, line_width, fill_closed,
  group }`; and `to_graphics(&ParsedDrawing, &GraphicsOptions) -> Vec<Graphic>` converting once to
  nanometres. Parsers and the import command build on these.
- Tests: to_graphics_applies_unit_scale_and_origin; to_graphics_maps_layers_and_reports_unmapped;
  closed_shapes_become_filled_polygons_when_asked; curves_stay_arcs_and_beziers.
- Review focus: one rounding step, at conversion; curves are kept as curves where the model has
  them; unmapped source layers are reported, not dropped silently.

#### T3.004 Stage trait, dispatch table and GPU pool [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_006, ARCH_REND_001
- Depends on: none
- Files: crates/ticad-gpu/src/stage.rs (new), crates/ticad-gpu/src/pool.rs (new),
  crates/ticad-gpu/src/dispatch.rs (new), crates/ticad-gpu/src/lib.rs,
  crates/ticad-gpu/tests/stage.rs (new)
- Do: Add `trait Stage` with `run_cpu` and `run_gpu`, whose output is a candidate set the caller
  confirms on the CPU; `GpuPool { render, compute: Vec<Device> }` built at start-up by enumerating
  every Vulkan adapter (software adapters last); and `Dispatch`, the table `{stage, size class} ->
  Cpu | Gpu` with a `run(stage, input)` entry point that picks the path, falls back to `run_cpu`
  when no device is present or a GPU call fails, and counts which path ran. Keep `CapsuleBroadphase`
  and `compute_device()` working. Declare the preferences `gpu.compute` (auto, on, off),
  `gpu.render_adapter` and `gpu.compute_adapters`.
- Tests: stage_falls_back_to_cpu_without_device; dispatch_obeys_gpu_compute_off;
  pool_enumerates_adapters_on_lavapipe (one software adapter serves as render and compute);
  gpu_failure_mid_run_falls_back_and_reports.
- Review focus: a stage's GPU output type cannot carry a final result, only candidates; no blocking
  wait on the UI thread; device loss is handled, not unwrapped; adapter order is deterministic for a
  given machine.

#### T3.005 Per-net and per-group check scope in the DRC engine [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_007, ARCH_DRC_001
- Depends on: none
- Files: crates/ticad-drc/src/net_check.rs (new); crates/ticad-drc/tests/net_check.rs (new)
- Do: The stage 2 check registry already runs checks per tile, per net or per board (`Check::unit`),
  re-checks only the nets a commit touched, and its `Violation` record carries the rule and the
  measured and required values. Build on it, with no second registry or runner: add the unit `Group`
  (matched groups and differential pairs; a change to one member re-checks the group), the
  convenience traits `NetCheck { fn run_net(&Ctx, net) }` and `GroupCheck { fn run_group(&Ctx,
  group) }` that adapt to `Check`, and a `margin` value on `Violation` beside the stage 2 values,
  printed by the violation browser and reports.
- Tests: group_check_runs_once_per_group_in_stable_order;
  incremental_run_rechecks_only_touched_nets_and_their_groups;
  violation_prints_measured_limit_margin; net_and_group_checks_identical_at_1_and_8_threads.
- Review focus: stable violation order (net, then check, then position); a group membership change
  re-checks the whole group; no check is added here.

#### T3.006 Courtyards in the spatial index and one courtyard query [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_005, ARCH_GEOM_002
- Depends on: none
- Files: crates/ticad-drc/src/courtyard.rs (new); crates/ticad-geom/src/index.rs;
  crates/ticad-engine/src/lib.rs (the stage 2 placement resolver's overlap query calls the new
  code); crates/ticad-drc/tests/courtyard.rs (new)
- Do: Courtyard polygons exist: stage 1 gives `Footprint::courtyard(side)` as exact polygons from
  the courtyard-layer graphics, and stage 2's push and avoid placement has a bounded
  courtyard-overlap query. Do not rebuild either. Put the courtyards in the spatial index as their
  own item kind, report where a courtyard contour fails to close (with the gap position), and
  generalise the stage 2 query into `courtyard_hits(snapshot, footprint, trial_transform) ->
  Vec<Hit>`, which answers for one footprint at a trial position without changing the board, bounded
  to the footprint's neighbourhood. The stage 2 resolver is redirected to it, so there is one
  courtyard query.
- Tests: courtyards_indexed_per_side_and_updated_incrementally;
  unclosed_courtyard_reports_gap_location; courtyard_hits_at_trial_position_matches_full_check;
  stage_2_push_and_avoid_tests_unchanged; courtyard_query_bounded_on_largest_board (under 1 ms for
  one footprint).
- Review focus: the index rebuild stays incremental; the query is pure and safe to call from an
  interactive-class job; placement score results change only where the rectangle approximation was
  wrong.

#### T3.007 Free-space queries over the clearance map [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_ROUTE_003, ARCH_ROUTE_005
- Depends on: none
- Files: crates/ticad-route/src/freespace.rs (new); crates/ticad-route/tests/freespace.rs (new)
- Do: Expose the clearance map that path search rasterises as a reusable query:
  `free_corridor(segment, side, max_depth, net, width)` gives the legal depth beside a segment in
  steps, and `nearest_obstacles(point, direction)` gives the two bounding obstacles across a track.
  Results are candidates; callers commit through the route-session checker. Used by tuning, track
  centring and fanout.
- Tests: free_corridor_stops_at_obstacle_minus_clearance; nearest_obstacles_between_two_pads;
  freespace_ignores_own_net.
- Review focus: no second rasteriser: the same map and patching under dirty rectangles as path
  search; rule values come from the resolver.

#### T3.008 Multi-track route session core [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_ROUTE_004, ARCH_ROUTE_002
- Depends on: none
- Files: crates/ticad-route/src/multi.rs (new); crates/ticad-route/src/shove.rs (line-set entry
  point); crates/ticad-route/tests/multi.rs (new)
- Do: Add `MultiRoute`, n `Route` sessions driven by one centre line with a signed offset per
  member, exposing the same `to`, `via`, `undo`, `commit_ops` verbs. Each step is expanded to member
  segments (mitred so spacing holds round corners) and every member segment is checked by the
  existing checker; a reject names the member and the blocker. Add `shove::push_set`, which pushes
  with a set of lines as one so members are never pushed apart, and the matching `drag_set`. Pair
  and bus routing wrap this.
- Tests: multi_route_two_members_keep_offset_round_45_corner;
  multi_route_reject_names_member_and_blocker; push_set_moves_obstacle_once_for_both_members;
  multi_route_undo_steps_all_members.
- Review focus: single-track routing code paths unchanged (stage 2 tests green); the reject keeps
  the furthest legal point; if `push_set` needs a change to the line model, the reviewer checks the
  stage 2 shove tests and timings before merge.

#### T3.009 Rule syntax, property and unit diagnostics [S]
- Requirements: REQ_RUL_017
- Architecture: ARCH_RULE_004
- Depends on: none
- Files: crates/ticad-rules/src/validate.rs (new); crates/ticad-rules/tests/validate.rs (new)
- Do: `validate(text) -> Vec<Diagnostic>` with source spans: syntax errors, unknown rule kinds,
  unknown object properties and functions in scope expressions, values with a wrong or missing unit,
  minimum greater than maximum. Register `rule.validate`. The parser is not changed except to report
  spans where it has none.
- Tests: req_rul_017_syntax_error_has_span; req_rul_017_unknown_property_named;
  req_rul_017_unit_error_on_length_without_unit; valid_corpus_rule_files_have_no_diagnostics.
- Review focus: messages name the fix (UIG-114); spans are byte-exact so an editor can underline
  them; fast enough to run as the user types (under 1 ms for a typical file).

#### T3.010 Rule scope match preview and unreachable rules [S]
- Requirements: REQ_RUL_018, REQ_RUL_020
- Architecture: ARCH_RULE_004, ARCH_UI_009
- Depends on: none
- Files: crates/ticad-rules/src/matches.rs (new); crates/ticad-rules/tests/matches.rs (new)
- Do: `matches(scope, snapshot) -> Vec<ItemId>` using the evaluator's `could_match` pre-filter,
  parallel over index tiles. Command `rule.preview_scope RULE|EXPR` highlights the matched objects
  through the highlight state and returns the count; `rule.unreachable` lists enabled rules whose
  scope matches nothing, and a DRC run reports those rules as warnings before the checks start.
- Tests: req_rul_020_scope_preview_highlights_and_counts;
  req_rul_018_rule_matching_nothing_reported_before_drc; matches_identical_at_1_and_8_threads.
- Review focus: runs as a job on a snapshot, never on the UI thread (UIG-107); a rule shadowed by a
  higher-priority rule is not called unreachable here (that is the conflict task's subject).

#### T3.011 Conflicting rule detection [S]
- Requirements: REQ_RUL_019
- Architecture: ARCH_RULE_004
- Depends on: none
- Files: crates/ticad-rules/src/conflicts.rs (new); crates/ticad-rules/tests/conflicts.rs (new)
- Do: `conflicts(&RuleSet, snapshot) -> Vec<Conflict>`: pairs of enabled rules of one kind whose
  scopes can both match one item (or item pair) and whose value ranges do not intersect, or where a
  rule is fully shadowed by a higher-priority one. Command `rule.conflicts`; a DRC run reports them
  before the checks start.
- Tests: req_rul_019_disjoint_ranges_same_scope_reported; req_rul_019_shadowed_rule_reported;
  non_overlapping_scopes_are_not_conflicts.
- Review focus: no false positives on the corpus projects' rule files; the result names both rules
  and an example item.

#### T3.012 Break track [S]
- Requirements: REQ_RTE_083
- Architecture: ARCH_ROUTE_006
- Depends on: none
- Files: crates/ticad-route/src/edit/break_track.rs (new); crates/ticad-route/src/edit/mod.rs (new);
  crates/ticad-route/tests/edit_break.rs (new)
- Do: `break_at(track, point) -> Vec<Op>` splits a segment or arc at the point snapped onto it,
  giving two connected items with the original's net, width, layer and lock state. Command
  `route.break`. Creates the `edit` module that the other track-editing tasks add files to.
- Tests: req_rte_083_break_segment_keeps_connectivity; req_rte_083_break_arc_keeps_radius;
  break_at_end_point_is_refused.
- Review focus: connectivity unchanged after the break; the original's UUID stays on the first part.

#### T3.013 Corner fillets and arc to segment conversion [S]
- Requirements: REQ_RTE_086, REQ_RTE_087
- Architecture: ARCH_ROUTE_006
- Depends on: none
- Files: crates/ticad-route/src/edit/fillet.rs (new); crates/ticad-route/tests/edit_fillet.rs (new)
- Do: `fillet(selection, radius) -> Vec<Op>` replaces each selected corner between two segments by a
  tangent arc, shortening the segments, and skips (with a reason) corners where the radius does not
  fit or the result fails the region check. `arcs_to_segments(selection)` replaces each arc by the
  two segments meeting at the tangent intersection. Commands `route.fillet`, `route.unfillet`.
- Tests: req_rte_086_fillet_is_tangent_and_clears_drc;
  req_rte_086_too_large_radius_skipped_with_reason;
  req_rte_087_arc_back_to_corner_restores_segments.
- Review focus: tangency exact to the integer grid; locked items skipped; one undo step for a
  multi-corner selection.

#### T3.014 Unroute by segment, connection, net, component, room or board [S]
- Requirements: REQ_RTE_090
- Architecture: ARCH_ROUTE_006
- Depends on: none
- Files: crates/ticad-route/src/edit/unroute.rs (new); crates/ticad-engine/src/lib.rs (rip_net and
  delete_at call it); crates/ticad-route/tests/edit_unroute.rs (new)
- Do: Unroute by net and delete at a point exist (`rip_net`, `delete_at`). Add `unroute(scope) ->
  Vec<Op>` for the scopes segment, connection (pad to pad or to the next junction), net, component
  (routing attached to its pads up to the first junction), room and whole board, registered as
  `route.unroute`. tl `rip`, `del` and the MCP tools keep their names and behaviour and call the new
  function.
- Tests: req_rte_090_unroute_connection_stops_at_junction; req_rte_090_unroute_component_and_room;
  req_rte_090_unroute_board_leaves_zones; rip_and_del_unchanged (existing tl tests).
- Review focus: model-facing names stay stable; the reply counts what was removed.

#### T3.015 Track and via cleanup with preview list [M]
- Requirements: REQ_RTE_095, REQ_RTE_096
- Architecture: ARCH_ROUTE_006
- Depends on: none
- Files: crates/ticad-route/src/edit/cleanup.rs (new); crates/ticad-ui/src/dialogs/cleanup.rs (new);
  crates/ticad-route/tests/edit_cleanup.rs (new)
- Do: `cleanup(scope, &CleanupOptions) -> Vec<Op>` as queries over the connectivity graph: vias
  joining copper on one layer only, dangling track ends, tracks wholly inside a pad, duplicate and
  zero-length segments, collinear merges, and tracks shorting two nets; filtered by net, net class,
  layer or selection. `route.cleanup preview=true` returns the operation list without committing;
  the dialog shows that list as a table (item, reason), selecting a row frames the item, and Clean
  Up applies it.
- Tests: req_rte_095_removes_single_layer_via_and_dangling_track;
  req_rte_095_filter_by_net_class_and_layer;
  req_rte_096_preview_lists_every_item_then_apply_matches; cleanup_is_idempotent.
- Review focus: preview and apply are the same list; the confirming button names the action
  (UIG-092); table rules UIG-100 to UIG-103; nothing that changes connectivity is removed except the
  listed shorts.

#### T3.016 Teardrop generation and removal [M]
- Requirements: REQ_RTE_098, REQ_RTE_099
- Architecture: ARCH_ROUTE_006, ARCH_MODEL_007
- Depends on: none
- Files: crates/ticad-route/src/edit/teardrop.rs (new); crates/ticad-route/tests/edit_teardrop.rs
  (new)
- Do: `teardrops(scope, &TeardropParams) -> Vec<Op>` adds a teardrop at pad, via and
  track-width-change junctions as a generated object (kind teardrop) whose member is a zone with
  KiCad's teardrop attribute, so files round-trip. Parameters: length and width ratios and limits,
  straight or curved edges, and the size-ratio threshold below which none is made.
  `teardrops_remove(scope)` removes them for the selection or the board. Commands
  `route.teardrops.add`, `route.teardrops.remove`.
- Tests: req_rte_098_teardrop_at_pad_via_and_width_change; req_rte_098_ratio_threshold_suppresses;
  req_rte_099_remove_selected_and_all; teardrop_board_has_no_new_violations_in_kicad_cli (parity).
- Review focus: each teardrop is region-checked and a blocked one is skipped and counted; file form
  matches KiCad's; generation is deterministic.

#### T3.017 Route auto-completion under the registry [S]
- Requirements: REQ_RTE_023
- Architecture: ARCH_ROUTE_003
- Depends on: none
- Files: crates/ticad-edit/src/commands/route_auto.rs (new);
  crates/ticad-engine/tests/req_route_complete.rs (new)
- Do: Completion of the active route to its target exists (`route_auto`, tl `>>`). Register it as
  `route.complete` with the target defaulting to the nearest pad of the active connection; when no
  legal path exists, reply so with the furthest point reached and leave the route session open. Keep
  `route_auto` and `>>` as they are.
- Tests: req_rte_023_completes_to_target_when_path_exists;
  req_rte_023_reports_no_path_and_keeps_session; req_rte_023_same_board_by_registry_tl_mcp.
- Review focus: the path is replayed through the strict checker; no new search code.

#### T3.018 Autorouting scopes and routing selected connections [M]
- Requirements: REQ_RTE_027, REQ_RTE_153
- Architecture: ARCH_ROUTE_003, ARCH_API_006
- Depends on: none
- Files: crates/ticad-route/src/finish.rs; crates/ticad-route/src/scope.rs (new);
  crates/ticad-route/tests/finish_scope.rs (new)
- Do: The finishing router routes every remaining connection (`finish`, tl `fin`, MCP
  `route_finish`). Add `RouteScope` (all, net, net class, connection, component, area, selection of
  pads or ratsnest lines) to `FinishOptions`, so only connections in scope are attempted and rip-up
  never touches copper of nets outside the scope unless `rip_outside` is set. Command `route.auto
  scope=...`; `route.selected` is the selection scope with rip-up off, connections taken one after
  another in selection order.
- Tests: req_rte_153_scope_net_class_routes_only_that_class;
  req_rte_153_scope_area_component_and_connection;
  req_rte_027_selected_ratsnest_lines_routed_in_order; fin_without_scope_unchanged (existing finish
  tests).
- Review focus: results obey the interactive router's rules (replayed through the checker);
  deterministic order; it stays a tool the agent calls, with a compact reply stating routed, failed
  and ripped counts.

#### T3.019 Routing bundles and corridor-confined search [M]
- Requirements: REQ_RTE_055
- Architecture: ARCH_ROUTE_008, ARCH_ROUTE_003
- Depends on: none
- Files: crates/ticad-model/src/bundle.rs (new); crates/ticad-route/src/bundle.rs (new);
  crates/ticad-route/src/auto.rs (corridor constraint); crates/ticad-route/tests/bundle.rs (new)
- Do: Add `Bundle`, a planning object stored with the board and never fabricated: a polyline with a
  width, a layer set and a list of nets. Commands `route.bundle.add`, `.edit`, `.remove`, `.route`.
  Path search takes an optional corridor and confines its search window to it; `route.bundle.route`
  routes each member through the corridor in a fixed order and reports members that did not fit.
- Tests: req_rte_055_members_routed_inside_corridor; req_rte_055_bundle_saved_and_reloaded;
  req_rte_055_overfull_bundle_reports_unrouted_members.
- Review focus: bundles never appear in fabrication outputs or DRC; written so that KiCad ignores
  them; search without a corridor is unchanged.

#### T3.020 Pin swap during routing [S]
- Requirements: REQ_RTE_035
- Architecture: ARCH_ROUTE_003, ARCH_IO_005
- Depends on: none
- Files: crates/ticad-route/src/retarget.rs (new); crates/ticad-route/tests/retarget.rs (new)
- Do: When the active connection's target pad belongs to a swap group (stage 2), offer the
  equivalent pins as alternative targets: `route.swap_target` cycles them, and path search may pick
  the cheapest when the option `allow_pin_swap` is set. Finishing on a swapped pin commits the route
  and the pin swap (re-netting pads and copper, back-annotation record) as one commit.
- Tests: req_rte_035_route_to_equivalent_pin_swaps_nets;
  req_rte_035_swap_recorded_for_back_annotation; req_rte_035_no_swap_without_swap_group.
- Review focus: one undo step restores both route and nets; the stage 2 swap command is reused, not
  copied.

#### T3.021 Subnet jumper insertion [S]
- Requirements: REQ_RTE_036
- Architecture: ARCH_ROUTE_003
- Depends on: none
- Files: crates/ticad-route/src/jumper.rs (new); crates/ticad-route/tests/jumper.rs (new)
- Do: `route.jumper` places a jumper (a library footprint with a jumper pad group, or a two-pad
  board-only jumper) at the head of the active route, connects the route to one pad and continues
  from the other on the same net, so a connection blocked on a single-layer board is completed over
  the obstacle. The autorouter may use it, at a cost, when `allow_jumpers` is set.
- Tests: req_rte_036_jumper_completes_blocked_single_layer_connection;
  req_rte_036_connectivity_treats_jumper_pads_as_joined; req_rte_036_not_used_unless_allowed.
- Review focus: the stage 1 jumper pad groups are what joins the subnets; the jumper is a board-only
  component that a netlist update leaves alone.

#### T3.022 Arrange components in a rectangle, a room or outside the board [M]
- Requirements: REQ_BRD_124, REQ_BRD_125, REQ_BRD_126
- Architecture: ARCH_PLACE_002
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/pack.rs (new), crates/ticad-engine/src/place_auto/mod.rs
  (new); crates/ticad-engine/tests/req_arrange.rs (new)
- Do: A deterministic shelf packer over courtyard bounding boxes with a spacing parameter, keeping
  groups (by sheet path, room or value) together. Command `place.arrange target=rect|room|outside`:
  inside a rectangle the user drew, inside the room each component is assigned to, or in a compact
  block beside the board outline. Components that do not fit are left and listed.
- Tests: req_brd_124_arrange_in_rectangle_no_overlap; req_brd_125_arrange_in_room_stays_inside;
  req_brd_126_arrange_outside_outline; arrange_is_deterministic_and_one_undo_step.
- Review focus: locked components do not move; orientation and side are kept; no overlap by
  courtyard.

#### T3.023 Placement from and to a file [S]
- Requirements: REQ_BRD_132, REQ_BRD_133, REQ_LIB_150
- Architecture: ARCH_PLACE_002
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/table.rs (new; `place_table` moves here);
  crates/ticad-engine/tests/req_place_file.rs (new)
- Do: Placement from a table exists (`place_table`, tl `place`, MCP `place_table`: ref, x, y, rot,
  side). Register it as `place.from_file`; accept CSV and whitespace-separated text with a header or
  a column option, a unit option and an origin option (for files from MCAD); report unknown
  references and rows that failed. Add `place.to_file` writing the same format, so export then
  import leaves the board unchanged.
- Tests: req_brd_132_place_from_csv_moves_rotates_and_flips;
  req_brd_133_export_then_import_is_identity; req_lib_150_mcad_text_file_with_origin_and_units;
  place_table_tl_and_mcp_unchanged.
- Review focus: existing names and the CSV form keep working; a bad row never leaves a half-applied
  commit.

#### T3.024 Geographic re-annotation [S]
- Requirements: REQ_BRD_135
- Architecture: ARCH_PLACE_002, ARCH_IO_005
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/reannotate.rs (new);
  crates/ticad-engine/tests/req_reannotate.rs (new)
- Do: `place.reannotate direction=... side=front|back|both start=N [scope]` renumbers reference
  designators by board position (row or column sweeps with a grid tolerance), keeping prefixes, and
  records each change in the back-annotation change list of stage 2.
- Tests: req_brd_135_left_to_right_top_to_bottom; req_brd_135_back_side_and_start_number;
  req_brd_135_changes_appear_in_back_annotation.
- Review focus: one commit, so no reader sees duplicate references; locked references are kept on
  request.

#### T3.025 Placement density and congestion map [S]
- Requirements: REQ_BRD_137
- Architecture: ARCH_PLACE_002, ARCH_REND_004
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/density.rs (new; `HeatGrid` moves here);
  crates/ticad-ui/src/overlays/density.rs (new); crates/ticad-engine/tests/req_density.rs (new)
- Do: The GUI already draws a placement density heat map from `ticad-engine::HeatGrid`. Move the
  grid to the placement module, add a second mode, connection congestion (ratsnest crossings per
  cell against the routing capacity of the cell), compute it in a pipeline job, and draw it through
  the overlay renderer with a legend. Commands `view.density_map off|placement|congestion` and
  `place.density_map`, which returns the grid as text for agents.
- Tests: req_brd_137_density_grid_peaks_under_dense_cluster;
  req_brd_137_congestion_mode_peaks_at_crossing_bundle; req_brd_137_overlay_screenshot_has_legend.
- Review focus: computed off the UI thread and cached per revision (UIG-107); colours from tokens,
  with a legend so the map is not colour alone (UIG-027, UIG-045).

#### T3.026 Unplaced components report [S]
- Requirements: REQ_BRD_210
- Architecture: ARCH_PLACE_002
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/unplaced.rs (new);
  crates/ticad-engine/tests/req_unplaced.rs (new)
- Do: `place.unplaced` lists components that are outside the board outline or have never been moved
  since they were added, with reference, value, footprint and sheet; the generic table panel shows
  it and selecting a row selects the component.
- Tests: req_brd_210_lists_off_board_and_never_moved; req_brd_210_empty_when_all_placed.
- Review focus: "placed" is defined once and shared with the unplaced-component picker of stage 2.

#### T3.027 Automatic room generation [S]
- Requirements: REQ_BRD_143
- Architecture: ARCH_MODEL_004, ARCH_PLACE_002
- Depends on: none
- Files: crates/ticad-engine/src/place_auto/rooms.rs (new);
  crates/ticad-engine/tests/req_rooms_gen.rs (new)
- Do: `place.rooms.generate by=sheet|class [margin]` creates one room per schematic sheet path or
  component class, bound to those components and sized to the bounding box of their courtyards plus
  the margin; where the components are unplaced the room is sized to their packed area and put
  beside the board.
- Tests: req_brd_143_one_room_per_sheet_bound_to_components; req_brd_143_room_sized_to_contents;
  req_brd_143_rerun_updates_rooms_not_duplicates.
- Review focus: uses the stage 1 room model unchanged; hand-made rooms are not altered.

#### T3.028 Circuit matching for layout reuse [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLACE_003
- Depends on: none
- Files: crates/ticad-engine/src/reuse/matching.rs (new), crates/ticad-engine/src/reuse/mod.rs
  (new); crates/ticad-engine/tests/reuse_matching.rs (new)
- Do: `match_circuits(source_set, target_candidates) -> Mapping` giving component-to-component and
  net-to-net correspondence, tried in order: by schematic hierarchy path (the same relative path
  under another sheet instance), then by footprint and connectivity (graph matching seeded from
  unique footprints), leaving unmatched items listed for a manual mapping. A `Mapping` can be edited
  and checked (`is_complete`, `conflicts`), and parsed from text (`R1:R101,...`).
- Tests: match_by_hierarchy_on_multichannel_corpus_board; match_by_connectivity_without_hierarchy;
  ambiguous_parts_left_unmatched_not_guessed; mapping_is_deterministic.
- Review focus: never guesses between equivalent candidates; the net mapping covers internal nets
  and marks boundary nets; a pure function of the snapshot.

#### T3.029 Mounting holes and tooling holes [S]
- Requirements: REQ_BRD_213
- Architecture: ARCH_EDIT_003, ARCH_OUT_003
- Depends on: none
- Files: crates/ticad-engine/src/mech/holes.rs (new), crates/ticad-engine/src/mech/mod.rs (new);
  crates/ticad-engine/tests/req_mech_holes.rs (new)
- Do: `place_mechanical(kind, params, position)` builds a board-only footprint from parameters.
  `place.mounting_hole` (diameter, plated or not, pad ring, keep-out rule area radius, net) and
  `place.tooling_hole` (non-plated, diameter). Both are flagged so a netlist update leaves them
  alone, and tooling holes appear in the non-plated drill output of stage 2.
  Groundwork for REQ_BRD_216 (stage 4), whose acceptance test is written there.
- Tests: req_brd_213_plated_hole_with_ring_net_and_rule_area;
  req_brd_213_unplated_hole_has_no_copper; tooling_hole_in_npth_drill_file;
  mechanical_items_survive_netlist_update.
- Review focus: REQ_BRD_216 also names panel outputs, which are stage 4: here the hole carries the
  tooling attribute the panel writer will read. Round-trips as an ordinary KiCad footprint.

#### T3.030 Fiducials and assembly flagging [S]
- Requirements: REQ_BRD_214, REQ_BRD_215
- Architecture: ARCH_EDIT_003, ARCH_OUT_006
- Depends on: none
- Files: crates/ticad-engine/src/mech/fiducial.rs (new); crates/ticad-fab/src/outputs.rs (fiducial
  column and filter); crates/ticad-engine/tests/req_fiducials.rs (new)
- Do: `place.fiducial kind=global|local [for=REF]` builds a copper dot with a solder mask opening
  and a copper keep-out rule area, flagged as a fiducial (global, or local to a component). The
  placement file writer gains a type column and a template filter, so assembly outputs can mark or
  list fiducials.
- Tests: req_brd_214_fiducial_has_mask_opening_and_rule_area;
  req_brd_214_local_fiducial_bound_to_component; req_brd_215_fiducial_flagged_in_placement_file.
- Review focus: the default placement file of stage 2 stays byte-identical for boards without
  fiducials; no vendor-specific column names.

#### T3.031 Test point placement and flagging [S]
- Requirements: REQ_BRD_217, REQ_BRD_218
- Architecture: ARCH_EDIT_003, ARCH_MODEL_003
- Depends on: none
- Files: crates/ticad-engine/src/mech/testpoint.rs (new);
  crates/ticad-engine/tests/req_testpoints.rs (new)
- Do: `testpoint_set(pad, on)` sets the stage 1 test-point fabrication property on a pad or via.
  `place.test_point net=N kind=pad|via` adds a board-only single-pad footprint or a via on the net
  at the chosen point, flagged as a test point.
- Tests: req_brd_217_test_point_pad_and_via_on_net; req_brd_218_flag_existing_pad_as_test_point;
  test_point_flag_round_trips_in_file.
- Review focus: designation is the pad property and nothing else, so reports and checks have one
  source.

#### T3.032 Allowed component sides and orientations [S]
- Requirements: REQ_BRD_157, REQ_RUL_091, REQ_RUL_092
- Architecture: ARCH_DRC_005
- Depends on: none
- Files: crates/ticad-drc/src/checks/place_side.rs (new); crates/ticad-drc/tests/req_place_side.rs
  (new)
- Do: Two checks driven by the stage 1 rule kinds: a component on a board side that its rule scope
  or its own side restriction forbids, and a component whose orientation is not in the allowed set
  of its rule scope. Each violation names the component, the rule and the allowed values.
- Tests: req_brd_157_component_on_forbidden_side; req_rul_092_side_rule_scoped_by_class_and_area;
  req_rul_091_orientation_not_in_allowed_set; allowed_placements_give_no_violation.
- Review focus: orientation compared modulo 360 degrees, with no symmetry assumed; the incremental
  scope is the moved component.

#### T3.033 Component height check [S]
- Requirements: REQ_RUL_090
- Architecture: ARCH_DRC_005, ARCH_MODEL_004
- Depends on: none
- Files: crates/ticad-drc/src/checks/place_height.rs (new);
  crates/ticad-drc/tests/req_place_height.rs (new)
- Do: Flag a component whose height attribute is outside the minimum and maximum of the height
  region (stage 1) it stands in on its board side, or of a height rule whose scope matches it. A
  component with no height in a restricted region is reported once as "height unknown".
- Tests: req_rul_090_too_tall_in_height_region; req_rul_090_side_specific_limit;
  req_rul_090_unknown_height_reported_once.
- Review focus: uses the height attribute only (height from a 3D model is stage 4); the region test
  uses the footprint's body outline, not its anchor.

#### T3.034 Fiducial presence and clearance checks [S]
- Requirements: REQ_RUL_093, REQ_RUL_094
- Architecture: ARCH_DRC_005
- Depends on: none
- Files: crates/ticad-drc/src/checks/fiducial.rs (new);
  crates/ticad-drc/tests/req_fiducial_checks.rs (new)
- Do: A board-level check that each assembled side has at least the number of global fiducials the
  assembly rule requires (and local ones for the components the rule scope names), and a clearance
  check of copper, mask openings and silkscreen around fiducials, and of any object around tooling
  holes, against the rule value.
- Tests: req_rul_093_too_few_fiducials_on_assembled_side; req_rul_093_unassembled_side_needs_none;
  req_rul_094_copper_inside_fiducial_clearance; req_rul_094_component_inside_tooling_hole_clearance.
- Review focus: fiducials and tooling holes are identified by their attributes, not by footprint
  name.

#### T3.035 Escape feasibility and pad dispersal checks [S]
- Requirements: REQ_RUL_095, REQ_RUL_096
- Architecture: ARCH_DRC_009
- Depends on: none
- Files: crates/ticad-drc/src/checks/escape.rs (new); crates/ticad-drc/tests/req_escape_checks.rs
  (new)
- Do: For footprints above a pin-count and pitch threshold: an escape feasibility estimate (pins to
  escape per ring against the channel capacity given by pitch, pad size, track width, clearance and
  the signal layers available; a violation gives the shortfall and the layer count that would do),
  and a pad dispersal check of pad-to-pad spacing and pad density against the assembly rule.
- Tests: req_rul_095_bga_needing_more_layers_flagged_with_count; req_rul_095_feasible_bga_passes;
  req_rul_096_pad_spacing_below_assembly_rule.
- Review focus: stated as an estimate in the violation text; rule values through the resolver; no
  routing is attempted.

#### T3.036 Test point rule checks [S]
- Requirements: REQ_RUL_145
- Architecture: ARCH_DRC_009
- Depends on: none
- Files: crates/ticad-drc/src/checks/testpoint.rs (new);
  crates/ticad-drc/tests/req_testpoint_rules.rs (new)
- Do: Check every pad flagged as a test point against the test-point rule: allowed side, minimum
  probe pad size, centre-to-centre spacing between test points, not under a component body or
  courtyard, and position on the probe grid. Exposes `valid_test_points(snapshot)` for the coverage
  report and the automatic generator.
- Tests: req_rul_145_wrong_side_small_pad_and_spacing; req_rul_145_under_component_and_off_grid;
  valid_test_points_excludes_violating_ones.
- Review focus: spacing is a pair check in the tile scheme with stable ordering; one definition of
  "valid".

#### T3.037 Acid trap and sliver checks completed for the manufacturability suite [S]
- Requirements: REQ_RUL_198
- Architecture: ARCH_DRC_009, ARCH_DRC_003
- Depends on: none
- Files: crates/ticad-drc/src/checks/copper_shape.rs (exists from stage 2: extend),
  crates/ticad-drc/src/checks/mask_sliver.rs (new); crates/ticad-drc/tests/req_dfm_copper.rs (new)
- Do: Stage 2 already flags copper slivers and acute-angle copper features (its copper shape check)
  and solder mask webs between pads. Add only what the manufacturability suite still lacks, without
  a second sliver or acid-trap check: the acute angle between a track and a pad edge and between two
  tracks at a junction as its own violation type with its own limit (an acid trap), reported by the
  stage 2 check; and slivers of solder mask away from pads (between openings of tracks, zones and
  vias), found on the merged mask polygons per layer and tile. Limits come from rule values, so the
  suite can take them from a profile.
- Tests: req_rul_198_acid_trap_at_acute_track_junction;
  req_rul_198_copper_sliver_between_zone_cutouts; req_rul_198_mask_sliver_between_pads;
  clean_corpus_board_has_no_false_slivers.
- Review focus: tile results merge without duplicates at tile borders; exact integer geometry; stays
  within the batch DRC time budget of stage 2 on the largest board.

#### T3.038 Spreadsheet constraint editor [M]
- Requirements: REQ_RUL_002
- Architecture: ARCH_UI_016, ARCH_UI_010
- Depends on: none
- Files: crates/ticad-ui/src/panels/constraints.rs (new); crates/ticad-ui/tests/req_constraints.rs
  (new)
- Do: A Constraints panel built on the virtualised `ItemTable`: nets, net classes, differential
  pairs and groups as rows (one tab each); columns for the rule values that apply (width, clearance,
  via, length minimum and maximum, pair gap, impedance); a cell edit issues the `rule.*` or
  net-class command that sets that value at that row's scope. The panel holds no rule state: it
  re-reads the RuleSet on every change event. A `MeasuredColumns` hook is left for the task that
  adds measured values.
- Tests: req_rul_002_rows_for_nets_classes_pairs_groups;
  req_rul_002_cell_edit_sets_scoped_value_one_undo_step;
  req_rul_002_refreshes_when_rule_file_changes; constraints_table_frame_cost_on_largest_board.
- Review focus: a panel, not a dialog (UIG-089); table rules UIG-100 to UIG-103; inherited values
  shown differently from set ones without colour alone (UIG-045); tabular digits (UIG-034); contents
  computed off the UI thread (UIG-107).

#### T3.039 Class-to-class clearance matrix [S]
- Requirements: REQ_RUL_030
- Architecture: ARCH_UI_016, ARCH_RULE_001
- Depends on: none
- Files: crates/ticad-ui/src/panels/clearance_matrix.rs (new);
  crates/ticad-ui/tests/req_clearance_matrix.rs (new)
- Do: A matrix view of net class against net class with selectors for object pair type (track, pad,
  via, zone combinations) and layer; each cell shows the resolved clearance, and an edit creates or
  updates the two-scope clearance rule for that class pair, pair type and layer.
- Tests: req_rul_030_cell_edit_sets_class_pair_clearance; req_rul_030_per_layer_and_pair_type;
  req_rul_030_resolver_and_drc_use_matrix_value.
- Review focus: no private storage: the matrix is a view of rules, and a rule written by hand that
  fits the pattern shows in it; table rules UIG-100, UIG-101; invalid values per UIG-098.

#### T3.040 Docked constraint panel for the selection [S]
- Requirements: REQ_RUL_012
- Architecture: ARCH_UI_016
- Depends on: none
- Files: crates/ticad-ui/src/panels/selection_rules.rs (new);
  crates/ticad-ui/tests/req_selection_rules.rs (new)
- Do: A docked panel listing, for the current selection, each rule kind with the value that applies
  and the rule it comes from (from the resolver's explanation), editable in place: an edit changes
  that rule or, on request, adds an override rule scoped to the selection. Jump to Rule opens the
  rule in the rule editor.
- Tests: req_rul_012_shows_resolved_rules_for_selected_track;
  req_rul_012_edit_creates_override_for_selection; req_rul_012_updates_on_selection_change.
- Review focus: form layout UIG-095 to UIG-099; mixed selections show "(mixed)" (UIG-097); the
  resolver query runs off the UI thread.

#### T3.041 In-context rule documentation [S]
- Requirements: REQ_RUL_024
- Architecture: ARCH_UI_016, ARCH_RULE_002
- Depends on: none
- Files: crates/ticad-rules/src/docs.rs (new); crates/ticad-ui/src/panels/rule_help.rs (new);
  crates/ticad-rules/tests/req_rule_docs.rs (new)
- Do: A documentation table in ticad-rules with one entry per rule kind, object property and
  expression function (signature, units, one example), generated from the tables the parser and
  evaluator use so it cannot fall behind. The rule editors show the entry for the item under the
  text cursor in a help pane; `rule.help TOPIC` returns it as text for tl and MCP.
- Tests: req_rul_024_every_rule_kind_property_and_function_documented (fails when one is added
  without an entry); req_rul_024_help_for_token_under_cursor; req_rul_024_rule_help_command_text.
- Review focus: wording rules UIG-118, UIG-122; every example is valid (each is parsed in the test).

#### T3.193 Wire bond object: model, file, connectivity and commands [M]
- Requirements: REQ_RUL_220
- Architecture: ARCH_MODEL_003, ARCH_MODEL_001, ARCH_CONN_001
- Depends on: none
- Files: crates/ticad-model/src/wire_bond.rs (new); crates/ticad-model/src/item.rs (one variant);
  crates/ticad-conn/src/lib.rs (bond edges); crates/ticad-edit/src/commands/wire_bond.rs (new);
  crates/ticad-model/tests/req_wire_bond_object.rs (new)
- Do: Add the item kind `WireBond { uuid, die_pad, finger_pad, diameter, material, loop_profile, net
  }`: the two ends name pads by UUID (a pad of the die's footprint and a substrate bond-finger pad),
  the diameter is a length, the material a name (gold, aluminium, copper or user text), the loop
  profile a kind with a loop height and optional intermediate points, and the net is that of its
  pads (a bond between pads of different nets is refused). It implements `Reflect`, so `object.add`,
  `object.set`, `object.get` and `object.remove` work on it and it is undoable like every item; it
  is stored in the board file through the extension properties of stage 1, so KiCad ignores it and
  ticad round-trips it. Connectivity treats a bond as a connection between its two pads, so the
  ratsnest line between them goes away and the unrouted count drops. Register `place.wire_bond
  DIE_PAD FINGER_PAD [diameter] [material] [loop]`, `edit.wire_bond` and `place.wire_bonds_auto
  DIE_REF` (the nearest free finger pad of the same net for every die pad). A bond follows its pads
  when either footprint moves and is removed with either pad.
- Tests: req_rul_220_wire_bond_joins_die_pad_to_bond_finger_with_diameter_material_loop_profile_and_net
  (place by command, read every property back, save and reload byte-identically);
  req_rul_220_place_edit_and_delete_by_command_each_one_undo_step (registry, tl and MCP give
  identical boards); wire_bond_connects_its_pads_in_connectivity;
  wire_bond_between_different_nets_refused;
  wire_bond_follows_moved_footprint_and_is_removed_with_its_pad;
  board_with_wire_bonds_still_opens_in_kicad.
- Review focus: ends are pad UUIDs, never coordinates; lengths are integer nanometres; no per-kind
  code in the generic object commands; boards without bonds are byte-identical to before.

#### T3.195 Input latency on the reference board: profile and fix the UI thread [M]
- Requirements: none (infrastructure; the stage 2 input-latency requirement, carried over)
- Architecture: ARCH_UI_001, ARCH_CORE_004, ARCH_REND_002
- Depends on: none
- Files: crates/ticad-ui/src/latency.rs, crates/ticad-ui/src/app.rs, crates/ticad-ui/src/canvas.rs,
  crates/ticad-ui/src/overlays/, crates/ticad-render/src/, crates/ticad-engine/src/handle.rs,
  crates/ticad-ui/tests/latency.rs, apps/ticad/src/main.rs, scripts/gpu_bench.sh,
  bench/stage2-latency-2026-12-20.txt (read)
- Do: The stage 2 gate (main 4a73c79e, 2026-12-20) measured REQ_UI_281 on the RTX 4070 with the
  quiet limits off (`ticad bench latency target/refboard.kicad_pcb --corpus corpus/boards --gui
  --gpu "NVIDIA GeForce RTX 4070" --wait-quiet 60 --quiet-cpu 100 --quiet-gpu 101
  --quiet-run-queue 1000 --settle 1 --quiet-attempts 1`):
  on the reference board (20,000 components, 200,000 tracks, 50 layers) the largest input-to-present
  time was 160 ms idle and 859 ms while long operations ran, with 845 ms of it inside the UI
  thread's `ui` section; over all boards 12-22 % of 1,774 inputs took over 5 ms
  (`bench/stage2-latency-2026-12-20.txt`). The lavapipe test `req_ui_281_visible_response_within_5_ms`
  passes today, so only the hardware run shows the failure. The guarded gate runs were reported as not measured,
  because a bound miss with any over-limit load sample is voided (T2.599). Find what the UI thread
  does per input in proportion to board size: add per-phase timing to the latency probe (event
  handling, engine snapshot access, overlay build, scene update and upload, egui layout, present
  wait) and record it in the report. Then move every board-sized piece off the UI thread or bound
  it per frame, as ARCH_REND_002 and the stage 2a latency rule already require (workers build;
  the UI thread uploads bounded pieces and shows the last image). Report the per-phase numbers
  before and after in the PR. If one change is not enough to meet 5 ms, say which phases remain
  and over how much, so the follow-up tasks can be written; do not loosen the bound or the guard.
- Tests: latency_report_has_phase_breakdown; refboard_input_latency_within_bound (hardware GPU
  only, ignored on lavapipe; `scripts/gpu_bench.sh` runs the same check through `ticad bench
  latency`, and the PR records its result on both cards); no_board_sized_work_on_ui_thread (a
  unit test that counts items visited by the UI thread per input on a synthetic 200,000-track
  board and bounds it).
- Review focus: the 5 ms bound and the quiet guard unchanged; nothing deferred indefinitely (a
  pending result shows the previous image, UIG-108).

#### T3.196 Frame rate when layers must be redrawn [S]
- Requirements: none (infrastructure; the frame-rate requirement of stage 2)
- Architecture: ARCH_REND_002
- Depends on: none
- Files: crates/ticad-ui/src/fps.rs, crates/ticad-ui/tests/fps.rs, apps/ticad/src/main.rs,
  scripts/gpu_bench.sh
- Do: The stage 2 gate's `bench fps` runs recorded `geom 0 comp 60`. That is the designed invariant
  (`FpsReport::check` fails on any geometry pass on the UI thread; layers re-render off it while the
  previous image is shown shifted and scaled, UIG-108), so keep it. What is not measured is the
  other half: after a zoom that crosses a cache level, how long until the re-rendered, sharp image
  replaces the scaled one. Add a sequence that crosses zoom levels, keep 30 fps and `geom 0` over
  its frames, and also report the time from each such zoom to the re-rendered image (max and
  p95) on the reference board, with a bound recorded in the report (propose one in the PR from
  the measurement; UIG-108 gives the behaviour, not a number).
- Tests: fps_sequence_crosses_cache_levels (the tour invalidates every layer cache at least once,
  still `geom 0`); rerender_time_reported_and_bounded.
- Review focus: the reference-size check (`check_reference_size`) still applies.

#### T3.197 Connectivity serial fraction trend [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_009
- Depends on: none
- Files: crates/ticad-conn/src/, scripts/scale_check.sh (read)
- Do: `scripts/scale_check.sh` at the stage 2 gate warned that connectivity's serial fraction rises
  with threads, 0.041 at 2 threads to 0.091 at 6 (+0.050, flag at +0.03; it rose +0.039 at the
  previous gate). Profile the connectivity rebuild at 1-6 threads on the reference board, find
  the part that serialises (a merge, a lock or a sequential pass) and parallelise or shorten it.
  Results stay identical at every thread count.
- Tests: conn_identical_at_1_2_8_threads (existing, must still pass); the scale check's
  connectivity trend under +0.03 on the GPU machine, recorded in the PR.
- Review focus: determinism.

#### T3.198 Status bar messages and the Measure hint [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: none
- Files: crates/ticad-ui/src/status.rs, crates/ticad-edit/src/tools/measure.rs,
  crates/ticad-ui/tests/conformance.rs, crates/ticad-ui/locales/en.ftl, crates/ticad-ui/locales/qps.ftl
- Do: The first three minor findings of the stage 2 final UI review (`bench/stage2-uig-final.md`;
  its other minor findings stay recorded there for a later polish task): transient
  messages (the select hover summary, the violation marker message) are cut to one word in qps and
  elided in English, because indicators give way only to a tool hint (`status.rs` around line
  463): let them give way to transient messages too. The Measure hint is built in English with
  " | " separators (`tools/measure.rs` around 548-556), so its next expected input is the part that
  is cut: make it translated " · " parts with the next input first. The T2.608 check
  (`check_status_bar_for_captured_screen` in `conformance.rs`) covers only dark en and qps and
  ignores transient messages: extend it to transient messages and to the light variant.
- Tests: transient_message_first_part_whole (select and violation_marker, en and qps);
  measure_hint_next_input_shown; the extended captured-screen check.
- Review focus: `select_*`, `violation_marker_*`, `measure_*` screenshots.

#### T3.199 Stage 2 UI polish: remaining review findings [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003
- Depends on: none
- Files: crates/ticad-edit/src/overlays/markers.rs, crates/ticad-ui/src/overlays/,
  crates/ticad-ui/src/status.rs, crates/ticad-ui/src/panels/, crates/ticad-ui/src/tokens.rs,
  crates/ticad-ui/tests/conformance.rs, bench/stage2-uig-final.md (read)
- Do: Fix (after T3.198 is merged; both edit `status.rs`) the minor findings of the stage 2 final UI review that T3.198 does not cover (all are
  listed in `bench/stage2-uig-final.md`). Chief among them: canvas label offsets do not follow the
  UI scale (at 150 % and 200 % the net labels in `violation_marker_*` overlap and the marker
  label touches its glyph; `emit_marker_label` uses a fixed 12 px offset; the move snap label sits
  on the footprint outline), so scale every canvas label offset by the UI scale; with no board the
  status bar's zoom cell disappears and later cells shift (UIG-015); the F.Mask swatch differs
  between themes and from the canvas; History rows are never captured (add a screen with rows);
  plus the remaining elided cells, the Object List last row and the `_200w` toolbox scroll
  indicator named in the review.
- Tests: canvas_labels_clear_at_every_scale (100, 150 and 200 %); status_cells_stable_without_board;
  layer_swatch_matches_canvas_colour; history_rows_screen_in_catalogue.
- Review focus: the named screens at 150 % and 200 %.

### Wave 2

#### T3.042 Delay model: layer velocity and via barrels [S]
- Requirements: REQ_RTE_071
- Architecture: ARCH_SIG_001, ARCH_MODEL_002
- Depends on: T3.001
- Files: crates/ticad-signal/src/delay.rs (new); crates/ticad-signal/tests/req_delay.rs (new)
- Do: Add the z-axis part of every via to `NetMetrics`: the barrel length between the two layers the
  signal enters and leaves at that via, from the layer stack thicknesses (not the full via span), as
  a separate `via_length` term included in totals by a board setting that defaults to on. Add
  `velocity(layer)` from the stack (effective dielectric constant of the layer's surroundings, or a
  per-layer override) and a delay per segment and via, summed in integer femtoseconds.
- Tests: req_rte_071_via_barrel_uses_layers_entered_and_left;
  req_rte_071_total_with_and_without_barrels; delay_on_inner_layer_slower_than_outer;
  delay_sum_is_order_independent.
- Review focus: no floating-point accumulation across segments (convert per segment, sum integers);
  the unused part of a barrel is not counted here; the setting is stored with the board.

#### T3.043 Pad package length and delay in totals [S]
- Requirements: REQ_RTE_072
- Architecture: ARCH_SIG_001, ARCH_MODEL_003
- Depends on: T3.001
- Files: crates/ticad-signal/src/package.rs (new); crates/ticad-signal/tests/req_package_length.rs
  (new)
- Do: Read the per-pad package (die) length and delay properties of the pad model and add them to
  net and path totals as a separate `package` term; where only a length is given, delay comes from a
  board-level package velocity setting. `NetMetrics` reports routed, via and package parts
  separately so views can show each.
- Tests: req_rte_072_pad_die_length_added_to_net_total; req_rte_072_pad_delay_used_when_given;
  req_rte_072_path_between_pins_counts_only_its_two_pads.
- Review focus: KiCad's pad-to-die length and delay fields round-trip unchanged; the term is zero
  when the properties are absent.

#### T3.044 Extended nets and pin-pair paths through series parts [M]
- Requirements: REQ_RTE_073, REQ_RUL_037
- Architecture: ARCH_SIG_001, ARCH_RULE_001
- Depends on: T3.001
- Files: crates/ticad-signal/src/extnet.rs (new); crates/ticad-signal/tests/req_extended_net.rs
  (new)
- Do: Build extended nets: nets joined through two-pin series components, from the stage 1
  extended-net definitions and automatically for components whose class is marked series (such as
  series resistors and coupling capacitors). `ExtNetMetrics::path(source_pin, dest_pin)` walks net
  A, crosses the component (adding a per-component length or delay if set) and continues on net B.
  The resolver sees the extended net as a scope, so length, delay and topology rules written on it
  apply from source to destination.
- Tests: req_rte_073_path_through_series_resistor_sums_both_nets;
  req_rul_037_length_rule_on_extended_net_resolves; req_rul_037_auto_extended_net_from_series_class;
  pull_up_resistor_is_not_a_series_part.
- Review focus: a two-pin part to a power net is never treated as series; ambiguous chains are
  reported, not guessed; automatic extended nets get deterministic names.

#### T3.045 Differential pair coupling profile [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_001
- Depends on: T3.001
- Files: crates/ticad-signal/src/pair.rs (new); crates/ticad-signal/tests/pair_profile.rs (new)
- Do: `pair_profile(snapshot, pair) -> PairProfile`: walk both legs of a differential pair from one
  end and split them into runs that are coupled (parallel, same layer, gap within the rule's range)
  and uncoupled, giving per run the gap, the length of each leg and the running length difference at
  each run boundary; plus totals (coupled length, uncoupled length per leg, end-to-end skew). Read
  by the routing readout, tuning and the pair checks.
- Tests: pair_profile_fully_coupled_pair_has_zero_uncoupled;
  pair_profile_breakout_counted_as_uncoupled; pair_profile_running_skew_at_each_corner;
  pair_profile_on_corpus_pair.
- Review focus: gap measured edge to edge in integers; corners handled (the inner leg is shorter);
  stable run order.

#### T3.046 Reference planes of each signal layer [S]
- Requirements: REQ_RTE_171
- Architecture: ARCH_SIG_002, ARCH_MODEL_002
- Depends on: T3.001
- Files: crates/ticad-signal/src/refplane.rs (new);
  crates/ticad-signal/tests/req_reference_planes.rs (new)
- Do: `reference_planes(stack, layer) -> { above, below }`: the nearest copper layers of plane or
  mixed type on each side with the dielectric heights between, taken from the layer stack, with a
  per-layer user override stored in the stack; exposed as read-only properties of each layer. The
  impedance, delay and return-path code reads this and nothing else for reference layers (`velocity`
  takes its heights from here once both are merged).
- Tests: req_rte_171_microstrip_has_one_reference_stripline_two;
  req_rte_171_override_replaces_derived_plane;
  req_rte_171_recorded_per_layer_and_recomputed_on_stack_change;
  req_rte_171_layer_without_reference_reported.
- Review focus: single source: no other module derives reference layers.

#### T3.047 Closed-form impedance models [M]
- Requirements: REQ_RUL_188
- Architecture: ARCH_SIG_002
- Depends on: T3.001
- Files: crates/ticad-signal/src/impedance.rs (new); crates/ticad-signal/tests/req_impedance.rs
  (new)
- Do: `impedance(structure, width, gap, &Stackup) -> Ohms` and the effective dielectric constant for
  surface and embedded microstrip, symmetric and offset stripline, coplanar waveguide with ground,
  and the edge-coupled differential form of each, from published closed-form equations (the source
  of each cited in the code), with copper thickness and solder mask corrections;
  `solve_width(target, structure, gap, &Stackup)` by bracketed root finding on a 1 nm grid. Each
  model has a validity range; outside it the result is flagged.
- Tests: req_rul_188_microstrip_and_stripline_match_reference_values (published cases, within 2 per
  cent); req_rul_188_coplanar_embedded_and_differential_cases; solve_width_inverts_impedance;
  out_of_range_geometry_is_flagged.
- Review focus: each formula has its source and validity range; evaluation in microseconds with no
  allocation; `solve_width` returns the same integer width on every run (fixed iteration, rounding
  stated).

#### T3.048 Analysis trait, result tables and overlay data [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_003, ARCH_REND_004
- Depends on: T3.001
- Files: crates/ticad-signal/src/analysis.rs (new); crates/ticad-signal/tests/analysis.rs (new)
- Do: `trait Analysis { fn id(); fn params() -> Schema; fn run(&Snapshot, &Params, &JobCtx) ->
  AnalysisResult }`, where a result is a typed table (columns with units) plus optional per-item
  scalar overlay data with a legend range. A registry of analyses; `analysis.run ID [params]` as a
  foreground job, parallel per net, with progress and cancel; `analysis.export ID FILE` writing the
  table as CSV or JSON.
- Tests: analysis_runs_as_job_with_progress_and_cancel; analysis_result_table_exports_csv_and_json;
  analysis_results_identical_at_1_and_8_threads (with a stub analysis).
- Review focus: results are tied to the revision they were computed for; no solver; rows in a stable
  order.

#### T3.049 Track current and fusing calculators [S]
- Requirements: REQ_RUL_209, REQ_RUL_214
- Architecture: ARCH_SIG_004
- Depends on: T3.001
- Files: crates/ticad-signal/src/calc/current.rs (new), crates/ticad-signal/src/calc/mod.rs (new),
  crates/ticad-signal/data/ipc2152.toml (new); crates/ticad-signal/tests/req_calc_current.rs (new)
- Do: Pure functions registered as commands (`calc.track_current`, `calc.fusing_current`): track
  width against current and temperature rise by the IPC-2221 formula (inner and outer layers) and by
  IPC-2152 from a data file of the chart fits, in either direction, reporting resistance, voltage
  drop and power loss for a given length; and fusing current and time by the Onderdonk equation. The
  `calc` module holds the typed-quantity helpers the other calculators share.
- Tests: req_rul_209_ipc2221_width_for_current_matches_worked_example;
  req_rul_209_ipc2152_result_from_data_file; req_rul_209_reports_resistance_drop_and_loss;
  req_rul_214_onderdonk_fusing_current.
- Review focus: formulas and constants cited; the standards' numbers are data, not code; the
  commands appear in the palette with typed parameters (UIG-063, UIG-079).

#### T3.050 Via properties calculator [S]
- Requirements: REQ_RUL_210
- Architecture: ARCH_SIG_004
- Depends on: T3.001
- Files: crates/ticad-signal/src/calc/via.rs (new); crates/ticad-signal/tests/req_calc_via.rs (new)
- Do: `calc.via`: from drill, pad and anti-pad diameters, plating thickness, barrel length and
  dielectric constant, give resistance, current capacity for a temperature rise, thermal resistance,
  capacitance and inductance, with the formula source named for each. The command pre-fills its
  parameters from a selected via.
- Tests: req_rul_210_via_resistance_and_current_capacity;
  req_rul_210_via_thermal_resistance_capacitance_inductance; req_rul_210_defaults_from_selected_via.
- Review focus: units typed end to end; results state their approximation.

#### T3.051 Electrical spacing calculators [S]
- Requirements: REQ_RUL_212, REQ_RUL_213
- Architecture: ARCH_SIG_004
- Depends on: T3.001
- Files: crates/ticad-signal/src/calc/spacing.rs (new),
  crates/ticad-signal/data/ipc2221_spacing.toml (new), crates/ticad-signal/data/iec60664.toml (new);
  crates/ticad-signal/tests/req_calc_spacing.rs (new)
- Do: `calc.spacing_ipc2221` (voltage and conductor case, internal, external, coated and uncoated,
  give the minimum spacing, with the per-volt rule above the table) and `calc.creepage_iec60664`
  (working voltage, pollution degree, material group and overvoltage category give clearance and
  creepage). The tables are data files the user can replace.
- Tests: req_rul_212_internal_external_coated_uncoated_cases; req_rul_212_per_volt_rule_above_table;
  req_rul_213_creepage_by_pollution_degree_and_material_group;
  req_rul_213_clearance_by_overvoltage_category.
- Review focus: the reviewer checks table values against the cited tables; a missing or malformed
  table is reported with its file name (UIG-114).

#### T3.052 Delay, wavelength and auxiliary calculators [M]
- Requirements: REQ_RUL_216, REQ_RUL_217
- Architecture: ARCH_SIG_004
- Depends on: T3.001
- Files: crates/ticad-signal/src/calc/wave.rs (new), crates/ticad-signal/src/calc/aux.rs (new),
  crates/ticad-signal/data/galvanic.toml (new); crates/ticad-signal/tests/req_calc_aux.rs (new)
- Do: `calc.delay_wavelength` converting between length, delay, frequency and wavelength for an
  effective dielectric constant; and the small calculators: RF attenuators (pi, tee, bridged tee),
  regulator feedback dividers, nearest E-series values, resistor colour codes both ways, cable size
  (gauge, area, resistance, current) and galvanic corrosion between two metals from a data table.
- Tests: req_rul_216_length_delay_frequency_wavelength_round_trip;
  req_rul_217_pi_and_tee_attenuator; req_rul_217_regulator_divider_with_e_series;
  req_rul_217_colour_code_both_ways; req_rul_217_cable_size_and_galvanic_pair.
- Review focus: each calculator is a pure function with typed inputs; no GUI code here.

#### T3.053 Net statistics panel [S]
- Requirements: REQ_UI_102, REQ_UI_103
- Architecture: ARCH_UI_010, ARCH_SIG_001
- Depends on: T3.001
- Files: crates/ticad-ui/src/panels/net_stats.rs (new); crates/ticad-ui/tests/req_net_stats.rs (new)
- Do: Add to the stage 2 net panel the columns it lacks, fed by `MetricsCache`: pad count, via
  count, unrouted connection count, routed length per layer (one column per copper layer, hidden by
  default beyond the total), signal delay and die (package) length. Delay and die length show what
  the model holds as the other wave 2 tasks fill it in; the panel needs no change then.
- Tests: req_ui_102_columns_present_and_match_metrics; req_ui_102_updates_after_route_commit;
  req_ui_102_per_layer_lengths_sum_to_total; net_stats_scroll_cost_on_largest_board;
  req_ui_103_sort_filter_and_group_rows_by_any_column (every column of the finished panel, including
  the per-layer length, delay and die length columns added here, sorts, filters and groups the
  rows).
- Review focus: table rules UIG-100 to UIG-103; virtualised and computed off the UI thread
  (UIG-107); units in headers, tabular digits (UIG-034); the stage 2 sorting and filtering still
  work. The gate re-runs the test with delay and die length present.

#### T3.054 Courtyard overlap and component clearance checks [S]
- Requirements: REQ_RUL_051, REQ_BRD_203
- Architecture: ARCH_DRC_005
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/courtyard_overlap.rs (new);
  crates/ticad-drc/tests/req_courtyard_overlap.rs (new)
- Do: A pair check over courtyard items in the tile scheme: flag courtyards on the same side that
  overlap or are closer than the component clearance the resolver gives for the pair (scoped by
  component class, board side or rule area). KiCad's `courtyards_overlap` is the zero-clearance case
  and is compared with the oracle.
- Tests: req_rul_051_overlapping_courtyards_flagged; req_rul_051_closer_than_courtyard_clearance;
  req_brd_203_clearance_scoped_by_class_side_and_area; courtyard_overlap_parity_with_kicad_cli.
- Review focus: front and back are independent except for through-hole parts, which occupy both; a
  pair belongs to the tile of its lower-numbered item; incremental under dirty rectangles.

#### T3.055 Missing and malformed courtyard checks [S]
- Requirements: REQ_RUL_052, REQ_RUL_053, REQ_BRD_204
- Architecture: ARCH_DRC_005
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/courtyard_valid.rs (new);
  crates/ticad-drc/tests/req_courtyard_valid.rs (new)
- Do: Two checks from the courtyard builder's result: a footprint with no courtyard (footprints
  flagged exempt excluded, as in KiCad), and a footprint whose courtyard does not form closed,
  non-self-intersecting contours, with the marker at the gap or crossing. `inspect.courtyards` lists
  both kinds as a report.
- Tests: req_rul_052_footprint_without_courtyard; req_rul_053_open_and_self_intersecting_courtyard;
  req_brd_204_report_lists_missing_and_malformed; courtyard_validity_parity_with_kicad_cli.
- Review focus: default severities as KiCad's so parity holds; the marker is at a useful position.

#### T3.056 Holes inside courtyards [S]
- Requirements: REQ_RUL_054
- Architecture: ARCH_DRC_005
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/courtyard_hole.rs (new);
  crates/ticad-drc/tests/req_courtyard_hole.rs (new)
- Do: Flag a plated or non-plated hole of one footprint lying inside or crossing the courtyard of
  another footprint (KiCad's `pth_inside_courtyard` and `npth_inside_courtyard`), using the
  courtyard index and the hole primitives.
- Tests: req_rul_054_pth_inside_other_courtyard; req_rul_054_npth_inside_other_courtyard;
  req_rul_054_own_holes_not_flagged; hole_in_courtyard_parity_with_kicad_cli.
- Review focus: slots handled as capsules; free vias are not footprint holes.

#### T3.057 Assembly spacing matrix [M]
- Requirements: REQ_RUL_055
- Architecture: ARCH_DRC_005, ARCH_RULE_001
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/assembly_spacing.rs (new); crates/ticad-rules/src/assembly.rs
  (new); crates/ticad-drc/tests/req_assembly_spacing.rs (new)
- Do: A rule kind `assembly_spacing` holding a matrix of minimum body-to-body spacing by package
  class pair, board side and relative orientation (side to side, end to end, side to end, from each
  footprint's long axis). The check classifies each neighbouring pair and compares the measured gap;
  the same function is a bounded query for one moved component, which the live collision overlay
  shows during a move.
- Tests: req_rul_055_side_to_side_vs_end_to_end_limits;
  req_rul_055_matrix_by_package_class_and_side;
  req_rul_055_live_query_for_moved_component_matches_batch; matrix_rule_round_trips_in_rule_file.
- Review focus: the orientation classification is stated and tested at 45 degrees; the rule is
  expressible in the text rule file; the query is bounded like the routing check.

#### T3.058 Component outside board, over cut-out and in keep-out [S]
- Requirements: REQ_BRD_207, REQ_BRD_208, REQ_BRD_209
- Architecture: ARCH_DRC_005, ARCH_MODEL_004
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/place_bounds.rs (new);
  crates/ticad-drc/tests/req_place_bounds.rs (new)
- Do: Three checks on each component's courtyard (or body outline when it has none): not wholly
  inside the board outline; overlapping an internal cut-out; and inside or crossing a rule area that
  keeps out footprints, or outside a package keep-in area that applies to it. Components flagged as
  allowed to overhang (edge connectors) are exempt from the first.
- Tests: req_brd_207_component_crossing_outline; req_brd_208_component_over_cutout;
  req_brd_209_component_in_keepout_and_outside_keepin; overhang_allowed_component_not_flagged.
- Review focus: rule-area semantics are those of stage 1 (side, object kinds); exact polygon tests.

#### T3.059 Component outside its room [S]
- Requirements: REQ_BRD_142
- Architecture: ARCH_DRC_005, ARCH_MODEL_004
- Depends on: T3.006
- Files: crates/ticad-drc/src/checks/place_room.rs (new); crates/ticad-drc/tests/req_place_room.rs
  (new)
- Do: Flag a component assigned to a room whose courtyard is not wholly inside the room on the
  room's side.
- Tests: req_brd_142_component_outside_assigned_room; req_brd_142_component_inside_room_passes;
  req_brd_142_moving_room_with_contents_gives_no_violation.
- Review focus: the incremental scope covers both a moved component and an edited room.

#### T3.060 Alternate components per variant excluded from each other [S]
- Requirements: REQ_BRD_200
- Architecture: ARCH_MODEL_005, ARCH_DRC_005
- Depends on: T3.006
- Files: crates/ticad-drc/src/variant_filter.rs (new);
  crates/ticad-drc/tests/req_variant_alternates.rs (new)
- Do: A pair filter applied before every placement and clearance pair check: two components that are
  never fitted in the same variant (from the stage 1 variant model) do not conflict, so alternates
  may share a location, pads and courtyards. `place.alternate REF of=REF` sets the variant fit so
  that exactly one of the two is fitted in each variant and places the alternate at the other's
  position. Each is still checked against everything else.
- Tests: req_brd_200_alternates_at_one_location_give_no_violation;
  req_brd_200_alternates_still_checked_against_neighbours;
  req_brd_200_components_sharing_a_variant_do_conflict.
- Review focus: the filter is exact (disjoint over all variants, including the base); a short
  between alternates' pads on different nets is still reported.

#### T3.061 Live courtyard collision during a move [S]
- Requirements: REQ_BRD_202
- Architecture: ARCH_PLACE_001, ARCH_DRC_005
- Depends on: T3.006
- Files: crates/ticad-edit/src/tools/move_collision.rs (new);
  crates/ticad-ui/tests/req_live_courtyard.rs (new)
- Do: While the stage 2 move tool drags components, ask `courtyard_hits` for each moved footprint at
  the trial position as an interactive-class job and draw the overlapping courtyards in
  `canvas.error` hatching in the tool preview, naming the other component in the tool hint. A hook
  lets other bounded placement queries (the assembly spacing matrix) add their hits. The move is not
  blocked unless the placement mode says so.
- Tests: req_brd_202_overlap_hatched_while_dragging (UI test, screenshot);
  req_brd_202_highlight_clears_when_overlap_ends; req_brd_202_latency_within_5_ms_on_largest_board.
- Review focus: UIG-060 (courtyard in error hatching), UIG-045 (pattern, not colour alone); results
  for an older cursor position are dropped; nothing over 1 ms on the UI thread (UIG-107).

#### T3.062 Test coverage and probe spacing report [S]
- Requirements: REQ_RUL_146, REQ_RUL_147, REQ_BRD_219
- Architecture: ARCH_DRC_009
- Depends on: T3.036
- Files: crates/ticad-drc/src/testability.rs (new); crates/ticad-drc/tests/req_testability.rs (new)
- Do: `testability(snapshot) -> Report` from `valid_test_points`: per net whether it has a test
  point and whether that point passes the test-point rules; the percentage of nets covered (the
  excluded nets named: single-pad and no-connect nets); and the closest probe pairs with their
  spacing. Command `inspect.test_coverage` returning a table; a violation when the rule sets a
  minimum coverage and the board is below it.
- Tests: req_rul_146_net_list_marks_valid_test_points;
  req_rul_147_percentage_counts_only_testable_nets;
  req_brd_219_report_lists_coverage_and_closest_probe_pairs;
  req_rul_147_below_threshold_is_violation.
- Review focus: one definition of a valid test point; deterministic table order; the report type is
  public because the stage 4 test point outputs read it.

#### T3.063 Manufacturability check suite [S]
- Requirements: REQ_RUL_198
- Architecture: ARCH_DRC_009, ARCH_RULE_003
- Depends on: T3.037
- Files: crates/ticad-drc/src/suite.rs (new); crates/ticad-drc/tests/req_dfm_suite.rs (new)
- Do: `run_suite(snapshot, &Profile) -> Vec<Violation>`: a named selection of registered checks
  (copper width and spacing, mask web and expansion, silkscreen over pads and line width, drill size
  and spacing, annular ring, copper and holes to outline, acid traps, slivers) run with limits from
  a fabricator capability profile instead of the board's rules. `drc.dfm PROFILE` runs it for
  sign-off; `drc.dfm.live PROFILE|off` adds the suite's checks to the incremental pipeline so
  violations show in-design. Results carry the profile name and form their own group in the
  violation browser.
- Tests: req_rul_198_suite_covers_each_named_category (one seeded defect per category is found);
  req_rul_198_limits_come_from_profile_not_board_rules; req_rul_198_live_mode_flags_after_edit;
  req_rul_198_same_result_batch_and_incremental.
- Review focus: nothing implemented twice: the suite only selects and parameterises checks; profiles
  are user files, no fabricator built in; the stage 4 output-data validation calls the same
  function.

#### T3.064 Automatic test point generation [M]
- Requirements: REQ_BRD_220
- Architecture: ARCH_EDIT_003, ARCH_DRC_009
- Depends on: T3.031, T3.036
- Files: crates/ticad-engine/src/mech/testpoint_auto.rs (new);
  crates/ticad-engine/tests/req_testpoint_auto.rs (new)
- Do: `testpoints_auto(&ProbeRules, scope) -> Vec<Op>`: for each net without a valid test point,
  first designate an existing pad or via that satisfies the probe rules (size, side, spacing to
  points already chosen, not under a component); failing that, add a test point pad or via at a
  legal free position near the net and connect it with a short checked stub. Greedy in net order;
  nets that cannot be served are listed. Command `place.test_points.auto` with probe size, spacing
  and side parameters defaulting to the test-point rule.
- Tests: req_brd_220_existing_pads_designated_first;
  req_brd_220_added_points_respect_size_spacing_and_side; req_brd_220_unserved_nets_listed;
  req_brd_220_result_passes_test_point_check.
- Review focus: every added item goes through the route-session checker; deterministic; one undo
  step; runs as a job with progress.

#### T3.065 Coupled differential pair routing [M]
- Requirements: REQ_RTE_046, REQ_RTE_047, REQ_RTE_016
- Architecture: ARCH_ROUTE_004, ARCH_ROUTE_001
- Depends on: T3.008
- Files: crates/ticad-route/src/pair.rs (new); crates/ticad-edit/src/commands/route_pair.rs (new);
  crates/ticad-route/tests/req_pair_route.rs (new)
- Do: `PairRoute` over `MultiRoute`: started at either pad of a pair (or with `route.pair`), it
  finds the partner pad, builds the breakout from the two pads to the coupled centre line, and
  routes both legs at the width and gap the resolver gives for the pair on the layer, re-read at
  each layer change. `via` places a coupled via pair at the rule's via gap. Works in the walkaround
  and shove modes through `push_set`. The verbs, tl forms (`@`, `>`, `v`, `.`) and MCP tools are
  those of single-track routing; the stage 2 route tool needs only the pair start.
- Tests: req_rte_046_width_gap_and_uncoupled_limit_from_pair_rule;
  req_rte_047_both_legs_at_rule_gap_through_corners; req_rte_047_coupled_via_pair_at_via_gap;
  req_rte_047_shove_and_walkaround_modes; req_rte_047_same_board_by_registry_tl_mcp;
  req_rte_016_width_clearance_via_size_and_pair_values_from_net_class_and_rules (a single net and a
  pair: width, clearance and via size come from the net class; a rule that applies at the head
  overrides the class; the pair's width, gap and via gap come from the pair rule on each layer).
- Review focus: the rule's uncoupled-length limit bounds the breakout (a longer one is a reject
  stating the value); every member segment passed the checker; DRC on the result is clean against
  the oracle; stage 2 route tests unchanged.

#### T3.066 Multi-trace bus routing [S]
- Requirements: REQ_RTE_052
- Architecture: ARCH_ROUTE_004
- Depends on: T3.008
- Files: crates/ticad-route/src/bus.rs (new); crates/ticad-route/tests/req_bus_route.rs (new)
- Do: `BusRoute` over `MultiRoute` for two or more selected connections: members are ordered across
  the bus from their start pads, gathered to a user-set track-to-track spacing (default: the
  clearance), routed together with the shared verbs, and fanned out to their target pads at the end
  by per-member completion. Command `route.bus spacing=...`; the spacing can be changed while
  routing.
- Tests: req_rte_052_four_connections_at_set_spacing; req_rte_052_spacing_change_mid_route;
  req_rte_052_members_end_on_own_pads_without_crossing; req_rte_052_same_board_by_registry_tl_mcp.
- Review focus: member order never crosses; a member that cannot finish is left open and named; a
  spacing below the clearance is refused.

#### T3.067 Interactive fanout [M]
- Requirements: REQ_RTE_053
- Architecture: ARCH_ROUTE_008
- Depends on: T3.007
- Files: crates/ticad-route/src/fanout.rs (new); crates/ticad-route/tests/req_fanout.rs (new)
- Do: `fanout(scope, &FanoutParams) -> Vec<Op>` for a component, net or pad: for each surface pad in
  scope a short stub and a via, placed by a pattern (inward, outward, alternating, dog-bone by BGA
  quadrant, via-in-pad where the rules allow) with the direction, via type, stub length limit and
  target layer span from the parameters. Each stub and via is committed through the route-session
  checker; pads that could not be fanned out are listed. Command `route.fanout`.
- Tests: req_rte_053_soic_fanout_in_and_out_patterns; req_rte_053_bga_dog_bone_by_quadrant;
  req_rte_053_scope_net_and_single_pad; req_rte_053_blocked_pads_listed_and_result_drc_clean.
- Review focus: a pad that already has a via or routing is not fanned out again; deterministic;
  locked items respected.

#### T3.068 Track centring between obstacles [S]
- Requirements: REQ_RTE_093
- Architecture: ARCH_ROUTE_006
- Depends on: T3.007, T3.012
- Files: crates/ticad-route/src/edit/centre.rs (new); crates/ticad-route/tests/edit_centre.rs (new)
- Do: `centre(selection) -> Vec<Op>`: for each selected segment, find the two bounding obstacles
  with `nearest_obstacles` and move the segment (stretching its neighbours, as drag does) so the two
  clearances are equal; where it passes between two pads only the part between them is moved,
  splitting the segment as needed. Command `route.centre`.
- Tests: req_rte_093_track_between_two_pads_is_centred; req_rte_093_neighbours_stay_connected;
  req_rte_093_no_move_when_one_side_is_open.
- Review focus: the result is region-checked; angles stay on the 45 degree set unless the track was
  off it.

#### T3.069 Teardrop automatic update [S]
- Requirements: REQ_RTE_100
- Architecture: ARCH_ROUTE_006, ARCH_CORE_003, ARCH_MODEL_007
- Depends on: T3.016
- Files: crates/ticad-route/src/edit/teardrop_update.rs (new);
  crates/ticad-engine/tests/req_teardrop_update.rs (new)
- Do: Register the teardrop generator as a consumer in the generated-objects stage of the change
  pipeline: when a commit moves, resizes or deletes a track, pad or via that a teardrop joins, the
  teardrop is regenerated with its stored parameters, or removed when the junction is gone. A board
  setting turns automatic update off.
- Tests: req_rte_100_teardrop_follows_dragged_track; req_rte_100_teardrop_removed_with_its_track;
  req_rte_100_regeneration_is_part_of_the_users_undo_step; req_rte_100_off_setting_leaves_teardrops.
- Review focus: no regeneration loop; only teardrops under the dirty rectangles are touched;
  deterministic, so co-editing peers agree.

#### T3.070 Locked track and via protection [S]
- Requirements: REQ_RTE_041
- Architecture: ARCH_ROUTE_002, ARCH_ROUTE_003, ARCH_ROUTE_006
- Depends on: T3.014, T3.015, T3.018
- Files: crates/ticad-route/src/locked.rs (new); crates/ticad-route/tests/req_locked.rs (new)
- Do: One predicate, `is_protected(item)`, used by shove (exists: locked items stop the push), the
  autorouter's rip-up, cleanup, unroute, fillet, centring and teardrop update. Where a code path
  tests the lock flag itself, replace it with the predicate. The user locks and unlocks with the
  stage 2 lock commands.
- Tests: req_rte_041_shove_does_not_move_locked_track_or_via;
  req_rte_041_autorouter_rip_up_skips_locked; req_rte_041_cleanup_keeps_locked_dangling_track;
  req_rte_041_unroute_net_keeps_locked_and_counts_them.
- Review focus: no route or edit module reads the lock flag except through the predicate (checked by
  a search); replies say how many items were kept because locked.

#### T3.071 Autorouter progress, abort and single-step undo [M]
- Requirements: REQ_RTE_156, REQ_RTE_157, REQ_RTE_158
- Architecture: ARCH_ROUTE_003, ARCH_CORE_004, ARCH_CORE_002, ARCH_API_006
- Depends on: T3.018
- Files: crates/ticad-edit/src/commands/route_job.rs (new); crates/ticad-route/src/finish.rs
  (progress and cancel hooks); crates/ticad-engine/tests/req_auto_job.rs (new)
- Do: Run `route.auto` as a foreground job on a branch: the router reports connections done and
  total and the current unrouted count through `JobCtx::progress`, checks `cancelled()` between and
  within connection searches, and the canvas shows the branch as it grows. On completion the branch
  lands as a single commit; on abort the user or agent keeps what was routed so far as one commit or
  discards it. tl `fin` and MCP `route_finish` keep their blocking form and time limit and gain
  progress lines in the stream.
- Tests: req_rte_156_progress_reported_during_run;
  req_rte_157_abort_stops_promptly_and_keep_or_discard; req_rte_158_one_undo_removes_whole_run;
  canvas_stays_responsive_during_autoroute (latency probe).
- Review focus: UIG-110 (status bar progress with Cancel), UIG-023 (accept or discard); the result
  does not depend on how often progress was read; an aborted run leaves no half-routed connection.

#### T3.072 Sketch routing [S]
- Requirements: REQ_RTE_031
- Architecture: ARCH_ROUTE_003, ARCH_UI_006
- Depends on: T3.019
- Files: crates/ticad-route/src/sketch.rs (new); crates/ticad-edit/src/tools/sketch_route.rs (new);
  crates/ticad-route/tests/req_sketch.rs (new)
- Do: `route.sketch path=[points] connections=[...]`: turn a freehand polyline into a corridor (the
  path widened by a tolerance) and route each chosen connection through it with the
  corridor-confined search, so the tracks follow the sketch and stay legal; several connections are
  ordered across the path. The canvas tool records the pointer trail and sends the simplified path;
  agents send points directly.
- Tests: req_rte_031_track_follows_sketched_detour; req_rte_031_three_connections_follow_one_sketch;
  req_rte_031_infeasible_sketch_reports_where_it_failed.
- Review focus: the trail is simplified deterministically; tool hint per UIG-058; no private search
  code.

#### T3.073 DRC broad phase as an offloadable stage [S]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_DRC_001
- Depends on: T3.004
- Files: crates/ticad-drc/src/broadphase_stage.rs (new); crates/ticad-drc/tests/req_gpu_drc.rs (new)
- Do: The GPU capsule broad phase exists (`CapsuleBroadphase`, used by batch DRC). Wrap it as a
  `Stage` with the CPU index sweep as `run_cpu`, route batch and incremental DRC through `Dispatch`,
  and widen the GPU candidate distance by a stated margin so f32 rounding can only add candidates.
  Every candidate is confirmed by the exact CPU check, as now.
- Tests: req_ui_297_drc_violations_identical_gpu_cpu (corpus; lavapipe in CI);
  req_ui_296_drc_broad_phase_runs_on_gpu_when_dispatch_says (path counter);
  gpu_candidates_are_superset_of_cpu_candidates.
- Review focus: the superset property is argued in a comment and tested; violation order unchanged;
  no result is read from GPU floats.

#### T3.074 Zone fill candidate stages on the GPU [M]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_ZONE_001
- Depends on: T3.004
- Files: crates/ticad-zone/src/gpu_stage.rs (new), crates/ticad-gpu/src/zone_cull.wgsl (new);
  crates/ticad-zone/tests/req_gpu_zone.rs (new)
- Do: Offload the wide parts of zone fill: per (zone, layer), the cull of obstacles that can affect
  the zone (bounds overlap with clearance), and the thermal-relief spoke and island candidate tests,
  as `Stage`s returning candidate lists. The polygon booleans stay on the CPU and consume the
  candidates in sorted order, so the fill has the same vertices either way.
- Tests: req_ui_297_zone_fill_identical_gpu_cpu (vertex for vertex, corpus);
  req_ui_296_zone_cull_runs_on_gpu_for_large_board; zone_candidates_superset_of_cpu.
- Review focus: candidates are sorted before use so GPU order cannot leak into the result; the stage
  2 fill parity tests still pass; no boolean on the GPU.

#### T3.075 Connectivity broad phase on the GPU [S]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_CONN_001
- Depends on: T3.004
- Files: crates/ticad-conn/src/gpu_stage.rs (new); crates/ticad-conn/tests/req_gpu_conn.rs (new)
- Do: Offload touching-pair finding for a full connectivity rebuild (same-layer item bounds
  overlapping at zero gap, reusing the capsule shader) as a `Stage`; the CPU confirms each pair with
  exact geometry and builds clusters in a fixed order. The incremental per-net path stays on the
  CPU.
- Tests: req_ui_297_connectivity_and_ratsnest_identical_gpu_cpu;
  req_ui_296_rebuild_uses_gpu_on_large_board; conn_candidates_superset_of_cpu.
- Review focus: cluster numbering and ratsnest edges are identical, not merely equivalent; small
  boards stay on the CPU by dispatch.

#### T3.076 Routing clearance map and cost grid on the GPU [M]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_ROUTE_003
- Depends on: T3.004
- Files: crates/ticad-route/src/gpu_stage.rs (new), crates/ticad-gpu/src/clearance_raster.wgsl
  (new); crates/ticad-route/tests/req_gpu_route.rs (new)
- Do: Offload rasterising the clearance map by layer and tile, and the distance field used as the
  search heuristic, as `Stage`s. GPU cells are conservative: cells within a safety margin of an
  obstacle edge are marked undecided and resolved on the CPU, so the final map equals the CPU map
  cell for cell. The found path is replayed through the exact checker as before.
- Tests: req_ui_297_clearance_map_identical_gpu_cpu (cell for cell);
  req_ui_297_autoroute_result_identical_gpu_cpu (same tracks on a corpus board);
  req_ui_296_map_raster_runs_on_gpu_for_large_window.
- Review focus: the heuristic field must not change which path the search returns: it is made
  identical too (quantised to integers, undecided cells resolved on the CPU), and the reviewer
  checks that argument; patching under dirty rectangles still works.

#### T3.077 Placement scoring on the GPU [S]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_PLACE_002
- Depends on: T3.004
- Files: crates/ticad-engine/src/place_auto/score_stage.rs (new);
  crates/ticad-engine/tests/req_gpu_place.rs (new)
- Do: The placement score (ratsnest length and courtyard overlap) exists on the CPU. Make its batch
  evaluation a `Stage`: many candidate placements scored at once, with overlap candidate pairs and
  per-net bounding lengths computed on the GPU in integers, and the chosen candidates re-scored
  exactly on the CPU. `placement_score` replies are unchanged.
- Tests: req_ui_297_placement_score_identical_gpu_cpu; req_ui_296_batch_scoring_runs_on_gpu;
  placement_score_reply_unchanged (existing test).
- Review focus: integer arithmetic in the shader, no float accumulation; ranking ties broken by a
  stable key.

#### T3.078 Output rasterisation on the GPU [S]
- Requirements: REQ_UI_296, REQ_UI_297
- Architecture: ARCH_REND_006, ARCH_OUT_010
- Depends on: T3.004
- Files: crates/ticad-fab/src/raster_stage.rs (new); crates/ticad-fab/tests/req_gpu_output.rs (new)
- Do: Make rasterising a fabrication layer to a bitmap (used by the fabrication data comparison and
  the raster outputs of stage 2) a `Stage`: on the GPU through the board renderer's pipeline without
  anti-aliasing, on the CPU by a scan converter. Cells on shape edges are marked undecided by the
  GPU and resolved on the CPU with integer geometry, so both paths give the same pixels; for
  comparison, the raster yields candidate difference regions that exact geometry confirms.
- Tests: req_ui_297_layer_raster_identical_gpu_cpu (pixel for pixel, lavapipe and hardware);
  req_ui_297_output_compare_result_identical_gpu_cpu; req_ui_296_raster_runs_on_gpu_for_large_layer.
- Review focus: writers of text formats stay on the CPU; edge cells are decided by integer geometry
  only.

#### T3.079 Compute queues per device and render GPU isolation [M]
- Requirements: REQ_UI_298
- Architecture: ARCH_REND_006, ARCH_CORE_004
- Depends on: T3.004
- Files: crates/ticad-core/src/gpu_queue.rs (new); crates/ticad-gpu/src/pool.rs;
  crates/ticad-ui/src/app.rs (render device taken from the pool);
  crates/ticad-core/tests/req_multi_gpu.rs (new)
- Do: Give each compute device its own submission queue fed by the worker pool; `Dispatch::run`
  takes the least-loaded compute device. With two or more adapters the window renders on one
  (preference `gpu.render_adapter`, default: the adapter driving the display) and compute goes only
  to the others (`gpu.compute_adapters`, default: all others). With one adapter, compute shares it
  and is submitted in bounded slices between frames. A lost device is removed from the pool and its
  queued work re-run elsewhere. The performance settings page lists the adapters by name.
- Tests: req_ui_298_two_adapters_render_and_compute_are_separate (hardware test on the RTX 4070 Ti
  and RTX 4070; skipped with a notice where one adapter exists);
  req_ui_298_work_spread_over_all_compute_devices (mock devices);
  req_ui_298_single_adapter_slices_between_frames; device_loss_reroutes_work.
- Review focus: the UI thread never waits on a compute device; results do not depend on which device
  ran a stage; a preference change applies without restart or says that one is needed; settings page
  rules UIG-093, UIG-095.

#### T3.080 Initial spread of new components on netlist import [S]
- Requirements: REQ_BRD_123
- Architecture: ARCH_PLACE_002, ARCH_IO_005
- Depends on: T3.022
- Files: crates/ticad-engine/src/place_auto/spread.rs (new);
  crates/ticad-engine/tests/req_initial_spread.rs (new)
- Do: When a netlist update adds components, place them with the packer outside the board outline
  (clear of components already parked there) in a compact arrangement grouped by schematic sheet,
  room or value according to an import option, in the same commit as the update. Replaces the fixed
  import position of today's `netlist` import.
- Tests: req_brd_123_new_parts_outside_outline_grouped_by_sheet;
  req_brd_123_group_by_room_and_value_options; req_brd_123_second_import_does_not_stack_on_first;
  netlist_import_one_undo_step.
- Review focus: `ticad netlist` and the MCP tool keep their parameters; components already placed
  never move.

#### T3.081 Multi-channel placement replication [S]
- Requirements: REQ_BRD_167
- Architecture: ARCH_PLACE_003
- Depends on: T3.028
- Files: crates/ticad-engine/src/reuse/replicate.rs (new);
  crates/ticad-engine/tests/req_replicate_placement.rs (new)
- Do: `reuse.replicate_placement source=SHEET|selection anchor=REF [targets] [map=...]`: match the
  reference channel to every other instance of the same sheet with `match_circuits`, and give each
  target channel's components the source's positions, rotations and sides relative to the anchor
  component, whose current position in each target fixes where the copy goes. With an incomplete
  mapping the command returns it and changes nothing.
- Tests: req_brd_167_channels_copy_reference_placement_about_anchor;
  req_brd_167_matching_by_hierarchy_on_multichannel_board;
  req_brd_167_unmatched_channel_returns_partial_mapping.
- Review focus: reference text positions follow; locked target components are left and listed; one
  undo step.

#### T3.082 Multi-channel routing replication [M]
- Requirements: REQ_BRD_168, REQ_RTE_094
- Architecture: ARCH_PLACE_003
- Depends on: T3.028
- Files: crates/ticad-engine/src/reuse/replicate_routing.rs (new);
  crates/ticad-engine/tests/req_replicate_routing.rs (new)
- Do: `reuse.replicate_routing`: copy the tracks, vias and zones of the reference channel (those on
  nets internal to it, and the parts of boundary nets inside its region) to each matched channel,
  transformed by the target's anchor placement and with nets remapped through the mapping. Works for
  sheet channels and for any block the user selects as source with a matching target set. Requires
  the target placement to match the source (the reply says so and names `reuse.replicate_placement`
  otherwise). Copper that violates rules in the target is still placed and is reported by a region
  DRC.
- Tests: req_brd_168_tracks_vias_zones_copied_with_remapped_nets;
  req_rte_094_block_routing_reused_on_identical_block;
  req_brd_168_target_connectivity_complete_after_copy; req_brd_168_conflicts_reported_by_region_drc.
- Review focus: existing routing on the target's nets is replaced only on request; zone names and
  priorities stay unique; UUIDs of the copies are deterministic.

#### T3.083 Manual mapping dialog for replication [S]
- Requirements: REQ_BRD_169
- Architecture: ARCH_PLACE_003
- Depends on: T3.028
- Files: crates/ticad-ui/src/dialogs/reuse_mapping.rs (new);
  crates/ticad-ui/tests/req_reuse_mapping.rs (new)
- Do: When a reuse command returns a partial mapping, show source and target components side by side
  (reference, value, footprint): matched rows filled, unmatched rows with a chooser limited to
  compatible footprints, the pair under the cursor cross-highlighted on the canvas. Confirming
  re-runs the command with the completed mapping. For tl and MCP the mapping is the
  `map=R1:R101,...` parameter.
- Tests: req_brd_169_dialog_opens_with_unmatched_rows;
  req_brd_169_manual_pairs_complete_the_replication;
  req_brd_169_mapping_parameter_by_tl_gives_same_board.
- Review focus: a dialog is right here (a decision before the command can continue, UIG-090); the
  button names the action (UIG-092); table rules UIG-100, UIG-101; a conflicting choice is refused
  with a reason. The dialog is generic over the reuse commands, so the test uses a stub command.

#### T3.084 Copy placement pattern to a matching set [S]
- Requirements: REQ_BRD_177
- Architecture: ARCH_PLACE_003
- Depends on: T3.028
- Files: crates/ticad-engine/src/reuse/pattern.rs (new);
  crates/ticad-engine/tests/req_placement_pattern.rs (new)
- Do: `reuse.copy_pattern source=[refs] target=[refs] anchor=REF`: without hierarchy, pair the two
  sets by footprint and connectivity (the second matching step) and give the target components the
  relative positions, rotations and sides of the source about the anchor pair.
- Tests: req_brd_177_pattern_applied_to_set_with_matching_footprints;
  req_brd_177_sets_of_different_footprints_refused; req_brd_177_ambiguous_parts_need_manual_mapping.
- Review focus: reuses `match_circuits`; reads no hierarchy data.

#### T3.085 Append a board and paste between boards with net remapping [M]
- Requirements: REQ_BRD_175, REQ_BRD_176
- Architecture: ARCH_PLACE_003, ARCH_EDIT_004
- Depends on: T3.028
- Files: crates/ticad-engine/src/reuse/append.rs (new);
  crates/ticad-engine/tests/req_append_paste.rs (new)
- Do: `reuse.append FILE [at] [nets=keep|prefix:P|map:...]` loads another board file and adds its
  layout as a group at a chosen position. Pasting clipboard text that came from another board (the
  stage 2 clipboard format carries net names) uses the same `remap_nets` function: by name where the
  net exists, through the component mapping where components of the same reference and footprint
  exist, otherwise as new nets with a prefix or as no net, as the option says. Layers are mapped by
  name, then by function; unmapped content is reported.
- Tests: req_brd_175_append_board_remaps_nets_by_option;
  req_brd_176_paste_from_other_board_remaps_nets; req_brd_175_layer_mismatch_reported;
  append_is_one_undo_step.
- Review focus: no net is merged with an existing net unless the option says so; reference
  designators are made unique by the stage 2 paste rules; the source file is never written.

#### T3.086 Global and project library tables [M]
- Requirements: REQ_LIB_069, REQ_LIB_070
- Architecture: ARCH_LIB_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/table.rs (new); crates/ticad-lib/tests/req_lib_tables.rs (new)
- Do: `LibTable`: read and write KiCad's `fp-lib-table` files, the global one in the user's
  configuration directory and the project one beside the board. An entry holds nickname, path (with
  `${VAR}` substitution from the environment and the project's path variables), format, options,
  description and enabled and visible flags. `Resolver` merges both, project entries overriding
  global ones of the same nickname, and resolves a `LibId` to a `Library`. Commands `lib.table.add`,
  `.edit`, `.remove`, `.list`. Today's search-directory resolution stays as the fallback for boards
  with no tables.
- Tests: req_lib_069_project_entry_overrides_global_nickname;
  req_lib_070_entry_fields_round_trip_in_fp_lib_table; req_lib_070_path_variable_substitution;
  req_lib_069_disabled_entry_is_not_resolved; kicad_fp_lib_table_round_trips_byte_identical.
- Review focus: unknown formats and options are preserved on write; a missing variable is reported
  with the entry's name (UIG-114); paths are local, nothing is fetched.

#### T3.087 Library-qualified footprint identity [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_001, ARCH_MODEL_003
- Depends on: T3.002
- Files: crates/ticad-lib/src/identity.rs (new); crates/ticad-lib/tests/req_lib_identity.rs (new)
- Do: Every placed footprint records the `LibId` it came from (boards read from KiCad hold it in the
  footprint name). Make it a typed property set by one function, `stamp_identity`, which every path
  that places a footprint calls (netlist update now; place from library, swap and design blocks as
  they arrive), shown read-only in the properties panel, with an optional `revision` field that a
  library may supply. Groundwork for REQ_LIB_071 (stage 4), whose acceptance test is written there.
- Tests: placed_footprint_records_nickname_and_name;
  identity_round_trips_in_board_file;
  revision_recorded_when_library_supplies_one (stub library).
- Review focus: managed libraries that supply revisions are stage 4; here the field and its round
  trip are proven with a stub. No path places a library footprint without an identity.

#### T3.088 Library metadata index, search and filters [M]
- Requirements: REQ_LIB_073, REQ_LIB_074
- Architecture: ARCH_LIB_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/index.rs (new), crates/ticad-lib/src/search.rs (new);
  crates/ticad-lib/tests/req_lib_search.rs (new)
- Do: A metadata index per library (name, description, keywords, pad count, attributes, file hash),
  built by a background job with one task per footprint file, refreshed only for files whose
  modification time or hash changed, and cached on disk. `search(pattern, filters)` matches names,
  descriptions and keywords with wildcards or a regular expression, filtered by library, pad count
  and a list of footprint filter patterns (those of the schematic symbol, carried by the netlist).
  Command `lib.search`.
- Tests: req_lib_073_wildcard_and_regex_over_name_description_keywords;
  req_lib_074_filter_by_library_and_pad_count; req_lib_074_symbol_footprint_filters_applied;
  index_refresh_reparses_only_changed_files; search_10k_footprints_under_10_ms.
- Review focus: search never parses footprint files; results in a stable order; an invalid regular
  expression gives a message, not a panic; the index is identical at any thread count.

#### T3.089 Library and footprint editing operations [S]
- Requirements: REQ_LIB_077
- Architecture: ARCH_LIB_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/ops.rs (new); crates/ticad-lib/tests/req_lib_ops.rs (new)
- Do: Commands over `Library`: create, rename, copy, move, delete and save-as for libraries and for
  footprints; cut, copy and paste of footprints between libraries through the clipboard text format.
  Deletes go to the desktop trash where one exists. Read-only libraries refuse with a reason.
- Tests: req_lib_077_library_create_rename_copy_delete; req_lib_077_footprint_move_and_save_as;
  req_lib_077_cut_copy_paste_between_libraries; req_lib_077_read_only_library_refuses.
- Review focus: confirmation only where the effect cannot be undone (UIG-004); no partial writes
  (write to a temporary file, then rename).

#### T3.090 Library from board [S]
- Requirements: REQ_LIB_078
- Architecture: ARCH_LIB_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/harvest.rs (new); crates/ticad-lib/tests/req_lib_from_board.rs (new)
- Do: `lib.from_board target=LIB [scope=all|selection]`: write each distinct footprint used on the
  board (normalised to the origin, unrotated, front side, with instance data such as nets removed)
  into a new or existing library, one file per distinct footprint; name clashes are resolved by an
  option (skip, overwrite, rename). `normalise(placed) -> Footprint` is public for the comparison
  and editing tasks.
- Tests: req_lib_078_all_footprints_exported_once_each;
  req_lib_078_selection_only_and_existing_library;
  req_lib_078_exported_footprint_reloads_equal_to_normalised_source.
- Review focus: two placed footprints with one name but different content are both kept (renamed)
  and reported; back-side instances are un-flipped exactly.

#### T3.091 Library change detection and reload [S]
- Requirements: REQ_LIB_090
- Architecture: ARCH_LIB_001, ARCH_IO_006
- Depends on: T3.002
- Files: crates/ticad-lib/src/watch.rs (new); crates/ticad-lib/tests/req_lib_reload.rs (new)
- Do: Watch the directories and files of enabled libraries with the file watcher of the earlier
  stages; on a change, publish a library change event naming the changed files, which the index and
  the browser follow, so new and changed footprints appear without a restart. A footprint open in
  the editor with unsaved edits is not replaced: the message bar offers reload or keep.
- Tests: req_lib_090_new_file_appears_without_restart;
  req_lib_090_changed_footprint_publishes_event; req_lib_090_open_edited_footprint_not_overwritten.
- Review focus: bursts of changes are coalesced; no polling on the UI thread; message per UIG-114.

#### T3.092 Favourite libraries and recently used footprints [S]
- Requirements: REQ_LIB_075, REQ_LIB_076
- Architecture: ARCH_LIB_001, ARCH_UI_012
- Depends on: T3.002
- Files: crates/ticad-lib/src/recent.rs (new); crates/ticad-lib/tests/req_lib_favourites.rs (new)
- Do: Two lists kept in the user's state, not the project: pinned favourite libraries (`lib.pin`,
  `lib.unpin`) and the most recently placed footprints (`note_used(lib_id)`, called by every
  placement from a library; length set by a preference). Both are exposed for the browser's first
  two tree nodes.
- Tests: req_lib_075_pinned_libraries_persist_between_sessions;
  req_lib_076_recent_list_updates_on_use_and_is_bounded;
  req_lib_076_missing_footprint_drops_from_recents.
- Review focus: per-user state that survives a missing library without error.

#### T3.093 Footprint document: a footprint opened as a board [M]
- Requirements: REQ_LIB_044, REQ_LIB_054
- Architecture: ARCH_LIB_002, ARCH_UI_002
- Depends on: T3.002
- Files: crates/ticad-lib/src/fpdoc.rs (new); crates/ticad-edit/src/document_kind.rs (new);
  crates/ticad-ui/tests/req_footprint_document.rs (new)
- Do: `FootprintDoc::open(library, name)` builds a `Board` holding one footprint at the origin and
  opens it as a document of kind footprint in the main window, edited through the same session,
  commands, tools, canvas and renderer; `save` writes `.kicad_mod` back through `Library::save`. The
  document kind restricts the layer set to footprint layers and disables commands that do not apply
  (routing, zone fill, netlist). Because it is a board, the stage 2 drawing tools give lines, arcs,
  circles, rectangles, polygons, Béziers, filled shapes, dimensions, reference points and tables
  with the same snapping and constraints; this task verifies each and fixes what the footprint
  writer does not yet carry. The footprint document shows the footprint's private layers (stored by
  stage 1, which keeps them out of the board scene, checks and outputs) in its layer list and on its
  canvas.
- Tests: req_lib_044_each_primitive_drawn_saved_and_reloaded_in_footprint;
  req_lib_044_snapping_same_as_board_editor; footprint_document_undo_and_tl_work;
  commands_not_applicable_are_disabled_not_hidden;
  req_lib_054_private_layer_graphics_visible_only_in_footprint_editor (a footprint with a graphic on
  a private layer: drawn and editable in the footprint document; after placing it on a board the
  graphic is absent from the board canvas, DRC and Gerber, and present again when the placed
  footprint is opened in the editor).
- Review focus: no parallel editor code: this adds a document kind and nothing else; UIG-008
  (disabled, not hidden), UIG-016 (document tabs); saving is lossless for untouched content. From
  T3.099: the document's DRC must run `footprint_definition` as `RunAs::FootprintChecker` and leave
  out the board checks for the same defects. Run as board DRC it does not report a missing
  courtyard, which REQ_LIB_056 asks of the footprint editor.

#### T3.094 Padstack libraries with blind, buried and micro via padstacks [M]
- Requirements: REQ_LIB_032, REQ_LIB_037, REQ_LIB_038
- Architecture: ARCH_LIB_003, ARCH_MODEL_003
- Depends on: T3.002
- Files: crates/ticad-lib/src/padstack_lib.rs (new); crates/ticad-lib/tests/req_padstack_lib.rs
  (new)
- Do: `PadstackLib`, a library kind holding named pad and via padstack definitions as text files, in
  a project or a global location, with commands `padstack.new`, `.save`, `.delete`, `.list` and
  `.apply` (to selected pads or vias). A pad or via using one records the name it came from. Via
  padstacks carry start and end layers (blind, buried, micro), checked against the via spans the
  stack allows, and a micro via hole may be an oval or rectangular slot with length, width and
  rotation.
- Tests: req_lib_032_padstack_shared_by_footprint_and_board; req_lib_032_project_overrides_global;
  req_lib_037_blind_buried_micro_with_start_end_layers;
  req_lib_038_slotted_micro_via_hole_oval_and_rectangular; padstack_file_round_trips.
- Review focus: the stage 1 padstack model is used unchanged; a span the stack does not allow is
  refused with the allowed spans named; slotted micro via holes reach the drill output as slots.

#### T3.095 Parametric padstack sizing [S]
- Requirements: REQ_LIB_035
- Architecture: ARCH_LIB_003, ARCH_UNIT_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/padstack_expr.rs (new); crates/ticad-lib/tests/req_padstack_sizing.rs
  (new)
- Do: Dependent padstack dimensions (mask expansion, paste reduction, anti-pad, thermal gap, inner
  pad size) may be expressions over the base pad size and drill, evaluated by the units expression
  evaluator. `resolve(&Padstack) -> Padstack` recomputes them; changing the base size through
  `object.set` re-resolves in the same commit. A dimension set to a plain number stays fixed.
- Tests: req_lib_035_mask_and_antipad_follow_base_size; req_lib_035_fixed_dimension_does_not_change;
  req_lib_035_expression_error_reported_with_field.
- Review focus: expressions are stored as text and survive save and load; cyclic references are
  refused.

#### T3.096 Generator trait and parameter schema [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_004
- Depends on: T3.002
- Files: crates/ticad-lib/src/gen/mod.rs (new); crates/ticad-lib/tests/gen_trait.rs (new)
- Do: `trait Generator { fn id(); fn params() -> Schema; fn generate(&Params) -> Result<Footprint>
  }` with a registry; the helpers every generator shares (pad rows and grids, courtyard from extents
  rounded outward to a grid, silkscreen outline clipped clear of pads, assembly outline and pin 1
  mark, reference and value text); and commands `lib.generate ID params... [to=LIB]` and
  `lib.generators`. The schema is the one the palette and forms already render.
- Tests: generator_registry_lists_and_runs_stub; helper_silkscreen_is_clipped_from_pads;
  helper_courtyard_rounds_outward_to_grid; lib_generate_writes_to_library.
- Review focus: helpers are deterministic; output goes through the same writer as hand-made
  footprints.

#### T3.097 IPC-7351 footprint calculator [M]
- Requirements: REQ_LIB_062
- Architecture: ARCH_LIB_004
- Depends on: T3.002
- Files: crates/ticad-lib/src/gen/ipc7351.rs (new), crates/ticad-lib/data/ipc7351_goals.toml (new);
  crates/ticad-lib/tests/req_ipc7351.rs (new)
- Do: Pure functions for the IPC-7351 land pattern calculation: from body size, lead span and
  terminal length and width with tolerances, fabrication and placement tolerances and the density
  level (most, nominal, least), compute pad length, width and spacing (toe, heel and side fillet
  goals per lead family from a data file, tolerances combined by root sum of squares, rounding), the
  courtyard excess and the standard land pattern name. `ipc_footprint(&PackageDims, level)`
  assembles pads, courtyard, silkscreen, assembly outline and name into a footprint, with its own
  minimal drawing code.
- Tests: req_lib_062_gull_wing_pads_match_worked_example_at_three_densities;
  req_lib_062_chip_and_no_lead_families;
  req_lib_062_footprint_has_pads_courtyard_silk_assembly_and_name;
  req_lib_062_tolerances_change_result_as_expected.
- Review focus: the fillet goal tables are data with their source named; rounding rules stated; does
  not depend on the generator trait (same wave); the family generators later replace the minimal
  drawing code with the shared helpers.

#### T3.098 Footprint comparison with the library [M]
- Requirements: REQ_LIB_108, REQ_BRD_183
- Architecture: ARCH_LIB_005
- Depends on: T3.002
- Files: crates/ticad-lib/src/compare.rs (new); crates/ticad-lib/tests/req_fp_compare.rs (new)
- Do: `compare(placed, library_footprint, tolerance) -> Vec<Difference>`: normalise both to the
  origin, unrotated and front side, match pads by number and other items by layer and geometry, and
  list each geometric or property difference (added, removed, changed with both values).
  `lib.compare [scope]` reports every placed footprint that differs from its library source, with
  the differences, as a table, and replaces the comparison function behind the stage 2
  library-mismatch and missing-library checks (`ticad-engine/src/library_compare.rs`), which keep
  their check IDs: no second check is registered, and the marker now opens the difference list. A
  footprint whose library item cannot be found is reported as such.
- Tests: req_lib_108_moved_pad_and_changed_text_listed_with_values;
  req_lib_108_within_tolerance_is_no_difference;
  req_brd_183_report_lists_each_differing_footprint_with_differences;
  req_brd_183_missing_library_item_reported; library_mismatch_parity_with_kicad_cli.
- Review focus: instance data (reference, value, nets, position) is not a difference; this is the
  one comparison function the update preview and the check both call.

#### T3.099 Footprint checker [M]
- Requirements: REQ_LIB_056, REQ_RUL_111
- Architecture: ARCH_LIB_008, ARCH_DRC_001
- Depends on: T3.002
- Files: crates/ticad-drc/src/checks/footprint_def.rs (new); crates/ticad-lib/src/check.rs (new);
  crates/ticad-lib/tests/req_footprint_check.rs (new)
- Do: `check_footprint(&Footprint, &LibRules) -> Vec<Violation>` as checks registered with the DRC
  engine that run on a footprint's own geometry: missing or malformed courtyard, overlapping or
  shorting pads, drill larger than the pad, missing mask or paste on SMD pads, SMD pad on inner
  layers, through-hole pad without a hole, silkscreen clipped by mask or over pads, invalid net-tie
  groups, and attribute inconsistencies (SMD attribute with through-hole pads and the reverse). Each
  violation has a location. On a board the same checks run once per distinct footprint and flag
  every instance (`footprint_definition`).
- Tests: req_lib_056_each_named_defect_is_found_with_location (one fixture per defect);
  req_lib_056_clean_kicad_library_footprints_pass;
  req_rul_111_board_flags_instances_of_bad_footprint;
  req_rul_111_checked_once_per_distinct_footprint.
- Review focus: in a footprint document the results show in the ordinary violations panel with jump
  to marker (UIG-061); the courtyard test here is self-contained (no dependency on the index task of
  wave 1 beyond calling its builder if present); severities configurable.

#### T3.100 Design block libraries and saving a selection as a block [M]
- Requirements: REQ_LIB_183, REQ_BRD_171, REQ_LIB_187
- Architecture: ARCH_PLACE_003, ARCH_LIB_001
- Depends on: T3.002
- Files: crates/ticad-lib/src/blocks.rs (new); crates/ticad-engine/src/reuse/block_save.rs (new);
  crates/ticad-lib/tests/req_design_blocks.rs (new)
- Do: `DesignBlock`, a library kind: a directory per block holding a small board file (components
  with relative placement, tracks, vias, zones, graphics and rule areas, normalised to an anchor)
  and a description file (name, description, keywords, the internal netlist and boundary nets, the
  source sheet path or a linked schematic file if any, a revision counter). Blocks without
  connectivity (graphics, cut-outs, mechanical patterns, net-less copper) are allowed. `block.save
  target=LIB:NAME` writes the current selection as a new block or updates an existing one, raising
  its revision.
- Tests: req_lib_183_block_stores_placement_routing_zones_graphics_rule_areas;
  req_lib_183_block_without_connectivity; req_brd_171_selection_saved_as_block_in_library;
  req_lib_187_saving_again_updates_block_and_revision; block_board_file_opens_as_ordinary_board.
- Review focus: the block's board file is a valid board any tool can open; nets are stored by
  block-local names; a selection holding only part of a net's copper is saved as it is and noted in
  the description.

#### T3.101 Eagle library reader [S]
- Requirements: REQ_LIB_082
- Architecture: ARCH_LIB_007
- Depends on: T3.002
- Files: crates/ticad-interop/src/lib_eagle.rs (new), crates/ticad-interop/src/loss.rs (new);
  crates/ticad-interop/tests/req_lib_eagle.rs (new)
- Do: A read-only `Library` over an Eagle `.lbr` XML file: packages become footprints (pads, SMDs,
  holes, wires, arcs, circles, polygons and text on mapped layers), listed and loaded in place from
  a library table entry of format `eagle`, with no conversion step. Items the footprint model cannot
  hold are collected in a `LossLog` per footprint (the type is defined here; the other readers use
  it once merged and keep a local list until then).
- Tests: req_lib_082_eagle_lbr_listed_and_loaded_in_place; eagle_package_geometry_matches_fixture;
  eagle_unsupported_items_recorded_in_loss_log.
- Review focus: fixture files are written for the test or freely licensed; read-only (save refuses);
  the parser is reusable by the stage 4 board importer.

#### T3.102 Altium PcbLib and IntLib reader [M]
- Requirements: REQ_LIB_082
- Architecture: ARCH_LIB_007
- Depends on: T3.002
- Files: crates/ticad-interop/src/lib_altium.rs (new), crates/ticad-interop/src/cfb.rs (exists from
  T4.082, which ran early for the Altium round trip: reuse it and its primitive decoders);
  crates/ticad-interop/tests/req_lib_altium.rs (new)
- Do: A read-only `Library` over Altium `.PcbLib` (a compound file with one stream per footprint)
  and `.IntLib` (an archive containing PcbLib files): pads with shapes and holes per layer, tracks,
  arcs, fills, regions and text on mapped layers. Listed and loaded in place from a table entry of
  format `altium`. A small compound-file reader is included; unknown record types are skipped and
  logged.
- Tests: req_lib_082_altium_pcblib_listed_and_loaded_in_place; altium_intlib_footprints_listed;
  altium_pad_shapes_and_holes_match_fixture; altium_truncated_file_is_an_error_not_a_panic.
- Review focus: malformed input never panics; memory use bounded for large libraries; fixture
  provenance stated.

#### T3.103 PADS and Allegro library readers [M]
- Requirements: REQ_LIB_082
- Architecture: ARCH_LIB_007
- Depends on: T3.002
- Files: crates/ticad-interop/src/lib_pads.rs (new), crates/ticad-interop/src/lib_allegro.rs (new);
  crates/ticad-interop/tests/req_lib_pads_allegro.rs (new)
- Do: Read-only `Library` implementations for PADS ASCII decal libraries and for Allegro package
  symbols in their ASCII export form (binary `.dra` and `.psm` files are listed with a message
  naming the export needed). Decals and symbols become footprints with padstacks, outlines and text
  on mapped layers.
- Tests: req_lib_082_pads_decal_library_listed_and_loaded;
  req_lib_082_allegro_ascii_symbols_listed_and_loaded; allegro_binary_file_gives_actionable_message;
  pads_units_and_rotations_match_fixture.
- Review focus: the limitation on Allegro binary files is stated in the entry's status and the
  documentation; malformed input never panics.

#### T3.104 DXF parser [M]
- Requirements: REQ_BRD_012, REQ_LIB_179
- Architecture: ARCH_IO_004
- Depends on: T3.003
- Files: crates/ticad-interop/src/graphics/dxf.rs (new); crates/ticad-interop/tests/req_dxf.rs (new)
- Do: Parse ASCII and binary DXF natively into `ParsedDrawing`: LINE, ARC, CIRCLE, ELLIPSE,
  LWPOLYLINE and POLYLINE with bulges (as arcs), SPLINE (as Béziers where exact, else fitted),
  SOLID, HATCH boundaries, TEXT and MTEXT, INSERT of blocks with transforms, layers, and the header
  units as the default unit.
- Tests: req_brd_012_dxf_entities_parsed_with_layers_and_units;
  req_lib_179_dxf_polyline_bulges_become_arcs; dxf_block_inserts_are_transformed;
  dxf_malformed_file_reports_line.
- Review focus: no panic on malformed input; curves kept as curves; a mechanical outline fixture
  gives closed contours (end points meet exactly after conversion).

#### T3.105 SVG parser [S]
- Requirements: REQ_BRD_012, REQ_LIB_179
- Architecture: ARCH_IO_004
- Depends on: T3.003
- Files: crates/ticad-interop/src/graphics/svg.rs (new); crates/ticad-interop/tests/req_svg.rs (new)
- Do: Parse SVG into `ParsedDrawing`: path data (lines, cubic and quadratic Béziers, elliptical
  arcs), basic shapes, groups with transforms, fill rule and stroke width, `viewBox` and physical
  units; groups or Inkscape layers become source layers. Text elements are reported as unsupported
  unless converted to paths.
- Tests: req_brd_012_svg_paths_and_shapes_parsed_to_scale; req_lib_179_svg_filled_shapes_with_holes;
  svg_nested_transforms_applied; svg_text_reported_as_unsupported.
- Review focus: even-odd and non-zero fill rules both give correct holes; no external entity or
  network access when parsing.

#### T3.106 Image to polygon conversion kernel [S]
- Requirements: REQ_LIB_180
- Architecture: ARCH_IO_004
- Depends on: T3.003
- Files: crates/ticad-interop/src/graphics/trace.rs (new); crates/ticad-interop/tests/req_trace.rs
  (new)
- Do: `trace_image(image, threshold, invert, size_or_resolution) -> Vec<Polygon>`: decode PNG, JPEG
  or BMP, threshold to black and white, trace the boundaries into polygons with holes, simplify
  within half a pixel, and scale to the chosen physical size or resolution.
- Tests: req_lib_180_png_jpeg_bmp_traced_to_polygons_with_holes; req_lib_180_threshold_and_invert;
  req_lib_180_size_and_resolution_scaling; trace_is_deterministic.
- Review focus: polygon and vertex counts bounded for noisy images (minimum area option); no
  self-intersections in the output.

#### T3.107 Reference bitmap images [M]
- Requirements: REQ_BRD_022, REQ_LIB_181
- Architecture: ARCH_IO_004, ARCH_MODEL_006
- Depends on: T3.003
- Files: crates/ticad-model/src/ref_image.rs (new); crates/ticad-render/src/ref_image.rs (new);
  crates/ticad-engine/tests/req_reference_image.rs (new)
- Do: `ReferenceImage`, a board item on a non-fabricated layer holding an embedded bitmap, position,
  scale, rotation, opacity and lock state, read and written in KiCad's image form. Commands
  `place.reference_image FILE` and `image.scale_by_points` (pick two points and give their real
  distance). Drawn by the renderer below copper; excluded from every output and from DRC. Works in
  board and footprint documents.
- Tests: req_brd_022_image_placed_scaled_and_positioned;
  req_brd_022_excluded_from_gerber_drill_and_plots;
  req_lib_181_image_on_non_fabricated_layer_in_board_and_footprint;
  req_brd_022_two_point_calibration; reference_image_round_trips_in_board_file.
- Review focus: an image is uploaded once and drawn as one textured quad (frame time unchanged);
  image bytes are shared between snapshots, not copied per commit.

#### T3.108 Typed rule list editor [M]
- Requirements: REQ_RUL_003, REQ_RUL_004
- Architecture: ARCH_UI_016
- Depends on: T3.009
- Files: crates/ticad-ui/src/panels/rule_list.rs (new), crates/ticad-ui/src/panels/rule_forms.rs
  (new); crates/ticad-ui/tests/req_rule_list.rs (new)
- Do: A Rules panel: a table of rules (name, type, scope summary, values, enabled, priority) with
  reordering for priority, and a form for the selected rule that is specific to its type (the value
  fields that type has, per-layer values, the scope as an expression field with diagnostics from
  `validate` as the user types). Every edit is a `rule.*` command; the panel re-reads the RuleSet on
  change events and so stays in step with the text rule file and the constraints table. The panel
  can create nothing the stage 1 rule file writer cannot write, and shows every construct the parser
  accepts: a completeness test walks every rule kind and field registered by stages 1 to 3 in both
  directions.
- Tests: req_rul_003_rule_fields_name_type_scope_values_enable_priority;
  req_rul_003_form_differs_by_rule_type; req_rul_003_edit_in_form_changes_text_rule_file_view;
  req_rul_003_invalid_scope_shows_inline_diagnostic;
  req_rul_004_text_rules_have_the_expressive_power_of_the_rule_editor (for every rule kind and every
  field its form offers: create it in the editor, write the rule file, parse it back and compare
  equal; a rule file using every construct of the language loads with every value shown in a form
  and none reported as unsupported; an edit of the text file appears in the panel).
- Review focus: form rules UIG-095 to UIG-099 (an invalid value gets the negative border and a
  one-line reason, the board unchanged); table rules UIG-100 to UIG-103; a panel, not a dialog
  (UIG-089); no rule state held by the panel.

#### T3.194 Wire bonds on the canvas: display and bonding tool [S]
- Requirements: REQ_RUL_220
- Architecture: ARCH_MODEL_003, ARCH_UI_006, ARCH_REND_004
- Depends on: T3.193
- Files: crates/ticad-render/src/scene.rs (bond primitives);
  crates/ticad-edit/src/tools/wire_bond.rs (new); crates/ticad-ui/tests/req_wire_bond_tool.rs (new)
- Do: Draw each wire bond in the board scene as a line of its diameter from the die pad to the bond
  finger, on a Wire Bonds object class with its own visibility and colour token, pickable and
  selectable like a track. Add the bonding tool on the tool framework: click a die pad, then a
  bond-finger pad (valid targets of the same net are highlighted, others refused with the reason),
  repeating until Escape; the tool options bar holds diameter, material and loop profile. A selected
  bond is edited in the Properties panel and deleted with Delete. The tool issues the
  `place.wire_bond` command of T3.193 only.
- Tests: req_rul_220_user_places_edits_and_deletes_wire_bond_on_canvas (UI test: place two bonds
  with the tool, change the diameter of one in the Properties panel, delete the other; the canvas
  screenshot shows each state and the board equals the one made by commands);
  wire_bond_class_visibility_toggle; bonding_tool_refuses_pad_of_other_net_with_reason.
- Review focus: UIG-055 to UIG-059 (tool rules, rejection with reason), UIG-045 (bonds
  distinguishable from tracks by pattern, not colour alone); the Gerber and drill outputs do not
  contain bonds.

#### T3.200 Input latency follow-up: first overlay frame, palette open and menu refresh [M]
- Requirements: none (infrastructure; the stage 2 input-latency requirement, carried over)
- Architecture: ARCH_UI_001, ARCH_REND_002
- Depends on: T3.195
- Files: crates/ticad-ui/src/overlays/, crates/ticad-ui/src/palette.rs, crates/ticad-ui/src/menus.rs,
  crates/ticad-ui/src/app.rs, crates/ticad-ui/src/latency.rs, crates/ticad-ui/tests/latency.rs,
  bench/t3195-latency-2026-12-22.txt (read)
- Do: T3.195 brought the reference board's worst input-to-present time from 859 ms to 13-15 ms
  idle and 7-10 ms loaded, but `refboard_input_latency_within_bound` still fails the 5 ms bound on
  both RTX cards. Its report (`bench/t3195-latency-2026-12-22.txt`, "What remains") names the
  phases left; fix these three. Overlay build (`ovl`) spikes of 2.3-8.0 ms on pointer move, wheel
  and click: the hover and label providers build on the UI thread on the first frame of a new view
  before their worker result arrives; show the previous result (or nothing) on that frame instead,
  as the other providers do (UIG-108). The first Command Palette open (~12 ms once per session):
  build the palette's match list off the UI thread or at start-up, and preload the palette font's
  glyphs so the first open uploads no new glyph texture. The menu bar's per-selection-change
  `Menus::refresh` (1.7-2.5 ms, every registry command's enabled state and tooltip): evaluate only
  the open menu, or cache the results per selection revision. Record the per-phase numbers before
  and after with `scripts/gpu_bench.sh` on both cards in the PR. Do not loosen the bound or the
  quiet guard.
- Tests: overlay_first_frame_does_not_build_on_ui_thread (the UI-thread visit counter stays bounded
  on the first frame after a zoom on a synthetic 200,000-track board);
  palette_first_open_within_frame_budget; menus_refresh_bounded_per_selection_change;
  refboard_input_latency_within_bound (hardware GPU only) improves on the T3.195 numbers.
- Review focus: no deferred result is held indefinitely (a pending result shows the previous image,
  UIG-108); the 5 ms bound and the quiet guard unchanged.

#### T3.201 Input latency follow-up: Search filter and the baseline frame [M]
- Requirements: none (infrastructure; the stage 2 input-latency requirement, carried over)
- Architecture: ARCH_UI_001, ARCH_REND_002
- Depends on: T3.195
- Files: crates/ticad-ui/src/panels/search.rs, crates/ticad-ui/src/widgets/item_table.rs,
  crates/ticad-ui/src/app.rs, crates/ticad-ui/src/panels/, crates/ticad-ui/tests/latency.rs,
  bench/t3195-latency-2026-12-22.txt (read)
- Do: The rest of what T3.195's report lists over 5 ms on the reference board. The Search panel's
  filter keystroke filters the 20,000-row table on the UI thread (`build_projection`, 1.3-1.7 ms,
  board-sized): move the filtering to the Search worker and show the previous rows until the new
  projection arrives. The baseline frame costs 3-4 ms on every input on this board (egui layout
  ~2 ms, tessellation and upload ~1.1 ms): find which docked panels lay out rows they do not show
  and clip them to the visible rows, so the baseline leaves room for the 5 ms bound. Run
  `scripts/gpu_bench.sh` on both cards; if the bound still fails, the PR names the phases left and
  by how much. Do not loosen the bound or the quiet guard.
- Tests: search_filter_keystroke_off_ui_thread (the UI-thread visit counter stays bounded on a
  20,000-row table); baseline_frame_lays_out_visible_rows_only;
  refboard_input_latency_within_bound (hardware GPU only) passes on both cards.
- Review focus: the 5 ms bound and the quiet guard unchanged; the Search panel still shows the
  previous rows while a filter is pending (UIG-108).

### Wave 3

#### T3.109 Impedance profiles and impedance-driven geometry [M]
- Requirements: REQ_BRD_038, REQ_BRD_039
- Architecture: ARCH_SIG_002, ARCH_MODEL_002
- Depends on: T3.046, T3.047
- Files: crates/ticad-model/src/impedance_profile.rs (new); crates/ticad-signal/src/profile.rs
  (new); crates/ticad-signal/tests/req_impedance_profiles.rs (new)
- Do: `ImpedanceProfile` stored with the layer stack: a name, a kind (single-ended or differential),
  a target impedance and tolerance, and per layer the structure (microstrip, stripline, coplanar)
  and the reference layers, which default to those of `reference_planes`. Commands
  `stack.impedance.add`, `.edit`, `.remove`, `.list`. `solve_profile(profile, layer)` gives the
  track width (and gap, for differential, at a chosen width or a chosen gap) that meets the target
  on that layer, cached per (profile, layer) and recomputed when the stack changes;
  `stack.impedance.solve` returns the table for all layers.
- Tests: req_brd_038_profile_kinds_and_structures_per_layer_with_references;
  req_brd_038_profiles_round_trip_in_board_file; req_brd_039_solved_width_gives_target_impedance;
  req_brd_039_differential_width_and_gap; req_brd_039_recomputed_when_stack_changes.
- Review focus: profiles are written so KiCad ignores or keeps them; a layer where no structure
  applies is reported, not given a number; the cache key includes the stack revision.

#### T3.110 Transmission-line calculator [S]
- Requirements: REQ_RUL_211
- Architecture: ARCH_SIG_004, ARCH_SIG_002
- Depends on: T3.047, T3.049
- Files: crates/ticad-signal/src/calc/tline.rs (new); crates/ticad-signal/tests/req_calc_tline.rs
  (new)
- Do: `calc.tline`: the impedance models with free-standing inputs (dielectric constant, height,
  copper thickness, width, gap, frequency) for microstrip, stripline, coplanar waveguide with
  ground, coupled microstrip and coupled stripline; analysis (geometry to impedance, effective
  dielectric constant, delay per length, loss estimate) and synthesis (target impedance to width or
  gap). `from_stack=LAYER` pre-fills the inputs from the board's stack.
- Tests: req_rul_211_analysis_for_each_of_five_structures; req_rul_211_synthesis_inverts_analysis;
  req_rul_211_inputs_prefilled_from_stack_layer.
- Review focus: no second copy of the formulas: this calls `impedance` and `solve_width`.

#### T3.111 Coupling screening analysis [S]
- Requirements: REQ_RUL_190
- Architecture: ARCH_SIG_003
- Depends on: T3.047, T3.048
- Files: crates/ticad-signal/src/analyses/coupling.rs (new), crates/ticad-signal/src/analyses/mod.rs
  (new); crates/ticad-signal/tests/req_an_coupling.rs (new)
- Do: An `Analysis` that finds, for each routed net, the parallel runs with other nets on the same
  and on adjacent layers (gap, run length, layer), estimates a coupling coefficient per run from the
  closed-form coupled-line models and the height to the reference plane, and sums the worst
  aggressors per victim. Result: a table (victim, aggressor, length, gap, coefficient) and a
  per-segment overlay value. `coupled_runs(net)` is public for the checks.
- Tests: req_rul_190_parallel_run_found_with_length_and_gap;
  req_rul_190_closer_run_has_higher_coefficient; req_rul_190_result_has_table_and_overlay_values;
  coupling_identical_at_1_and_8_threads.
- Review focus: stated as a screening estimate; pairs of one differential pair are excluded from
  each other; the neighbour search uses the spatial index, not all pairs.

#### T3.112 Decoupling placement analysis [S]
- Requirements: REQ_RUL_194
- Architecture: ARCH_SIG_003
- Depends on: T3.048
- Files: crates/ticad-signal/src/analyses/decoupling.rs (new);
  crates/ticad-signal/tests/req_an_decoupling.rs (new)
- Do: An `Analysis` that, for each power pin of components in scope, finds the nearest capacitor
  between that pin's net and a ground net, and reports the routed distance from pin to capacitor
  pad, the distance from the capacitor to its vias or plane connection, an estimated loop inductance
  from those lengths and widths, and power pins with no capacitor within a parameter distance.
  Capacitors are identified by component class or reference prefix parameter.
- Tests: req_rul_194_each_power_pin_gets_nearest_capacitor_and_distance;
  req_rul_194_pin_without_capacitor_listed;
  req_rul_194_longer_connection_gives_higher_loop_estimate.
- Review focus: an estimate, labelled so; no vendor data; parameters documented in the schema.

#### T3.113 Route quality grading and export [S]
- Requirements: REQ_RUL_199, REQ_RUL_200
- Architecture: ARCH_SIG_003
- Depends on: T3.045, T3.048
- Files: crates/ticad-signal/src/analyses/quality.rs (new);
  crates/ticad-signal/tests/req_an_quality.rs (new)
- Do: An `Analysis` grading each routed net: detour (routed length over the Manhattan or octilinear
  distance of its connections), via count against the layer changes needed, segment count against
  the corners needed, and, for differential pairs, the phase mismatch along the route from the pair
  profile. Each measure gets a grade A to E by thresholds in the parameters, and the net gets the
  worst. Result table plus a per-net overlay value so grades show on the board. Export uses
  `analysis.export`, to CSV or JSON.
- Tests: req_rul_199_detour_vias_segments_and_phase_graded;
  req_rul_199_grades_available_as_overlay_values;
  req_rul_200_export_writes_findings_file_csv_and_json.
- Review focus: thresholds are parameters with documented defaults; grades are deterministic; the
  export has a stable column order.

#### T3.114 Analysis results panel and overlay [M]
- Requirements: REQ_RUL_189, REQ_RUL_190, REQ_RUL_199
- Architecture: ARCH_SIG_003, ARCH_REND_004, ARCH_UI_010
- Depends on: T3.048
- Files: crates/ticad-ui/src/panels/analysis.rs (new); crates/ticad-ui/src/overlays/analysis.rs
  (new); crates/ticad-ui/tests/req_analysis_panel.rs (new)
- Do: An Analysis panel generic over `AnalysisResult`: choose an analysis, set its parameters from
  the schema, run it as a job, and show the result table (virtualised; selecting a row selects and
  frames its items). The overlay draws the per-item values as a colour ramp over the routes with a
  legend showing the range and unit, switched by `view.analysis_overlay ID|off`. A result computed
  for an older revision is marked stale.
- Tests: req_rul_190_coupling_result_shown_as_overlay_and_table (stub result in this task; the gate
  re-runs it with the real analyses); req_rul_189_overlay_colours_segments_with_legend;
  req_rul_199_grades_drawn_on_board; analysis_panel_marks_stale_result.
- Review focus: a panel, not a dialog (UIG-089); the ramp is colour-blind safe and has a legend, and
  values are readable in the table, so nothing is colour alone (UIG-043, UIG-045); table rules
  UIG-100 to UIG-103; progress per UIG-110.

#### T3.115 Calculator panel and results into rules [M]
- Requirements: REQ_RUL_218
- Architecture: ARCH_SIG_004, ARCH_UI_016
- Depends on: T3.049, T3.050, T3.051, T3.052
- Files: crates/ticad-signal/src/calc/apply.rs (new); crates/ticad-ui/src/panels/calculators.rs
  (new); crates/ticad-ui/tests/req_calc_apply.rs (new)
- Do: `apply_to_rule(result, target)` is a commit that writes a calculator's width, gap or clearance
  into a chosen net class field or design rule value; command `calc.apply value=...
  to=netclass:NAME.field|rule:NAME.field`. A Calculators panel lists the registered `calc.*`
  commands, renders each one's parameter schema as a form with live results, and offers Apply to
  Rule… on results that are a width, gap or clearance.
- Tests: req_rul_218_width_result_applied_to_net_class;
  req_rul_218_clearance_result_applied_to_rule_one_undo_step; req_rul_218_apply_by_tl_and_mcp;
  calculators_panel_lists_every_calc_command.
- Review focus: the panel has no formula of its own; form rules UIG-095 to UIG-099; units per
  UIG-124 to UIG-126; a result of the wrong kind cannot be applied (the reason is shown).

#### T3.116 Return-path projection and continuity checks [M]
- Requirements: REQ_RTE_172, REQ_RUL_139
- Architecture: ARCH_DRC_007, ARCH_SIG_002
- Depends on: T3.005, T3.046
- Files: crates/ticad-signal/src/return_path.rs (new); crates/ticad-drc/src/checks/return_path.rs
  (new); crates/ticad-drc/tests/req_return_path.rs (new)
- Do: `return_path(snapshot, net) -> Vec<Discontinuity>`: project each track of the net onto its
  reference layer and intersect it with the gaps in that layer's merged copper (filled zones and
  other copper of the reference nets), giving each crossing of a gap, split or void with its length;
  and find each layer change where the reference layer changes with no stitching via (or, for
  different reference nets, stitching capacitor) within a rule distance. The check reports each as a
  violation with the location, for nets the rule scope selects.
- Tests: req_rte_172_track_over_plane_split_flagged_with_gap; req_rte_172_continuous_plane_passes;
  req_rul_139_void_under_track_flagged; req_rul_139_reference_change_without_stitching_via_flagged;
  req_rul_139_stitching_via_within_distance_passes.
- Review focus: per-net scope plus a re-check when a reference zone's fill changes; exact polygon
  tests; a tolerance parameter ignores crossings shorter than a rule value (anti-pad clipping).

#### T3.117 Net length limits and delay-based constraints [S]
- Requirements: REQ_RUL_118, REQ_RUL_120, REQ_RTE_074
- Architecture: ARCH_DRC_007, ARCH_SIG_001
- Depends on: T3.005, T3.042, T3.043, T3.044
- Files: crates/ticad-drc/src/checks/length.rs (new); crates/ticad-drc/tests/req_length_check.rs
  (new)
- Do: A `NetCheck` flagging a routed length outside the minimum and maximum the resolver gives for a
  net, pin pair, net class, group or extended net, stating the measured value, the limit and the
  margin. A rule value with a time unit is a delay constraint and is compared with the delay from
  the per-layer velocity model; the rule parser accepts time units for length and matching rule
  kinds. A shared `measure(subject) -> Length | Delay` picks the quantity for every high-speed
  check.
- Tests: req_rul_118_net_too_long_states_actual_and_margin; req_rul_118_pin_pair_and_group_limits;
  req_rul_120_rule_in_picoseconds_uses_layer_velocity;
  req_rul_120_same_length_passes_on_fast_layer_fails_on_slow;
  length_check_incremental_only_touched_nets;
  req_rte_074_length_and_delay_rules_applied_through_series_passive (driver, series resistor,
  receiver: a maximum-length rule and a maximum-delay rule on the extended net are each violated
  only when the sum over both nets exceeds the limit, and the violation lists both nets and the
  resistor).
- Review focus: totals include via and package terms as the board settings say, the same as the net
  panel (one source); unrouted nets are not reported as too short unless the rule asks.

#### T3.118 Length matching and skew check against tuning targets [S]
- Requirements: REQ_RUL_119, REQ_RTE_077, REQ_LIB_022
- Architecture: ARCH_DRC_007, ARCH_SIG_001
- Depends on: T3.005, T3.042, T3.044, T3.045, T3.043
- Files: crates/ticad-drc/src/checks/match_group.rs (new), crates/ticad-drc/src/targets.rs (new);
  crates/ticad-drc/tests/req_match_check.rs (new)
- Do: A `GroupCheck` for matched-length and maximum-skew rules over a group of nets or pin pairs:
  each member is compared with the longest member or a named target member within the tolerance, in
  length or delay. `targets(subject) -> Target { min, max, target, tolerance, source_rule }` is the
  one function that turns the applicable length, delay, skew or uncoupled-length rules into a tuning
  target, and every violation of these kinds reports the measured value against that target. Member
  lengths include the pad-to-die (package) term of each end pad that stage 1 stores on the pad and
  T3.043 adds to the totals.
- Tests: req_rul_119_member_outside_tolerance_of_longest_flagged; req_rul_119_named_target_member;
  req_rul_119_matching_in_delay; req_rte_077_violations_state_value_against_tuning_target;
  req_rte_077_length_delay_skew_and_uncoupled_rules_all_checked (with the neighbouring checks
  present at the gate); req_lib_022_pad_to_die_length_stored_on_pad_and_counted_in_length_matching
  (two nets of equal routed length, one with a pad-to-die length beyond the tolerance: the group
  check flags it and names the package part; clearing the value clears the violation; the value
  survives save and reload).
- Review focus: `targets` is what tuning and the gauge will read, so a check and the gauge cannot
  disagree; a change to one member re-checks the group.

#### T3.119 Differential pair gap and uncoupled length checks [S]
- Requirements: REQ_RUL_124, REQ_RUL_125
- Architecture: ARCH_DRC_007
- Depends on: T3.005, T3.045
- Files: crates/ticad-drc/src/checks/pair_gap.rs (new); crates/ticad-drc/tests/req_pair_gap.rs (new)
- Do: Two `GroupCheck`s over the pair profile: each coupled run whose gap is outside the minimum and
  maximum of the pair's rule (marker on the run, measured gap stated), and a pair whose total
  uncoupled length exceeds the maximum (per leg, the worse stated). KiCad's
  `diff_pair_gap_out_of_range` and `diff_pair_uncoupled_length_too_long` are compared with the
  oracle.
- Tests: req_rul_124_gap_too_wide_and_too_narrow_runs_flagged;
  req_rul_125_uncoupled_length_over_maximum; req_rul_125_breakout_within_limit_passes;
  pair_checks_parity_with_kicad_cli.
- Review focus: parity differences from KiCad's definition of "coupled" are listed and justified;
  marker positions are stable.

#### T3.120 Static and dynamic intra-pair skew checks [S]
- Requirements: REQ_RUL_126, REQ_RUL_127
- Architecture: ARCH_DRC_007
- Depends on: T3.005, T3.042, T3.045
- Files: crates/ticad-drc/src/checks/pair_skew.rs (new); crates/ticad-drc/tests/req_pair_skew.rs
  (new)
- Do: Two `GroupCheck`s: end-to-end skew of a pair (difference of the two legs' length or delay,
  including via and package terms) over the tolerance; and dynamic skew, where the running
  difference along the route from the pair profile exceeds the tolerance and is not compensated
  within the rule's distance, with a marker where it first exceeds.
- Tests: req_rul_126_end_to_end_skew_over_tolerance; req_rul_126_skew_in_delay_units;
  req_rul_127_uncompensated_skew_beyond_distance_flagged;
  req_rul_127_compensated_within_distance_passes.
- Review focus: the running difference is taken at run boundaries of the profile, which is stated in
  the violation text.

#### T3.121 Via count limits and matched via counts [S]
- Requirements: REQ_RUL_128, REQ_RUL_129
- Architecture: ARCH_DRC_007
- Depends on: T3.001, T3.005
- Files: crates/ticad-drc/src/checks/via_count.rs (new); crates/ticad-drc/tests/req_via_count.rs
  (new)
- Do: A `NetCheck` flagging a net (or each net of a class) whose via count from `NetMetrics` is
  outside the rule's minimum and maximum, and a `GroupCheck` flagging a group whose members' via
  counts differ when the group rule requires matched counts, naming the members and counts.
- Tests: req_rul_128_net_over_via_limit; req_rul_128_class_limit_applies_per_net;
  req_rul_129_group_with_unequal_via_counts; req_rul_129_equal_counts_pass.
- Review focus: a via counts only where the signal changes layer through it (a via used on one layer
  is cleanup's subject); pin-pair scopes count along the path.

#### T3.122 Routing topology and stub length checks [M]
- Requirements: REQ_RUL_130, REQ_RUL_131
- Architecture: ARCH_DRC_007, ARCH_RULE_001
- Depends on: T3.005, T3.044
- Files: crates/ticad-drc/src/checks/topology.rs (new); crates/ticad-signal/src/topology.rs (new);
  crates/ticad-drc/tests/req_topology.rs (new)
- Do: `topology(net) -> Tree` classifies the routed copper graph of a net: the trunk from the source
  pin, branch points and the stub length from each branch point to each pin. A topology rule (daisy
  chain, star, fly-by, or custom with named T-points and a pin order) is checked against it: wrong
  pin order, a branch where none is allowed, unequal star arms beyond a tolerance; and each stub
  longer than the maximum stub length is flagged with its length. Command `net.topology NET kind=...
  [order=...]` writes the rule.
- Tests: req_rul_131_daisy_chain_order_checked; req_rul_131_star_and_fly_by_recognised;
  req_rul_131_custom_t_points; req_rul_130_stub_over_maximum_flagged_with_length;
  req_rul_130_fly_by_short_stubs_pass.
- Review focus: the source pin comes from the rule or the pin type, never guessed silently; unrouted
  nets are reported as "topology not checkable", once.

#### T3.123 Back-drill stub and removed-layer checks [S]
- Requirements: REQ_RUL_132, REQ_RUL_133
- Architecture: ARCH_DRC_007, ARCH_MODEL_003
- Depends on: T3.005, T3.042
- Files: crates/ticad-drc/src/checks/backdrill.rs (new); crates/ticad-drc/tests/req_backdrill.rs
  (new)
- Do: For each via or pad with a back-drill definition (stage 1): the remaining stub beyond the last
  connected layer against the rule's maximum stub length; a back-drill that cuts a layer the rule
  names as no-cut; the clearance from the back-drill diameter to other copper on the drilled layers;
  and any track, zone connection or pad connection made to that via on a layer the back-drill
  removes.
- Tests: req_rul_132_stub_longer_than_maximum; req_rul_132_no_cut_layer_drilled;
  req_rul_132_backdrill_clearance_to_copper; req_rul_133_track_connected_on_removed_layer_flagged.
- Review focus: stub length from stack thicknesses, the same as the via barrel term; pair checks use
  the tile scheme.

#### T3.124 Parallel run and exposed length limits [S]
- Requirements: REQ_RUL_136, REQ_RUL_138
- Architecture: ARCH_DRC_007
- Depends on: T3.001, T3.005
- Files: crates/ticad-drc/src/checks/parallel.rs (new); crates/ticad-drc/tests/req_parallel.rs (new)
- Do: A pair check flagging tracks of different nets that run parallel within the rule's gap for
  longer than the maximum parallel length (accumulated over collinear segments, same layer or
  adjacent layers as the rule says); and a `NetCheck` flagging a net whose length on outer layers,
  from the per-layer lengths of `NetMetrics`, exceeds the maximum exposed length.
- Tests: req_rul_136_long_parallel_run_within_gap_flagged;
  req_rul_136_run_broken_by_jog_is_accumulated_per_rule;
  req_rul_138_outer_layer_length_over_maximum; req_rul_138_inner_routing_not_counted.
- Review focus: members of one differential pair are exempt from the parallel rule; deterministic
  marker position (the start of the run).

#### T3.125 Stitching via spacing check [S]
- Requirements: REQ_RUL_140
- Architecture: ARCH_DRC_007
- Depends on: T3.005
- Files: crates/ticad-drc/src/checks/stitching.rs (new); crates/ticad-drc/tests/req_stitching.rs
  (new)
- Do: For nets and zone edges the rule scope selects (a shielded net with a via fence, a plane
  edge): walk the route or edge and flag each stretch where consecutive stitching vias of the shield
  net are further apart than the maximum stitching spacing, or absent.
- Tests: req_rul_140_gap_in_via_fence_flagged_with_distance;
  req_rul_140_plane_edge_without_stitching; req_rul_140_regular_fence_passes.
- Review focus: distance measured along the route; the via fences and stitching groups of stage 2
  pass their own rule by construction (tested).

#### T3.126 Wire bond checks [S]
- Requirements: REQ_RUL_144
- Architecture: ARCH_DRC_007, ARCH_RULE_001
- Depends on: T3.005, T3.193
- Files: crates/ticad-drc/src/checks/wire_bond.rs (new); crates/ticad-rules/src/wire_bond.rs (new);
  crates/ticad-drc/tests/req_wire_bond.rs (new)
- Do: A rule kind `wire_bond` (minimum and maximum bond length, minimum bond-finger pad size and
  pitch, minimum spacing between adjacent wires given their diameters, maximum bond angle from the
  die edge normal, no crossing bonds, allowed wire diameters and materials) and its check for
  chip-on-board designs, run on the wire bond objects of T3.193: length and angle are measured
  between the two pads along the bond, pitch and size on the finger pads that bonds end on, and
  crossings between bonds in plan view. Nothing is derived from pad flags.
- Tests: req_rul_144_bond_too_long_and_too_short; req_rul_144_finger_pitch_and_size;
  req_rul_144_wire_spacing_and_angle; req_rul_144_crossing_bonds_flagged;
  req_rul_144_board_without_wire_bonds_has_no_violations.
- Review focus: each violation names the bond objects and gives the measured and required values;
  crossings use exact integer geometry; a die pad without a bond is reported by the unconnected
  check, not here.

#### T3.127 Current capacity check [S]
- Requirements: REQ_RUL_197
- Architecture: ARCH_SIG_004, ARCH_DRC_007
- Depends on: T3.005, T3.049, T3.050
- Files: crates/ticad-drc/src/checks/current.rs (new); crates/ticad-drc/tests/req_current.rs (new)
- Do: For each net with a declared current (a net or net class property added here): flag each track
  segment whose width gives a temperature rise above the rule's limit by the chosen standard
  (IPC-2152 or IPC-2221, inner or outer layer), and each layer change where the vias in parallel
  cannot carry the current, using the calculator functions. The violation states the needed width or
  via count.
- Tests: req_rul_197_narrow_track_on_power_net_flagged_with_needed_width;
  req_rul_197_too_few_vias_at_layer_change; req_rul_197_ipc2152_and_ipc2221_selectable;
  req_rul_197_net_without_declared_current_not_checked.
- Review focus: no formula here: the check calls the calculators; zones are not assessed (stated in
  the rule documentation).

#### T3.128 Differential pair dimension override while routing [S]
- Requirements: REQ_RTE_048
- Architecture: ARCH_ROUTE_004
- Depends on: T3.065
- Files: crates/ticad-route/src/pair_override.rs (new);
  crates/ticad-route/tests/req_pair_override.rs (new)
- Do: During pair routing, `route.pair.set width=.. gap=.. via_gap=..` changes the dimensions used
  from the next step, within the minimum and maximum of the pair's rules; a value outside them is
  refused with the limits named. The route tool's options bar shows the three fields with the rule
  range.
- Tests: req_rte_048_gap_changed_mid_route_within_limits;
  req_rte_048_value_outside_rule_range_refused_with_limits;
  req_rte_048_via_gap_override_used_by_next_via_pair.
- Review focus: tool options only in the options bar (UIG-012); invalid values per UIG-098; the
  override ends with the route session.

#### T3.129 Single-leg routing within a pair and uncoupled length readout [S]
- Requirements: REQ_RTE_049, REQ_RTE_050
- Architecture: ARCH_ROUTE_004, ARCH_SIG_001
- Depends on: T3.045, T3.065
- Files: crates/ticad-route/src/pair_leg.rs (new); crates/ticad-edit/src/tools/pair_readout.rs
  (new); crates/ticad-route/tests/req_pair_leg.rs (new)
- Do: A route started on a pair member with `single=true` (or the tool's single-leg toggle) routes
  and edits that leg alone, with the single-track router and the pair's width. While one leg is
  routed, dragged or edited, the pair profile is recomputed for the preview and the uncoupled length
  of each leg and the rule's maximum are shown in the tool readout and returned in the command
  reply.
- Tests: req_rte_049_one_leg_routed_independently; req_rte_049_leg_edit_leaves_partner_unchanged;
  req_rte_050_uncoupled_length_shown_while_routing_leg;
  req_rte_050_readout_matches_pair_check_value.
- Review focus: the readout and the check read the same profile; the profile for the preview runs as
  an interactive-class job (UIG-107); the readout uses tabular digits (UIG-034).

#### T3.130 Coupled drag of differential pairs [S]
- Requirements: REQ_RTE_051
- Architecture: ARCH_ROUTE_004, ARCH_ROUTE_002
- Depends on: T3.065
- Files: crates/ticad-route/src/pair_drag.rs (new); crates/ticad-route/tests/req_pair_drag.rs (new)
- Do: When the drag of stage 2 picks a segment or via of a coupled run, find the partner segment or
  via from the pair geometry and drag both with `drag_set`, keeping the gap; corners stay mitred as
  in pair routing. A modifier (or `coupled=false`) drags one leg only.
- Tests: req_rte_051_dragging_one_leg_moves_both_at_rule_gap; req_rte_051_via_pair_dragged_together;
  req_rte_051_uncoupled_modifier_drags_single_leg; req_rte_051_result_passes_pair_gap_check.
- Review focus: uncoupled stretches (breakouts) are dragged singly; stage 2 drag tests unchanged.

#### T3.131 BGA escape routing [M]
- Requirements: REQ_RTE_054
- Architecture: ARCH_ROUTE_008
- Depends on: T3.065, T3.067
- Files: crates/ticad-route/src/escape.rs (new); crates/ticad-route/tests/req_escape.rs (new)
- Do: `escape(component, layers, &EscapeParams) -> Vec<Op>`: assign each pad of a dense array
  footprint to a layer by ring (outer rings on the first layer, inner rings on later layers through
  the fanout vias), and route each from its pad or via between the pad rows to just beyond the
  footprint perimeter, in a fixed order so routes do not cross. Differential pairs escape together
  through `PairRoute`; via types and spans come from the rules. Pads that could not escape on the
  chosen layers are listed. Command `route.escape`.
- Tests: req_rte_054_outer_rings_escape_on_first_layer;
  req_rte_054_inner_rings_use_chosen_layers_via_fanout; req_rte_054_pairs_escape_coupled;
  req_rte_054_unescaped_pads_listed_and_result_drc_clean.
- Review focus: every segment passed the checker; power and ground pads are skipped by default; runs
  as a job with progress and cancel; deterministic.

#### T3.132 Length tuning engine for a single track [M]
- Requirements: REQ_RTE_056, REQ_RTE_065
- Architecture: ARCH_ROUTE_005, ARCH_MODEL_007
- Depends on: T3.007, T3.042, T3.043
- Files: crates/ticad-route/src/tune/mod.rs (new), crates/ticad-route/src/tune/fit.rs (new);
  crates/ticad-route/tests/req_tune_single.rs (new)
- Do: `tune(line, start, end, target, &PatternParams) -> Generated`: along the chosen stretch of a
  routed track, add accordion meanders into the free space given by `free_corridor`, one at a time,
  growing the amplitude of the last one in steps until the net's measured length (from `NetMetrics`,
  the single source) is within the tolerance of the target, then stop. The result is a generated
  object of kind tuning pattern owning plain tracks, each checked like any other. `PatternParams` is
  a struct with defaults; a `PatternStyle` trait has one implementation (accordion with 45 degree
  corners). Command `route.tune net=.. at=.. to=.. target=..` for agents; the canvas tool comes
  later.
- Tests: req_rte_056_meanders_added_until_target_reached;
  req_rte_065_stops_within_tolerance_never_over_maximum; req_rte_056_meanders_avoid_obstacles;
  req_rte_056_target_unreachable_reports_best_length; tuned_net_passes_drc.
- Review focus: length is read from the signal model, not recomputed here; the pattern never
  violates clearance or its own spacing; deterministic; one undo step.

#### T3.133 Autorouter pass configuration [M]
- Requirements: REQ_RTE_154
- Architecture: ARCH_ROUTE_003
- Depends on: T3.013, T3.015, T3.067, T3.071
- Files: crates/ticad-route/src/passes.rs (new); crates/ticad-route/tests/req_auto_passes.rs (new)
- Do: `PassConfig`, an ordered list of passes each with on or off and its options: fanout (the
  fanout generator on components above a pin count), memory (route bus-like pin patterns between two
  components as straight parallel runs first), main route (the finishing router, with pass count and
  rip-up limits), clean (the cleanup command plus removal of needless corners), spread (centre
  tracks in spare space) and miter (45 degree chamfers or arcs at right-angle corners). `route.auto
  passes=...` takes the list; a named configuration can be saved in preferences.
- Tests: req_rte_154_each_pass_can_be_enabled_and_disabled;
  req_rte_154_pass_order_respected_in_progress_log;
  req_rte_154_clean_and_miter_do_not_change_connectivity;
  req_rte_154_default_config_equals_previous_fin_result.
- Review focus: with the default configuration `fin` gives the same board as before; every pass
  output is replayed through the checker; spread and miter skip locked items.

#### T3.134 GPU calibration and the GPU bench [M]
- Requirements: REQ_UI_296
- Architecture: ARCH_REND_006, ARCH_CORE_010
- Depends on: T3.073, T3.074, T3.075, T3.076, T3.077, T3.078, T3.079
- Files: crates/ticad-gpu/src/calibrate.rs (new); apps/ticad/src/bench_gpu.rs (new);
  apps/ticad/tests/req_gpu_bench.rs (new)
- Do: Calibration: on first start and when the adapters change, time each stage both ways on
  synthetic inputs of each size class as a background job, and fill the dispatch table so a stage
  goes to the GPU only where the GPU completes it faster than the CPU worker pool (upload and
  read-back included); the table is cached per adapter set. `ticad bench gpu BOARD [--check]` runs
  each of the six stages (DRC, zone fill, connectivity rebuild, routing search, placement scoring,
  output rasterisation) both ways on the board, prints both times, the choice made and whether
  results were identical, and runs its timed part under the stage 1 quiet-machine wait
  (`--wait-quiet`), with the load samples in the report. Calibration on a user's machine does not
  wait; it takes the best of several short runs.
- Tests: req_ui_296_dispatch_picks_faster_path_per_stage (injected timings);
  req_ui_296_bench_gpu_lists_six_stages_with_choice;
  req_ui_296_gpu_faster_stages_run_on_gpu_on_largest_board (hardware: RTX 4070 Ti and RTX 4070,
  largest reference board; after the quiet-machine wait; *not measured* if the machine never becomes
  quiet); calibration_runs_in_background_and_is_cached.
- Review focus: calibration never blocks start-up or a frame; the bench waited for a quiet machine,
  was not void and touches no other process; with `gpu.compute=off` every stage runs on the CPU; a
  stage slower on the GPU at every size is reported so it can be removed.

#### T3.135 GPU and CPU identity check in CI [S]
- Requirements: REQ_UI_297
- Architecture: ARCH_CORE_010, ARCH_CORE_009, ARCH_REND_006
- Depends on: T3.073, T3.074, T3.075, T3.076, T3.077, T3.078
- Files: apps/ticad/src/bench_identity.rs (new); scripts/gpu_identity.sh (new);
  apps/ticad/tests/req_gpu_identity.rs (new)
- Do: `ticad bench identity BOARD` runs full DRC, zone fill, a connectivity rebuild, an autoroute of
  a fixed scope and the fabrication outputs with `gpu.compute` off and on (forced, bypassing
  calibration) and compares violation lists, fill vertices, cluster and ratsnest data, routed tracks
  and output files byte for byte. CI runs it on lavapipe on every push for the corpus boards; the
  script runs it on each hardware adapter in turn (the RTX 4070 Ti, then the RTX 4070) and on both
  together.
- Tests: req_ui_297_identity_on_lavapipe_for_corpus (CI);
  req_ui_297_identity_on_each_hardware_adapter (hardware);
  identity_check_fails_when_a_stage_is_made_to_differ (fault injection).
- Review focus: forced-GPU mode really runs the GPU path (path counters asserted); the comparison is
  byte for byte, with no tolerance anywhere.

#### T3.136 Compute never delays a canvas frame [S]
- Requirements: REQ_UI_298
- Architecture: ARCH_REND_006, ARCH_CORE_010
- Depends on: T3.073, T3.074, T3.079
- Files: apps/ticad/src/bench_frames.rs (new); apps/ticad/tests/req_gpu_frames.rs (new);
  crates/ticad-gpu/src/zone_cull.rs, clearance_raster.rs, place_score.rs, layer_raster.rs
- Do: T3.079 cuts only the capsule broad phase into slices: `zone_cull`, `clearance_raster`,
  `place_score` and `layer_raster` still submit each pass whole through `submit_flight`, so on a
  single adapter one pass can exceed the 1 ms bound of ARCH_REND_006. Cut them into
  `submit_slices` pieces within `slice_budget` before any job running beside the window builds a
  `Dispatch` for them. Then `ticad bench frames BOARD --during gpu-compute`: with the latency probe of stage 2, pan and
  zoom the largest reference board while a forced-GPU batch DRC and a zone refill loop run, and
  report the input-to-present maximum and frame times with compute on the second adapter, and again
  with one adapter only (sliced submission). The hardware runs go under the stage 1 quiet-machine
  wait. Passes when the 5 ms input bound and 30 frames per second hold in both arrangements.
- Tests: req_ui_298_frame_times_unaffected_with_compute_on_second_gpu (hardware: renders on the RTX
  4070 Ti, computes on the RTX 4070); req_ui_298_single_gpu_sliced_compute_keeps_frame_bound
  (hardware, one adapter enabled); frames_bench_runs_on_lavapipe_without_bound (CI smoke test).
- Review focus: the bench states which adapter did what, from the driver's own names; the run waited
  for a quiet machine and was not void, or is recorded as *not measured*; nothing is killed or
  re-prioritised.

#### T3.137 Automatic placement [M]
- Requirements: REQ_BRD_134
- Architecture: ARCH_PLACE_002
- Depends on: T3.022, T3.032, T3.054, T3.058, T3.077
- Files: crates/ticad-engine/src/place_auto/autoplace.rs (new);
  crates/ticad-engine/tests/req_autoplace.rs (new)
- Do: `place.auto scope=selection|offboard` as a foreground job on a branch: cluster the components
  by connectivity, seed each cluster near the placed components it connects to (or in its room),
  then improve by moves, swaps and rotations that lower the placement score, scored in batches
  through the scoring stage, accepting only placements that pass the placement checks (courtyard
  clearance, board outline, rule areas, rooms, allowed sides and orientations). Fixed seed, so the
  result is repeatable. The user or agent accepts or discards the branch.
- Tests: req_brd_134_offboard_components_placed_inside_outline_without_overlap;
  req_brd_134_rooms_rule_areas_and_sides_respected; req_brd_134_connected_parts_end_up_clustered
  (score lower than the packed start); req_brd_134_progress_cancel_and_single_undo;
  autoplace_is_deterministic_at_any_thread_count.
- Review focus: locked and already placed components do not move unless selected; UIG-110 and
  UIG-023; determinism with the GPU on or off.

#### T3.138 Update replicated instances after the source changes [S]
- Requirements: REQ_BRD_170
- Architecture: ARCH_PLACE_003
- Depends on: T3.081, T3.082
- Files: crates/ticad-engine/src/reuse/update.rs (new);
  crates/ticad-engine/tests/req_reuse_update.rs (new)
- Do: Replication records on each target group its source set, the mapping and the source revision
  (a hash of the source's layout). `reuse.update [source]` re-applies placement and routing from the
  changed source to every recorded instance through the stored mapping, so each instance keeps its
  own nets; `reuse.status` lists instances that are out of date. Local edits in an instance are
  replaced only after being listed, on confirmation or with `force=true`.
- Tests: req_brd_170_instances_follow_source_change; req_brd_170_each_instance_keeps_its_nets;
  req_brd_170_out_of_date_instances_listed; req_brd_170_local_edits_listed_before_replacement.
- Review focus: one undo step for all instances; the record lives on the group and round-trips in
  the file.

#### T3.139 Library browser with preview [M]
- Requirements: REQ_LIB_073, REQ_LIB_074, REQ_LIB_075, REQ_LIB_076
- Architecture: ARCH_LIB_001, ARCH_UI_010
- Depends on: T3.086, T3.088, T3.091, T3.092
- Files: crates/ticad-ui/src/panels/library.rs (new); crates/ticad-ui/tests/req_library_browser.rs
  (new)
- Do: A Libraries panel: a tree of Favourites, Recent, then every visible library with its
  footprints (and other kinds as later tasks add them); a search field (wildcard or regular
  expression) and filters for library, pad count and the symbol's footprint filters, all served by
  the index; and for the selected footprint a live 2D preview drawn by the board renderer into an
  offscreen view, with its metadata (description, keywords, pad count, attributes, library and
  path). The preview pane has a 2D and a 3D tab; the 3D tab is filled by the stage 4 viewer (T4.216)
  and until then says so. The panel follows library change events. Groundwork for REQ_LIB_072 (stage
  4), whose acceptance test is written there.
- Tests: tree_lists_libraries_and_footprints_with_2d_preview_and_metadata;
  req_lib_073_search_field_filters_tree_as_typed;
  req_lib_074_filters_by_library_pad_count_and_symbol_filters;
  req_lib_075_favourites_node_shows_pinned; req_lib_076_recent_node_shows_recent;
  library_browser_scroll_cost_with_10k_footprints.
- Review focus: a tree is right here (libraries are a hierarchy, UIG-100); search as the user types
  (UIG-101); empty state names the command to add a library (UIG-103); previews render off the UI
  thread and the list is virtualised (UIG-107). REQ_LIB_072's 3D preview needs stage 4.

#### T3.140 Place a footprint from the library [S]
- Requirements: REQ_BRD_085
- Architecture: ARCH_PLACE_001, ARCH_LIB_001
- Depends on: T3.086, T3.087, T3.092
- Files: crates/ticad-edit/src/tools/place_footprint.rs (new);
  crates/ticad-edit/src/commands/place_footprint.rs (new);
  crates/ticad-ui/tests/req_place_from_library.rs (new)
- Do: `place.footprint LIB:NAME [at] [ref=..]` loads the footprint through the resolver, stamps its
  identity, notes it as recently used and adds it as a board-only component. The canvas tool
  attaches it to the cursor with the placement preview of stage 2 (rotate, flip, snapping) and
  commits on click; it starts from the palette, from the Libraries panel (double click or drag) and
  from tl or MCP with a position.
- Tests: req_brd_085_chosen_footprint_follows_cursor_and_places_on_click (UI test);
  req_brd_085_same_board_by_registry_tl_mcp; placed_footprint_has_identity_and_enters_recents.
- Review focus: tool behaviour per UIG-055 to UIG-058 (pointer, Escape, status hint); the footprint
  file is loaded off the UI thread; one undo step.

#### T3.141 Pads from graphics and custom pad explosion [S]
- Requirements: REQ_LIB_003, REQ_LIB_004
- Architecture: ARCH_LIB_002, ARCH_MODEL_003
- Depends on: T3.093
- Files: crates/ticad-lib/src/fped/pad_shape.rs (new), crates/ticad-lib/src/fped/mod.rs (new);
  crates/ticad-lib/tests/req_pad_graphics.rs (new)
- Do: `pad.from_graphics` converts the selected drawn graphics on a copper layer into one custom
  pad: the shapes become the pad's primitives, an anchor pad (circle or rectangle) is placed at a
  chosen point inside, and number, type and layers come from the default pad properties.
  `pad.explode` turns a custom pad back into its graphic primitives on the pad's layer, leaving the
  anchor as an ordinary pad or removing it. Creates the `fped` module the other footprint editor
  tasks add files to.
- Tests: req_lib_003_selected_graphics_become_custom_pad; req_lib_003_anchor_must_lie_inside_shape;
  req_lib_004_explode_restores_primitives; pad_from_graphics_then_explode_round_trips.
- Review focus: the custom pad is the stage 1 model's, written in KiCad's form; works on a footprint
  document and on a placed footprint in a board.

#### T3.142 Interactive pad renumbering and pad arrays [M]
- Requirements: REQ_LIB_025, REQ_LIB_026
- Architecture: ARCH_LIB_002
- Depends on: T3.093
- Files: crates/ticad-lib/src/fped/renumber.rs (new), crates/ticad-lib/src/fped/pad_array.rs (new);
  crates/ticad-edit/src/tools/pad_renumber.rs (new); crates/ticad-lib/tests/req_pad_numbering.rs
  (new)
- Do: A numbering scheme type: numeric, alphabetic, and BGA row and column letters that skip I, O,
  Q, S, X and Z, each with a start value, an increment and a prefix. `pad.renumber` assigns numbers
  to pads in click order (the canvas tool) or by a geometric sweep (rows, columns, circular, with a
  direction), given as a parameter for tl and MCP. `pad.array` creates a linear, grid or circular
  array of a pad with counts, pitches or angle and a numbering scheme and order (row-major,
  column-major, serpentine).
- Tests: req_lib_025_click_order_renumbering_with_start_increment_prefix;
  req_lib_025_geometric_sweep_orders; req_lib_026_linear_and_circular_arrays;
  req_lib_026_bga_letters_skip_i_o_q_s_x_z; req_lib_026_numeric_and_alphabetic_schemes.
- Review focus: after Z the letters continue AA, AB with the same skips; duplicate numbers are
  warned about, not prevented (net ties and thermal pads use them); tool hint per UIG-058.

#### T3.143 Tabular pad editing [S]
- Requirements: REQ_LIB_027
- Architecture: ARCH_LIB_002, ARCH_UI_010
- Depends on: T3.093
- Files: crates/ticad-ui/src/panels/pad_table.rs (new); crates/ticad-ui/tests/req_pad_table.rs (new)
- Do: A Pads panel for the footprint document (and for a selected footprint on a board): one row per
  pad with number, position, size, shape, drill and type columns on the generic `ItemTable`, each
  cell editable through `object.set`, multi-row edits as one undo step, and selection linked both
  ways with the canvas.
- Tests: req_lib_027_columns_number_position_size_shape_drill_type;
  req_lib_027_cell_edit_changes_pad; req_lib_027_multi_row_edit_is_one_undo_step;
  req_lib_027_row_selection_selects_pad_on_canvas.
- Review focus: table rules UIG-100 to UIG-103 (sort, filter, copy rows as text); invalid values per
  UIG-098; "(mixed)" for multi-edit (UIG-097).

#### T3.144 Default pad properties and pad property copy [S]
- Requirements: REQ_LIB_028, REQ_LIB_029
- Architecture: ARCH_LIB_002
- Depends on: T3.093
- Files: crates/ticad-lib/src/fped/pad_defaults.rs (new); crates/ticad-lib/tests/req_pad_defaults.rs
  (new)
- Do: Default pad properties, kept in preferences with a per-footprint override: every pad the
  add-pad tool or a pad command creates starts from them; `pad.defaults.set` edits them and
  `pad.defaults.from_selected` takes them from a pad. `pad.copy_properties from=PAD
  to=similar|selection [scope=footprint|board]` copies shape, size, drill, layers and fabrication
  properties (not number, position or net) to every similar pad, where similar means the same type
  and shape.
- Tests: req_lib_028_new_pad_takes_default_properties; req_lib_028_defaults_from_selected_pad;
  req_lib_029_copy_to_similar_pads_in_footprint; req_lib_029_copy_to_similar_pads_on_board.
- Review focus: the list of copied properties is explicit and shown before applying on a board; one
  undo step.

#### T3.145 Courtyard generation and anchor relocation [S]
- Requirements: REQ_LIB_042, REQ_LIB_060
- Architecture: ARCH_LIB_002
- Depends on: T3.093
- Files: crates/ticad-lib/src/fped/courtyard_gen.rs (new), crates/ticad-lib/src/fped/anchor.rs
  (new); crates/ticad-lib/tests/req_fp_courtyard_anchor.rs (new)
- Do: `footprint.courtyard.generate [margin] [shape=rect|hull]` builds a courtyard for a footprint
  that has none from the extents of its pads and body graphics plus a margin, rounded outward to a
  grid, on the right side. `footprint.anchor.set to=pad:N|centroid|pnp|point` moves the anchor
  without moving the geometry: every item's local coordinates shift, and for a placed footprint the
  position changes by the opposite amount so nothing moves on the board.
- Tests: req_lib_042_courtyard_generated_around_pads_and_body;
  req_lib_042_existing_courtyard_not_replaced_without_flag;
  req_lib_060_anchor_to_pad_1_centroid_and_pnp_centre; req_lib_060_geometry_stays_in_place_on_board.
- Review focus: the generated courtyard passes the courtyard validity check; the centroid definition
  is the one the placement file uses.

#### T3.146 Footprint graphics cleanup [S]
- Requirements: REQ_LIB_058
- Architecture: ARCH_LIB_002
- Depends on: T3.093
- Files: crates/ticad-lib/src/fped/gfx_cleanup.rs (new);
  crates/ticad-lib/tests/req_fp_gfx_cleanup.rs (new)
- Do: `footprint.cleanup_graphics [merge] [dedupe] [chains]`: merge collinear touching lines of one
  layer and width, remove duplicate items, and convert closed chains of lines and arcs into
  polygons, within a tolerance. With `preview=true` it returns the operation list.
- Tests: req_lib_058_collinear_lines_merged; req_lib_058_duplicates_removed;
  req_lib_058_closed_chain_becomes_polygon; cleanup_graphics_is_idempotent.
- Review focus: nothing that changes the drawn shape beyond the tolerance; works on board graphics
  too.

#### T3.147 Editing a placed footprint and saving it to board or library [M]
- Requirements: REQ_LIB_079, REQ_LIB_080, REQ_BRD_184, REQ_LIB_081
- Architecture: ARCH_LIB_002
- Depends on: T3.087, T3.090, T3.093
- Files: crates/ticad-lib/src/fped/placed.rs (new);
  crates/ticad-ui/tests/req_placed_footprint_edit.rs (new)
- Do: `footprint.edit REF` opens a placed footprint as a footprint document (normalised, with a link
  to the board and component it came from). Saving offers three targets, each a command:
  `footprint.save_to_board` writes the edited footprint back into that component only (position,
  side, nets by pad number and reference kept; library and other instances untouched);
  `footprint.save_to_library` writes it to its library item; `footprint.save_as LIB:NAME` writes a
  new library item and optionally re-points the component's identity to it.
- Tests: req_lib_079_placed_footprint_opens_in_footprint_editor;
  req_lib_080_save_to_board_leaves_library_unchanged;
  req_brd_184_edit_in_place_changes_only_that_component;
  req_lib_081_save_to_library_item_and_to_new_item; nets_survive_save_to_board.
- Review focus: the board change is one commit on the board's own undo stack; a pad removed in the
  edit leaves its net's copper and is reported; the save choice names the action (UIG-092).

#### T3.148 Padstack update from library and report [S]
- Requirements: REQ_LIB_033, REQ_LIB_034
- Architecture: ARCH_LIB_003
- Depends on: T3.094, T3.095
- Files: crates/ticad-lib/src/padstack_update.rs (new);
  crates/ticad-lib/tests/req_padstack_update.rs (new)
- Do: `update_padstacks(board, scope, keep_overrides) -> (commit, report)`: for each pad and via
  that records a library padstack name, compare it with the library definition and replace it,
  either keeping properties that were overridden locally or replacing them, as the option says. The
  report lists each padstack changed, the items it was on and the properties that changed, and each
  name not found in any library. Command `padstack.update`, with `preview=true` giving the report
  alone.
- Tests: req_lib_033_pads_and_vias_follow_library_definition;
  req_lib_033_keep_or_replace_local_overrides;
  req_lib_034_report_lists_each_changed_padstack_and_items; req_lib_034_missing_padstack_reported.
- Review focus: preview and apply give the same report; one undo step; connectivity is re-derived by
  the pipeline, not here.

#### T3.149 Padstack editor [M]
- Requirements: REQ_LIB_031
- Architecture: ARCH_LIB_003, ARCH_UI_010
- Depends on: T3.094, T3.095
- Files: crates/ticad-ui/src/panels/padstack_editor.rs (new);
  crates/ticad-ui/tests/req_padstack_editor.rs (new)
- Do: A padstack editor panel for a named pad or via padstack: a per-layer table (shape, size,
  offset, anti-pad, thermal), drill (round or slot, plated, tolerance), start and end layers, mask
  and paste expansions, and post-machining (back-drill, counterbore, countersink); dependent fields
  accept expressions. A live preview shows a top view of a chosen layer and a cross-section through
  the stack. New, Save and Save As write to a padstack library through the `padstack.*` commands.
- Tests: req_lib_031_create_edit_and_save_named_padstack;
  req_lib_031_layer_drill_mask_paste_and_post_machining_fields;
  req_lib_031_preview_top_view_and_cross_section (screenshot); req_lib_031_via_padstack_with_span.
- Review focus: form rules UIG-095 to UIG-099; table rules UIG-100; a panel in the footprint and
  board workspaces, not a modal dialog (UIG-089); preview colours from layer tokens (UIG-027).

#### T3.150 Padstack search when adding pins [S]
- Requirements: REQ_LIB_036
- Architecture: ARCH_LIB_003, ARCH_LIB_002
- Depends on: T3.093, T3.094
- Files: crates/ticad-lib/src/padstack_search.rs (new);
  crates/ticad-ui/src/panels/padstack_picker.rs (new); crates/ticad-ui/tests/req_padstack_search.rs
  (new)
- Do: `padstack.search TEXT [kind] [drill] [size]` over the library padstacks and the padstacks in
  use in the open design, returning name, source and key dimensions. The add-pad tool's options bar
  opens a picker with the search field, the result list and a preview of the selected padstack;
  choosing one makes it the padstack of the pads the tool adds.
- Tests: req_lib_036_search_finds_library_and_in_design_padstacks; req_lib_036_picker_shows_preview;
  req_lib_036_chosen_padstack_used_by_add_pad_tool.
- Review focus: the picker is a transient pop-up of the options bar (UIG-012, UIG-013); list rules
  UIG-100, UIG-101; keyboard-only use works (UIG-079).

#### T3.151 Parametric generators for surface-mount families [M]
- Requirements: REQ_LIB_063
- Architecture: ARCH_LIB_004
- Depends on: T3.096, T3.097
- Files: crates/ticad-lib/src/gen/smd.rs (new); crates/ticad-lib/tests/req_gen_smd.rs (new)
- Do: `Generator`s for chip (R, C, L), SOT, SOIC, SSOP, TSSOP, QFP, and QFN and DFN with an optional
  exposed pad (with paste windowing and thermal via options): parameters are the package dimensions
  with tolerances and the density level; pads come from the IPC-7351 calculator; courtyard,
  silkscreen, assembly outline, pin 1 mark and name from the shared helpers.
- Tests: req_lib_063_chip_sot_soic_ssop_tssop_qfp_generated; req_lib_063_qfn_dfn_with_exposed_pad;
  req_lib_063_generated_footprints_pass_footprint_check;
  smd_generators_match_kicad_library_reference_within_tolerance.
- Review focus: every generated footprint passes the footprint checker; pad numbering follows the
  package convention (counter-clockwise from pin 1); names follow IPC-7351.

#### T3.152 Parametric generators for array, through-hole and connector families [M]
- Requirements: REQ_LIB_063
- Architecture: ARCH_LIB_004
- Depends on: T3.096, T3.097
- Files: crates/ticad-lib/src/gen/array.rs (new), crates/ticad-lib/src/gen/tht.rs (new);
  crates/ticad-lib/tests/req_gen_tht.rs (new)
- Do: `Generator`s for BGA (full, perimeter with a row count, and depopulated from a list or a mask
  of balls), PGA, DIP, SIP, pin headers (rows, pitch, straight or angled), generic two-row and
  single-row connectors, and FPC connectors (pitch, contact count, mounting pads). BGA and PGA use
  the row and column letter scheme with skipped letters; hole and pad sizes for through-hole parts
  come from lead diameter by the IPC-2222 allowances as parameters.
- Tests: req_lib_063_bga_full_perimeter_and_depopulated; req_lib_063_pga_dip_sip_generated;
  req_lib_063_pin_header_connector_and_fpc_generated;
  req_lib_063_array_generated_footprints_pass_footprint_check.
- Review focus: BGA lettering is implemented here in the same way as the pad array task (I, O, Q, S,
  X, Z skipped) and unified by whichever merges second; every output passes the footprint checker.

#### T3.153 Touch button, slider and wheel generators [S]
- Requirements: REQ_LIB_066
- Architecture: ARCH_LIB_004
- Depends on: T3.096
- Files: crates/ticad-lib/src/gen/touch.rs (new); crates/ticad-lib/tests/req_gen_touch.rs (new)
- Do: `Generator`s for capacitive touch buttons (round or rectangular, with an optional hatched
  ground ring), linear sliders (n interdigitated chevron segments) and wheels (n segments round a
  ring), built as custom-shape pads with a clearance between segments and one pad number per
  segment.
- Tests: req_lib_066_button_slider_and_wheel_generated;
  req_lib_066_segments_keep_clearance_and_have_own_pad_numbers;
  req_lib_066_generated_touch_footprints_pass_footprint_check.
- Review focus: segment shapes are valid custom pads (anchor inside); no self-intersections.

#### T3.154 Footprint generator plug-in interface [M]
- Requirements: REQ_LIB_065
- Architecture: ARCH_LIB_004, ARCH_API_005
- Depends on: T3.096
- Files: crates/ticad-script/src/generators.rs (new); crates/ticad-ui/src/panels/generator.rs (new);
  docs/api/footprint_generators.md (new); crates/ticad-script/tests/req_gen_plugin.rs (new)
- Do: Expose the generator interface to Python plug-ins: `@ticad.footprint_generator(id, name,
  params=[...])` registers a function that takes the parameter values and builds a footprint with a
  small drawing interface (pads, lines, arcs, polygons, text, and the shared helpers). A registered
  generator, built-in or plug-in, gets a Generator panel: the parameter form from the schema and a
  live preview regenerated in a job as values change, with Save to Library. The interface is
  documented with one complete example, which the test runs.
- Tests: req_lib_065_python_generator_registers_and_generates;
  req_lib_065_parameters_shown_as_form_with_live_preview; req_lib_065_documented_example_runs;
  plugin_error_reported_with_file_and_line.
- Review focus: the documentation file is required by the requirement ("documented"); the plug-in
  runs off the UI thread and an exception in it never takes the application down (UIG-114 for the
  message); form rules UIG-095 to UIG-099.

#### T3.155 Update footprints from the library [M]
- Requirements: REQ_BRD_178, REQ_BRD_179, REQ_BRD_180, REQ_LIB_107
- Architecture: ARCH_LIB_005
- Depends on: T3.086, T3.087, T3.098
- Files: crates/ticad-lib/src/update.rs (new); crates/ticad-ui/src/dialogs/update_footprints.rs
  (new); crates/ticad-lib/tests/req_fp_update.rs (new)
- Do: `update(scope, &Keep) -> commit`: replace placed footprints with their current library
  versions, keeping position, rotation, side, reference and nets (pads matched by number). Scope:
  all, selection, by reference pattern, by value or by library identifier. `Keep` options, each keep
  or reset: text positions, text content, text effects and layers, fabrication attributes, clearance
  and other local overrides, 3D models; and whether to remove items absent from the library
  footprint. `preview=true` returns the differences per footprint from `compare`. The dialog
  presents scope, options and the preview list.
- Tests: req_brd_178_update_keeps_position_side_and_nets;
  req_brd_179_scope_all_selection_reference_value_library_id;
  req_brd_180_keep_or_replace_local_overrides_per_option; req_lib_107_each_keep_or_reset_option;
  req_lib_107_remove_items_absent_from_library_option; update_preview_equals_applied_changes.
- Review focus: a pad number that disappears leaves its copper and is reported; one undo step;
  dialog rules UIG-090, UIG-092, UIG-095; command, tl and MCP take the same options.

#### T3.156 Change footprint [S]
- Requirements: REQ_BRD_181, REQ_LIB_110
- Architecture: ARCH_LIB_005
- Depends on: T3.086, T3.087, T3.098
- Files: crates/ticad-lib/src/swap.rs (new); crates/ticad-lib/tests/req_fp_swap.rs (new)
- Do: `swap(scope, new_id, &Keep) -> commit`: replace the footprint of one component, of all
  components with the same value, or of all components with the same current footprint, by a
  different library footprint, keeping position, orientation, side, reference, nets (by pad number)
  and the field data the options select. The change is recorded for back-annotation (stage 2).
  Command `footprint.change`.
- Tests: req_brd_181_change_keeps_reference_nets_and_placement;
  req_lib_110_scope_one_same_value_same_footprint; req_lib_110_selected_fields_preserved;
  req_lib_110_unmatched_pads_reported.
- Review focus: pads with no counterpart lose their net and are listed; attached tracks are left in
  place and DRC shows what no longer connects; one undo step.

#### T3.157 Footprint association report [S]
- Requirements: REQ_LIB_111, REQ_RUL_187
- Architecture: ARCH_LIB_005
- Depends on: T3.086, T3.098
- Files: crates/ticad-lib/src/assoc.rs (new); crates/ticad-lib/tests/req_fp_association.rs (new)
- Do: `inspect.footprint_associations` returns a table with one row per placed footprint: its
  reference, its source library identifier and whether that resolves, its schematic symbol link
  (symbol path and the footprint the netlist asks for) and whether that agrees, and whether it
  matches the library by `compare`. Exportable as CSV through the generic table export.
- Tests: req_lib_111_row_per_footprint_with_library_id_symbol_link_and_match;
  req_rul_187_association_states_reported; req_rul_187_netlist_footprint_mismatch_marked;
  association_report_order_is_stable.
- Review focus: runs as a job (it compares every footprint); table rules apply through the generic
  panel.

#### T3.158 Library import from other tools with a loss log [M]
- Requirements: REQ_LIB_084, REQ_LIB_085
- Architecture: ARCH_LIB_007
- Depends on: T3.086, T3.101, T3.102, T3.103
- Files: crates/ticad-interop/src/lib_migrate.rs (new);
  crates/ticad-interop/tests/req_lib_migrate.rs (new)
- Do: `migrate(source, target) -> LossLog`: read every footprint of a foreign library (Altium PcbLib
  and IntLib, Eagle lbr, PADS library, Allegro symbol files in ASCII form) through its read-only
  `Library` and write it into a native library, one task per footprint on the worker pool. The loss
  log, written beside the target as text and returned by the command, lists per footprint each item
  or property that could not be carried over and why. Command `lib.import SOURCE to=LIB
  [format=...]`.
- Tests: req_lib_084_eagle_altium_pads_allegro_libraries_imported_to_native;
  req_lib_084_imported_footprints_reload_equal;
  req_lib_085_loss_log_lists_each_dropped_item_with_reason; req_lib_085_clean_import_has_empty_log;
  migrate_identical_at_1_and_8_threads.
- Review focus: the three readers' local loss lists are unified on `LossLog` here; the log is
  deterministic (sorted by footprint, then item); nothing is fetched from anywhere.

#### T3.159 Batch library format upgrade [S]
- Requirements: REQ_LIB_083
- Architecture: ARCH_LIB_007
- Depends on: T3.086
- Files: crates/ticad-lib/src/upgrade.rs (new); crates/ticad-lib/tests/req_lib_upgrade.rs (new)
- Do: `lib.upgrade [LIB...|all]`: for each native library, find footprints written in an older
  file-format version (including the legacy `.mod` form where a reader exists) and rewrite them in
  the current version in one batch job, with a report of files upgraded, unchanged and failed.
  `dry_run=true` only reports.
- Tests: req_lib_083_old_version_footprints_rewritten_in_current_format;
  req_lib_083_batch_report_counts; req_lib_083_dry_run_changes_nothing;
  upgraded_footprint_geometry_unchanged.
- Review focus: originals are replaced atomically and only after the new file re-reads equal;
  read-only libraries are skipped with a reason.

#### T3.160 Vendor library package import [S]
- Requirements: REQ_LIB_106
- Architecture: ARCH_LIB_007
- Depends on: T3.086, T3.089
- Files: crates/ticad-lib/src/package.rs (new); crates/ticad-lib/tests/req_lib_package.rs (new)
- Do: `lib.import_package FILE to=LIB`: unpack a local archive the user has already downloaded
  (zip), find the footprint (native or a readable foreign format), the 3D model file and the
  metadata (description, keywords, part number, datasheet reference) by a layout table that is data,
  copy the footprint into the chosen library, the model beside it with the footprint's model
  reference set, and the metadata into the footprint's fields, in one action with a summary.
- Tests: req_lib_106_package_footprint_model_and_metadata_imported_in_one_action;
  req_lib_106_model_reference_points_to_copied_file;
  req_lib_106_unrecognised_archive_reports_contents; archive_paths_cannot_escape_target_directory.
- Review focus: no network access and no vendor-specific code: archive layouts are a data table the
  user can extend; archive entries are validated (no path traversal, size limit). The model is
  stored and referenced here; viewing it is stage 4.

#### T3.161 Library-wide quality checks and library report [M]
- Requirements: REQ_LIB_057, REQ_LIB_087
- Architecture: ARCH_LIB_008
- Depends on: T3.086, T3.099
- Files: crates/ticad-lib/src/lib_check.rs (new), crates/ticad-lib/src/report.rs (new);
  crates/ticad-lib/tests/req_lib_checks.rs (new)
- Do: `check_library(library, &LibRules) -> Report`: run the footprint checker on every footprint of
  a library, one task per footprint, with user-defined library rules from a rule file
  (silkscreen-to-pad clearance, courtyard margin, line widths, text sizes, required fields, a naming
  pattern), and write a report (text, CSV or JSON) of violations per footprint. Command `lib.check
  LIB [rules=FILE] [out=FILE]`. `lib.report LIB [out=FILE]` exports a documentation report: per
  footprint its name, description, keywords, pad count, dimensions, attributes and check status.
- Tests: req_lib_057_library_checked_against_user_rules;
  req_lib_057_naming_and_courtyard_margin_rules; req_lib_057_report_written_per_footprint;
  req_lib_087_library_report_exported_with_metadata; lib_check_identical_at_1_and_8_threads.
- Review focus: library rules are an ordinary rule file validated by the rule validator; report
  order is stable; a large library does not load every footprint into memory at once.

#### T3.162 Place a design block [M]
- Requirements: REQ_LIB_185, REQ_BRD_172
- Architecture: ARCH_PLACE_003
- Depends on: T3.028, T3.085, T3.100
- Files: crates/ticad-engine/src/reuse/block_place.rs (new);
  crates/ticad-engine/tests/req_block_place.rs (new)
- Do: `block.place LIB:NAME [at] [map=...]`: paste a design block onto the board as a group that
  records its source block and revision. A block with connectivity is mapped to the existing netlist
  components by `match_circuits` between the block's internal netlist and the board (those
  components move into the block's layout and its nets are remapped to theirs; unmatched parts go to
  the manual mapping); a block without connectivity (graphics, cut-outs, mechanical patterns,
  net-less copper) is pasted as it is. The canvas tool is the paste preview of stage 2.
- Tests: req_brd_172_block_mapped_to_existing_netlist_components;
  req_lib_185_block_pasted_from_library_onto_board;
  req_lib_185_unconnected_block_of_graphics_and_netless_copper;
  block_instance_records_source_and_revision; req_brd_172_same_board_by_registry_tl_mcp.
- Review focus: no new components are invented for a connected block unless `add_missing=true`; one
  undo step; uses `remap_nets`, not a copy of it.

#### T3.163 Apply a design block's layout to matching footprints [S]
- Requirements: REQ_LIB_186
- Architecture: ARCH_PLACE_003
- Depends on: T3.081, T3.082, T3.100
- Files: crates/ticad-engine/src/reuse/block_apply.rs (new);
  crates/ticad-engine/tests/req_block_apply.rs (new)
- Do: `block.apply LIB:NAME [to=SHEET|selection|all-matches]`: find the circuits in the netlist that
  match the block (by the block's source hierarchy path or identifier first, then by footprint and
  connectivity) and apply its stored placement and routing to each, in place about an anchor
  component, with nets remapped, through the replication functions.
- Tests: req_lib_186_layout_applied_to_footprints_matching_by_hierarchy_path;
  req_lib_186_matching_by_identifier; req_lib_186_nets_remapped_per_instance;
  req_lib_186_no_match_reports_why.
- Review focus: no layout code of its own: matching and replication are reused; each instance is a
  group with the block link.

#### T3.164 Graphics import command [M]
- Requirements: REQ_BRD_012, REQ_LIB_179, REQ_BRD_233
- Architecture: ARCH_IO_004
- Depends on: T3.104, T3.105
- Files: crates/ticad-interop/src/graphics/import.rs (new);
  crates/ticad-ui/src/dialogs/import_graphics.rs (new);
  crates/ticad-interop/tests/req_graphics_import.rs (new)
- Do: `import_graphics(path, &GraphicsOptions)` and the command `import.graphics FILE [unit] [scale]
  [origin|interactive] [layer=..|map=SRC:DST,...] [line_width] [fill=true] [group=true]`: parse by
  file type, convert with the options, and either place the result at the origin offset or attach it
  to the cursor for interactive placement, as one group if asked. Works in board and footprint
  documents and on any graphic layer, including silkscreen and copper, so a vector logo is placed by
  the same command. The dialog shows the source layers with a target chooser each, the unit and
  scale, and the resulting size.
- Tests: req_brd_012_dxf_and_svg_imported_with_unit_scale_offset_and_layer_mapping;
  req_lib_179_import_onto_chosen_layer_with_line_width_and_grouping;
  req_lib_179_closed_shapes_to_filled_polygons_option;
  req_lib_179_interactive_placement_in_footprint_editor;
  req_brd_233_vector_logo_placed_on_silkscreen_and_copper.
- Review focus: import mapping is one of the cases where a dialog is right (UIG-090); the import
  parses in a job with progress (UIG-110); the result is one undo step; the mapping is remembered
  per source file name.

#### T3.166 Image to polygons and logo placement [S]
- Requirements: REQ_LIB_180, REQ_BRD_233
- Architecture: ARCH_IO_004
- Depends on: T3.106
- Files: crates/ticad-interop/src/graphics/image_import.rs (new);
  crates/ticad-interop/tests/req_image_import.rs (new)
- Do: `import.image FILE layer=.. [size|dpi] [threshold] [invert] [as=footprint|graphics]`: trace a
  PNG, JPEG or BMP with `trace_image` and deliver the polygons either placed directly on the chosen
  silkscreen, copper, mask or user layer as one group, or as a new footprint (board-only, or saved
  to a library) so a logo can be reused. On copper the polygons are net-less filled shapes.
- Tests: req_lib_180_image_to_polygons_on_silk_copper_mask_and_user_layers;
  req_lib_180_delivered_as_new_footprint_or_placed_directly;
  req_brd_233_raster_logo_placed_on_silkscreen_and_copper;
  req_lib_180_size_threshold_and_invert_options.
- Review focus: output is checked by the ordinary DRC (silkscreen over pads, copper clearance); one
  undo step; tracing runs in a job.

#### T3.191 Automatic return vias at layer transitions [S]
- Requirements: REQ_RTE_174
- Architecture: ARCH_ROUTE_007, ARCH_SIG_002
- Depends on: T3.046
- Files: crates/ticad-route/src/return_via.rs (new); crates/ticad-route/tests/req_return_via.rs
  (new)
- Do: When a layer change moves a route between layers whose reference planes (`reference_planes` of
  T3.046, the only source) carry different nets or different planes of one net, and the route
  setting `return_via` is on, add a return via of the reference net at the nearest legal position
  within a set distance of the signal via; where the two planes have different nets, mark the spot
  for a stitching capacitor and, if a capacitor footprint is nominated, place it. The addition is
  part of the route's commit and works through the stage 2 `route.via` step, so the route tool, tl
  and MCP need no change.
- Tests: req_rte_174_return_via_added_near_signal_via_when_reference_plane_changes;
  req_rte_174_stitching_capacitor_placed_or_proposed_when_plane_nets_differ;
  req_rte_174_nothing_added_when_reference_plane_is_unchanged;
  return_via_is_undone_with_its_route_step.
- Review focus: the added via passes the step check or the step reports why none fits; the setting
  is off for scripted routes unless asked; no reference-plane logic outside ticad-signal.

#### T3.192 Via structures with via pairs in pair routing [S]
- Requirements: REQ_RTE_115
- Architecture: ARCH_ROUTE_007, ARCH_ROUTE_004
- Depends on: T3.065
- Files: crates/ticad-route/src/via_structure.rs; crates/ticad-route/src/pair.rs;
  crates/ticad-route/tests/req_via_structure.rs (new)
- Do: Complete the stage 2 via structures (defined with `via.structure_define`, placed for single
  signal vias by `route.via structure=NAME`) for differential pairs: a structure holding a via pair
  with its return-path vias, short tracks and anti-pad voids is placed by `PairRoute` as one unit on
  a layer change, oriented to the pair's direction, checked as a whole and refused as a whole.
- Tests: req_rte_115_single_via_structure_with_return_vias_tracks_and_antipads_placed_as_one_unit;
  req_rte_115_via_pair_structure_placed_as_one_unit_on_pair_layer_change;
  req_rte_115_structure_refused_whole_when_one_part_violates;
  placed_structure_is_one_group_and_removed_together.
- Review focus: one definition serves single and pair routing; anti-pad voids reach the zone filler
  as rule areas of the group; DRC on the result is clean against the oracle.

### Wave 4

#### T3.167 Impedance-driven width and gap in the rules and the router [M]
- Requirements: REQ_RUL_134, REQ_RTE_170
- Architecture: ARCH_SIG_002, ARCH_ROUTE_001, ARCH_RULE_002
- Depends on: T3.065, T3.109
- Files: crates/ticad-rules/src/impedance.rs (new); crates/ticad-route/src/impedance_width.rs (new);
  crates/ticad-route/tests/req_impedance_routing.rs (new)
- Do: A net or net class may name an impedance profile (or a target single-ended or differential
  impedance, which selects or creates one). The resolver then derives the track width and the
  differential pair gap for each layer from `solve_profile` instead of a fixed value, through a
  provider trait the signal crate implements, so ticad-rules does not depend on ticad-signal. The
  route session and `PairRoute` already read widths and gaps from the resolver per layer, so routing
  an impedance-controlled net changes width at each via; the task proves that and fixes any place
  that cached a width at route start.
- Tests: req_rul_134_width_and_gap_per_layer_derived_from_target_impedance;
  req_rul_134_stack_change_updates_derived_width;
  req_rte_170_router_uses_impedance_width_on_each_layer;
  req_rte_170_pair_gap_from_profile_after_layer_change;
  explicit_width_rule_of_higher_priority_still_wins.
- Review focus: one source for widths (no copy in the router); the rule explanation in the selection
  panel names the profile; boards without profiles resolve exactly as before.

#### T3.168 Impedance deviation check [S]
- Requirements: REQ_RUL_135
- Architecture: ARCH_DRC_007, ARCH_SIG_002
- Depends on: T3.005, T3.109
- Files: crates/ticad-drc/src/checks/impedance.rs (new);
  crates/ticad-drc/tests/req_impedance_check.rs (new)
- Do: A `NetCheck` for nets with a target impedance: compute the impedance of each routed segment
  from its width, its layer, the profile's structure and reference planes (and, for coupled runs of
  a pair, the measured gap) and flag segments that deviate from the target by more than the
  tolerance, stating the computed value. Consecutive deviating segments give one violation with the
  total length.
- Tests: req_rul_135_wrong_width_segment_flagged_with_computed_impedance;
  req_rul_135_pair_gap_deviation_flagged; req_rul_135_neck_down_shorter_than_rule_length_ignored;
  req_rul_135_on_target_routing_passes.
- Review focus: the value comes from the same models as the profile solver, so a net routed at the
  solved width passes exactly; out-of-range geometry is reported as "not assessable", once per net.

#### T3.169 Impedance discontinuity screening [S]
- Requirements: REQ_RUL_189
- Architecture: ARCH_SIG_003
- Depends on: T3.048, T3.109, T3.111
- Files: crates/ticad-signal/src/analyses/discontinuity.rs (new);
  crates/ticad-signal/tests/req_an_discontinuity.rs (new)
- Do: An `Analysis` computing the impedance of every segment of the routed nets in scope (width,
  layer, structure, reference planes; coupled impedance for pair runs) and listing each change along
  a net: width changes, layer changes, vias, segments with no reference plane, and deviation from
  the net's target where it has one. Result: a table (net, location, from, to, step in ohms) and the
  per-segment impedance as overlay values, which the analysis panel shows as a colour overlay and a
  table.
- Tests: req_rul_189_width_change_listed_with_impedance_step;
  req_rul_189_segment_without_reference_listed; req_rul_189_per_segment_overlay_values_and_table
  (shown through the panel in a UI test); discontinuity_identical_at_1_and_8_threads.
- Review focus: parallel per net; via steps are labelled as estimates; no solver.

#### T3.170 Crosstalk estimate limit [S]
- Requirements: REQ_RUL_137
- Architecture: ARCH_SIG_003, ARCH_DRC_007
- Depends on: T3.005, T3.111
- Files: crates/ticad-drc/src/checks/crosstalk.rs (new); crates/ticad-drc/tests/req_crosstalk.rs
  (new)
- Do: A `NetCheck` for nets the crosstalk rule selects: sum the estimated coupling from
  `coupled_runs` for the victim (the worst aggressor and the total, as the rule says) and flag the
  net when the estimate exceeds the rule's limit, with a marker on the longest contributing run and
  the aggressors named.
- Tests: req_rul_137_victim_over_limit_flagged_with_aggressors; req_rul_137_under_limit_passes;
  req_rul_137_moving_aggressor_away_clears_violation;
  crosstalk_check_rechecks_neighbours_of_touched_nets.
- Review focus: incremental scope includes nets near a touched net, not only the touched net; the
  estimate is the analysis's, not a second formula.

#### T3.171 Return path quality analysis [S]
- Requirements: REQ_RUL_192
- Architecture: ARCH_SIG_003
- Depends on: T3.048, T3.116
- Files: crates/ticad-signal/src/analyses/return_quality.rs (new);
  crates/ticad-signal/tests/req_an_return.rs (new)
- Do: An `Analysis` giving each routed signal a return-path quality figure from `return_path`: the
  fraction of its length over a continuous reference, the number and total length of gap crossings,
  and the reference changes without nearby stitching, combined into a 0 to 100 score by documented
  weights. The table lists each net with its score and each discontinuity with its location; the
  overlay marks the discontinuities.
- Tests: req_rul_192_net_over_solid_plane_scores_100;
  req_rul_192_split_crossing_lowers_score_and_is_located;
  req_rul_192_reference_change_without_stitching_listed.
- Review focus: the weights are parameters with documented defaults; locations are the ones the
  return-path check reports.

#### T3.172 Meander pattern styles and geometry parameters [M]
- Requirements: REQ_RTE_059, REQ_RTE_060
- Architecture: ARCH_ROUTE_005
- Depends on: T3.132
- Files: crates/ticad-route/src/tune/styles.rs (new); crates/ticad-route/tests/req_tune_styles.rs
  (new)
- Do: `PatternStyle` implementations: accordion (serpentine), trombone (long folded runs for large
  additions) and sawtooth (small-amplitude zigzag). `PatternParams` gains minimum and maximum
  amplitude, spacing between meanders (at least the rule's self-spacing), corner style (chamfer, arc
  or 90 degree), corner radius or chamfer fraction, and placement single-sided (left or right) or
  centred on the track. Every parameter can be changed while a pattern is being placed:
  `route.tune.set key=value` refits the pending pattern.
- Tests: req_rte_059_accordion_trombone_and_sawtooth_reach_target;
  req_rte_060_amplitude_limits_and_spacing_respected;
  req_rte_060_corner_styles_chamfer_arc_and_right_angle; req_rte_060_single_sided_and_centred;
  req_rte_060_parameter_change_while_placing_refits.
- Review focus: spacing never below the clearance to the same net that the rules give; arcs are true
  arcs; each style passes DRC on its own output.

#### T3.173 Parametric tuning patterns and explosion [S]
- Requirements: REQ_RTE_061, REQ_RTE_063
- Architecture: ARCH_MODEL_007, ARCH_ROUTE_005
- Depends on: T3.132
- Files: crates/ticad-route/src/tune/object.rs (new); crates/ticad-route/tests/req_tune_object.rs
  (new)
- Do: The tuning pattern is a generated object that stores its parameters, target and the base
  stretch it replaced. Selecting any member selects the pattern; it can be moved along its track,
  resized by its end handles or the `start` and `end` properties, and re-parameterised through the
  properties panel or `object.set`, each of which refits it (`retune`). `route.tune.explode` drops
  the owner and keeps the members as plain tracks.
- Tests: req_rte_061_pattern_selected_as_one_object_with_parameters;
  req_rte_061_move_resize_and_reparameterise_refit; req_rte_061_pattern_round_trips_in_board_file;
  req_rte_063_explode_leaves_plain_tracks_same_geometry.
- Review focus: written in KiCad's tuning-pattern form where it maps, otherwise as a group KiCad
  keeps; properties appear in the generic properties panel with no panel code; one undo step per
  edit.

#### T3.174 Tuning pattern regeneration when the route changes [S]
- Requirements: REQ_RTE_062
- Architecture: ARCH_ROUTE_005, ARCH_CORE_003, ARCH_MODEL_007
- Depends on: T3.132
- Files: crates/ticad-route/src/tune/regen.rs (new); crates/ticad-engine/tests/req_tune_regen.rs
  (new)
- Do: Register tuning as a consumer in the generated-objects stage of the change pipeline: when a
  commit changes the net a pattern belongs to (a drag, a re-route, a moved component, a stack change
  that alters delay), the pattern is refitted to its stored target with its stored parameters; if it
  can no longer reach the target it is kept at its best fit and a warning marker is raised. A board
  setting turns automatic regeneration off.
- Tests: req_rte_062_pattern_refits_after_track_elsewhere_on_net_is_lengthened;
  req_rte_062_pattern_follows_dragged_base_track;
  req_rte_062_unreachable_target_keeps_best_fit_and_warns;
  req_rte_062_regeneration_joins_the_users_undo_step.
- Review focus: no regeneration loop; only patterns on touched nets are refitted; deterministic so
  co-editing peers agree.

#### T3.175 Tuning targets from rules and delay-based tuning [S]
- Requirements: REQ_RTE_064, REQ_RTE_070
- Architecture: ARCH_ROUTE_005, ARCH_SIG_001
- Depends on: T3.117, T3.118, T3.132
- Files: crates/ticad-route/src/tune/target.rs (new); crates/ticad-route/tests/req_tune_targets.rs
  (new)
- Do: When `route.tune` is given no target it takes the target and tolerance from `targets()` for
  the net, pin pair or group (the applicable length, delay or matched-group rule; for a matched
  group the target is the longest member or the named one), and records on the pattern that its
  target follows the rule, so a rule change retunes it; an explicit target is a user override,
  stored as such. When the target is a delay, the fit loop measures delay (per-layer velocity from
  the stack, via and package terms) instead of length.
- Tests: req_rte_064_target_and_tolerance_taken_from_length_rule;
  req_rte_064_matched_group_target_is_longest_member; req_rte_064_user_override_wins_and_is_stored;
  req_rte_070_tune_to_delay_target_in_picoseconds;
  req_rte_070_same_delay_needs_different_length_on_inner_layer.
- Review focus: `targets()` is the one the checks use, so a tuned net passes its check; a net with
  no applicable rule and no override is refused with that reason.

#### T3.176 Differential pair length and skew tuning [M]
- Requirements: REQ_RTE_057, REQ_RTE_058
- Architecture: ARCH_ROUTE_005, ARCH_ROUTE_004
- Depends on: T3.065, T3.120, T3.132
- Files: crates/ticad-route/src/tune/pair.rs (new); crates/ticad-route/tests/req_tune_pair.rs (new)
- Do: Pair length tuning: fit coupled meanders on both legs of a coupled run (the pattern is built
  on the pair centre line and offset to each leg, keeping the gap) until the pair's length reaches
  the target. Skew tuning: add compensation to the shorter leg only, as small bumps; static mode
  places it once to bring the end-to-end difference within tolerance; dynamic mode places a bump
  near each point where the running difference from the pair profile exceeds the tolerance, so phase
  is matched along the route. Commands `route.tune.pair`, `route.tune.skew mode=static|dynamic`.
- Tests: req_rte_057_coupled_meanders_on_both_legs_reach_target;
  req_rte_057_gap_kept_through_meanders; req_rte_058_static_skew_compensated_on_shorter_leg;
  req_rte_058_dynamic_compensation_near_each_mismatch; tuned_pair_passes_gap_and_skew_checks.
- Review focus: bumps keep the uncoupled length within the rule or report that they cannot; the skew
  measure is the one the skew checks use.

#### T3.177 Pin-pair length tuning [S]
- Requirements: REQ_RTE_076
- Architecture: ARCH_ROUTE_005
- Depends on: T3.044, T3.117, T3.132
- Files: crates/ticad-route/src/tune/pin_pair.rs (new);
  crates/ticad-route/tests/req_tune_pin_pair.rs (new)
- Do: `route.tune from=PIN to=PIN ...` tunes the length or delay of the path between a chosen pin
  pair of a multi-pin net (or extended net): the fit loop measures `path(pin_a, pin_b)` and the
  pattern may only be placed on a stretch that lies on that path; a stretch off the path is refused
  with the reason. Branches to other pins are not changed.
- Tests: req_rte_076_path_between_pin_pair_reaches_target; req_rte_076_other_branches_unchanged;
  req_rte_076_stretch_off_the_path_refused; req_rte_076_pin_pair_through_series_resistor.
- Review focus: the pin-pair rule's target is used when none is given; one undo step.

#### T3.178 Tuning canvas tool with live length and delay gauge [M]
- Requirements: REQ_RTE_067, REQ_RTE_056, REQ_RTE_060
- Architecture: ARCH_ROUTE_005, ARCH_SIG_001, ARCH_UI_006
- Depends on: T3.117, T3.118, T3.132
- Files: crates/ticad-edit/src/tools/tune.rs (new); crates/ticad-edit/src/gauge.rs (new);
  crates/ticad-ui/src/overlays/gauge.rs (new); crates/ticad-ui/tests/req_tune_gauge.rs (new)
- Do: `Gauge`: for a net, pin pair or pair being routed or tuned, the current length or delay with
  the minimum, maximum, target and tolerance from `targets()`, recomputed for the preview as an
  interactive-class job. The overlay draws it next to the cursor as a bar with the marks and the
  number, in the too-short, in-range and too-long states told apart by colour token and by a glyph.
  It shows in the route tool (stage 2), the pair tool and the new Tune tool, which picks a track,
  previews the pattern following the cursor (amplitude and side from pointer distance) and commits
  on click; its options bar holds the pattern parameters as far as the engine supports them.
- Tests: req_rte_067_gauge_shows_length_against_min_max_target_while_routing;
  req_rte_067_gauge_states_too_short_in_range_too_long (screenshots);
  req_rte_067_gauge_in_delay_units_for_delay_rule;
  req_rte_056_tune_tool_adds_meanders_interactively_to_target;
  req_rte_060_options_bar_parameters_apply_while_placing; tune_preview_latency_within_5_ms.
- Review focus: UIG-045 (state not by colour alone), UIG-034 (tabular digits), UIG-012 (options
  bar), UIG-058 (hint line), UIG-107 (fit runs off the UI thread; stale previews dropped); the gauge
  value equals what the check will report after commit.

#### T3.179 Timing slack colouring on the canvas [S]
- Requirements: REQ_RTE_068
- Architecture: ARCH_REND_004, ARCH_SIG_001
- Depends on: T3.117, T3.118, T3.120
- Files: crates/ticad-ui/src/overlays/slack.rs (new); crates/ticad-edit/src/slack.rs (new);
  crates/ticad-ui/tests/req_slack_colouring.rs (new)
- Do: `view.slack_colouring on|off`: colour each routed net that has a length, delay, matching or
  skew rule by its status against `targets()`: within tolerance, too short, too long, and for pairs
  skew out of tolerance, with a stroke pattern per state and a legend; nets without such rules are
  dimmed. The status table is computed per commit for touched nets in the pipeline and read by the
  overlay. `net.slack` returns the table as text for agents.
- Tests: req_rte_068_nets_coloured_by_slack_status (screenshot with legend);
  req_rte_068_skew_status_for_pairs; req_rte_068_colour_updates_after_tuning;
  req_rte_068_net_slack_command_table.
- Review focus: colours from tokens (UIG-027); a pattern as well as a colour per state (UIG-045);
  dimming per UIG-047; no per-frame computation.

#### T3.180 Actual against required values in the constraint editor [S]
- Requirements: REQ_RUL_175
- Architecture: ARCH_UI_016
- Depends on: T3.038, T3.117, T3.118, T3.119, T3.121
- Files: crates/ticad-ui/src/panels/constraints_actuals.rs (new);
  crates/ticad-ui/tests/req_constraint_actuals.rs (new)
- Do: Fill the constraint editor's measured columns: beside each required value (length, delay,
  skew, via count, pair gap, uncoupled length) the measured value and the margin for that net, pair
  or group, from the same functions the checks use, with a pass or fail mark by colour token and a
  glyph. Values update per commit for touched nets; a failed cell's context menu jumps to the
  violation.
- Tests: req_rul_175_measured_value_and_margin_beside_each_rule_value;
  req_rul_175_pass_fail_marked_by_colour_and_glyph; req_rul_175_values_update_after_route_change;
  req_rul_175_cell_agrees_with_drc_violation.
- Review focus: UIG-045 (glyph as well as colour), UIG-034, UIG-101 (numbers right-aligned, unit in
  the header); values computed off the UI thread; no second measurement code.

#### T3.181 High-speed-aware autorouting [M]
- Requirements: REQ_RTE_155
- Architecture: ARCH_ROUTE_003, ARCH_ROUTE_004, ARCH_ROUTE_005
- Depends on: T3.065, T3.118, T3.132, T3.133
- Files: crates/ticad-route/src/auto_hs.rs (new); crates/ticad-route/tests/req_auto_hs.rs (new)
- Do: Make the autorouter honour high-speed constraints: connections of a differential pair are
  routed together through `PairRoute` driven by the path search on the pair centre line (falling
  back to reporting the pair unrouted, never to two uncoupled tracks); nets with a layer-set rule
  are searched only on their allowed layers; and a final pass tunes each matched-length group to its
  target with the tuning engine, where space allows, and reports the groups left out of tolerance.
- Tests: req_rte_155_pairs_autorouted_coupled_at_rule_gap;
  req_rte_155_layer_restricted_nets_stay_on_allowed_layers;
  req_rte_155_matched_group_tuned_within_tolerance_after_autoroute;
  req_rte_155_unachievable_constraints_reported_not_violated.
- Review focus: the result passes the pair, length and matching checks or the reply says exactly
  which constraints are not met; deterministic; still one undoable run.

#### T3.182 Command-line and programming interface for library operations [S]
- Requirements: REQ_LIB_088, REQ_LIB_089
- Architecture: ARCH_API_007, ARCH_LIB_001
- Depends on: T3.090, T3.158, T3.159, T3.161
- Files: apps/ticad/src/lib_cmd.rs (new); crates/ticad-script/src/lib_api.rs (new);
  apps/ticad/tests/req_lib_cli.rs (new)
- Do: `ticad lib upgrade|export|check|report|import ...` subcommands that open no window and need no
  GPU: upgrade libraries, export a board's footprints to a library, check a library against rules
  with a report and a non-zero exit status when violations at or above a severity remain, and import
  a foreign library. The same operations are reachable from the Python module
  (`ticad.lib.upgrade(...)`, `.export(...)`, `.check(...)`) and, being registry commands, from the
  inter-process API, without the GUI.
- Tests: req_lib_088_cli_upgrade_export_and_check_run_headless;
  req_lib_088_check_exit_status_reflects_violations; req_lib_089_python_api_upgrade_export_check;
  req_lib_089_operations_available_over_the_inter_process_api.
- Review focus: the subcommands only parse arguments and invoke registry commands; exit codes
  documented in the usage text; no display or GPU initialised (tested with both unavailable).

#### T3.183 Global footprint update by filter [S]
- Requirements: REQ_UI_161
- Architecture: ARCH_LIB_005
- Depends on: T3.155, T3.156
- Files: crates/ticad-lib/src/global_update.rs (new);
  crates/ticad-ui/src/dialogs/global_footprints.rs (new);
  crates/ticad-lib/tests/req_global_fp_update.rs (new)
- Do: `footprint.update_matching filter=... [change_to=LIB:NAME] [keep options]`: select the
  components that match a footprint filter (a query over reference, value, library identifier,
  footprint name pattern, side and selection) and update them from the library or change them to
  another footprint, in one commit. The dialog adds the filter fields above the options of the
  update dialog, with a live count and list of the matching components.
- Tests: req_ui_161_update_all_components_matching_filter;
  req_ui_161_change_all_matching_to_other_footprint; req_ui_161_match_count_shown_before_applying;
  req_ui_161_same_board_by_registry_tl_mcp.
- Review focus: the filter is the stage 2 query language, not a new one; dialog rules UIG-090,
  UIG-092; no update or swap logic of its own.

#### T3.184 Batch footprint generation from tables [S]
- Requirements: REQ_LIB_064
- Architecture: ARCH_LIB_004
- Depends on: T3.151, T3.152
- Files: crates/ticad-lib/src/gen/batch.rs (new); crates/ticad-lib/tests/req_gen_batch.rs (new)
- Do: `lib.generate_batch TABLE to=LIB [generator=..]`: read a CSV or spreadsheet (xlsx or ods)
  table with one package per row (a generator column, or one generator for all, and a column per
  parameter with units in the header or the cell), generate each footprint, write them to the chosen
  library and produce a report (row, footprint name, written, skipped as existing, or failed with
  the reason).
- Tests: req_lib_064_csv_table_generates_multiple_footprints_into_library;
  req_lib_064_spreadsheet_table_read; req_lib_064_report_lists_each_row_result;
  req_lib_064_bad_row_does_not_stop_the_run.
- Review focus: generator tables are data files, as the architecture says; one task per row on the
  pool with output in row order; an existing footprint is not overwritten without the option.

#### T3.185 Design block library browsing [S]
- Requirements: REQ_LIB_184
- Architecture: ARCH_PLACE_003, ARCH_LIB_001
- Depends on: T3.100, T3.139, T3.162
- Files: crates/ticad-ui/src/panels/library_blocks.rs (new);
  crates/ticad-ui/tests/req_block_browser.rs (new)
- Do: Show design block libraries in the Libraries panel as their own tree section: each block with
  its description and keywords, searchable by the same field, and a preview of the block's board
  file drawn by the offscreen renderer. Double click or drag starts `block.place`.
- Tests: req_lib_184_blocks_listed_with_preview_description_and_keywords;
  req_lib_184_block_search_by_keyword; req_lib_184_double_click_starts_block_placement.
- Review focus: a tree section is right for design blocks (UIG-100); the preview renders off the UI
  thread; empty state names the command that saves a block (UIG-103).

#### T3.186 Design block links: update from source and push edits back [M]
- Requirements: REQ_BRD_173, REQ_BRD_174, REQ_LIB_188
- Architecture: ARCH_PLACE_003
- Depends on: T3.162
- Files: crates/ticad-engine/src/reuse/block_link.rs (new);
  crates/ticad-engine/tests/req_block_link.rs (new)
- Do: Each placed instance keeps its link (library, block name, revision, mapping). `block.status`
  lists instances whose block has a newer revision or whose source is missing; `block.update
  [instance|all]` re-applies the block's current layout to the instance through its mapping, keeping
  the instance's nets and position, when the user asks; `block.push instance` writes the instance's
  current layout back to the library block (normalised, nets back to block-local names) and raises
  the revision, after which the other instances show as out of date and follow on update.
  `block.unlink` makes an instance a plain group.
- Tests: req_brd_173_instance_updated_from_library_source_on_request;
  req_brd_174_instance_edits_written_back_to_source;
  req_lib_188_link_kept_and_later_block_change_propagates_to_instances;
  req_lib_188_link_round_trips_in_board_file; block_update_lists_local_edits_before_replacing.
- Review focus: nothing updates without a request; push to a read-only library is refused with a
  reason; one undo step per command on the board (the library write is not undone and the command
  says so, UIG-004).

#### T3.187 Design block placement across layer stacks [S]
- Requirements: REQ_LIB_189
- Architecture: ARCH_PLACE_003
- Depends on: T3.162
- Files: crates/ticad-engine/src/reuse/layer_map.rs (new);
  crates/ticad-engine/tests/req_block_layer_map.rs (new)
- Do: `map_layers(block_stack, board_stack) -> LayerMap`: map the block's layers to the board's by
  name, then by function (outer signal, inner signal in order, plane, and the technical layers by
  kind and side), with a user-given override (`layers=In1.Cu:In2.Cu,...`). `block.place` and
  `block.update` use it when the layer counts differ; content on a layer with no counterpart
  (tracks, zones, and vias whose span cannot be mapped) is left out and listed in the reply.
- Tests: req_lib_189_four_layer_block_placed_on_six_layer_board;
  req_lib_189_block_with_more_layers_than_board_reports_unmapped_content;
  req_lib_189_mapping_by_name_then_function; req_lib_189_user_layer_override.
- Review focus: via spans are remapped to legal spans of the target stack or reported;
  `reuse.append` is switched to this function so there is one layer mapper.

### Wave 5

#### T3.188 Automatic group tuning [M]
- Requirements: REQ_RTE_066
- Architecture: ARCH_ROUTE_005, ARCH_ROUTE_002
- Depends on: T3.172, T3.175, T3.176
- Files: crates/ticad-route/src/tune/group.rs (new); crates/ticad-route/tests/req_tune_group.rs
  (new)
- Do: `route.tune.group [nets|group]` as a foreground job on a branch: for the selected routed nets
  of a matched group, take the group target from `targets()`, order the members from the most to the
  least constrained, and for each choose the stretch with the most free space and tune it (pairs
  with pair tuning); where free space is short, shove neighbouring tracks aside with the shove
  kernel to make room, within the rules. Members already in tolerance are left; members that cannot
  be brought into tolerance are reported with their best length.
- Tests: req_rte_066_group_members_tuned_to_matched_target;
  req_rte_066_neighbours_shoved_to_make_room; req_rte_066_members_in_tolerance_untouched;
  req_rte_066_unreachable_member_reported; req_rte_066_group_passes_matching_check_and_single_undo.
- Review focus: shoved neighbours pass DRC and locked items are never moved; progress and cancel per
  UIG-110; deterministic.

#### T3.189 Stage 3 end-to-end scenario [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_002, ARCH_API_003, ARCH_UI_003
- Depends on: T3.167, T3.168, T3.169, T3.170, T3.171, T3.175, T3.176, T3.179, T3.180, T3.181,
  T3.182, T3.183, T3.184, T3.186, T3.187
- Files: tests/stage3/scenario.tl (new), tests/stage3/scenario_mcp.json (new),
  tests/stage3/fixtures/ (new: netlist, stack, rules, package table);
  apps/ticad/tests/stage3_scenario.rs (new); crates/ticad-ui/tests/stage3_scenario_gui.rs (new)
- Do: Script the scenario of the Gate section once as tl, once as the same commands over MCP, and
  once through the GUI test harness (commands invoked from the palette, tools driven by synthetic
  input), each from the same fixtures: a six-layer board with a BGA, a DDR-style matched group, two
  differential pairs, a replicated four-channel block and a generated footprint library. The test
  asserts the three resulting boards are identical, that DRC with the full rule set and the
  manufacturability suite report 0 errors, and that the scenario's intermediate replies (lengths,
  coverage, reports) match golden files.
- Tests: stage3_scenario_tl_passes_with_zero_drc_errors; stage3_scenario_mcp_board_identical_to_tl;
  stage3_scenario_gui_board_identical_to_tl; stage3_scenario_identical_with_gpu_on_and_off.
- Review focus: the scenario uses only registry commands (no test-only back door); golden files are
  small and reviewed; the run is deterministic at any thread count and stays under ten minutes on CI
  with lavapipe.

#### T3.190 Command parity, registry and UI review sweep for stage 3 [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_UI_011
- Depends on: T3.178, T3.179, T3.180, T3.181, T3.182, T3.183, T3.184, T3.185, T3.186, T3.187
- Files: crates/ticad-edit/tests/stage3_registry.rs (new); docs/plan/review/stage3_ui_checklist.md
  (new)
- Do: Extend the generated command parity test to every command registered in stage 3 and add a
  registry audit: each has a name, description, keywords, exactly one menu location, typed
  parameters, a tl long name and an MCP tool (UIG-063, UIG-008). Write the review checklist for the
  stage 3 panels, dialogs, overlays and tools (rule editors, constraints, calculators, analysis,
  libraries, footprint and padstack editors, gauge, slack colouring, import and update dialogs)
  against the UI guide, with a screenshot of each in the light and dark themes produced by the UI
  tests, for the Fable review check.
- Tests: stage3_every_command_passes_parity; stage3_registry_entries_complete;
  stage3_no_command_missing_from_menus; stage3_ui_screenshots_generated_for_review.
- Review focus: the checklist cites the UIG rule for each item (UIG-027 to UIG-045 for colour and
  emphasis, UIG-089 to UIG-104 for panels, dialogs, forms and tables, UIG-118 to UIG-127 for wording
  and numbers, UIG-128 to UIG-132 for accessibility); findings are fixed by the owning task's
  implementer before the gate.

### Gate

Stage 3 ends when every item below holds on `main`.

1. **Requirement tests.** `python3 scripts/stage_gate.py 3` reports every requirement of stages
   1, 2 and 3 as pass (no fail, no missing): the 247 requirements of this stage and the 705 of
   the earlier stages. REQ_UI_281 (input latency within 5 ms), which failed at the stage 2 gate and
   was carried over by the maintainer's decision of 2026-12-20, passes on both RTX cards of the GPU
   machine through `scripts/gpu_bench.sh` (T3.195, with the follow-ups T3.200 and T3.201).
2. **Plan check.** `python3 scripts/plan_check.py --reqs docs/plan/parts/stage3.txt
   docs/plan/stages/stage3.md` reports 0 problems.
3. **Workspace tests.** `cargo test --workspace` passes, including the kicad-cli parity tests
   for the new checks that KiCad also has (courtyards, holes in courtyards, differential pair
   gap and uncoupled length, library mismatch, teardrops).
4. **End-to-end scenario** (T3.189), identical by tl, MCP and the GUI harness, with 0 DRC errors:
   1. Create a six-layer board; define the stack and a 50 Ω single-ended and a 100 Ω
      differential impedance profile; read the solved widths and gaps.
   2. Generate a footprint library from a package table (batch generation), check it with the
      library checker, and add it to the project library table.
   3. Import the netlist: new components are spread outside the outline by sheet; generate
      rooms; place the BGA and connectors from a placement file; run automatic placement for
      the rest; place mounting holes, fiducials and tooling holes.
   4. Replicate the placement and routing of one channel onto the three others; save the
      channel as a design block, place it on a four-layer copy of the board and update it from
      its source after an edit.
   5. Fan out and escape the BGA; route the two differential pairs coupled, with a via pair,
      one of them by sketch; route an eight-bit bus; autoroute the remaining nets with pass
      configuration, progress and a single undo, then redo.
   6. Tune the matched group automatically and one pair's skew; the constraint editor shows
      every measured value in range and slack colouring shows no out-of-range net.
   7. Add teardrops, run cleanup with its preview, fillet a selection of corners, add test
      points automatically and read the coverage report.
   8. Run full DRC with the placement, high-speed and testability checks, the manufacturability
      suite against a profile, and the screening analyses; export route quality.
   9. Swap one footprint, update all footprints matching a filter from the library, and read
      the association report.
5. **GPU compute** on the machine with the RTX 4070 Ti and the RTX 4070, each timed run after
   the quiet-machine wait of stage 1 (not void; *not measured* is not a pass; no other process is
   stopped or re-prioritised):
   - `ticad bench gpu BOARD --check` on the largest reference board: each of the six stages
     runs on the GPU where calibration found it faster, and every result is identical
     (REQ_UI_296, REQ_UI_297).
   - `scripts/gpu_identity.sh`: identity on lavapipe, on each card alone and on both
     (REQ_UI_297). The lavapipe run is also in CI on every push.
   - `ticad bench frames BOARD --during gpu-compute`: rendering on one card and compute on the
     other holds the 5 ms input bound and 30 frames per second; so does the single-card
     arrangement with sliced compute (REQ_UI_298).
6. **Earlier performance bounds still hold** with the stage 3 pipeline consumers (metrics,
   teardrop and tuning regeneration, slack table, live suite): the latency probe (UIG-106), the
   frame-rate bench and `ticad bench scale BOARD --check` pass as at the stage 2 gate.
7. **Command parity and registry audit** (T3.190) pass for every stage 3 command.
8. **UI review.** The Fable review of the stage 3 screenshots against
   `docs/plan/review/stage3_ui_checklist.md` has no open finding.
9. **Model-facing stability.** The tl and MCP names that existed before the stage (`rip`, `del`,
   `fin`, `>>`, `place`, `route_auto`, `route_finish`, `place_table`, `placement_score` and the
   rest) behave as before; the existing tl and MCP tests are unchanged and green.

**Requirements moved to stage 4,** where their statements are fully met; the stage 3 tasks keep
the groundwork:

| Requirement | Groundwork in stage 3 | Completed by |
|---|---|---|
| REQ_LIB_072 | browser tree, 2D preview and metadata; an empty 3D tab (T3.139) | the 3D preview (T4.216) |
| REQ_BRD_216 | tooling holes placed and in the board's drill output (T3.029) | panel outputs (T4.136) |
| REQ_LIB_071 | library nickname and item name on every placed footprint, and a revision field (T3.087) | managed revisions (T4.186) |

**Requirements kept in stage 3** although something related comes later:

| Requirement | Why it is complete here |
|---|---|
| REQ_LIB_106 | the statement asks for the footprint, the 3D model file and the metadata to be imported and linked in one action; viewing the model is a different requirement |
| REQ_RUL_198 | the suite runs in-design and as sign-off on the board; sign-off on generated output data is REQ_OUT_187 (stage 4), which calls the same suite |

**Owner's decisions applied.** Wire bonds are board objects (REQ_RUL_220: T3.193, T3.194) and
the wire bond checks of REQ_RUL_144 run on them (T3.126). DWG import is dropped: REQ_BRD_012 is
DXF and SVG only, and no DWG library is linked.
