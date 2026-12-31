## Stage 4: Manufacturing, exchange and collaboration

**Goal.** Everything that takes a finished layout out of ticad or shares it: the intelligent
manufacturing formats, vector plots and printing, drawing and panel documents, output jobs and
numbered releases, the fabrication data viewer and comparison, test and stencil data, reports;
import from and export to other design tools; the 3D view, solid models and mechanical CAD
exchange; Git inside ticad with an object-level board merge; peer-to-peer co-editing; design
review; simulation export; managed libraries; and the inter-process API. 246 requirements.

**Entry condition.** The stage 3 gate has passed (`scripts/stage_gate.py 3`). Tasks here rely on
earlier stages for: the command registry and its tl and MCP forms (ARCH_UI_003), persistent
snapshots and the job system (ARCH_CORE_008, ARCH_CORE_004), the output framework with Gerber,
drill, placement and BOM generators (ARCH_OUT_001, ARCH_OUT_002, ARCH_OUT_003, ARCH_OUT_006), the
project store (ARCH_IO_002), netlist comparison and ECO review (ARCH_IO_005), graphics import
(ARCH_IO_004), libraries and land-pattern generators (ARCH_LIB_001, ARCH_LIB_004), signal models
(ARCH_SIG_001), the manufacturability suites (ARCH_DRC_009), embedded Python (ARCH_API_005) and
per-user undo (ARCH_CORE_001). The crates `ticad-plot`, `ticad-doc`, `ticad-3d`, `ticad-collab`
and `ticad-api` are created in wave 1 of this stage.

**What exists today and is kept.** Gerber X2, Excellon, placement and template-driven BOM output
(`ticad-fab`), a Gerber rasteriser used for verification (`gerber_read::rasterise`), `ticad fab`,
the engine's `diff` against a checkpoint, and `ticad serve` (tl over a loopback socket). Tasks
that touch these say so: they extend or re-base the code and keep its interfaces and output.

**Exit condition.** `scripts/stage_gate.py 4` reports every requirement of stages 1 to 4 as
pass, and the end-to-end scenarios in the Gate section pass.

**Main risks.**

* *OpenCASCADE.* A C++ kernel behind the `occt` feature of `ticad-3d`: build time, packaging and
  the binding's coverage. Mesh formats, the viewer, primitives and collision checks are planned
  so that they work without it; STEP, IGES, BREP and XAO need it. CI builds both ways from wave 1.
* *Foreign board formats.* Altium and Allegro files are binary and undocumented by their
  vendors; the readers are separate tasks from the mappers, tested against sample files with
  compatible licences in `corpus/import/`, with KiCad's importers as the oracle where they exist.
  Allegro support is limited to the versions whose layout is publicly known, and the importer
  says so.
* *3D PDF.* It has no small open writer and needs a native PRC stream. It is isolated in one
  module; if it proves larger than its task, it is split there, not spread. (DWG export was
  dropped by the owner: DXF is the CAD exchange format and no DWG library is linked.)
* *Co-editing latency and convergence.* Proven only by the multi-process tests on an impaired
  loopback link, so the test kit is a wave 1 task and every collaboration task names the run that
  proves it. The 5 ms figure is measured on the GPU machine under the quiet-machine wait of stage 1;
  CI checks identity and ordering.
* *Determinism.* Merge, comparison, release reproduction and co-editing all assume that the same
  commits give the same board and the same bytes. Every writer in this stage has a
  thread-count-independence or byte-stability test.
* *Neutrality.* No manufacturer, distributor, simulator or hosting service is named in code or
  defaults: output presets, simulators, library servers and BOM mappings are user configuration,
  and nothing is fetched from a web page. A gate script checks this.
* *Shared files.* New crates add one line to the workspace `Cargo.toml`; new modules add one line
  to a `lib.rs`; new commands are registered, as in stages 1 to 3, in `crates/ticad-edit/src/commands/<area>.rs`
  with one line in `commands/mod.rs` (the operation itself is a function in the crate that owns the
  logic); new panels, dialogs and overlays go in `crates/ticad-ui/src/panels/`, `dialogs/` and
  `overlays/`; `apps/ticad`
  subcommands add one match arm. These merges are mechanical and are not repeated in each task.

### Wave 1

#### T4.001 Shared fabrication model (FabModel) [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_004
- Depends on: none
- Files: crates/ticad-fab/src/fabmodel.rs (new); crates/ticad-fab/src/lib.rs (module line);
  crates/ticad-fab/tests/fabmodel.rs (new)
- Do: Build `FabModel::from_snapshot(&Snapshot, &FabOptions)`: layers with their functions, features
  (lines, arcs, flashes, regions) carrying net, component and pin attributes, drill spans with
  plating and tool, component placements, the netlist and the layer stack with fabrication
  parameters. Built once and read by every intelligent-format writer and the simulation exports.
  Tile large layers in parallel and concatenate in tile order. The Gerber writer stays as it is.
- Tests: fabmodel_is_identical_at_every_thread_count; fabmodel_feature_counts_match_gerber_output
  (every corpus board: flashes, regions and drill hits equal those parsed from ticad's own Gerber
  and Excellon files); fabmodel_carries_net_and_component_attributes.
- Review focus: Top-view coordinate convention in integer nanometres; deterministic ordering
  (ARCH_CORE_009); reads a snapshot only; nothing format-specific in the model.

#### T4.002 Plot crate: Plotter trait, options and board traversal [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_005
- Depends on: none
- Files: crates/ticad-plot/ (new crate: Cargo.toml, src/lib.rs, src/plotter.rs, src/options.rs,
  src/traverse.rs, src/record.rs); Cargo.toml (workspace member line)
- Do: Create ticad-plot. `trait Plotter { begin_page, begin_layer, line, arc, polygon, text, end }`,
  `PlotOptions` (layers, one file per layer or one multi-page file, plus hooks filled by later
  tasks) and `plot(snapshot, &Appearance, &PlotOptions, &mut dyn Plotter)`, the one traversal that
  drives every vector format with the same Appearance value as the screen renderer. Add
  `RecordingPlotter` (stores the calls) for tests. Register a `plot` generator under the output
  framework (ARCH_OUT_001) and the command `plot.layers`; formats register themselves later.
- Tests: plot_traversal_visits_every_visible_object (recorded primitive counts equal the board's
  objects on the chosen layers, every corpus board); plot_uses_appearance_layer_set;
  plot_is_deterministic_across_thread_counts.
- Review focus: Text reaches the plotter as text, not strokes; no format knowledge in traverse.rs;
  later option tasks can each add one module without editing the traversal's core loop.

#### T4.003 Document crate: drawing document model and file [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_007
- Depends on: none
- Files: crates/ticad-doc/ (new crate: Cargo.toml, src/lib.rs, src/drawing.rs, src/file.rs);
  Cargo.toml (workspace member line)
- Do: Create ticad-doc with the `Drawing` document: sheets, each holding `ViewRef { region, layers,
  appearance, scale }` references, annotation objects (the types of ARCH_MODEL_006) and tables with
  a source; the board revision the drawing was last updated from; a deterministic text file
  (`<name>.ticad_dwg`, s-expression) read and written through the project store. A drawing opens as
  a document with its own session, so commits, undo and snapshots work as for a board.
- Tests: drawing_file_round_trip_is_byte_identical; drawing_commit_and_undo;
  drawing_view_is_a_reference_not_a_copy (changing the board changes what the view resolves to).
- Review focus: Views hold no copied geometry; annotation anchors name board features by UUID; file
  is deterministic text (ARCH_IO_001 rules).

#### T4.004 Panel document: instances and flatten [M]
- Requirements: REQ_OUT_130
- Architecture: ARCH_OUT_008
- Depends on: none
- Files: crates/ticad-doc/src/panel.rs (new); crates/ticad-doc/src/panel_file.rs (new);
  crates/ticad-doc/tests/panel.rs (new)
- Do: The `Panel` document: `Instance { board path, transform (offset, rotation, mirror) }` for one
  or more source boards, step-and-repeat creation with user spacing (`panel.new`, `panel.array`,
  `panel.add_instance`), a deterministic text file, and `Panel::flatten() -> Board`, which gives
  every instance's objects new deterministic UUIDs and per-instance net and reference names. Written
  in its own modules so it merges with the drawing task by one `lib.rs` line.
- Tests: req_out_130_panel_step_and_repeat (2 x 3 array of a corpus board with spacing, one row
  rotated 180 degrees and one instance mirrored: flattened board has six copies at the expected
  positions); req_out_130_panel_of_two_different_boards; panel_flatten_is_deterministic.
- Review focus: Flatten yields an ordinary board accepted by DRC and every generator; source boards
  are never modified; mirrored instances swap layers correctly.

#### T4.005 Output job definitions as text files [M]
- Requirements: REQ_OUT_144, REQ_OUT_145
- Architecture: ARCH_OUT_009
- Depends on: none
- Files: crates/ticad-project/src/job.rs (new); crates/ticad-project/tests/job.rs (new)
- Do: The `Job` type: a named, ordered list of steps, each a generator ID with its own variant, data
  source (board, panel, drawing) and parameters, stored as a human-readable TOML file
  (`<name>.ticad_job`) in the project. Commands `job.new`, `job.add_step`, `job.remove_step`,
  `job.move_step`, `job.set`. Parameters are validated against each generator's settings schema
  (ARCH_OUT_001). No execution yet.
- Tests: req_out_144_job_is_ordered_list_with_variant_source_and_parameters;
  req_out_145_job_file_is_readable_text_and_round_trips (written file is TOML, byte-identical after
  load and save, and diffs by one line when one parameter changes).
- Review focus: No manufacturer names or presets in code or defaults; unknown keys are kept on
  rewrite; deterministic key order.

#### T4.006 Project revision identifier [S]
- Requirements: REQ_OUT_175
- Architecture: ARCH_IO_002
- Depends on: none
- Files: crates/ticad-project/src/revision.rs (new)
- Do: Store a revision identifier (free text, for example "B2") and a list of revision history
  entries (revision, date, author, description) in the project file; expose them as the project
  variables `${REVISION}` and friends and as the commands `project.set_revision` and
  `project.add_revision_entry`.
- Tests: req_out_175_revision_is_stored_and_reloaded; revision_variable_resolves_in_text.
- Review focus: Stored with the design, not in user preferences; written deterministically.

#### T4.007 3D crate: scene built from a snapshot [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_3D_001
- Depends on: none
- Files: crates/ticad-3d/ (new crate: Cargo.toml, src/lib.rs, src/scene.rs, src/extrude.rs);
  Cargo.toml (workspace member line)
- Do: Create ticad-3d. `Scene3d::build(snapshot)` extrudes the board body (outline minus cut-outs
  and holes), copper, mask, silkscreen and paste from the same tessellation the 2D renderer uses, at
  the heights the layer stack gives; `Scene3d::update(change_set)` rebuilds only what changed. Nodes
  keep the UUIDs of their source objects. Headless: no wgpu in this task; component models come
  later. A board with several disjoint outlines (the stage 2 `bodies(snapshot)`) gives one body node
  per outline.
- Tests: scene_build_has_one_node_per_layer_and_body; scene_layer_heights_follow_stack;
  scene_update_equals_rebuild (apply random commits, compare with a fresh build);
  scene_build_is_deterministic.
- Review focus: Shares tessellation with ticad-render rather than re-deriving it; build runs on
  workers, never the UI thread; crate builds without any C++ dependency.

#### T4.008 Solid-model kernel binding behind a Cargo feature [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_3D_002
- Depends on: none
- Files: crates/ticad-3d/src/solid.rs (new); crates/ticad-3d/src/occt.rs (new, feature `occt`);
  crates/ticad-3d/Cargo.toml (feature); .github/workflows (one job building with the feature)
- Do: Add the Cargo feature `occt` binding OpenCASCADE, confined to this crate: `load_model(path) ->
  Solid` for STEP, STPZ and IGES, `mesh(&Solid, tolerance) -> Mesh`, `bounding_box`, `faces`,
  `intersect(a, b) -> Option<Overlap>`, extrusion and boolean operations, and STEP writing. Without
  the feature the same functions return a clear "built without solid-model support" error. Meshes
  are cached per file content hash.
- Tests: kernel_loads_step_and_meshes (feature on: a unit cube STEP gives 12 triangles and the right
  volume); kernel_intersect_reports_overlap_volume; kernel_absent_reports_clear_error (feature off);
  headless_build_does_not_link_occt (cargo tree check).
- Review focus: No OpenCASCADE type leaks out of occt.rs; the default headless build links no C++;
  LGPL notice added to the licence list; model loading is a job, not UI-thread work.

#### T4.009 VRML and X3D model loaders [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_3D_002
- Depends on: none
- Files: crates/ticad-3d/src/vrml.rs (new); crates/ticad-3d/src/x3d.rs (new)
- Do: Native readers for WRL (VRML 2.0) and X3D component models to the crate's `Mesh` type with
  materials (diffuse colour, transparency), with the VRML unit convention used by KiCad libraries
  (0.1 inch) handled by an explicit scale option. No kernel feature needed.
- Tests: vrml_indexed_face_set_loads_with_materials; x3d_loads_same_mesh_as_vrml_twin;
  malformed_model_reports_error_with_line.
- Review focus: Bounded memory and no panic on malformed files (untrusted input); deterministic
  vertex order.

#### T4.010 Vcs trait on libgit2: init, status, stage, commit [M]
- Requirements: REQ_UI_240
- Architecture: ARCH_IO_007
- Depends on: none
- Files: crates/ticad-project/src/vcs.rs (new); crates/ticad-project/src/vcs_git2.rs (new);
  crates/ticad-project/tests/vcs_local.rs (new)
- Do: `trait Vcs` with one method per operation and its implementation on the `git2` crate. This
  task: open, init, status (per file), stage, unstage, commit, log, and reading a blob at a commit;
  registry commands `git.init`, `git.status`, `git.stage`, `git.unstage`, `git.commit`, `git.log`.
  Author identity and credentials come from the user's Git configuration. Repositories stay ordinary
  Git repositories.
- Tests: req_ui_240_init_status_stage_commit (temporary project: init, edit board, status shows it
  modified, stage, commit; the `git` command line reads the same history);
  vcs_unchanged_board_has_empty_diff; vcs_commands_run_from_tl_and_mcp.
- Review focus: No `git` executable needed at run time; nothing outside vcs_git2.rs names git2
  types; long walks are jobs; no credentials stored by ticad.

#### T4.011 General board comparison [M]
- Requirements: REQ_RUL_203
- Architecture: ARCH_IO_009, ARCH_CORE_002
- Depends on: none
- Files: crates/ticad-project/src/compare.rs (new); crates/ticad-project/tests/compare.rs (new);
  crates/ticad-engine/src/lib.rs (`diff` re-based)
- Do: `compare(a: &Board, b: &Board) -> BoardDiff`: match objects by UUID, then unmatched objects by
  kind and geometry, then compare matched objects property by property through the property table
  (ARCH_EDIT_004); entries for added, removed and changed objects, nets, components and design
  rules, each with a location. Derived data is excluded and reported as "refill needed". The
  engine's existing `diff` against a checkpoint (tl `diff`, MCP `diff`) already works item by item:
  re-base it on this routine, keep its reply format, and accept a file as the other side.
- Tests: req_rul_203_compare_reports_added_removed_changed_objects_nets_components_rules (scripted
  edits on a corpus board give exactly the expected entries); compare_identical_boards_is_empty;
  compare_ignores_delete_and_identical_redraw; compare_excludes_zone_fills;
  existing_checkpoint_diff_reply_unchanged.
- Review focus: Deterministic entry order; cost near-linear on the largest reference board and run
  as a job; no false differences from float formatting.

#### T4.012 Collaboration crate: wire messages and codec [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_NET_001
- Depends on: none
- Files: crates/ticad-collab/ (new crate: Cargo.toml, src/lib.rs, src/proto.rs); Cargo.toml
  (workspace member line)
- Do: Create ticad-collab with the wire messages: `Hello { version, key }`, `Commit { author,
  client_seq, base_seq, ops }`, `Accepted { seq, author, client_seq, ops }`, `Rejected { client_seq,
  reason, objects }`, `Claim`, `Release`, `Join { last_seq }`, `Snapshot`, `Deltas`, `Handover`,
  `Presence`, with a compact, versioned binary encoding of commit operations (the existing
  invertible operations naming objects by UUID). The encoding of commit operations is the canonical
  `ops_codec` that stage 2 wrote for the recovery journal; it is reused here, not written a second
  time.
- Tests: proto_round_trip_every_message; proto_commit_encoding_round_trips_every_operation_kind;
  proto_rejects_unknown_version; proto_decode_never_panics_on_random_bytes.
- Review focus: Encoding is canonical (same commit, same bytes); length limits on every field
  (untrusted peer input); no board state other than operations in a commit message.

#### T4.013 Co-editing test kit: impaired link and multi-process harness [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_NET_003
- Depends on: none
- Files: crates/ticad-collab/tests/support/netem.rs (new);
  crates/ticad-collab/tests/support/procs.rs (new); crates/ticad-collab/tests/support/mod.rs (new)
- Do: Test support only. `netem`: a userspace UDP relay on loopback with configurable one-way delay,
  jitter, loss, reordering and a switch that cuts and restores the link, needing no root. `procs`:
  start N `ticad` processes with scripted tl input, wait for a condition, read each board's content
  hash and sequence number, record latency samples, and stop only the processes it started (by child
  handle).
- Tests: netem_applies_configured_delay_and_loss (measured on an echo socket);
  procs_start_and_stop_only_own_children; harness_board_hash_matches_saved_file_hash.
- Review focus: Never uses pkill or signals to processes it did not spawn; ports are picked free at
  run time; tests are deterministic under a fixed random seed.

#### T4.014 Installation key pair and invitations [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_NET_003
- Depends on: none
- Files: crates/ticad-collab/src/identity.rs (new); crates/ticad-collab/src/invite.rs (new)
- Do: A long-lived key pair per installation (created on first use, stored in the user's
  configuration directory with owner-only permissions), the self-signed certificate derived from it,
  and `Invitation { addresses, port, host key fingerprint, one-time token }` encoded as a short
  string and as a file; the host's accepted-keys list (accept once by token, or permanently by key).
- Tests: invitation_string_round_trip; token_is_single_use; key_file_has_owner_only_permissions;
  accepted_keys_persist.
- Review focus: Tokens from the system random source and compared in constant time; no key material
  in logs or in the project directory.

#### T4.015 API crate: structured socket server and version [M]
- Requirements: REQ_UI_226, REQ_UI_227
- Architecture: ARCH_API_004, ARCH_API_003
- Depends on: none
- Files: crates/ticad-api/ (new crate: Cargo.toml, src/lib.rs, src/server.rs, src/json.rs);
  crates/ticad-api/tests/server.rs (new); Cargo.toml (workspace member line)
- Do: Create ticad-api: a local socket (Unix socket, or loopback TCP with a per-session token)
  carrying newline-delimited JSON requests `{id, command, params}` and replies, handled on a service
  thread that sends commands to the board's commit thread. `ticad serve PORT` exists today as tl
  over loopback TCP with `@@rev` and `@@board`: keep it unchanged as the tl encoding and serve both
  from one listener. Add `api.version` (semantic version of the API, plus the ticad version), sent
  in the greeting and on request; board queries and modifications go through registry commands.
- Tests: req_ui_226_external_process_queries_and_modifies_board (a Python client over the socket
  reads the board summary, moves a footprint, and the board changes);
  req_ui_227_api_version_reported_in_greeting_and_on_request; existing_tl_serve_protocol_unchanged;
  api_rejects_connection_without_token.
- Review focus: Language-neutral (plain JSON, documented in the crate docs); never listens beyond
  loopback; no socket wait on the commit or UI thread; malformed requests get an error reply, not a
  dropped connection.

#### T4.016 Importer trait, translation report and layer mapping [M]
- Requirements: REQ_LIB_170
- Architecture: ARCH_IO_003
- Depends on: none
- Files: crates/ticad-interop/src/import/mod.rs (new); crates/ticad-interop/src/import/report.rs
  (new); crates/ticad-interop/src/import/layermap.rs (new); crates/ticad-interop/src/import/netlist/
  (moved from crates/ticad-engine/src/eco/read_*.rs); crates/ticad-interop/src/loss.rs
- Do: `trait Importer { probe(&[u8]) -> bool; import(path, &ImportOptions) -> (Board, ImportReport)
  }`, the registry of importers, and the command `import.board FILE [format=] [map=]` that opens the
  result as a new board. `ImportReport` lists every dropped or approximated item (objects and design
  rules) with kind, source location and reason, as text and CSV. `ImportOptions` carries the layer
  mapping; `auto_map(foreign layers) -> LayerMap` matches by function and name. A tiny test format
  exercises the framework. `ImportReport` is built on the `LossLog` of the stage 3 library readers
  (`ticad-interop/src/loss.rs`), extended with rules and source locations, so libraries and boards
  report losses in one form. Move the stage 2 third-party netlist readers unchanged from
  `ticad-engine/src/eco/` into `ticad-interop/src/import/netlist/` behind the same `Netlist`
  structure; `netlist.plan` calls them there and their stage 2 tests move with them.
- Tests: req_lib_170_report_lists_untranslated_items_and_rules (test importer drops two objects and
  one rule: all three are in the report with locations); layermap_auto_matches_by_function;
  import_probe_selects_importer_by_content; stage_2_netlist_format_tests_pass_from_interop.
- Review focus: Importers read files only, never a network; an imported board passes the integrity
  check (ARCH_CORE_007); the report cannot be empty when something was dropped.

#### T4.017 SPECCTRA DSN export [M]
- Requirements: REQ_RTE_151, REQ_LIB_174
- Architecture: ARCH_IO_008
- Depends on: none
- Files: crates/ticad-interop/src/export/mod.rs (new, `Exporter` trait);
  crates/ticad-interop/src/export/dsn.rs (new); crates/ticad-interop/tests/dsn.rs (new)
- Do: Add `trait Exporter { export(&Board, &Options) -> Files }`, adapted to the output framework's
  `Generator` so every exporter is also an output-job step and a command-line export. Implement the
  DSN writer: structure (layers, boundary, keep-outs, rules), placement, library (images and
  padstacks), network with classes, and existing wiring, with the s-expression writer of
  ticad-sexpr. Command `export.dsn`.
- Tests: req_rte_151_dsn_export_matches_kicad (corpus boards: component, pin, net and padstack
  counts and the boundary equal those of the KiCad-written DSN);
  req_lib_174_dsn_is_registered_generator; dsn_export_is_deterministic.
- Review focus: Units and resolution stated once and exact; quoting of names with spaces or
  parentheses; protected (locked) wiring marked as such.

#### T4.018 P-CAD ASCII PCB export [S]
- Requirements: REQ_LIB_174
- Architecture: ARCH_IO_008
- Depends on: none
- Files: crates/ticad-interop/src/export/pcad.rs (new); crates/ticad-interop/tests/pcad.rs (new)
- Do: P-CAD ASCII PCB writer (layers, pad and via styles, patterns, components, nets, tracks,
  polygons, text) under the generator interface; command `export.pcad`. Defines its own minimal
  trait adapter if the DSN task has not merged; the merge keeps one.
- Tests: req_lib_174_pcad_ascii_export_contains_all_components_nets_and_tracks (counts equal the
  board's; file parses with the test's own reader); pcad_export_is_deterministic.
- Review focus: Units and layer numbering follow the published format; unsupported objects are
  reported, not dropped silently.

#### T4.019 Report framework and board statistics [M]
- Requirements: REQ_RUL_181, REQ_RUL_182
- Architecture: ARCH_OUT_012
- Depends on: none
- Files: crates/ticad-fab/src/report/mod.rs (new); crates/ticad-fab/src/report/stats.rs (new);
  crates/ticad-fab/tests/report_stats.rs (new)
- Do: A report is a function from a snapshot (and optional selection) to rows; `report(kind,
  format)` renders rows as text, CSV, JSON or a table object, and each report is a generator and the
  command `report.run KIND [format=] [file=]`. The engine's `info`, `footprints` and `unrouted`
  replies are the first reports and keep their text. Implement board statistics: dimensions, area,
  component counts by type and side, pad, via, net and hole counts, drill table, copper area,
  minimum track width, clearance and drill used, stack thickness and routing completion, for the
  board and for the selection.
- Tests: req_rul_181_board_statistics_whole_board_and_selection (values checked against a
  hand-counted small board and against KiCad's board statistics on corpus boards);
  req_rul_182_statistics_export_to_file (text and CSV written, CSV parses to the same values);
  existing_info_reply_unchanged.
- Review focus: One row source for text, CSV and table; parallel over layers with identical results
  at every thread count; numbers formatted per UIG-124..126.

#### T4.020 Review records stored with the board [S]
- Requirements: REQ_RUL_201
- Architecture: ARCH_UI_018, ARCH_IO_002
- Depends on: none
- Files: crates/ticad-edit/src/review.rs (new); crates/ticad-project/src/review_file.rs (new)
- Do: `Comment { id, anchor (location or object UUID), author, timestamp, status open or resolved,
  assignee, text, replies }` and `Review` records, stored as one text file per thread under
  `review/` in the project so that they merge under version control, loaded with the board and
  changed only by commits of the review kind.
- Tests: req_rul_201_comment_has_anchor_author_time_status_and_replies (create, reply, save, reload:
  all fields survive); comment_anchor_follows_moved_object;
  comment_files_merge_without_conflict_when_two_users_add_threads.
- Review focus: Timestamps are stored, never part of board content hashes; an anchor to a deleted
  object falls back to its last location; deterministic file names.

#### T4.021 Read-only session flag [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_018, ARCH_CORE_001
- Depends on: none
- Files: crates/ticad-core/src/session.rs; crates/ticad-core/tests/readonly.rs (new)
- Do: A `read_only` flag on the session: the commit layer refuses every commit except those of the
  review kind, with the reason "Board is open read-only"; the registry reports edit commands as
  disabled with that reason. Navigation, queries, measurement and search are unaffected.
- Tests: read_only_session_refuses_edit_commits; read_only_session_accepts_review_commits;
  disabled_command_reports_reason.
- Review focus: Enforced in the commit layer, not per command (UIG-067 for the reason text); no way
  to clear the flag through a board command.

#### T4.022 Simulation setup records and simulator configuration [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_005
- Depends on: none
- Files: crates/ticad-signal/src/simsetup.rs (new); crates/ticad-signal/src/simconfig.rs (new)
- Do: `SimSetup` stored with the design: ports, sources, sinks, IBIS model assignments, component
  power and net currents, edited by `sim.set_*` commands. `[[simulator]]` entries in `ticad.toml`:
  name, kind, export format and options, command line with placeholders, optional result file.
  Nothing is built in: an empty configuration lists no simulators.
- Tests: simsetup_round_trips_with_design; simulator_config_parses_placeholders;
  no_simulator_is_built_in (default configuration is empty).
- Review focus: No simulator or vendor name in code, defaults or tests beyond a neutral fake; stored
  with the design, not in preferences.

#### T4.023 Gerber, Excellon and job file reader to FabLayer [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_010
- Depends on: none
- Files: crates/ticad-fab/src/gerber_read.rs; crates/ticad-fab/src/excellon_read.rs (new);
  crates/ticad-fab/src/jobfile_read.rs (new); crates/ticad-fab/tests/fabread.rs (new)
- Do: `gerber_read::rasterise` exists and is used to verify ticad's output; keep it, and put a
  parser under it: `gerber_read::parse -> FabLayer` holding apertures (including macros), draws,
  arcs, flashes and regions with polarity, and the X2 and X3 file, aperture and object attributes
  (function, net, component, pin, D-code); an Excellon reader (tools, hits, slots, units, zero
  suppression); and a Gerber job file reader giving the layer order and stack. Rasterise from the
  parsed form.
- Tests: fabread_parses_own_output_for_every_corpus_board (object counts equal what was written);
  fabread_parses_kicad_written_files (X1 legacy, X2, X3); fabread_attributes_attached_to_objects;
  fabread_rasterise_unchanged (existing image comparisons still pass);
  fabread_never_panics_on_truncated_input.
- Review focus: Untrusted input: bounded memory, no panic; RS-274X and deprecated commands still met
  in the field are handled or reported by line; exact integer coordinates.

#### T4.024 Managed library interface and records [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_006
- Depends on: none
- Files: crates/ticad-lib/src/managed/mod.rs (new)
- Do: `trait ManagedLibrary: Library { revisions(item), checkout(item), checkin(item, message),
  publish(item), lifecycle(item), set_lifecycle, where_used(item), permissions(), lock_state(item)
  }` with the records `ItemRevision { id, number, author, date, message, content hash }`,
  `LifecycleState`, `Permission`, `Lock`; library-table entries of kind `managed` with a
  user-configured location. An in-memory implementation for tests.
- Tests: managed_trait_in_memory_checkout_checkin_creates_revision;
  managed_library_table_entry_round_trips.
- Review focus: The interface is a documented protocol with no named product; a managed library is
  still a `Library`, so browsers and placement need no change.

#### T4.025 IDF 3.0 reader and writer [M]
- Requirements: REQ_LIB_141, REQ_LIB_142
- Architecture: ARCH_MCAD_001
- Depends on: none
- Files: crates/ticad-interop/src/idf.rs (new); crates/ticad-interop/tests/idf.rs (new)
- Do: `idf::write(board) -> (emn, emp)`: board outline, cut-outs, drilled holes, keep-outs (route,
  via, place with height), component placements and component outlines with heights. `idf::read(emn,
  emp) -> IdfBoard` and `import.idf FILE`, which updates the outline and the component placements of
  the open board as one commit and reports unmatched references. Commands `export.idf`,
  `import.idf`; the export is a generator.
- Tests: req_lib_141_idf_export_has_outline_cutouts_holes_keepouts_placements_heights (compared with
  KiCad's IDF export on corpus boards: same counts, positions within 1 micrometre);
  req_lib_142_idf_import_updates_outline_and_placements (edit the .emn, import, board follows; one
  undo step); idf_round_trip_is_stable.
- Review focus: Units (mm and thou) and bottom-side rotation convention; arcs in outlines; import
  never moves locked components without saying so.

#### T4.026 Mechanical ownership flag and lock [S]
- Requirements: REQ_LIB_151, REQ_LIB_152
- Architecture: ARCH_MCAD_001
- Depends on: none
- Files: crates/ticad-core/src/mech_owner.rs (new); crates/ticad-core/tests/mech_owner.rs (new)
- Do: A `mechanical_owner` flag on items (stored in the board file as a property, shown and editable
  in the generic Properties panel): the commit layer rejects any move, rotation or deletion of a
  flagged object by an electrical edit, naming the object, unless the commit carries the
  mechanical-exchange kind or the user first clears the flag with `mech.release`. Group moves, shove
  and placement automation skip flagged objects.
- Tests: req_lib_151_objects_can_be_flagged_mechanically_owned_and_flag_round_trips;
  req_lib_152_owned_objects_do_not_move_in_electrical_edits (move, group move, shove router and
  auto-placement leave a flagged connector and mounting hole in place and report why).
- Review focus: Enforced once in the commit layer; rejection message says what and why (UIG-114,
  UIG-115); property changes that do not move the object stay allowed.

#### T4.027 IDX (EDMD) document reader and writer [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_MCAD_001
- Depends on: none
- Files: crates/ticad-interop/src/idx/mod.rs (new); crates/ticad-interop/src/idx/xml.rs (new);
  crates/ticad-interop/tests/idx_xml.rs (new)
- Do: The ProSTEP EDMD (IDX) XML documents as typed data: baseline, change proposal, response and
  clearance messages; items (board outline, cut-outs, holes, keep-outs and keep-ins, components,
  copper shapes, bend areas) with their identifiers and curve sets. Reader and deterministic writer
  only; no board mapping yet.
- Tests: idx_xml_round_trip_baseline_and_proposal (public sample files read and rewritten to
  equivalent XML); idx_reader_reports_unknown_item_types; idx_reader_never_panics_on_malformed_xml.
- Review focus: Vendor-neutral: only the published schema, no tool-specific extension handling; XML
  entity expansion disabled; stable item identifiers.

#### T4.028 Counterbore and countersink in drill outputs [S]
- Requirements: REQ_BRD_045
- Architecture: ARCH_OUT_003
- Depends on: none
- Files: crates/ticad-fab/src/drill_cbore.rs (new); crates/ticad-fab/tests/drill_cbore.rs (new)
- Do: Add counterbored and countersunk holes (diameter, depth or angle, side, from the padstack
  model of ARCH_MODEL_003) to the shared `DrillTable`: separate tool entries and files per side for
  depth-controlled features, rows in the drill map and report, and the feature fields in `FabModel`
  drill spans.
- Tests: req_brd_045_counterbore_and_countersink_in_drill_files_and_table (board with one of each
  per side: tools, depths and angles appear in Excellon, the drill report and the drill table).
- Review focus: Same tool numbering in every output; the 3D half of the requirement is a later task
  of this stage.

#### T4.029 Test point report and probe locations [S]
- Requirements: REQ_OUT_085, REQ_OUT_086
- Architecture: ARCH_OUT_011
- Depends on: none
- Files: crates/ticad-fab/src/testdata.rs (new); crates/ticad-fab/tests/testdata.rs (new)
- Do: Generators reading the test-point designations of ARCH_EDIT_003: a CSV test point report
  (side, net, coordinates, pad size, access) with template-selectable columns like the BOM, and
  probe location files for in-circuit and flying-probe test (one probe per net or per test point,
  side filter, probe type by pad size).
- Tests: req_out_085_test_point_report_csv_columns_and_values;
  req_out_086_probe_locations_for_ict_and_flying_probe (every designated net has a probe on an
  accessible side; undesignated nets are listed as uncovered).
- Review focus: Coordinates relative to the chosen origin, top view; deterministic row order; no
  tester brand in formats or names.

#### T4.030 Test fixture drill files [S]
- Requirements: REQ_OUT_087
- Architecture: ARCH_OUT_011
- Depends on: none
- Files: crates/ticad-fab/src/fixture.rs (new); crates/ticad-fab/tests/fixture.rs (new)
- Do: A generator writing Excellon drill files for a test fixture from designated test points: one
  file per side, tool by probe size from a user table, tooling-hole positions included.
- Tests: req_out_087_fixture_drill_file_per_side (hits equal the test points of that side; bottom
  file mirrored as configured; file reads back with the Excellon reader of the drill outputs).
- Review focus: Mirror convention stated in the file header; probe-size table is user configuration.

#### T4.031 Probe size and spacing check [S]
- Requirements: REQ_OUT_088
- Architecture: ARCH_DRC_009, ARCH_OUT_011
- Depends on: none
- Files: crates/ticad-drc/src/checks/testpoint.rs (exists from stage 3: extend);
  crates/ticad-drc/src/probe.rs (new: the testability suite selection);
  crates/ticad-drc/tests/probe.rs (new)
- Do: The test-point rule checks exist from stage 3 (side, minimum probe pad size, centre-to-centre
  spacing, under a component, probe grid: `ticad-drc/src/checks/testpoint.rs`). Do not write them
  again: add the two limits they lack for test data (probe to component body by height class, probe
  to board edge), let all their limits come from the capability profile when the checks run as the
  testability suite, and write the acceptance test over designated test points. Results are ordinary
  violations.
- Tests: req_out_088_probe_size_and_spacing_violations (too-small pad, two test points closer than
  the limit, one under a component courtyard: three violations, each naming its test points).
- Review focus: Uses the spatial index, not all pairs; limits come from the profile, none
  hard-coded.

#### T4.032 Stencil paste data and step-stencil zones [S]
- Requirements: REQ_OUT_089, REQ_OUT_090
- Architecture: ARCH_OUT_011
- Depends on: none
- Files: crates/ticad-fab/src/stencil.rs (new); crates/ticad-fab/tests/stencil.rs (new);
  crates/ticad-model/src/board.rs (step-stencil rule-area kind)
- Do: A stencil generator: paste layers with each pad's resolved expansion or reduction applied (the
  rule resolver's paste values, including per-pad overrides and ratio), as Gerber and DXF-ready
  polygons. Step-stencil zones as a rule-area kind with a stencil thickness, drawn like other rule
  areas, written to a stencil-step layer and listed in the stencil report.
- Tests: req_out_089_stencil_apertures_have_per_pad_expansion_applied (rasterised openings equal pad
  shapes offset by the resolved values); req_out_090_step_stencil_zone_defined_saved_and_output.
- Review focus: Paste shapes come from the resolver, not recomputed; zero-area or negative openings
  are reported.

#### T4.033 Library browser filtering by component parameter [S]
- Requirements: REQ_LIB_102
- Architecture: ARCH_LIB_006
- Depends on: none
- Files: crates/ticad-lib/src/param_filter.rs (new); crates/ticad-ui/src/panels/library_filter.rs
  (new)
- Do: Parameter filters in the library browser: choose a typed component parameter (ARCH_MODEL_005),
  an operator and a value with units (`capacitance >= 100 nF`, `package = 0603`), combine filters,
  and see the list narrow as typed. The filter is a query over library records, available as
  `lib.filter` in tl and MCP.
- Tests: req_lib_102_filter_browser_by_parameter (library of 200 parts: numeric range, text equality
  and combined filters give the expected sets); lib_filter_first_results_within_budget; UI test:
  filter row above the table filters as the user types.
- Review focus: UIG-101 (filter field above the table), UIG-103 (empty result placeholder), UIG-098
  (unit suffixes); filtering large libraries runs off the UI thread (UIG-107).

#### T4.034 Bulk remapping of 3D model paths [S]
- Requirements: REQ_BRD_192, REQ_LIB_119
- Architecture: ARCH_3D_002
- Depends on: none
- Files: crates/ticad-lib/src/model_paths.rs (new); crates/ticad-lib/tests/model_paths.rs (new)
- Do: `model.remap_paths`: list every 3D model reference of the board or a library with whether it
  resolves, then rewrite in bulk by prefix or pattern, by old-to-new library path, or by replacing
  an environment variable, with a dry-run listing; one commit. A Model Paths table (generic list
  panel) shows missing models.
- Tests: req_brd_192_remap_board_model_paths_in_bulk (40 footprints, prefix replaced, one undo
  step); req_lib_119_remap_missing_paths_old_library_paths_and_variables (three rules, dry run
  equals applied result).
- Review focus: Paths stay variable-relative where they were; no file is moved or fetched; dry run
  and apply share one code path.

#### T4.035 Markup layer for review [S]
- Requirements: REQ_RUL_202
- Architecture: ARCH_UI_018
- Depends on: none
- Files: crates/ticad-edit/src/markup.rs (new); crates/ticad-edit/tests/markup.rs (new)
- Do: A non-manufacturing Review Markup layer with a visibility toggle in the layer panel; the
  existing graphic tools (arrow, line, rectangle, circle, polygon, text) draw on it; markup commits
  are of the review kind, so they work in viewer mode. No output generator includes the layer.
- Tests: req_rul_202_reviewer_draws_arrows_shapes_text_on_markup_layer_and_toggles_it;
  markup_layer_absent_from_every_fabrication_output; markup_allowed_in_read_only_session_kind.
- Review focus: Layer excluded from generators by its function, not by name; overlay distinct by
  shape or pattern, not colour alone (UIG-045, UIG-133).

#### T4.036 Signal integrity limits as design rules [S]
- Requirements: REQ_RUL_141
- Architecture: ARCH_RULE_001, ARCH_SIG_005
- Depends on: none
- Files: crates/ticad-rules/src/si_limits.rs (new); crates/ticad-rules/tests/si_limits.rs (new)
- Do: Rule kinds for overshoot, undershoot, slope (edge rate) and flight time limits with the usual
  scope expressions, units (V, V/ns, ps), precedence and rule-file syntax; resolved per net by the
  rule resolver. ticad does not check them: they are stored and exported.
- Tests: req_rul_141_si_limits_stored_resolved_and_round_trip (rule file with class and net scopes:
  the resolver gives the expected limit per net; file round trip is byte-identical).
- Review focus: No solver or check added; units parsed by the common numeric input (ARCH_UNIT_001);
  the export half of the requirement is the signal-integrity export task.

#### T4.220 Altium ASCII PcbDoc writer: board, stack, nets, components and primitives [M]
- Requirements: REQ_LIB_190
- Architecture: ARCH_IO_008
- Depends on: none
- Files: crates/ticad-interop/src/export/mod.rs (exists, empty);
  crates/ticad-interop/src/export/altium/mod.rs, writer.rs, records.rs (new);
  crates/ticad-interop/tests/export_altium.rs (new)
- Do: Write the board as an Altium ASCII PcbDoc, following the files Altium Designer 20 itself
  writes (samples in corpus/import/altium/<board>/, `*.altium-ascii.PcbDoc`; Altium's own object
  counts for them in `altium-check-*.json`, see PROVENANCE.md): the record order, the property names
  and their formats (units as Altium writes them, booleans, layer names, indices linking primitives
  to nets and components). Records: board (outline, origin, layer stack with copper, dielectric,
  mask, paste, silk and mechanical layers), nets, components (designator, footprint pattern,
  position, rotation, side, locked), and the primitives: pads (shapes per layer, holes, slots,
  plating, mask and paste expansion), vias (span, diameter, hole), tracks, arcs, fills and texts,
  each owned by its component where it belongs to a footprint. A minimal `Exporter`-style adapter if
  the DSN task (T4.017) has not merged; the merge keeps one. Command `export.altium FILE`.
- Tests: req_lib_190_altium_ascii_export_counts (corpus boards: component, net, pad, via, track and
  arc counts in the file equal the board's); altium_ascii_export_matches_altium_format (record
  kinds, property names and value formats match Altium's own ASCII samples);
  altium_export_is_deterministic.
- Review focus: Units and coordinates exact (Altium's origin and y direction); every board object is
  written or reported, never dropped silently; no Altium code or library used.

### Wave 2

#### T4.037 IPC-2581 writer: revisions B and C, units and precision [M]
- Requirements: REQ_OUT_034, REQ_OUT_035
- Architecture: ARCH_OUT_004
- Depends on: T4.001
- Files: crates/ticad-fab/src/ipc2581/mod.rs (new); crates/ticad-fab/src/ipc2581/xml.rs (new);
  crates/ticad-fab/tests/ipc2581.rs (new)
- Do: The IPC-2581 generator serialising `FabModel`: Content, LogisticHeader, Ecad (CadHeader,
  CadData with layers, padstack definitions, packages, components, logical nets, layer features and
  drills), in revision B or C by setting, with units (millimetre, inch, micron) and coordinate
  precision as settings. BOM, stack and special attributes are separate later modules. Command
  `export.ipc2581`.
- Tests: req_out_034_ipc2581_revision_b_or_c (both validate against the published schema of that
  revision); req_out_035_ipc2581_units_and_precision (same board in mm at 6 places and inch at 4:
  coordinates agree within the precision); ipc2581_counts_match_kicad_export (components, nets, pads
  per corpus board); ipc2581_is_deterministic.
- Review focus: Schema-valid XML; revision differences isolated in one place; streaming writer (no
  whole-file string for large boards); bytes independent of thread count.

#### T4.038 ODB++ job export [M]
- Requirements: REQ_OUT_033
- Architecture: ARCH_OUT_004
- Depends on: T4.001
- Files: crates/ticad-fab/src/odb/mod.rs (new); crates/ticad-fab/src/odb/features.rs (new);
  crates/ticad-fab/src/odb/eda.rs (new); crates/ticad-fab/tests/odb.rs (new)
- Do: The ODB++ generator: the job tree (matrix, misc/info, fonts, symbols, steps/pcb with profile,
  layers with features and attributes, drill layers with tools, components top and bottom, eda/data
  with nets and packages, netlists/cadnet) written as a directory or as a compressed archive (.tgz
  or .zip) by setting. Command `export.odb`.
- Tests: req_out_033_odb_job_complete_as_directory_and_archive (matrix lists every layer and drill
  span; feature, component and net counts equal FabModel's; archive content equals the directory);
  odb_feature_counts_match_kicad_export; odb_is_deterministic (archive bytes stable: fixed
  timestamps and order).
- Review focus: Symbol naming and units per the public specification; archive has no host-dependent
  metadata; layer files written in parallel, bytes unchanged.

#### T4.039 IPC-D-356A test netlist [S]
- Requirements: REQ_OUT_039
- Architecture: ARCH_OUT_004
- Depends on: T4.001
- Files: crates/ticad-fab/src/ipcd356.rs (new); crates/ticad-fab/tests/ipcd356.rs (new)
- Do: IPC-D-356A writer from `FabModel`: records for through holes, surface pads, and through and
  blind or buried vias, with test access side, pad sizes, hole size and plating, mid-point flags and
  net names (with the long-name alias table). Command `export.ipcd356`.
- Tests: req_out_039_ipcd356_has_access_side_pad_sizes_vias_and_midpoints (record-by-record
  comparison with KiCad's file on corpus boards, order-insensitive);
  ipcd356_fixed_columns_are_exact.
- Review focus: Fixed-column layout exact; net-name truncation is collision-free; units header
  matches the data.

#### T4.040 GenCAD 1.4 export [S]
- Requirements: REQ_OUT_040, REQ_LIB_174
- Architecture: ARCH_OUT_004, ARCH_IO_008
- Depends on: T4.001
- Files: crates/ticad-fab/src/gencad.rs (new); crates/ticad-fab/tests/gencad.rs (new)
- Do: GenCAD 1.4 writer from `FabModel` (HEADER, BOARD, PADS, PADSTACKS, SHAPES, COMPONENTS,
  DEVICES, SIGNALS, TRACKS, ROUTES) with the settings unique pin names, flipped bottom-side
  footprints and use of the drill origin. Command `export.gencad`.
- Tests: req_out_040_gencad_options_unique_pins_flipped_bottom_drill_origin (each option changes
  exactly the expected sections); req_lib_174_gencad_export_matches_kicad_counts (shapes,
  components, signals on corpus boards).
- Review focus: Section order and keywords per the 1.4 specification; coordinates in the stated
  units; deterministic.

#### T4.041 GDSII export for electromagnetic simulation [S]
- Requirements: REQ_OUT_191
- Architecture: ARCH_OUT_004, ARCH_SIG_005
- Depends on: T4.001
- Files: crates/ticad-fab/src/gdsii.rs (new); crates/ticad-fab/tests/gdsii.rs (new)
- Do: GDSII stream writer from `FabModel`: copper, via and board-outline geometry as boundaries, one
  GDSII layer per board layer (vias on a layer per span), database unit 1 nm, with a layer map text
  file giving the stack heights. Command `export.gdsii`.
- Tests: req_out_191_gdsii_one_layer_per_board_layer_with_copper_vias_outline (file read back by the
  test's reader: polygon area per layer equals the board's copper area within 0.01 %).
- Review focus: Polygons with holes are cut correctly (no self-overlap); record length limits
  respected; exact nanometre coordinates.

#### T4.042 PDF plotter with searchable text [M]
- Requirements: REQ_OUT_044, REQ_OUT_045
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/pdf.rs (new); crates/ticad-plot/tests/pdf.rs (new)
- Do: A `Plotter` writing vector PDF: one file per layer or one multi-page file by option, page size
  from the drawing sheet or the board extents, layers as optional content groups, and text emitted
  as PDF text in an embedded font with the stroke-font outline drawn over it where the look must
  match, so that text stays searchable and selectable. Written directly (no external tool).
- Tests: req_out_044_pdf_one_file_per_layer_or_one_multipage_file (page and file counts; rasterised
  pages match the canvas rendering of the same layers within tolerance);
  req_out_045_pdf_text_is_searchable (text extraction finds every reference designator and value at
  the right place); pdf_is_deterministic (no timestamp unless set by metadata).
- Review focus: Valid PDF (checked with a validator in the test); fonts subset and embedded; file
  size on the largest reference board reasonable (streams compressed); bytes stable.

#### T4.043 SVG plotter [S]
- Requirements: REQ_OUT_050
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/svg.rs (new); crates/ticad-plot/tests/svg.rs (new)
- Do: A `Plotter` writing SVG with a user-selected coordinate precision and the option to fit the
  page to the board (view box equal to the board extents) or keep the sheet; layers as groups with
  ids; text as text elements with a stroke fallback option.
- Tests: req_out_050_svg_precision_and_fit_page_to_board (number of decimals as set; view box equals
  board extents when fitted; rasterised result matches the canvas rendering).
- Review focus: Well-formed XML with escaped text; no scripts or external references in the output.

#### T4.044 DXF plotter [S]
- Requirements: REQ_OUT_051
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/dxf.rs (new); crates/ticad-plot/tests/dxf.rs (new)
- Do: A `Plotter` writing DXF (R2000 text form): a board-layer to DXF-layer mapping with names and
  colours, units millimetre or inch, outline or filled mode for tracks and pads, and polygon mode
  (zones as closed polylines or hatches).
- Tests: req_out_051_dxf_layer_mapping_units_outline_or_filled_and_polygon_mode (each option checked
  by reading the file back with the graphics importer of ARCH_IO_004; outline round trip returns the
  same board outline).
- Review focus: Arcs stay arcs (not segments) where the format allows; header units variable agrees
  with the data.

#### T4.045 PostScript and HPGL plotters [S]
- Requirements: REQ_OUT_053
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/ps.rs (new); crates/ticad-plot/src/hpgl.rs (new);
  crates/ticad-plot/tests/legacy.rs (new)
- Do: Two `Plotter` implementations: PostScript (level 2, with document structuring comments and
  pages) and HPGL (pen plotting with pen number and pen diameter options, fills as hatched strokes).
- Tests: req_out_053_postscript_and_hpgl_plot_files (PostScript rasterised with Ghostscript where
  installed matches the canvas rendering, otherwise structure-checked; HPGL command stream
  interpreted by the test covers every track end point).
- Review focus: No dependence on Ghostscript at run time; pen-up and pen-down sequences minimal and
  deterministic.

#### T4.046 Plot scale, mirroring, corrections and line width [S]
- Requirements: REQ_OUT_054, REQ_OUT_055, REQ_OUT_056, REQ_OUT_057
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/transform.rs (new); crates/ticad-plot/tests/transform.rs (new)
- Do: Plot options applied between traversal and plotter, so every format gets them: scale 1:1, fit
  to page or a custom value; mirroring; independent X and Y scale corrections; and a line-width
  adjustment added to every stroke width (with a floor at a hairline).
- Tests: req_out_054_plot_scale_one_to_one_fit_and_custom; req_out_055_plot_mirror;
  req_out_056_plot_xy_scale_correction; req_out_057_plot_line_width_adjustment (each on the
  recording plotter: coordinates and widths equal the expected transform of the unmodified plot).
- Review focus: Mirroring keeps text readable or mirrors it as the option says, consistently in all
  formats; corrections applied in integer arithmetic before format rounding.

#### T4.047 Drill marks, content filters and sketch mode [S]
- Requirements: REQ_OUT_058, REQ_OUT_059, REQ_OUT_060
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/filter.rs (new); crates/ticad-plot/tests/filter.rs (new)
- Do: Plot options: holes shown as no mark, a small mark or actual size; include or exclude
  reference designators, values, other footprint text, pad numbers and the drawing sheet frame per
  plot; and sketch mode, which draws pad outlines instead of filled shapes on fabrication layers.
- Tests: req_out_058_drill_marks_none_small_actual; req_out_059_content_filters_per_plot (each of
  the five switches removes exactly its objects); req_out_060_sketch_mode_draws_pad_outlines (all on
  the recording plotter).
- Review focus: Filters select by object role from the model, not by text content; defaults
  reproduce the unfiltered plot.

#### T4.048 Colour modes, background and not-fitted display in plots [S]
- Requirements: REQ_OUT_061, REQ_OUT_062, REQ_OUT_080
- Architecture: ARCH_OUT_005
- Depends on: T4.002
- Files: crates/ticad-plot/src/style.rs (new); crates/ticad-plot/tests/style.rs (new)
- Do: Plot options: colour from a named colour theme, from the physical colours of the layer stack
  (mask, silkscreen, finish), or black and white; a background colour; and do-not-populate
  components of the chosen variant drawn hidden, sketched or crossed out on assembly and fabrication
  plots.
- Tests: req_out_061_plot_colour_theme_stack_colours_or_monochrome;
  req_out_062_plot_background_colour; req_out_080_dnp_hidden_sketched_or_crossed_out (variant with
  two not-fitted parts, each mode checked on the recording plotter and in an SVG-independent
  raster).
- Review focus: Colours come from Appearance and the stack, no literals; monochrome output stays
  legible (nothing carried by colour alone, UIG-133).

#### T4.049 Drawing editor: sheets on the canvas [M]
- Requirements: REQ_OUT_092
- Architecture: ARCH_OUT_007
- Depends on: T4.003
- Files: crates/ticad-ui/src/drawing_doc.rs (new); crates/ticad-doc/src/commands.rs (new);
  crates/ticad-ui/tests/drawing_editor.rs (new)
- Do: Open a drawing as a document tab on the standard canvas with the same tools, selection,
  properties, undo and commands as a board. Commands `drawing.new`, `drawing.add_sheet`,
  `drawing.remove_sheet`, `drawing.rename_sheet`, `drawing.goto_sheet`, `drawing.place_view`; a
  Sheets list panel; File menu entries. Fabrication and assembly drawing templates are user files,
  not built in.
- Tests: req_out_092_multi_sheet_drawing_editor (UI test: create a drawing with three sheets, place
  a view and a text on sheet 2, switch sheets, undo, save, reopen);
  drawing_commands_identical_through_registry_tl_and_mcp.
- Review focus: UIG-016 (document tabs), UIG-019..021 (Sheets panel), UIG-063 (every command in the
  registry), UIG-103 (empty drawing placeholder); no board-only assumptions broken in shared tools.

#### T4.050 Drawing text, graphics, images and DXF import [S]
- Requirements: REQ_OUT_124, REQ_OUT_125
- Architecture: ARCH_OUT_007
- Depends on: T4.003
- Files: crates/ticad-doc/src/graphics.rs (new); crates/ticad-doc/tests/graphics.rs (new)
- Do: Text boxes, lines, shapes and images on drawing sheets, using the annotation object types of
  ARCH_MODEL_006 and the reference-image object, placed with the existing graphic tools; and
  `drawing.import_dxf FILE [scale=] [layer map]`, which runs the graphics importer of ARCH_IO_004
  into the current sheet as one commit.
- Tests: req_out_124_text_boxes_lines_shapes_and_images_on_drawings (place one of each, save,
  reload, plot on the recording plotter); req_out_125_dxf_import_into_drawing (a DXF with lines,
  arcs and text arrives as editable objects; one undo step).
- Review focus: Images are embedded or project-relative by user choice, never absolute paths; reuses
  the importer rather than a second DXF reader.

#### T4.051 Board fabrication view and detail views [M]
- Requirements: REQ_OUT_095, REQ_OUT_099
- Architecture: ARCH_OUT_007
- Depends on: T4.002, T4.003
- Files: crates/ticad-doc/src/view.rs (new); crates/ticad-doc/src/view_render.rs (new);
  crates/ticad-doc/tests/views.rs (new)
- Do: Resolve a `ViewRef` against a board snapshot through the plot traversal: the scaled
  fabrication view (outline, cut-outs, holes with drill symbols, selected layers) and enlarged
  detail views of a selected region with a border, a label and a marker on the parent view. Views
  render on the canvas through the same path as they plot. Commands `drawing.place_board_view`,
  `drawing.place_detail_view`.
- Tests: req_out_095_scaled_fabrication_view_with_outline_cutouts_holes_layers (view at 2:1:
  measured outline is twice the board's; hole count equals the drill table's);
  req_out_099_detail_view_of_region_enlarged_and_labelled; view_follows_board_change.
- Review focus: View is a reference rendered through the plot back-end, no copied geometry;
  dimensions placed on a view measure board units, not sheet units; rendering is tiled work off the
  UI thread.

#### T4.052 Drawing tables: sourced tables, layer stack table, user tables [S]
- Requirements: REQ_OUT_120, REQ_OUT_122
- Architecture: ARCH_OUT_007
- Depends on: T4.003
- Files: crates/ticad-doc/src/table.rs (new); crates/ticad-doc/tests/tables.rs (new)
- Do: Tables on drawings built on the table object of ARCH_MODEL_006 with a `source`: a report kind
  (regenerated on update) or none (user content). Implement the layer stack table (layer name, type,
  material, thickness, Dk, Df, copper weight, finish) and user tables with free cells, merged cells
  and column widths. Commands `drawing.place_table KIND`, `table.set_cell`.
- Tests: req_out_120_layer_stack_table_columns_and_auto_update (change a dielectric thickness,
  update: the cell changes); req_out_122_user_table_with_user_content_survives_update.
- Review focus: Sourced tables are never hand-edited silently (edits to generated cells are refused
  with a reason); column formatting per UIG-124..126.

#### T4.053 Drawing sheet fields and revision history block [S]
- Requirements: REQ_OUT_116, REQ_OUT_117
- Architecture: ARCH_OUT_007
- Depends on: T4.003, T4.006
- Files: crates/ticad-doc/src/sheet.rs (new); crates/ticad-doc/tests/sheet_fields.rs (new)
- Do: The drawing sheet (frame, zones, title block, logos) as a reusable object referenced by
  drawings, with text fields resolved from project and board variables (`${REVISION}`, title, date,
  sheet number and count, variant, any user variable), and a revision history block filled from the
  project's revision entries, newest first, with a row limit.
- Tests: req_out_116_sheet_fields_resolve_project_and_board_variables_including_revision;
  req_out_117_revision_history_block_filled_from_project_revisions (add an entry, update: a new row
  appears).
- Review focus: Unresolved variables are shown and reported, not blanked; one resolver shared with
  output path templates.

#### T4.054 Numbered notes, note templates and fabrication parameters [S]
- Requirements: REQ_OUT_118, REQ_OUT_119, REQ_OUT_183
- Architecture: ARCH_OUT_007
- Depends on: T4.003
- Files: crates/ticad-doc/src/notes.rs (new); crates/ticad-doc/tests/notes.rs (new)
- Do: Numbered note lists on drawings (add, remove, reorder, renumber, stable note identifiers);
  notes generated from user-defined template files whose placeholders are filled from board data
  (material, thickness, finish, class, copper weights, minimum track and space, impedance control);
  and a fabrication-parameters block showing the parameters of ARCH_MODEL_002.
- Tests: req_out_118_numbered_note_list_renumbers_and_keeps_identity;
  req_out_119_notes_from_template_filled_with_board_data;
  req_out_183_fabrication_parameters_shown_on_drawing (change the surface finish, update: note and
  block change).
- Review focus: No note text built into ticad: templates are user files; placeholders use the common
  variable resolver.

#### T4.055 Linked panel updates [S]
- Requirements: REQ_OUT_131
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_link.rs (new); crates/ticad-doc/tests/panel_link.rs (new)
- Do: Each instance records the content hash of its source board; a panel shows a message bar when a
  source has changed and `panel.update` re-reads the instances, keeping transforms and panel-only
  items. File-watch driven when the panel is open.
- Tests: req_out_131_panel_instances_update_when_source_board_changes (move a footprint in the
  source, update: every instance shows it; panel-only items untouched).
- Review focus: UIG-113 (message bar, not a dialog); update is one undoable commit; missing source
  reported with the path.

#### T4.056 Panel rails, fiducials and tooling holes [S]
- Requirements: REQ_OUT_132, REQ_OUT_137, REQ_OUT_138
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_rails.rs (new); crates/ticad-doc/tests/panel_rails.rs (new)
- Do: Panel-only items: rails of user-defined width on the sides the user selects (or a full frame),
  global fiducials on rails at user-defined positions (copper and mask opening sizes as parameters),
  and tooling holes on rails at user-defined positions and diameter. Commands `panel.rails`,
  `panel.add_fiducial`, `panel.add_tooling_hole`.
- Tests: req_out_132_rails_of_set_width_on_selected_sides;
  req_out_137_global_fiducials_on_rails_at_positions;
  req_out_138_tooling_holes_on_rails_at_positions (all checked on the flattened board).
- Review focus: Items outside a rail are refused with a reason; flattened fiducials and holes are
  ordinary pads and holes.

#### T4.057 Breakaway tabs and mouse bites [S]
- Requirements: REQ_OUT_133
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_tabs.rs (new); crates/ticad-doc/tests/panel_tabs.rs (new)
- Do: Generate breakaway tabs between boards and between boards and rails: tab width, count or pitch
  along each edge, manual tab positions, and perforation (mouse-bite) holes of user-defined size and
  pitch, inset by a parameter. `panel.tabs` regenerates; manual tabs are kept.
- Tests: req_out_133_tabs_with_perforation_holes_of_set_width_size_and_pitch (tab count, widths and
  hole positions on a 2 x 2 panel).
- Review focus: Tabs avoid corners and each other; perforation holes are non-plated holes in the
  flattened board; regenerate is deterministic.

#### T4.058 Panel routing channel and mill path [S]
- Requirements: REQ_OUT_136
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_route.rs (new); crates/ticad-doc/tests/panel_route.rs (new)
- Do: Compute the routing channel between boards for a user-defined tool diameter and the mill path
  along it (the board outlines offset by the tool radius, interrupted at tabs supplied as intervals
  by the caller), written to the outline and route layers of the flattened board.
- Tests: req_out_136_routing_channel_and_mill_path_for_tool_diameter (channel width equals the tool
  diameter; path leaves the given tab intervals uncut; inner corners have the tool radius).
- Review focus: Uses the geometry kernel's offset (ARCH_GEOM_001); spacing smaller than the tool is
  an error naming the pair of instances.

#### T4.059 V-score lines and output layer [S]
- Requirements: REQ_OUT_134, REQ_OUT_135
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_vscore.rs (new); crates/ticad-doc/tests/panel_vscore.rs (new)
- Do: V-score lines as panel-only items running edge to edge of the panel, horizontal or vertical,
  with depth (or remaining web) and angle shown as annotations; `panel.vscore` places them along
  instance edges or at a coordinate. Flattening writes them to a dedicated V-score layer that the
  Gerber generator outputs as its own file.
- Tests: req_out_134_vscore_lines_edge_to_edge_with_depth_and_angle;
  req_out_135_vscore_lines_on_dedicated_output_layer (Gerber file with the V-score function holds
  exactly the lines).
- Review focus: A score line that does not span the panel is refused; layer function comes from the
  model, not a naming convention.

#### T4.060 Panel labels with date and serial fields [S]
- Requirements: REQ_OUT_139
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_labels.rs (new); crates/ticad-doc/tests/panel_labels.rs (new)
- Do: Panel label items on rails: text with fields for date, panel name, revision and a serial
  number placeholder (resolved at output time, with a start value and increment for a batch of
  outputs), on silkscreen or copper, optionally as a barcode object of ARCH_MODEL_006.
- Tests: req_out_139_panel_labels_with_date_and_serial_fields (output run twice with serial 7 and 8
  gives labels 7 and 8; date from the job's clock).
- Review focus: The date comes from the job context so that outputs stay reproducible; fields use
  the common resolver.

#### T4.061 Impedance test coupons on panels [S]
- Requirements: REQ_OUT_140
- Architecture: ARCH_OUT_008
- Depends on: T4.004
- Files: crates/ticad-doc/src/panel_coupons.rs (new); crates/ticad-doc/tests/panel_coupons.rs (new)
- Do: `panel.add_coupon`: generate an impedance test coupon on a rail for each controlled-impedance
  structure the user picks from the board's impedance profiles (ARCH_SIG_001): single-ended or
  differential trace of the profile's width and gap on its layer with its reference planes, probe
  pads and a label.
- Tests: req_out_140_impedance_coupon_generated_from_board_profile (coupon trace width, gap, layer
  and reference layers equal the profile; flattened panel passes DRC).
- Review focus: Geometry comes from the profile, not re-entered; coupon is a generated group
  (ARCH_MODEL_007) that regenerates when the profile changes.

#### T4.062 Output job runner with per-output status [M]
- Requirements: REQ_OUT_152, REQ_OUT_153
- Architecture: ARCH_OUT_009
- Depends on: T4.005
- Files: crates/ticad-project/src/job_run.rs (new); crates/ticad-project/tests/job_run.rs (new)
- Do: `run_job(job, &JobCtx) -> Vec<StepResult>`: run all steps in order as one background job
  (ARCH_CORE_004) on one snapshot per data source, each generator writing through an `OutputSink`
  into the output directory; refill out-of-date zones first as the framework prescribes; record for
  each written file the board revision and a checksum (`outputs.lock` in the output folder). Each
  step reports success or failure with its message and files; one failing generator does not hide
  the others' results. Command `job.run NAME`.
- Tests: req_out_152_one_action_generates_all_outputs_of_a_job (job with Gerber, drill, placement
  and BOM on a corpus board: `job.run` writes them all, identical to the single exports);
  req_out_153_success_or_failure_reported_per_output (one step given a bad parameter fails, the rest
  succeed and say so); job_run_is_cancellable_and_leaves_no_partial_files.
- Review focus: Progress and cancel through the job system (UIG-110); files written to a temporary
  name and renamed; outputs identical to stand-alone generator runs; deterministic record file.

#### T4.063 Output path and name templates [S]
- Requirements: REQ_OUT_147
- Architecture: ARCH_OUT_009
- Depends on: T4.005
- Files: crates/ticad-project/src/job_template.rs (new)
- Do: Path and file-name templates for jobs and steps with the placeholders project name, revision,
  variant, date (with a format), layer and board title, plus any project variable, resolved by the
  common variable resolver; invalid file-name characters are replaced; a resolved path may not leave
  the project's output root unless the job says so.
- Tests: req_out_147_output_paths_from_template_with_project_revision_variant_date_layer_title;
  template_rejects_path_escape; template_unknown_placeholder_is_an_error.
- Review focus: Date comes from the job context (reproducible runs); no silent overwrite of two
  outputs that resolve to one name.

#### T4.064 Output job import from another project [S]
- Requirements: REQ_OUT_146
- Architecture: ARCH_OUT_009
- Depends on: T4.005
- Files: crates/ticad-project/src/job_import.rs (new)
- Do: `job.import FILE [as NAME]`: copy a job definition from another project into this one,
  re-validating every step against this board (layers, variants and generators that do not exist are
  listed and the step is kept disabled, not dropped).
- Tests: req_out_146_import_job_from_another_project (job from a 4-layer project imported into a
  2-layer one: steps kept, missing layers reported).
- Review focus: The source project is not modified; relative paths are re-based; UIG-114 for the
  report wording.

#### T4.065 Per-job setting override [S]
- Requirements: REQ_OUT_163
- Architecture: ARCH_OUT_009
- Depends on: T4.005
- Files: crates/ticad-project/src/job_settings.rs (new)
- Do: Each job step either uses the output settings stored with the board (the generator's saved
  preset) or overrides chosen keys with its own values; resolution is board settings, then job-level
  overrides, then step overrides, and `job.explain STEP` prints the effective settings with the
  origin of each.
- Tests: req_out_163_job_uses_board_settings_or_overrides_them (same job run with and without an
  override of Gerber precision gives the two expected files; board settings unchanged).
- Review focus: Override never writes back into the board's settings; explain output is complete.

#### T4.066 Project archive [S]
- Requirements: REQ_OUT_177
- Architecture: ARCH_IO_002, ARCH_OUT_009
- Depends on: T4.006
- Files: crates/ticad-project/src/archive.rs (new); crates/ticad-project/tests/archive.rs (new)
- Do: `project.archive FILE`: write the project with its boards, the footprints and 3D models the
  boards use (collected from libraries into a project-local library), drawing sheets, drawings,
  panels, jobs, rules and settings into one zip file whose name may use the revision;
  `project.unarchive` opens it elsewhere with paths re-based.
- Tests: req_out_177_archive_holds_project_footprints_models_sheets_settings (unpack on a path with
  no libraries configured: the board opens with no missing footprint or model).
- Review focus: Deterministic archive (sorted entries, fixed timestamps); no user preferences or
  credentials included; unpacking rejects paths that leave the target directory.

#### T4.067 Fabrication data viewer [M]
- Requirements: REQ_OUT_164
- Architecture: ARCH_OUT_010
- Depends on: T4.023
- Files: crates/ticad-ui/src/fab_viewer.rs (new); crates/ticad-fab/src/viewer_doc.rs (new);
  crates/ticad-ui/tests/fab_viewer.rs (new)
- Do: `fabview.open FILES|DIR`: load Gerber (X1, X2, X3), Excellon and job files as a read-only
  viewer document of graphics on the standard canvas, one layer per file, ordered and coloured from
  the job file or the X2 file function, with the layer panel's visibility toggles. Navigation and
  layer control are the canvas's own.
- Tests: req_out_164_viewer_displays_gerber_excellon_job_files_with_layer_toggles (UI test: open
  ticad's own output for a corpus board and a KiCad-written set, toggle a layer, compare screenshots
  with the rasteriser).
- Review focus: UIG-016 (document tab), UIG-111 (load progress on the canvas area); parsing is a
  job; the document refuses edits with a reason (UIG-067).

#### T4.068 Output comparison with the board [M]
- Requirements: REQ_OUT_168
- Architecture: ARCH_OUT_010
- Depends on: T4.023
- Files: crates/ticad-fab/src/compare.rs (new); crates/ticad-fab/tests/compare.rs (new)
- Do: `compare(outputs, snapshot) -> Vec<Difference>`: for each generated layer file, compare its
  geometry with the board's layer geometry (polygon symmetric difference above a tolerance, as
  regions with location and area), drill hits and sizes with the board's holes, and X2 net
  attributes with the board's connectivity. Command `output.compare DIR` printing a difference
  report; differences can be shown as markers.
- Tests: req_out_168_compare_fabrication_data_with_board_reports_differences (fresh outputs: none;
  after moving a track without regenerating: the difference is at the track, on its layer; a deleted
  drill hit is reported).
- Review focus: Exact geometry, not a raster, so small differences are not lost; tiled and parallel
  with identical results at every thread count; tolerance is a stated parameter.

#### T4.069 Gerber and Excellon conversion to board objects [S]
- Requirements: REQ_OUT_043
- Architecture: ARCH_OUT_010, ARCH_IO_003
- Depends on: T4.023
- Files: crates/ticad-fab/src/to_board.rs (new); crates/ticad-fab/tests/to_board.rs (new)
- Do: `import.gerber FILES [layer map]`: convert parsed layers to board objects on mapped layers:
  draws to track segments and arcs or graphic lines, flashes to pads or graphic shapes, regions to
  polygons or zones, drill hits to holes or vias; as one commit into the open board or a new one.
- Tests: req_out_043_gerber_and_excellon_imported_as_board_objects (ticad's own output imported
  back: object counts and copper area per layer equal the source board's).
- Review focus: Layer mapping uses the common layer-map type; apertures with macros become polygons,
  not dropped; one undo step.

#### T4.070 IPC-2581 reader and layer stack import [M]
- Requirements: REQ_LIB_177
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/ipc2581.rs (new);
  crates/ticad-interop/tests/ipc2581_read.rs (new)
- Do: An IPC-2581 (revisions B and C) reader to an intermediate model of layers, stack, features,
  drills, components and nets. `import.stack FILE` applies the stack-up (layer order, type,
  material, thickness, Dk, Df, copper weight) to the open board as one commit, mapping layers by
  function and name; the full board reconstruction uses the same reader later.
- Tests: req_lib_177_layer_stack_import_from_ipc2581 (stack written by a different tool's sample
  file and by KiCad: the board's stack equals it, one undo step);
  ipc2581_reader_never_panics_on_malformed_xml.
- Review focus: XML entity expansion disabled; unknown elements reported in the ImportReport; units
  converted exactly.

#### T4.071 ODB++ reader [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/odb.rs (new); crates/ticad-interop/tests/odb_read.rs (new)
- Do: A reader for ODB++ jobs (directory or archive): matrix, step profile, layer features with
  symbols and attributes, drill tools, components, eda nets and packages, to the same intermediate
  model as the IPC-2581 reader.
- Tests: odb_reader_reads_kicad_written_job (layer, feature, component and net counts);
  odb_reader_reads_archive_and_directory_identically; odb_reader_rejects_archive_path_escape.
- Review focus: Untrusted archives: no extraction outside a temporary directory, bounded sizes;
  standard symbol names fully covered or reported.

#### T4.072 Placement statistics and board utilisation [S]
- Requirements: REQ_BRD_138, REQ_BRD_139
- Architecture: ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/placement.rs (new)
- Do: Two reports: component counts by type (SMD, THT, other) and side with the numbers of placed
  and unplaced components (unplaced meaning outside the board outline or flagged unplaced), and the
  board area with the share covered by component area (courtyard union per side).
- Tests: req_brd_138_component_counts_by_type_and_side_placed_and_unplaced;
  req_brd_139_board_area_and_component_area_share (hand-computed small board; union counts
  overlapping courtyards once).
- Review focus: Area by exact polygon union; same rows in text, CSV and table.

#### T4.073 Copper coverage report [S]
- Requirements: REQ_RTE_148
- Architecture: ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/copper.rs (new)
- Do: Copper coverage per copper layer: copper area (tracks, pads, filled zones, minus holes), share
  of the board area, and the balance figure for each symmetric layer pair of the stack.
- Tests: req_rte_148_copper_coverage_per_layer (board with a full plane and a sparse layer: figures
  equal an independent rasterised estimate within 0.5 %).
- Review focus: Needs filled zones: the report refills or says fills are out of date; parallel per
  layer, identical at every thread count.

#### T4.074 Component report [S]
- Requirements: REQ_OUT_083
- Architecture: ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/components.rs (new)
- Do: A human-readable component report: for each component its footprint, position, rotation, side,
  attributes (type, exclusions, not fitted) and its pads with number, net, shape, size, layers and
  position. Extends the engine's existing `footprints` listing rather than duplicating it.
- Tests: req_out_083_component_report_lists_footprint_position_rotation_side_pads_attributes
  (compared with KiCad's footprint report on a corpus board for positions and pad counts).
- Review focus: Natural sort of references (existing `natural_key`); units and precision per
  UIG-126.

#### T4.075 Layer stack table export and layer stack report [S]
- Requirements: REQ_BRD_050, REQ_OUT_179
- Architecture: ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/stack.rs (new)
- Do: The layer stack as report rows (layer, type, material, thickness, Dk, Df, copper weight,
  finish, impedance requirements on the layer): exported as CSV, as text, and copied to the
  clipboard as tab-separated text by `stack.copy_table`. The same rows feed the drawing's stack
  table.
- Tests: req_brd_050_layer_stack_table_as_csv_and_clipboard;
  req_out_179_layer_stack_report_text_and_csv_with_impedance_requirements.
- Review focus: One row source shared with the drawing table; clipboard through the platform layer
  (ARCH_PLAT_001) so headless runs work.

#### T4.076 Controlled impedance report [S]
- Requirements: REQ_OUT_180
- Architecture: ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/impedance.rs (new)
- Do: A report of controlled-impedance requirements per layer from the board's impedance profiles
  and rules (ARCH_SIG_001): structure type, target impedance, track width and gap, reference planes
  and tolerance, with the nets or classes that use each.
- Tests: req_out_180_impedance_report_per_layer_target_geometry_reference_tolerance (board with a 50
  ohm single-ended and a 100 ohm differential profile on two layers).
- Review focus: Values are the stored requirements, not recomputed ones; rows shared with the
  drawing impedance table.

#### T4.077 Query-based reports [S]
- Requirements: REQ_RUL_185
- Architecture: ARCH_QUERY_001, ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-fab/src/report/query.rs (new)
- Do: `report.query QUERY [columns=] [file=]`: run a user-defined query of the query language
  (ARCH_QUERY_001) over the board and export the matching objects as CSV with the chosen properties
  as columns (default: the kind's key properties from the property table). Saved queries can be job
  steps.
- Tests: req_rul_185_user_query_exported_as_csv ("vias with drill < 0.3 mm on net class Power": rows
  equal the expected vias, columns as chosen).
- Review focus: CSV quoting as in the existing template outputs; query errors point at the offending
  token.

#### T4.078 Scripted reports [S]
- Requirements: REQ_RUL_186
- Architecture: ARCH_API_005, ARCH_OUT_012
- Depends on: T4.019
- Files: crates/ticad-script/src/report.rs (new); crates/ticad-script/tests/report.rs (new)
- Do: `report.script FILE [file=]`: run a user Python script (embedded interpreter of ARCH_API_005)
  that returns rows through `ticad.report(columns, rows)`, on a script thread against a snapshot,
  and export them as CSV; registered scripted reports appear as report kinds and as job steps.
- Tests: req_rul_186_user_script_exported_as_csv (script listing nets with their via counts: CSV
  equals the expected rows); scripted_report_is_cancellable; scripted_report_cannot_modify_board.
- Review focus: Runs on a script thread, never UI or worker pool; read-only snapshot; a script error
  is reported with its traceback.

#### T4.079 Eagle board importer [M]
- Requirements: REQ_LIB_169, REQ_LIB_172
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/eagle.rs (new); crates/ticad-interop/tests/import_eagle.rs
  (new); corpus/import/eagle/ (sample files with compatible licences)
- Do: Importer for Eagle XML boards (.brd): layer stack and layers, outline, packages to footprints
  with pads, signals to nets with wires, vias and polygons to tracks, vias and zones, texts, and
  design rules and net classes translated where ticad has an equivalent (clearances, widths, drill,
  via sizes); everything else goes to the ImportReport. Packages are read by the stage 3 Eagle
  library parser (`ticad-interop/src/lib_eagle.rs`): this task adds the board-level elements and
  calls that parser for the embedded library, with no second package parser.
- Tests: req_lib_169_eagle_board_import (sample boards: component, pad, net, track and via counts
  equal KiCad's import of the same file; imported board passes the integrity check);
  req_lib_172_eagle_rules_and_net_classes_translated.
- Review focus: Built through the public model and rule types only; untrusted XML (no entity
  expansion, no panic); nothing dropped without a report entry.

#### T4.080 PADS ASCII board importer [M]
- Requirements: REQ_LIB_169, REQ_LIB_172
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/pads.rs (new); crates/ticad-interop/tests/import_pads.rs
  (new); corpus/import/pads/
- Do: Importer for PADS ASCII PCB files: header and units, layer definitions and stack, board
  outline, part decals to footprints, parts, nets and routes with vias, copper pours to zones, text,
  and net classes and clearance and width rules translated where equivalent. Part decals are read by
  the stage 3 PADS decal parser (`ticad-interop/src/lib_pads.rs`); only the board sections are new
  here.
- Tests: req_lib_169_pads_ascii_board_import (sample boards: counts equal the reference figures
  stored with each sample; integrity check passes);
  req_lib_172_pads_rules_and_net_classes_translated.
- Review focus: Unit systems (mils, metric, basic) exact; version differences of the ASCII format
  handled or reported with the section and line.

#### T4.081 EasyEDA file importer [M]
- Requirements: REQ_LIB_169, REQ_LIB_172
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/easyeda.rs (new);
  crates/ticad-interop/tests/import_easyeda.rs (new); corpus/import/easyeda/
- Do: Importer for EasyEDA board files saved on disk (the JSON document of the standard edition and
  the project archive of the professional edition): layers and stack, outline, footprints with pads,
  tracks, arcs, vias, copper areas, text, and design rules where equivalent.
- Tests: req_lib_169_easyeda_file_import (sample files: counts equal KiCad's import of the same
  files; integrity check passes); req_lib_172_easyeda_rules_translated;
  easyeda_importer_makes_no_network_request (run with networking denied).
- Review focus: Files on disk only: no download, no web API, no part lookup by identifier; untrusted
  JSON and archive handling.

#### T4.082 Altium board file reader, binary and ASCII [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_003
- Depends on: none
- Files: crates/ticad-interop/src/cfb.rs (exists, empty: fill it);
  crates/ticad-interop/src/import/altium/mod.rs, records.rs, binary.rs, ascii.rs (new);
  crates/ticad-interop/tests/altium_records.rs (new); corpus/import/altium/ (exists: sample files
  and PROVENANCE.md)
- Do: A small Compound File Binary (OLE2) reader in `cfb.rs` (header, FAT, mini FAT, directory,
  stream by path; every length and sector index checked). Decode an Altium .PcbDoc into typed
  records: the property-text streams (`|KEY=VALUE|...` records: Board6, Classes6, Nets6,
  Components6, Polygons6, Rules6, Dimensions6 and the like) and the binary primitive streams (Pads6,
  Vias6, Tracks6, Arcs6, Fills6, Regions6, ShapeBasedRegions6, Texts6, ComponentBodies6). Also read
  the ASCII PcbDoc form, which carries the same records as text, one record per line, into the same
  typed records, so both forms decode identically. Keep every property of a record (including ones
  ticad does not use) in an ordered key/value list on the record, so an exporter can write them
  back. Altium units (1/10000 mil) are converted to nm exactly once, in one place. The decoders for
  primitives are public so the stage 3 PcbLib reader (T3.102) reuses them. No mapping to a board
  yet.
- Tests: altium_reader_decodes_all_streams_of_sample_boards (record counts per stream equal reference
  figures from KiCad's importer on the same files); altium_binary_and_ascii_forms_decode_alike (each
  sample saved by Altium as ASCII gives the same records as its binary form);
  altium_reader_reports_unknown_record_types; altium_reader_never_panics_on_truncated_file (every
  prefix length of a sample).
- Review focus: Untrusted binary input: every length checked, bounded allocation, no panics; no
  proprietary library linked; unit conversion exact and in one place.
#### T4.083 Allegro board file reader [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-interop/src/import/allegro/reader.rs (new);
  crates/ticad-interop/src/import/allegro/records.rs (new);
  crates/ticad-interop/tests/allegro_records.rs (new); corpus/import/allegro/
- Do: Read Allegro board data into typed records: the binary .brd of the versions for which the
  block layout is publicly documented (as read by KiCad's importer), and the ASCII extract form for
  other versions; layers and stack, padstacks, symbols, nets, clines, vias, shapes, text and
  constraints. No mapping to a board yet. Padstacks and package symbols in the ASCII extract form
  are read by the stage 3 Allegro library parser (`ticad-interop/src/lib_allegro.rs`); this task
  adds the board-level records and the binary block reader.
- Tests: allegro_reader_decodes_sample_boards (object counts per kind equal reference figures);
  allegro_reader_reports_unsupported_version_clearly; allegro_reader_never_panics_on_truncated_file.
- Review focus: Version detection first and explicit; unsupported versions say which export to use
  instead; bounded allocation.

#### T4.084 Layer mapping dialog on import [S]
- Requirements: REQ_LIB_171
- Architecture: ARCH_IO_003
- Depends on: T4.016
- Files: crates/ticad-ui/src/dialogs/import_board.rs (new); crates/ticad-ui/tests/import_dialog.rs
  (new)
- Do: The Import Board dialog: after the file is chosen and probed, a table of foreign layers with
  the auto-matched native layer in a drop-down per row, the choice to drop a layer, and a count of
  objects per layer; Import runs the importer as a job and then shows the translation report in a
  panel. The mapping can be saved and is the `map=` parameter of `import.board`.
- Tests: req_lib_171_layer_mapping_dialog_auto_matches_and_lets_user_remap_or_drop (UI test with the
  test importer: auto match shown, one layer remapped, one dropped, result as chosen).
- Review focus: UIG-090..092 (a decision before the command proceeds; verb title; one dialog only),
  UIG-100..102 (table), UIG-110 (job progress), UIG-120 ("Import Board…").

#### T4.085 Command-line import [S]
- Requirements: REQ_LIB_182
- Architecture: ARCH_API_007, ARCH_IO_003
- Depends on: T4.016
- Files: apps/ticad/src/import_cmd.rs (new); apps/ticad/src/main.rs (one match arm);
  apps/ticad/tests/import_cli.rs (new)
- Do: `ticad import FILE -o BOARD [--format F] [--map FILE|k=v,...] [--drop LAYER] [--report FILE]`:
  run any registered importer with every option of the dialog, write the board and the translation
  report, exit non-zero on failure. The options are generated from `ImportOptions`, so a new option
  appears in both places.
- Tests: req_lib_182_every_importer_runs_from_command_line_with_dialog_options (for each registered
  importer: the CLI result equals the result of `import.board` with the same options).
- Review focus: No display or GPU needed; test iterates the importer registry so later importers are
  covered without edits.

#### T4.086 SPECCTRA SES import [S]
- Requirements: REQ_RTE_152
- Architecture: ARCH_IO_008
- Depends on: T4.017
- Files: crates/ticad-interop/src/export/ses.rs (new); crates/ticad-interop/tests/ses.rs (new)
- Do: `import_ses(board, path) -> commit` and the command `import.ses FILE`: read the session file
  of an external autorouter (placement changes if any, wires and vias per net with their padstacks)
  and apply it as one commit, mapping names back through the same tables the DSN writer used.
- Tests: req_rte_152_ses_import_applies_routing_as_one_commit (DSN exported, a stored SES for it
  imported: nets connected, 0 new clearance violations, one undo removes it all; KiCad imports the
  same SES to the same track count).
- Review focus: Unknown nets or padstacks are reported, not guessed; existing locked routing
  untouched.

#### T4.087 3D models on footprints, and wire bonds in the scene [M]
- Requirements: REQ_LIB_114, REQ_LIB_115
- Architecture: ARCH_3D_002
- Depends on: T4.007, T4.008, T4.009
- Files: crates/ticad-3d/src/models.rs (new); crates/ticad-3d/src/wire_bond.rs (new);
  crates/ticad-3d/tests/models.rs (new)
- Do: Resolve each footprint's 3D model references (one or more per footprint; STEP, STPZ, IGES,
  WRL, X3D; library-relative or `${VAR}` paths through the project's path variables), load them
  through the kernel or the mesh loaders with a per-file cache, and add them to the scene with each
  reference's offset, rotation, scale, opacity and visibility. The model reference properties are in
  the property table, so the Properties panel edits them. The wire bond objects of stage 3 are added
  to the scene as swept round wires of their diameter and material colour along their loop profile,
  from the top of the die pad (at the die body's height) to the bond finger, with the bond's UUID so
  that selection is shared with the 2D view.
- Tests: req_lib_114_footprint_references_models_in_step_stpz_iges_wrl_x3d_by_relative_or_variable_path;
  req_lib_115_model_offset_rotation_scale_opacity_visibility (transform checked on the scene node's
  bounding box; invisible model absent); wire_bonds_drawn_as_loops_from_die_pad_to_bond_finger
  (scene nodes carry the bond UUIDs; loop apex at the profile's height; a moved die updates them).
- Review focus: Missing models are listed, not fatal; loading is parallel jobs; STEP and IGES need
  the `occt` feature and say so when absent; cache keyed by content.

#### T4.088 Interactive 3D view in the board view, on the 2D camera model [M]
- Requirements: REQ_LIB_120, REQ_BRD_017
- Architecture: ARCH_3D_001
- Depends on: T4.007
- Files: crates/ticad-3d/src/render.rs (new); crates/ticad-3d/src/camera.rs (new);
  crates/ticad-ui/src/view3d.rs (new); crates/ticad-ui/tests/view3d.rs (new)
- Do: Render `Scene3d` with the canvas's wgpu device in the board's own view area: the 3D view is a
  mode of the board view (and may also be opened as a second view or panel of the same board), not a
  separate window. Board body, copper, mask, silkscreen, paste and components are drawn with simple
  lit shading. `camera.rs` defines one camera model for both modes: a pose (target point on the
  board plane in board nanometres, distance, azimuth, elevation, roll) with a projection that blends
  orthographic and perspective. The 2D view transform of the canvas view controller (centre, scale,
  rotation, mirror) is exactly the pose looking straight down with the orthographic projection, in
  both directions (`Camera::from_view2d`, `Camera::to_view2d`), so going from 2D to 3D is a camera
  move and nothing else. Orbit, pan and zoom with the pointer and keyboard; preset views (top,
  bottom, front, back, left, right, isometric, fit); live update from change sets as the design
  changes. Commands `view3d.open`, `view3d.preset`, `view3d.orbit`, `view3d.zoom`, `view3d.fit`.
- Tests: req_lib_120_3d_view_renders_board_layers_components_with_orbit_pan_zoom_presets_and_live_update
  (headless on lavapipe: screenshots of presets compared with stored images; move a footprint, the
  next frame shows it moved); view3d_redraws_only_on_change;
  req_brd_017_disjoint_outlines_are_separate_bodies_in_drc_3d_view_and_fabrication_outputs (a board
  with two outlines: the 3D view shows two separate bodies with nothing between them; edge clearance
  is checked against each; both are in the outline Gerber and the IPC-2581 profile);
  camera_top_down_orthographic_equals_2d_view_transform (for random 2D views, including rotated and
  mirrored ones: every board point lands on the same pixel through the camera as through the 2D
  transform, and the conversion round-trips).
- Review focus: UIG-019/021 (panel rules), UIG-085 and UIG-088 (wheel and no Alt-drag), UIG-106/107
  (scene updates off the UI thread, input answered within budget), UIG-109 (no continuous redraw).

#### T4.089 Embedded 3D models [S]
- Requirements: REQ_LIB_113
- Architecture: ARCH_IO_001, ARCH_3D_002
- Depends on: T4.008, T4.009
- Files: crates/ticad-model/src/embedded.rs (new); crates/ticad-model/tests/embedded.rs (new)
- Do: `model.embed` and `model.unembed`: store a 3D model's file content in the library footprint or
  in the board file (compressed, base64 in an embedded-files section, with its name and hash)
  instead of a link, and resolve `embedded:NAME` references before the path variables. Identical
  content is stored once per file.
- Tests: req_lib_113_embed_3d_model_in_footprint_or_board_instead_of_link (embed, delete the
  original file, reopen: the model loads; board file round trip is byte-identical).
- Review focus: Deterministic compression output; size shown to the user before embedding; unembed
  restores the original bytes.

#### T4.090 Basic 3D primitive bodies [S]
- Requirements: REQ_LIB_118
- Architecture: ARCH_3D_002
- Depends on: T4.007
- Files: crates/ticad-3d/src/primitive.rs (new); crates/ticad-3d/tests/primitive.rs (new)
- Do: Footprint 3D bodies defined without a model file: an extruded polygon with standoff and
  height, a cylinder, or a sphere, with colour and opacity, stored in the footprint, meshed natively
  and shown in the scene. Commands `body.add_extrusion`, `body.add_cylinder`, `body.add_sphere`.
- Tests: req_lib_118_extruded_polygon_cylinder_and_sphere_bodies (volumes and bounding boxes of the
  meshes; round trip through the footprint file).
- Review focus: No kernel feature needed; meshes are watertight (needed later for collision and
  export).

#### T4.091 Component height from 3D model [S]
- Requirements: REQ_BRD_151
- Architecture: ARCH_MODEL_003, ARCH_3D_002
- Depends on: T4.008, T4.009
- Files: crates/ticad-3d/src/height.rs (new); crates/ticad-3d/tests/height.rs (new)
- Do: `footprint.height_from_model`: derive the component height as the top of the placed model's
  bounding box above the board surface (all models and primitive bodies of the footprint, with their
  transforms), store it in the footprint's height property as derived, and keep a manual override
  that wins until cleared.
- Tests: req_brd_151_height_from_model_with_manual_override (cube model of 2.5 mm with 0.1 mm offset
  gives 2.6 mm; override 3 mm wins; clearing returns 2.6 mm).
- Review focus: Derived and overridden values are distinguishable in the property table; height
  rules of earlier stages read the same property.

#### T4.092 Enclosure and mechanical model import [S]
- Requirements: REQ_LIB_135
- Architecture: ARCH_3D_002
- Depends on: T4.007, T4.008
- Files: crates/ticad-3d/src/mech_body.rs (new); crates/ticad-3d/tests/mech_body.rs (new)
- Do: `mech.import_model FILE [x= y= z= rot=]`: add a STEP model of an enclosure or mechanical part
  to the board as a mechanical body object positioned relative to the board origin, stored as a
  linked or embedded reference, shown in the 3D scene and listed in a Mechanical Bodies list.
- Tests: req_lib_135_enclosure_step_model_imported_and_positioned_relative_to_board (bounding box in
  the scene at the given offset; persists across save and reload).
- Review focus: Body is not part of any fabrication output; large models mesh as a cancellable job.

#### T4.093 Board outline from a 3D body face [S]
- Requirements: REQ_BRD_016
- Architecture: ARCH_MCAD_001, ARCH_3D_002
- Depends on: T4.008
- Files: crates/ticad-3d/src/face_outline.rs (new); crates/ticad-3d/tests/face_outline.rs (new)
- Do: `outline.from_model FILE face=N`: list the planar faces of an imported mechanical model of the
  board, and turn the outer and inner wires of the chosen face into the board outline and cut-outs
  (lines and arcs kept as such), as one commit. The face is chosen in tl by index and interactively
  by picking in the 3D view once that exists.
- Tests: req_brd_016_outline_from_selected_face_of_board_model (STEP plate with two holes and a
  rounded corner: outline has the arc, two circular cut-outs, dimensions exact to 1 micrometre).
- Review focus: Curves that are not lines or arcs are approximated within a stated tolerance and
  reported; result passes the outline closure check.

#### T4.094 Footprint from a 3D model [M]
- Requirements: REQ_LIB_067
- Architecture: ARCH_LIB_004, ARCH_3D_002
- Depends on: T4.008
- Files: crates/ticad-lib/src/from_model.rs (new); crates/ticad-lib/tests/from_model.rs (new)
- Do: `footprint.from_model FILE`: derive a footprint from a STEP model of the part: find the
  seating plane, the lead contact faces on it (or through-hole pins crossing it), and the body
  outline; propose pads (size from contact faces plus the land-pattern allowances of the generators
  of ARCH_LIB_004), numbering by position, silkscreen and fabrication outlines and the courtyard;
  and attach the model aligned. The result opens in the footprint editor for review.
- Tests: req_lib_067_footprint_pads_outlines_courtyard_derived_from_step_model (models of a two-lead
  chip, a gull-wing SOIC-8 and a through-hole header: pad count, pitch and courtyard within 0.05 mm
  of the reference footprints).
- Review focus: The proposal is reviewed by the user, never applied silently; pin numbering rule is
  stated; needs the `occt` feature and says so.

#### T4.095 IDF 4.0 reader and mechanical data import [M]
- Requirements: REQ_BRD_014
- Architecture: ARCH_MCAD_001
- Depends on: T4.025, T4.026, T4.027
- Files: crates/ticad-interop/src/idf4.rs (new); crates/ticad-interop/src/mech_import.rs (new);
  crates/ticad-interop/tests/mech_import.rs (new)
- Do: An IDF 4.0 reader, and `mech.import FILE` over IDF 3.0, IDF 4.0 and IDX baseline files: board
  outline, cut-outs, rule areas (keep-outs with heights), mounting holes and fixed component
  positions become board objects in one commit of the mechanical-exchange kind, flagged mechanically
  owned.
- Tests: req_brd_014_import_outline_cutouts_rule_areas_holes_fixed_positions_from_idf3_idf4_idx (one
  sample of each format describing the same board gives the same board objects).
- Review focus: The three formats share one mapping to board objects; unmatched component references
  are reported; one undo step.

#### T4.096 IDX baseline export [S]
- Requirements: REQ_LIB_143
- Architecture: ARCH_MCAD_001
- Depends on: T4.027
- Files: crates/ticad-interop/src/idx/baseline.rs (new); crates/ticad-interop/tests/idx_baseline.rs
  (new)
- Do: `idx::Baseline::from_board` and `export.idx_baseline`: write an EDMD baseline with the board
  outline, cut-outs, stack thickness, holes, keep-outs, components with positions, sides and
  heights, and bend areas, each with a stable identifier derived from the object's UUID. The
  baseline's content hash is recorded as the exchange's starting point.
- Tests: req_lib_143_idx_baseline_export_of_board (file validates against the schema; item counts
  equal the board's; re-export of an unchanged board is byte-identical).
- Review focus: Identifiers stable across exports; only the published schema; export is a generator.

#### T4.097 IDX incremental change proposals [M]
- Requirements: REQ_LIB_144, REQ_BRD_015
- Architecture: ARCH_MCAD_001
- Depends on: T4.027
- Files: crates/ticad-interop/src/idx/proposal.rs (new); crates/ticad-interop/tests/idx_proposal.rs
  (new)
- Do: `idx::Proposal`: send (`mech.propose`: the difference between the board and the last agreed
  state as an EDMD change proposal for outline, cut-outs, holes, keep-outs and rule areas, and
  component moves) and receive (`mech.receive FILE`: turn an incoming proposal into a change list of
  the same form as the ECO of ARCH_IO_005, each item with before and after). Responses (accepted and
  rejected items) are written back; `accept(item)` and `reject(item)` on the list; accepted items
  become one commit.
- Tests: req_lib_144_send_and_receive_idx_proposals_for_outline_holes_keepouts_moves;
  req_brd_015_incremental_exchange_both_directions_each_change_presented (board A proposes a moved
  connector, board B receives it as one item; B proposes an outline change back).
- Review focus: Nothing is applied before the user accepts; the agreed state advances only by
  accepted items; identifiers match the baseline's.

#### T4.098 Git branch, switch, tag, stash and revert [S]
- Requirements: REQ_UI_240
- Architecture: ARCH_IO_007
- Depends on: T4.010
- Files: crates/ticad-project/src/vcs_git2_local.rs (new); crates/ticad-project/tests/vcs_branch.rs
  (new)
- Do: Add to the `Vcs` implementation: branch (create, delete, rename, list), switch (reloading open
  documents from the new tree, refused with a reason when there are unsaved changes), tag
  (lightweight and annotated), stash (push, list, drop; pop is in the merge task) and revert of a
  commit that does not touch a board (board reverts are in the merge task). Commands `git.branch`,
  `git.switch`, `git.tag`, `git.stash`, `git.revert`.
- Tests: req_ui_240_branch_switch_tag_stash_revert (scripted on a temporary project; the `git`
  command line sees the same refs; switching reloads the open board).
- Review focus: Switch never loses unsaved work (UIG-004: asks only when not undoable); open
  documents follow the working tree; operations are undoable through Git itself, and say so.

#### T4.099 Git clone, fetch, push and pull [M]
- Requirements: REQ_UI_240
- Architecture: ARCH_IO_007
- Depends on: T4.010
- Files: crates/ticad-project/src/vcs_git2_remote.rs (new); crates/ticad-project/tests/vcs_remote.rs
  (new)
- Do: Add clone, fetch, push and pull (fetch, then fast-forward; a non-fast-forward pull hands over
  to the merge task's entry point) as background jobs with progress and cancel, over file, SSH and
  HTTPS remotes, with credentials from the user's Git configuration, SSH agent and credential
  helpers. Commands `git.clone`, `git.fetch`, `git.push`, `git.pull`.
- Tests: req_ui_240_clone_fetch_push_pull (two clones of a bare repository on disk: a commit pushed
  from one is pulled into the other); vcs_network_operations_are_cancellable_jobs;
  vcs_push_rejected_reports_reason.
- Review focus: ticad stores no credentials and never prompts for a password outside the helper
  mechanism; tests use only local remotes (no network); UIG-110 and UIG-114.

#### T4.100 Three-way board merge [M]
- Requirements: REQ_UI_291
- Architecture: ARCH_IO_010
- Depends on: T4.011
- Files: crates/ticad-project/src/merge.rs (new); crates/ticad-project/tests/merge.rs (new)
- Do: `merge(base, ours, theirs) -> Merged { board, conflicts }`: diff each side against the base
  with the comparison routine; apply changes made on one side only; apply identical changes once;
  report as a `Conflict` (object, both versions, base) different changes to the same property of the
  same object, or a change on one side to an object deleted on the other. Nets and net classes merge
  by name, rules as objects of the rule set, settings key by key; zone fills and other derived data
  are dropped and regenerated. The merged board holds ours for each conflict.
- Tests: req_ui_291_merge_object_by_object_against_common_ancestor (two branches moving different
  footprints and routing different nets merge with no conflict and both edits present; the same
  footprint moved differently gives one conflict naming it);
  merge_identical_sides_changes_nothing_and_writes_nothing; merge_edit_versus_delete_is_conflict;
  merge_is_deterministic.
- Review focus: Property-level granularity; output through the deterministic writer; no text-level
  merging of board files anywhere; cost near-linear on the largest reference board.

#### T4.101 Boards from commits and comparison between commits [S]
- Requirements: REQ_UI_292
- Architecture: ARCH_IO_007, ARCH_IO_009
- Depends on: T4.010, T4.011
- Files: crates/ticad-project/src/vcs_board.rs (new); crates/ticad-project/tests/vcs_board.rs (new)
- Do: Load a board (with its rules and settings) from the blobs of any commit without a checkout,
  cached by blob hash; extend the comparison's sources to a Git commit, a file, a checkpoint and the
  open board; `git.diff A B [board]` computes the board comparison between two commits (or a commit
  and the working board) and returns the difference list.
- Tests: req_ui_292_board_comparison_between_any_two_commits (three commits of a board: `git.diff`
  of the first and third lists exactly the edits made); board_loads_from_commit_without_checkout
  (working tree untouched).
- Review focus: Loading is a job; the working tree and index are never touched; cache bounded.

#### T4.102 Board comparison view: list, canvas and navigation [M]
- Requirements: REQ_RUL_203
- Architecture: ARCH_IO_009
- Depends on: T4.011
- Files: crates/ticad-ui/src/panels/compare.rs (new); crates/ticad-edit/src/compare_state.rs (new);
  crates/ticad-ui/tests/compare_panel.rs (new)
- Do: `board.compare OTHER`: show a `BoardDiff` as a Differences panel (a table of kind, object,
  change and properties, grouped as objects, nets, components and rules) and on the canvas by
  drawing both boards with the shared renderer and marking added, removed and changed objects with
  distinct patterns; Next Difference and Previous Difference commands zoom to each entry; selecting
  a row selects and shows the object.
- Tests: req_rul_203_differences_shown_as_list_and_graphically_with_navigation (UI test: compare a
  corpus board with an edited copy; panel rows equal the diff; next and previous visit each
  location; screenshot shows the three markings).
- Review focus: UIG-045 and UIG-133 (added, removed, changed distinguishable without colour),
  UIG-089 (a panel, not a dialog), UIG-100..103 (table rules), UIG-061-style selection behaviour;
  rendering the second board does not block input (UIG-107).

#### T4.103 Per-file version-control status [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_007
- Depends on: T4.010
- Files: crates/ticad-ui/src/widgets/project_files.rs (new); crates/ticad-ui/tests/project_files.rs
  (new)
- Do: A Project Files tree listing the project's files with a version-control status badge and text
  for each (unmodified, modified, staged, untracked, ignored, conflicted), refreshed by a background
  status job on file change and after each Git command; context commands Stage, Unstage and Compare
  With Last Commit. The tree is a self-contained widget that a project panel can host. Groundwork
  for REQ_UI_241 (stage 5), whose acceptance test is written there.
- Tests: version_control_status_shown_for_each_project_file (UI test: modify, stage and add files;
  the tree shows each state as icon and text).
- Review focus: UIG-133 (status not by colour alone), UIG-038 (tooltips), UIG-103 (no repository
  placeholder with the Init command), UIG-107 (status computed off the UI thread).

#### T4.104 Host sequencing and conflict detection [M]
- Requirements: REQ_UI_245
- Architecture: ARCH_NET_001
- Depends on: T4.012
- Files: crates/ticad-collab/src/host.rs (new); crates/ticad-collab/tests/host.rs (new)
- Do: The host side, without transport: a `Sequencer` on the host's commit thread that takes
  `Commit` messages from peers and local commits in arrival order, validates each against the
  current board (accept if none of the objects it modifies or deletes was modified or deleted by
  another author after its `base_seq`, and all objects it refers to exist), assigns the next
  sequence number, applies it and emits `Accepted` to every peer, or `Rejected` with the objects
  named to the author. Keeps a bounded log of accepted commits.
- Tests: req_ui_245_simultaneous_edits_of_same_object_one_accepted_one_rejected_with_object_named;
  host_commits_on_different_objects_commute_and_are_both_accepted;
  host_sequence_numbers_are_gapless_and_total; host_rejects_commit_referring_to_deleted_object.
- Review focus: Validation cost independent of board size (touched objects only); forwarding happens
  before the host's own derived-data pipeline; peer input is untrusted (operations validated like
  any command).

#### T4.105 Client-side prediction and reconciliation [M]
- Requirements: REQ_UI_286
- Architecture: ARCH_NET_002, ARCH_CORE_008
- Depends on: T4.012
- Files: crates/ticad-collab/src/client.rs (new); crates/ticad-collab/tests/client.rs (new)
- Do: The peer side, without transport: `confirmed` (board at the last accepted sequence number),
  `pending` (own unacknowledged commits) and `predicted = confirmed + pending` using persistent
  snapshots. A local command applies to `predicted` at once through the normal commit path and is
  queued for the host. `Accepted` for the oldest pending commit moves it to confirmed without
  changing predicted; another author's `Accepted` is applied to confirmed and pending is replayed;
  `Rejected`, or a pending commit that no longer applies, is dropped with the pending commits
  depending on its objects, and an event names the undone edit, the reason and the objects.
- Tests: req_ui_286_local_edit_applies_immediately_and_is_corrected_on_reject_or_reorder (scripted
  host: predicted equals the solo result at once; after a reject, predicted equals confirmed plus
  the surviving pending commits); client_own_accept_causes_no_visible_change;
  client_replay_after_foreign_commit_matches_host_board; client_local_commit_latency_equals_solo
  (same code path, measured).
- Review focus: No extra work on the local commit path compared with working alone; replay cost is a
  few chunk copies (ARCH_CORE_008); an interactive tool on a vanished object is cancelled cleanly.

#### T4.106 QUIC transport, admission and encryption [M]
- Requirements: REQ_UI_289
- Architecture: ARCH_NET_003
- Depends on: T4.012, T4.013, T4.014
- Files: crates/ticad-collab/src/transport.rs (new); crates/ticad-collab/src/admission.rs (new);
  crates/ticad-collab/tests/transport.rs (new)
- Do: QUIC with the `quinn` crate on service threads: per connection one ordered reliable stream for
  commits and control, a second reliable stream for bulk transfer, and unreliable datagrams; TLS 1.3
  always, the peer verifying the host certificate against the fingerprint pinned in the invitation,
  the host admitting a peer only when its key is on the accepted list or it presents an unused token
  and the host's user accepts; version check in the handshake; the host can remove a peer. Messages
  cross to the commit and UI threads on channels.
- Tests: req_ui_289_traffic_encrypted_and_peer_admitted_only_with_invitation_or_accepted_key (peer
  with no token refused; wrong host fingerprint refused by the peer; a captured loopback packet
  contains no plaintext commit bytes); transport_commit_stream_not_blocked_by_bulk_stream_loss
  (through the impaired link); transport_removed_peer_cannot_reconnect_with_spent_token.
- Review focus: There is no unencrypted mode and no fallback; certificate verification is the
  pinned-key check, not disabled verification; neither the commit thread nor the UI thread waits on
  a socket.

#### T4.107 Comment commands: add, reply, resolve, assign [S]
- Requirements: REQ_UI_249, REQ_UI_251
- Architecture: ARCH_UI_018
- Depends on: T4.020
- Files: crates/ticad-edit/src/review_cmds.rs (new); crates/ticad-edit/tests/review_cmds.rs (new)
- Do: Registry commands `review.comment` (at a location or on the selected object), `review.reply`,
  `review.resolve`, `review.reopen`, `review.assign PERSON`, `review.delete`, each a commit of the
  review kind and one undo step, usable from tl and MCP so that an agent can review too. The author
  is the user's configured name.
- Tests: req_ui_249_threaded_comment_attached_to_location_or_object;
  req_ui_251_comment_marked_resolved_and_assigned_to_person;
  review_commands_identical_through_registry_tl_and_mcp.
- Review focus: Commands work in a read-only session; assignee is free text or a known reviewer,
  never validated against a server.

#### T4.108 Review sign-off workflow [M]
- Requirements: REQ_RUL_207
- Architecture: ARCH_UI_018
- Depends on: T4.006, T4.020
- Files: crates/ticad-edit/src/signoff.rs (new); crates/ticad-ui/src/panels/review.rs (new);
  crates/ticad-edit/tests/signoff.rs (new)
- Do: A `Review` record tied to a board revision (project revision plus content hash, and the commit
  where the project is under Git): reviewers, a checklist loaded from a user template file, issues
  (comments assigned to people), and states draft, in review, changes requested and approved, with
  who and when for each transition. Commands `review.start`, `review.check ITEM`,
  `review.request_changes`, `review.approve`; a Review panel showing reviewers, checklist and open
  issues. Approval is refused while assigned issues are open, and is shown as stale when the board
  no longer matches the reviewed revision.
- Tests: req_rul_207_review_with_reviewers_checklist_issue_assignment_and_approval_tied_to_revision
  (full cycle scripted; editing the board after approval marks it stale); UI test of the Review
  panel states.
- Review focus: UIG-089 (panel), UIG-103, UIG-119 (verb labels), UIG-133 (state not by colour
  alone); checklist content is a user file, none built in; records merge under version control.

#### T4.109 Simulation export core: selection and ports [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_005, ARCH_OUT_004
- Depends on: T4.001, T4.022
- Files: crates/ticad-signal/src/simexport/mod.rs (new); crates/ticad-signal/src/simexport/ports.rs
  (new)
- Do: `SimExport::select(fab_model, nets or region) -> FabModel` keeping the chosen nets, the copper
  coupled to them within a margin, their vias and the stack; a port list writer (port name, net,
  reference net, position, layer, impedance) in CSV and a touchstone-ready order; and the command
  `sim.export NAME`, which runs the configured simulator's export format and options and writes into
  a run folder.
- Tests: simexport_selection_keeps_nets_coupled_copper_and_stack; simexport_port_list_round_trips;
  sim_export_writes_configured_format_into_run_folder.
- Review focus: A selection over the shared model, no second geometry path; formats are chosen by
  configuration.

#### T4.110 HyperLynx export [S]
- Requirements: REQ_LIB_175
- Architecture: ARCH_SIG_005, ARCH_IO_008
- Depends on: T4.001
- Files: crates/ticad-interop/src/export/hyperlynx.rs (new); crates/ticad-interop/tests/hyperlynx.rs
  (new)
- Do: A HyperLynx (.hyp) board writer from `FabModel`: board outline, stack-up with dielectric
  properties, devices, padstacks, and nets with segments, arcs, vias, pins and polygons. Command
  `export.hyperlynx`; also selectable as a simulator export format.
- Tests: req_lib_175_hyperlynx_export_for_si_tools (KiCad-written file of the same corpus board has
  the same device, net and segment counts; stack thicknesses equal).
- Review focus: Units and plane layers as the format requires; deterministic; the format name
  appears only as a format, with no tool-specific behaviour.

#### T4.111 Managed library on a Git repository: revisions, check-out, check-in [M]
- Requirements: REQ_LIB_091, REQ_LIB_093
- Architecture: ARCH_LIB_006
- Depends on: T4.010, T4.024
- Files: crates/ticad-lib/src/managed/git.rs (new); crates/ticad-lib/tests/managed_git.rs (new)
- Do: The reference managed library: a Git repository (the server is whatever hosts it, at a
  location the user configures) holding footprints, 3D models and component definitions one item per
  file with a small metadata file. `checkout` gives a working copy of an item; `checkin` or
  `publish` commits it as a new immutable revision (an annotated tag per item revision, numbered in
  sequence) and pushes; `revisions(item)` lists the history. Uses the `Vcs` trait only.
- Tests: req_lib_091_items_stored_versioned_on_server_with_checkout_checkin_publish (bare repository
  on disk as the server; two clients see each other's published items);
  req_lib_093_revisions_immutable_with_history (three check-ins give three revisions; an attempt to
  change a published revision is refused; history lists author, date, message).
- Review focus: No server software or named service assumed; revisions are never rewritten (no force
  push); network operations are jobs; tests use local remotes only.

#### T4.112 API selection control [S]
- Requirements: REQ_UI_228
- Architecture: ARCH_API_004
- Depends on: T4.015
- Files: crates/ticad-api/src/selection.rs (new); crates/ticad-api/tests/selection.rs (new)
- Do: Requests `selection.get` (UUIDs with kind and reference or net), `selection.set`,
  `selection.add`, `selection.remove`, `selection.clear`, acting on the headless editor state of the
  session the client is attached to, so that with the GUI hosting the server the user sees the
  change.
- Tests: req_ui_228_api_client_reads_and_changes_selection (client selects two footprints by
  reference; the editor state and a second client both report them).
- Review focus: Uses the registry's selection commands (no second implementation); unknown UUIDs
  give an error naming them.

#### T4.113 API command invocation [S]
- Requirements: REQ_UI_229
- Architecture: ARCH_API_001, ARCH_API_004
- Depends on: T4.015
- Files: crates/ticad-api/src/invoke.rs (new); crates/ticad-api/tests/invoke.rs (new)
- Do: The request `{command: ID, params}` for every registry command through `Engine::invoke(id,
  params)`, with parameters checked against the registry's schema, `commands.list` returning the IDs
  with their parameter schemas and descriptions, and interactive commands accepting their points and
  choices as parameters.
- Tests: req_ui_229_api_client_runs_any_command_by_identifier (generated test: every registry
  command is listed and invocable through the API; a sample of board-changing commands gives the
  same board as tl).
- Review focus: No command is special-cased or hidden; errors carry the registry's reason for a
  disabled command (UIG-067); the echo to the console is the tl line (UIG-066).

#### T4.114 API undoable commit groups [S]
- Requirements: REQ_UI_230
- Architecture: ARCH_API_004
- Depends on: T4.015
- Files: crates/ticad-api/src/commit.rs (new); crates/ticad-api/tests/commit.rs (new)
- Do: `commit.begin NAME` and `commit.end` (and `commit.abort`) per client connection: the changes
  made between them become one undoable commit with the given name; a connection that drops inside a
  group aborts it; nesting is an error.
- Tests: req_ui_230_changes_between_begin_and_end_are_one_undo_step (ten moves in a group, one undo
  restores all); api_dropped_connection_aborts_open_group.
- Review focus: A group from one client does not block the user or other clients for longer than a
  normal commit; abort leaves no trace in the undo history.

#### T4.115 API access to view state [S]
- Requirements: REQ_UI_237
- Architecture: ARCH_REND_005, ARCH_API_004
- Depends on: T4.015
- Files: crates/ticad-api/src/view.rs (new); crates/ticad-api/tests/view.rs (new)
- Do: Requests to read and set the visible layers, the active layer, the appearance settings
  (preset, per-layer colour and opacity, display modes), the view extents (centre and scale or a
  rectangle) and the highlighting (nets, objects), all through the headless appearance and view
  state.
- Tests: req_ui_237_api_reads_and_sets_layers_active_layer_appearance_extents_highlight (set each,
  read back, and with the GUI hosting the server a screenshot shows the change).
- Review focus: View state changes are not board commits and not undo steps; same commands as the
  GUI uses.

#### T4.116 API change subscriptions [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_004
- Depends on: T4.015
- Files: crates/ticad-api/src/events.rs (new); crates/ticad-api/tests/events.rs (new)
- Do: `subscribe` to change events on a connection: board revision changes with the change set
  summary, selection changes, view changes and job progress, delivered as JSON notifications with
  back-pressure (a slow client gets coalesced events, never blocks ticad).
- Tests: api_client_receives_selection_and_revision_events;
  api_slow_subscriber_does_not_block_commits.
- Review focus: Bounded queues per client; coalescing keeps the latest state correct.

#### T4.221 Altium export: polygons, regions, rules, classes and identities [M]
- Requirements: REQ_LIB_190, REQ_LIB_191
- Architecture: ARCH_IO_008
- Depends on: T4.220
- Files: crates/ticad-interop/src/export/altium/pour.rs, rules.rs (new);
  crates/ticad-interop/src/export/altium/writer.rs; crates/ticad-interop/tests/export_altium.rs
- Do: Add zones as Altium polygons (outline, net, layer, pour settings, thermal reliefs) with their
  current fill as poured regions, keep-out and rule areas, board cut-outs, net classes and design
  rules (clearance, width, via style, plane connect, mask and paste expansion, with scopes written
  as Altium query text), and the report of what could not be expressed. Write back the Altium
  identities that an imported board carries (`altium:` footprint fields and board properties from
  T4.151): a component keeps its UNIQUEID and SOURCE* properties; untranslated rule records are
  written verbatim. A footprint or board without them gets fresh, stable unique IDs derived from its
  ticad UUID.
- Tests: req_lib_190_altium_export_polygons_rules_and_classes;
  req_lib_191_altium_identities_written_back (a board with `altium:` fields exports them unchanged);
  altium_export_without_identities_uses_stable_ids (two exports give the same IDs).
- Review focus: A zone's pour settings survive (Altium repours it the same way); rule scopes are
  valid Altium query syntax or reported; identities are never invented for an imported component.

### Wave 3

#### T4.117 IPC-2581 BOM section [S]
- Requirements: REQ_OUT_036
- Architecture: ARCH_OUT_004
- Depends on: T4.037
- Files: crates/ticad-fab/src/ipc2581/bom.rs (new); crates/ticad-fab/tests/ipc2581_bom.rs (new)
- Do: Write the Bom and Avl sections with a user-defined mapping from component properties to
  internal ID, manufacturer, manufacturer part number, distributor and distributor part number (the
  mapping is a generator setting naming property keys), grouped as the BOM generator groups,
  honouring the variant and the exclude-from-BOM flag.
- Tests: req_out_036_ipc2581_bom_section_with_user_property_mapping (two mappings on one board give
  the two expected sections; schema-valid).
- Review focus: No default mapping that names a supplier or a supplier's field; unmapped fields are
  omitted, not written empty.

#### T4.118 Layer stack and fabrication parameters in outputs [S]
- Requirements: REQ_OUT_037, REQ_OUT_182
- Architecture: ARCH_OUT_004, ARCH_OUT_002
- Depends on: T4.037, T4.038
- Files: crates/ticad-fab/src/ipc2581/stack.rs (new); crates/ticad-fab/src/odb/stack.rs (new);
  crates/ticad-fab/src/jobfile.rs; crates/ticad-fab/tests/fmt_stack.rs (new)
- Do: Write the layer stack into IPC-2581 (Stackup, material specifications) and ODB++ (matrix and
  stack-up data) with the material, thickness, relative permittivity and loss tangent of each layer
  and the conductivity of each copper layer; and write the board fabrication parameters of
  ARCH_MODEL_002 (finish, mask and legend colours, edge plating, impedance control, class, and so
  on) into the Gerber job file, IPC-2581 and ODB++.
- Tests: req_out_037_stack_with_material_thickness_dk_df_conductivity_in_ipc2581_and_odb (read back
  by the readers of this stage: equal to the board's stack);
  req_out_182_fabrication_parameters_in_job_file_ipc2581_and_odb.
- Review focus: One source (FabModel's stack) for all three; job file stays valid against its
  published schema; units explicit.

#### T4.119 Via protection and cavity data in fabrication outputs [S]
- Requirements: REQ_RTE_111, REQ_BRD_047, REQ_LIB_015
- Architecture: ARCH_OUT_004, ARCH_OUT_002
- Depends on: T4.037, T4.038
- Files: crates/ticad-fab/src/special.rs (new); crates/ticad-fab/src/ipc2581/special.rs (new);
  crates/ticad-fab/src/odb/special.rs (new); crates/ticad-fab/tests/special.rs (new)
- Do: Write the via protection of each via side (tented, covered, plugged, filled, capped, per the
  IPC-4761 types held in the model) as Gerber X2 aperture function attributes and extra protection
  layer files, and as the corresponding IPC-2581 and ODB++ attributes and layers; write cavity
  geometry and height (depth, from which side, bottom layer) to IPC-2581 and ODB++ and as a Gerber
  layer with the cavity file function.
- Tests: req_rte_111_via_protection_of_each_side_in_fabrication_outputs (board with five protection
  types on top and bottom: each appears with its type in Gerber, IPC-2581 and ODB++);
  req_brd_047_cavity_geometry_and_height_in_fabrication_outputs;
  req_lib_015_tenting_plugging_filling_and_capping_per_side_recorded_and_exported_for_each_ipc_4761_type
  (one via per IPC-4761 type: the padstack's per-side record gives that type in the Gerber
  attributes, IPC-2581 and ODB++; the stage 1 mask openings agree with it).
- Review focus: Per-side, not per-via; attribute names per the published specifications; existing
  Gerber output for boards without these features is byte-identical.

#### T4.120 Restricted intelligent-format export [S]
- Requirements: REQ_OUT_038
- Architecture: ARCH_OUT_004
- Depends on: T4.037, T4.038
- Files: crates/ticad-fab/src/fab_filter.rs (new); crates/ticad-fab/tests/fab_filter.rs (new)
- Do: A `FabFilter` applied to `FabModel` before serialising: the layers to include and the data
  categories (netlist, BOM, components, drill, stack, attributes) to include or omit, as settings of
  the ODB++ and IPC-2581 generators.
- Tests: req_out_038_export_limited_to_selected_layers_and_categories (without netlist: no net names
  anywhere in either output; without BOM: no BOM section; two layers only: only those).
- Review focus: Omitted data leaves no trace (names in attributes, component properties); filter is
  on the model, so both formats agree.

#### T4.121 Board region export for electromagnetic simulation [S]
- Requirements: REQ_OUT_192
- Architecture: ARCH_SIG_005, ARCH_OUT_004
- Depends on: T4.037, T4.038, T4.041
- Files: crates/ticad-fab/src/fab_region.rs (new); crates/ticad-fab/tests/fab_region.rs (new)
- Do: `FabModel::clip(rect)`: keep the features inside a user-selected rectangle (clipped at its
  edge, with cut nets marked as ports candidates), the nets present and the layer stack; expose it
  as a `region=` setting of the IPC-2581, ODB++ and GDSII generators and as `export.region`.
- Tests: req_out_192_region_exported_with_its_nets_and_stack_as_ipc2581_odb_gdsii (all three outputs
  contain only geometry inside the rectangle, only nets that enter it, and the full stack).
- Review focus: Clipping is exact polygon clipping; the profile becomes the rectangle; net names
  kept.

#### T4.122 PDF bookmarks, metadata and component pop-ups [S]
- Requirements: REQ_OUT_046, REQ_OUT_047, REQ_OUT_048
- Architecture: ARCH_OUT_005
- Depends on: T4.042
- Files: crates/ticad-plot/src/pdf_extras.rs (new); crates/ticad-plot/tests/pdf_extras.rs (new)
- Do: Add to the PDF plotter: an outline (bookmarks) with an entry for each page, layer and
  component (jumping to the component's location); document metadata (title, author, subject,
  keywords, creator, and dates from the job context); and, by option, clickable component property
  pop-ups (annotations listing reference, value, footprint and chosen fields).
- Tests: req_out_046_pdf_bookmarks_for_pages_layers_components; req_out_047_pdf_document_metadata;
  req_out_048_pdf_with_or_without_component_popups (annotation count equals the component count when
  on, zero when off).
- Review focus: No script actions in the PDF; pop-up content is escaped; dates only from the job
  context so output stays reproducible.

#### T4.124 Printing [S]
- Requirements: REQ_OUT_063
- Architecture: ARCH_OUT_005
- Depends on: T4.042, T4.046, T4.047, T4.048
- Files: crates/ticad-plot/src/print.rs (new); crates/ticad-ui/src/dialogs/print.rs (new);
  crates/ticad-plot/tests/print.rs (new)
- Do: `plot.print [printer=] [layers=] [scale=] [colour=]`: plot the selected layers to PDF with the
  same layer, scale and colour options as plots and hand the file to the system print service (CUPS
  through its `lp` interface; the desktop print portal where sandboxed), with a Print dialog listing
  the printers and those options.
- Tests: req_out_063_print_selected_layers_with_plot_options (a fake print spooler receives a PDF
  equal to the plot with the same options; printer list comes from the service).
- Review focus: UIG-090..092 (dialog rules), UIG-120 ("Print…"); the job is sent off the UI thread;
  failure of the print service is reported with the reason (UIG-114).

#### T4.125 Footprint image export [S]
- Requirements: REQ_LIB_086
- Architecture: ARCH_LIB_002, ARCH_OUT_005
- Depends on: T4.042, T4.043
- Files: crates/ticad-lib/src/fp_image.rs (new); crates/ticad-lib/tests/fp_image.rs (new)
- Do: `footprint.export_image FILE [format=svg|pdf] [layers=]`: a footprint document is a board, so
  plot it through the plot back-end to SVG or PDF, fitted to the footprint with a margin; available
  for one footprint or a whole library (one file each).
- Tests: req_lib_086_footprint_images_as_svg_and_pdf (corpus footprints: both files produced;
  rasterised SVG matches the footprint editor's rendering).
- Review focus: No separate drawing code for footprints; batch export is a job.

#### T4.126 Assembly views per side and variant [S]
- Requirements: REQ_OUT_096, REQ_OUT_097
- Architecture: ARCH_OUT_007
- Depends on: T4.051
- Files: crates/ticad-doc/src/view_assembly.rs (new); crates/ticad-doc/tests/view_assembly.rs (new)
- Do: `drawing.place_assembly_view side=top|bottom [variant=]`: views showing component outlines
  (fabrication or courtyard layer by option) and reference designators, sized to fit their outlines,
  the bottom view mirrored; with a variant selected, only the fitted components are drawn
  (not-fitted ones follow the plot's hidden, sketched or crossed-out option).
- Tests: req_out_096_top_and_bottom_assembly_views_with_outlines_and_designators_bottom_mirrored;
  req_out_097_assembly_view_shows_only_components_fitted_in_variant.
- Review focus: Mirroring flips geometry but keeps text readable; variant comes from the view, so
  two views of one drawing can show two variants.

#### T4.127 Cross-section views on drawings [S]
- Requirements: REQ_OUT_098
- Architecture: ARCH_OUT_007
- Depends on: T4.051
- Files: crates/ticad-doc/src/view_section.rs (new); crates/ticad-doc/tests/view_section.rs (new)
- Do: `drawing.place_section_view`: a section along a cut line drawn on a board view: the layer
  stack to an exaggerated vertical scale with each layer's material hatch and thickness label, the
  copper, holes and vias the line crosses (with their spans and back-drills), and the cut line and
  arrows marked on the parent view.
- Tests: req_out_098_board_cross_section_view_on_drawing (line through a through via and a blind
  via: the section shows both spans on the right layers; thickness labels equal the stack).
- Review focus: Geometry from the snapshot and stack, regenerated on update; vertical scale stated
  on the view.

#### T4.128 Drawing projection method [S]
- Requirements: REQ_OUT_107
- Architecture: ARCH_OUT_007
- Depends on: T4.051
- Files: crates/ticad-doc/src/projection.rs (new); crates/ticad-doc/tests/projection.rs (new)
- Do: A drawing setting for the projection method, first angle or third angle: it determines how
  `drawing.place_projected_view` places and mirrors side and bottom views relative to a parent view,
  and adds the standard projection symbol to the title block field.
- Tests: req_out_107_projection_method_first_or_third_angle (bottom view placed and mirrored as each
  method requires; symbol field changes).
- Review focus: Changing the method re-lays projected views in one commit; manual view positions are
  kept where the user moved them.

#### T4.129 Drill table on drawings [S]
- Requirements: REQ_OUT_028
- Architecture: ARCH_MODEL_006, ARCH_OUT_007
- Depends on: T4.052
- Files: crates/ticad-doc/src/table_drill.rs (new); crates/ticad-doc/tests/table_drill.rs (new)
- Do: The drill table as a sourced table reading the shared `DrillTable` (symbol, count, finished
  size, tolerance, plating, span, type including back-drill, counterbore and countersink), with the
  same symbols the fabrication view draws at holes; it updates when the holes change.
- Tests: req_out_028_drill_table_on_drawing_updates_when_holes_change (add a via size: after update
  a new row with its symbol and count; the view shows the same symbol).
- Review focus: Symbols and tool order identical to the drill map and files (one `DrillTable`).

#### T4.130 Parts list table on drawings [S]
- Requirements: REQ_OUT_121
- Architecture: ARCH_OUT_007
- Depends on: T4.052
- Files: crates/ticad-doc/src/table_parts.rs (new); crates/ticad-doc/tests/table_parts.rs (new)
- Do: A parts list table sourced from the BOM rows of ARCH_OUT_006 for the selected variant: item
  number, quantity, references, value, footprint and user-chosen columns, with grouping and sorting
  as the BOM template defines. Item numbers are stable identifiers that callouts can reference.
- Tests: req_out_121_parts_list_table_from_board_and_variant (two variants give two different
  tables; rows equal the BOM output's).
- Review focus: Same rows as the BOM generator, no second grouping logic; long reference lists wrap
  within the cell.

#### T4.131 Impedance table on drawings [S]
- Requirements: REQ_OUT_123
- Architecture: ARCH_OUT_007
- Depends on: T4.052, T4.076
- Files: crates/ticad-doc/src/table_impedance.rs (new)
- Do: A transmission-line impedance table sourced from the controlled-impedance report rows:
  structure, layer, reference planes, width, gap, target and tolerance.
- Tests: req_out_123_impedance_table_on_drawing (rows equal the impedance report; change a profile
  width, update: the cell changes).
- Review focus: Shares the report's rows; units per UIG-124.

#### T4.132 Drawing sheet editor [M]
- Requirements: REQ_OUT_115
- Architecture: ARCH_OUT_007
- Depends on: T4.049, T4.053
- Files: crates/ticad-ui/src/sheet_editor.rs (new); crates/ticad-doc/src/sheet_commands.rs (new);
  crates/ticad-ui/tests/sheet_editor.rs (new)
- Do: Open a drawing sheet as a document on the canvas: draw and edit the frame, the zone grid
  (count and labelling of columns and rows), the title block as lines and field texts, and logos as
  images; page size and margins as properties; items may repeat or apply to the first sheet only.
  Commands `sheet.new`, `sheet.set_page`, `sheet.set_zones`, `sheet.add_field`. Sheets are user
  files; boards and drawings reference them.
- Tests: req_out_115_editor_for_user_drawing_sheets_with_frame_zones_title_block_logos (UI test:
  build a sheet, use it in a drawing, fields resolve); sheet_file_round_trip_is_byte_identical.
- Review focus: UIG-016, UIG-063, UIG-095..098 (properties form and numeric fields); reuses the
  graphic tools; no sheet content built into ticad beyond an empty frame.

#### T4.133 Drawing update from the board and out-of-date detection [S]
- Requirements: REQ_OUT_093, REQ_OUT_094
- Architecture: ARCH_OUT_007
- Depends on: T4.051, T4.052
- Files: crates/ticad-doc/src/update.rs (new); crates/ticad-doc/tests/update.rs (new)
- Do: A drawing records the board revision (content hash) it was last updated from; when the board
  differs it is flagged out of date (message bar in the drawing, a mark in the Sheets panel, and a
  field for the output-job check). `drawing.update` regenerates all linked views, sourced tables and
  dimensions from the current board in one commit, keeping manual annotations, which stay attached
  to their anchored board features; annotations whose feature is gone are kept and listed.
- Tests: req_out_093_update_linked_views_tables_dimensions_keeping_manual_annotations (move a
  connector and a mounting hole: views, drill table and an anchored dimension follow; a manual note
  and leader stay); req_out_094_drawing_flagged_out_of_date_when_board_changed.
- Review focus: UIG-113 (message bar), UIG-133; nothing manual is deleted by an update; update is
  one undo step.

#### T4.134 Drawing export to PDF and DXF [S]
- Requirements: REQ_OUT_127, REQ_OUT_128
- Architecture: ARCH_OUT_005, ARCH_OUT_007
- Depends on: T4.042, T4.044, T4.051
- Files: crates/ticad-doc/src/export.rs (new); crates/ticad-doc/tests/export.rs (new)
- Do: Generators that plot a drawing through the plot back-end: a multi-page PDF (one page per sheet
  at the sheet's size, sheet names as bookmarks, text searchable) and DXF (one file per sheet or
  model-space layout by option). Commands `drawing.export_pdf`, `drawing.export_dxf`; both usable as
  job steps with a drawing as the data source.
- Tests: req_out_127_drawing_exported_to_multipage_pdf (three sheets, three pages of the right
  sizes, view content matches the canvas); req_out_128_drawing_exported_to_dxf.
- Review focus: Views plot as vectors at their scale, not as images; an out-of-date drawing warns
  before export.

#### T4.135 Panel design rule check [S]
- Requirements: REQ_OUT_141
- Architecture: ARCH_OUT_008
- Depends on: T4.056, T4.057, T4.059
- Files: crates/ticad-doc/src/panel_check.rs (new); crates/ticad-doc/tests/panel_check.rs (new)
- Do: `panel.check`: on the flattened panel run checks registered for panels: spacing between
  instances against the tool or score requirement, clearance of tabs and perforation holes to
  components and copper, clearance of V-score lines to copper and components (by score depth and
  angle), and fiducial and tooling-hole clearances, with limits from the capability profile.
  Violations map back to the instance and source object.
- Tests: req_out_141_panel_spacing_tab_and_score_clearance_to_components_and_copper (tab next to an
  overhanging connector and a score line 0.2 mm from copper: two violations naming the instance and
  object).
- Review focus: Ordinary DRC checks on the flattened board; markers shown in the panel document
  through the standard violation browser.

#### T4.136 Panel outputs [S]
- Requirements: REQ_OUT_142, REQ_BRD_216
- Architecture: ARCH_OUT_008
- Depends on: T4.004, T4.037, T4.038
- Files: crates/ticad-doc/src/panel_output.rs (new); crates/ticad-doc/tests/panel_output.rs (new)
- Do: A panel as a data source of the output framework: generators run on the flattened board, so
  Gerber, drill, ODB++, IPC-2581 and placement outputs work unchanged; placement files carry
  per-instance reference designators by a user naming template (for example `{ref}_{instance}`) and
  optionally the instance index and panel coordinates as columns.
- Tests: req_out_142_gerber_drill_odb_ipc2581_placement_outputs_for_panel_with_per_instance_references
  (2 x 2 panel: placement file has four times the rows with unique references; Gerber copper equals
  four transformed copies plus panel items);
  req_brd_216_tooling_holes_placed_with_diameter_and_position_in_drill_and_panel_outputs (a board
  with two stage 3 tooling holes in a 2 x 2 panel with panel tooling holes: the board's non-plated
  drill file has its two; the panel's has the eight instance holes and the panel's own, at the given
  diameters and positions).
- Review focus: No generator has panel-specific code; reference template is user configuration.

#### T4.137 Panel fabrication drawing [S]
- Requirements: REQ_OUT_143
- Architecture: ARCH_OUT_008
- Depends on: T4.051, T4.056, T4.057, T4.059
- Files: crates/ticad-doc/src/panel_drawing.rs (new); crates/ticad-doc/tests/panel_drawing.rs (new)
- Do: `panel.make_drawing`: create a drawing with a view of the panel and generated annotations:
  array dimensions (overall size, pitch and spacing in X and Y), rail widths, tab positions and
  widths, score lines with depth and angle notes, tooling-hole and fiducial positions, linked to the
  panel so that the drawing update regenerates them.
- Tests: req_out_143_panel_drawing_with_array_dimensions_rails_tabs_score_annotations (dimension
  values equal the panel's parameters).
- Review focus: Annotations are ordinary dimension and note objects anchored to panel items; a
  drawing view accepts a panel as its source without special cases.

#### T4.138 Output job validation steps [M]
- Requirements: REQ_OUT_156, REQ_OUT_157, REQ_OUT_158, REQ_OUT_159
- Architecture: ARCH_OUT_009
- Depends on: T4.062
- Files: crates/ticad-project/src/job_validate.rs (new); crates/ticad-project/tests/job_validate.rs
  (new)
- Do: Validation step kinds for jobs: run DRC (with a severity threshold), check consistency between
  the board and the netlist (the comparison of ARCH_IO_005), and check that existing outputs are
  newer than the design (from the output record). A failed validation step stops the job: later
  steps are reported as not run, nothing further is generated, and a release in progress is aborted.
- Tests: req_out_156_drc_validation_step; req_out_157_netlist_consistency_validation_step;
  req_out_158_outputs_up_to_date_validation_step; req_out_159_generation_stops_when_validation_fails
  (board with one error: the DRC step fails, the Gerber step after it is "not run", no file is
  written).
- Review focus: A stopped job leaves the output folder as it was; step status wording per UIG-114;
  DRC runs on the job's snapshot.

#### T4.139 Copy and external command steps [S]
- Requirements: REQ_OUT_160, REQ_OUT_161
- Architecture: ARCH_OUT_009
- Depends on: T4.062
- Files: crates/ticad-project/src/job_custom.rs (new); crates/ticad-project/tests/job_custom.rs
  (new)
- Do: Step kinds: copy files (source pattern and destination, both templates) and run an external
  command with project variables substituted (argument vector, working directory, environment,
  timeout; output captured into the step result; non-zero exit fails the step). A job containing
  command steps shows them and asks once per job file content before the first run.
- Tests: req_out_160_copy_files_step; req_out_161_external_command_step_with_project_variables
  (command receives revision and output directory; a failing command fails the step);
  command_step_needs_user_approval_once_per_job_content.
- Review focus: Arguments are passed as a vector, never through a shell; a job file from elsewhere
  cannot run a command without the user's approval (UIG-004: confirm what cannot be undone); the
  child is stopped by handle on cancel.

#### T4.140 Zip archive, combined PDF and manifest [M]
- Requirements: REQ_OUT_149, REQ_OUT_150, REQ_OUT_151
- Architecture: ARCH_OUT_009
- Depends on: T4.042, T4.062
- Files: crates/ticad-project/src/job_package.rs (new); crates/ticad-plot/src/pdf_merge.rs (new);
  crates/ticad-project/tests/job_package.rs (new)
- Do: Job destinations: write the results (fabrication, assembly and drawing outputs) into a single
  zip archive; combine the PDF outputs of the job into one PDF in step order with bookmarks per
  source; and write a manifest (`manifest.json` and a plain checksum list) with name, size and
  SHA-256 of every file in the package, plus the project revision and the board content hash.
- Tests: req_out_149_job_results_in_single_zip_archive;
  req_out_150_pdf_outputs_combined_into_one_pdf (page count is the sum; text still searchable);
  req_out_151_manifest_with_checksum_for_each_file (checksums verify; a changed byte is detected).
- Review focus: Deterministic archive and manifest (sorted, fixed timestamps from the job context);
  the manifest does not list itself; PDF merge keeps fonts and outlines valid.

#### T4.141 Stale output detection [S]
- Requirements: REQ_OUT_171
- Architecture: ARCH_OUT_009
- Depends on: T4.062
- Files: crates/ticad-project/src/job_stale.rs (new); crates/ticad-project/tests/job_stale.rs (new)
- Do: `output.status`: compare the output record (board revision and checksum per generated file)
  with the current design and the files on disk and flag each output as current, stale (design
  changed since), modified (file changed since generation) or missing; shown in the Output Jobs
  panel and in the design status.
- Tests: req_out_171_outputs_older_than_design_flagged_stale (generate, move a track: all outputs
  stale; regenerate: current; edit a file by hand: modified).
- Review focus: Based on content hashes, not file times; view-only changes do not make outputs
  stale.

#### T4.142 Release gating policy [S]
- Requirements: REQ_RUL_169
- Architecture: ARCH_OUT_009
- Depends on: T4.062
- Files: crates/ticad-project/src/job_gate.rs (new); crates/ticad-project/tests/job_gate.rs (new)
- Do: A design setting, block or warn, applied whenever manufacturing output is generated (single
  export, job or release) while error-level violations or out-of-date zone fills remain: block
  refuses with the list of reasons and the commands that fix them; warn proceeds and records the
  warning in each step result and in the manifest.
- Tests: req_rul_169_block_or_warn_on_error_violations_or_stale_fills (each policy with each
  condition: four cases).
- Review focus: Applies to every route to output (GUI, tl, MCP, CLI) because it sits in the
  framework; UIG-114 (message offers Run DRC and Fill All Zones).

#### T4.143 Command-line exports and output jobs [S]
- Requirements: REQ_OUT_154, REQ_OUT_155
- Architecture: ARCH_API_007, ARCH_OUT_009
- Depends on: T4.062
- Files: apps/ticad/src/export_cmd.rs (new); apps/ticad/src/main.rs (two match arms);
  apps/ticad/tests/export_cli.rs (new)
- Do: `ticad export GENERATOR BOARD [-o DIR] [key=value ...]` for every registered generator, with
  options generated from the generator's settings schema, and `ticad job FILE [--variant V] [-o
  DIR]` running a whole output job; both headless, printing per-output status and exiting non-zero
  on any failure. The existing `ticad fab` stays as an alias for its current set of outputs.
- Tests: req_out_154_each_export_runs_from_command_line (test iterates the generator registry: each
  produces the same bytes as its registry command);
  req_out_155_whole_output_job_runs_from_command_line (exit status reflects a failed validation
  step); existing_ticad_fab_output_unchanged.
- Review focus: No display or GPU unless the generator renders; generators added later in this stage
  are covered by the registry-driven test without edits.

#### T4.144 Output Jobs panel [M]
- Requirements: REQ_OUT_152, REQ_OUT_153
- Architecture: ARCH_OUT_009
- Depends on: T4.062
- Files: crates/ticad-ui/src/panels/jobs.rs (new); crates/ticad-ui/tests/jobs_panel.rs (new)
- Do: An Output Jobs panel: the project's jobs, the ordered steps of the selected job in a table
  (generator, variant, source, destination, status, staleness), step settings in the Properties
  panel through the generator's schema, and Run Job, Run Step, Preview and Open Folder commands.
  Running shows progress in the status bar and each step's success or failure with its message in
  the table.
- Tests: req_out_152_run_job_from_panel_in_one_action; req_out_153_per_output_status_shown_in_panel
  (UI test with one failing step).
- Review focus: UIG-089, UIG-100..103, UIG-110 and UIG-112 (progress, notification when unfocused),
  UIG-114, UIG-119, UIG-133 (status as icon and text).

#### T4.145 Viewer measurement and display modes [S]
- Requirements: REQ_OUT_165, REQ_OUT_166
- Architecture: ARCH_OUT_010
- Depends on: T4.067
- Files: crates/ticad-ui/src/fab_viewer_modes.rs (new); crates/ticad-ui/tests/fab_viewer_modes.rs
  (new)
- Do: In the fabrication data viewer: the canvas's measurement tool snapping to flash centres, draw
  end points and drill hits; and three display modes for the loaded layers, sketch (outlines),
  exclusive-or (overlaps of layers show as gaps) and opacity (per-layer transparency), switchable
  per view.
- Tests: req_out_165_measure_between_points_in_viewer (distance between two flashes equals the pad
  pitch of the source board); req_out_166_viewer_sketch_xor_and_opacity_modes (screenshot
  assertions).
- Review focus: Uses the standard measurement tool and overlay; UIG-062 (mode change indicator),
  UIG-051 (snap glyph).

#### T4.146 Viewer attribute highlighting [S]
- Requirements: REQ_OUT_167
- Architecture: ARCH_OUT_010
- Depends on: T4.067
- Files: crates/ticad-ui/src/fab_viewer_attrs.rs (new); crates/ticad-ui/tests/fab_viewer_attrs.rs
  (new)
- Do: Show the net, component, pin, aperture function and D-code of an X2 or X3 object on hover and
  in the Properties panel, and highlight all objects sharing a chosen attribute value
  (`fabview.highlight net=GND`, `component=U3`, `dcode=12`, `function=SMDPad`), with lists of nets,
  components and apertures to pick from.
- Tests: req_out_167_viewer_shows_and_highlights_net_component_pin_function_dcode (highlight a net:
  exactly its objects are lit; properties show the five attributes).
- Review focus: UIG-047 (highlight dimming), UIG-053 (hover information within budget), UIG-099
  (read-only values selectable).

#### T4.147 Output preview [S]
- Requirements: REQ_OUT_170
- Architecture: ARCH_OUT_010
- Depends on: T4.067
- Files: crates/ticad-ui/src/output_preview.rs (new); crates/ticad-ui/tests/output_preview.rs (new)
- Do: `output.preview GENERATOR|STEP`: run the generator into an in-memory `OutputSink` and open the
  result without writing files: Gerber and drill data in the fabrication data viewer, vector plots
  and drawings as a rendered page view, text outputs (BOM, placement, reports) as a table or text
  view. Write Files from the preview writes exactly the previewed bytes. The
  Output Jobs panel's Preview Step (T4.144) passes only the generator name: change it to pass the
  step.
- Tests: req_out_170_preview_each_output_before_writing (preview Gerber, PDF and BOM: nothing on
  disk until Write Files; written bytes equal the previewed ones).
- Review focus: Every generator is previewable through the sink (generic fallback: file list with
  sizes and text); preview generation is a job.

#### T4.148 Read-only viewer for released outputs [S]
- Requirements: REQ_OUT_178
- Architecture: ARCH_OUT_010, ARCH_UI_018
- Depends on: T4.021, T4.067
- Files: crates/ticad-ui/src/release_viewer.rs (new); crates/ticad-ui/tests/release_viewer.rs (new)
- Do: `release.view DIR|ZIP`: open a release package read-only: its manifest as a file list with
  checksum verification, fabrication data in the viewer, PDFs and drawings as page views, BOM and
  placement as tables, with navigation, measurement and search but no editing; reachable as `ticad
  view PACKAGE` from a shell.
- Tests: req_out_178_read_only_viewer_for_released_outputs_and_documentation (open a package: every
  listed file opens; edit commands are disabled with the reason; a tampered file is flagged).
- Review focus: UIG-067 (disabled commands say why), UIG-103; archives are untrusted (no extraction
  outside a temporary directory).

#### T4.149 Board reconstruction from manufacturing data [M]
- Requirements: REQ_LIB_176
- Architecture: ARCH_IO_003, ARCH_OUT_010
- Depends on: T4.069, T4.070, T4.071
- Files: crates/ticad-interop/src/import/reconstruct.rs (new);
  crates/ticad-interop/tests/reconstruct.rs (new)
- Do: Importers that rebuild a board from Gerber and drill sets, ODB++ jobs and IPC-2581 files:
  layers and stack from the job data, copper converted to tracks (draws), pads (flashes, grouped
  into footprints where component data exists, otherwise loose pads), vias (drill hits with matching
  flashes) and regions to zones or polygons; nets from attributes or netlists where present,
  otherwise from connectivity; outline from the profile.
- Tests: req_lib_176_board_reconstructed_from_gerber_drill_odb_ipc2581 (corpus board exported in the
  three forms and reconstructed: same pad, via and track counts per layer, same connectivity
  partition, 0 shorts between reconstructed nets).
- Review focus: States in the ImportReport what was inferred rather than read; without attributes,
  net names are generated deterministically.

#### T4.150 DFM check on output data [S]
- Requirements: REQ_OUT_187
- Architecture: ARCH_DRC_009, ARCH_OUT_010
- Depends on: T4.023, T4.062
- Files: crates/ticad-fab/src/output_dfm.rs (new); crates/ticad-fab/tests/output_dfm.rs (new)
- Do: Run the manufacturability suite on generated data instead of the design: load the generated
  Gerber and drill files as a board of graphics and run the profile's checks that apply to plain
  geometry (minimum feature and gap, annular ring from flashes and hits, mask slivers, copper to
  outline, drill to drill). Available as `output.dfm DIR` and as a job validation step kind.
- Tests: req_out_187_dfm_check_runs_on_output_data (outputs of a board with a 0.05 mm sliver and a
  thin annular ring: both reported at their locations; clean board: none).
- Review focus: Reuses registered checks through `run_suite`, nothing re-implemented; limits from
  the profile.

#### T4.151 Altium board importer [M]
- Requirements: REQ_LIB_169, REQ_LIB_172, REQ_LIB_191
- Architecture: ARCH_IO_003
- Depends on: T4.016, T4.082
- Files: crates/ticad-interop/src/import/altium/build.rs (new);
  crates/ticad-interop/tests/import_altium.rs (new)
- Do: An `Importer` for Altium .PcbDoc (binary and ASCII) that maps the decoded records to a board:
  layer stack and layer mapping, outline from the board region, components to footprints with pads
  (padstack shapes per layer), tracks, arcs, vias with spans, polygons and regions to zones and
  copper shapes, texts, dimensions, classes to net classes, and rules translated where ticad has an
  equivalent (clearance, width, via style, plane connect, mask and paste expansion); the rest goes to
  the report. Keep the Altium identities: on each footprint, hidden fields named `altium:<KEY>` for
  UNIQUEID and every SOURCE* property of the component record; at board level, the Altium layer
  names, the board record's properties and the untranslated rule records verbatim, stored in the
  board's properties under `altium:` keys so they survive save and load in the KiCad-format file.
  An Altium board after "Update PCB" from a schematic (components placed off-board, no copper) is
  the main use: it imports with every net and footprint.
- Tests: req_lib_169_altium_board_import (sample boards: counts equal KiCad's import of the same
  files; integrity check passes; DRC connectivity shows no unexpected opens);
  req_lib_172_altium_rules_and_net_classes_translated;
  req_lib_191_altium_identities_stored_and_survive_save_and_load.
- Review focus: Rule scopes that cannot be expressed are reported with their source text; units
  exact; nothing dropped silently; identity fields hidden from silkscreen and fabrication output.
#### T4.152 Allegro board importer [M]
- Requirements: REQ_LIB_169, REQ_LIB_172
- Architecture: ARCH_IO_003
- Depends on: T4.083
- Files: crates/ticad-interop/src/import/allegro/build.rs (new);
  crates/ticad-interop/tests/import_allegro.rs (new)
- Do: Map the decoded Allegro records to a board: stack and layer mapping (classes and subclasses to
  layers), outline, symbols to footprints with padstacks, clines and vias, shapes to zones, text,
  and physical and spacing constraint sets to net classes and rules where equivalent.
- Tests: req_lib_169_allegro_board_import (sample boards: counts equal reference figures; integrity
  check passes); req_lib_172_allegro_constraints_translated_to_rules_and_net_classes.
- Review focus: Constraint regions and other untranslatable constraints are reported; dynamic shapes
  import as zones to refill, not as frozen copper, and the report says so.

#### T4.153 3D projection modes and thickness scaling [S]
- Requirements: REQ_LIB_121, REQ_LIB_129
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/projection.rs (new); crates/ticad-3d/tests/projection.rs (new)
- Do: Switch the 3D viewer between orthographic and perspective projection keeping the framed
  extent, and a board-thickness scale factor (1 to 50) that stretches stack heights for inspection
  without moving component seating relative to the surfaces. Commands `view3d.projection`,
  `view3d.thickness_scale`.
- Tests: req_lib_121_orthographic_and_perspective_projection (parallel edges stay parallel only in
  orthographic; framed extent kept); req_lib_129_board_thickness_scaled_for_inspection (layer
  heights multiplied; component models sit on the scaled surface).
- Review focus: View state, not board state (no commit, no undo step); UIG-062 indicator on change.

#### T4.154 3D mouse input [S]
- Requirements: REQ_LIB_122
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-ui/src/spacemouse.rs (new); crates/ticad-ui/tests/spacemouse.rs (new)
- Do: Accept six-degree-of-freedom input from a 3D mouse through the open spacenav protocol (a
  connection to the spacenavd socket, on a service thread, optional at run time): translation and
  rotation events drive the 3D viewer's camera, with sensitivity and axis inversion in Preferences;
  its buttons are bindable like keys.
- Tests: req_lib_122_3d_mouse_navigates_3d_viewer (a fake spacenav socket sends motion events: the
  camera moves accordingly; absent daemon: no error, no polling cost).
- Review focus: No vendor SDK linked; device I/O never on the UI thread; UIG-003 (an accelerator
  only: everything stays reachable without the device).

#### T4.155 3D materials from the layer stack [S]
- Requirements: REQ_LIB_123
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/materials.rs (new); crates/ticad-3d/tests/materials.rs (new)
- Do: A realistic material mode: board body, solder mask, silkscreen and surface finish coloured
  from the layer stack's physical properties (mask colour and opacity over copper and over laminate,
  legend colour, finish as gold, tin or bare copper, dielectric colour), with the layer-colour mode
  still selectable.
- Tests: req_lib_123_board_mask_silkscreen_finish_coloured_from_stack (change mask colour to blue
  and finish to gold: rendered pixels on mask and exposed pads change accordingly).
- Review focus: Colours from the stack and theme tokens, no literals in widget code (UIG-027); mask
  over copper is visibly distinct from mask over laminate.

#### T4.156 3D visibility, presets and not-fitted display [S]
- Requirements: REQ_LIB_125, REQ_LIB_126, REQ_BRD_197
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/visibility.rs (new); crates/ticad-ui/src/view3d_visibility.rs (new);
  crates/ticad-3d/tests/visibility.rs (new)
- Do: 3D visibility state: individual layers, and object classes (THT, SMD and virtual components,
  DNP components, models, zones, user layers), toggled from a section of the 3D View panel and by
  `view3d.show` and `view3d.hide`; named presets saved and recalled (`view3d.preset_save`,
  `view3d.preset_load`), stored with the project; and not-fitted components of the active variant
  drawn distinctly (translucent with a hatch pattern, or hidden, by setting).
- Tests: req_lib_125_toggle_layers_and_object_classes_in_3d;
  req_lib_126_save_and_recall_3d_visibility_presets;
  req_brd_197_not_fitted_components_distinguished_in_3d (screenshot and scene-node assertions).
- Review focus: UIG-133 (not-fitted not by colour alone: pattern or translucency), UIG-093 (changes
  apply at once), UIG-021; presets are design settings.

#### T4.157 3D cross-section plane [S]
- Requirements: REQ_LIB_127
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/clip.rs (new); crates/ticad-3d/tests/clip.rs (new)
- Do: An adjustable cutting plane in the 3D viewer: along X, Y or Z, with offset, tilt about two
  axes and invert, clipping board and components, with the cut faces capped in each material's
  colour so that the stack and via barrels read in section. Commands `view3d.section`.
- Tests: req_lib_127_cutting_plane_any_axis_offset_tilt_invert (plane through a via: the image shows
  the barrel and the layer stack; invert shows the other half).
- Review focus: Clipping in the shader with stencil capping, no geometry rebuild per drag (stays
  within the frame budget).

#### T4.158 3D measurement [S]
- Requirements: REQ_LIB_128
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/measure.rs (new); crates/ticad-3d/tests/measure.rs (new)
- Do: A 3D measure tool: pick points, edges and faces of board and component geometry (ray cast with
  snapping to vertices, edge midpoints and face planes) and report the distance, its components
  along X, Y and Z, and for parallel faces or edges the perpendicular distance.
- Tests: req_lib_128_measure_between_points_edges_and_faces_in_3d (top of a 2.5 mm component to the
  board surface: 2.5 mm; two parallel body faces: their spacing).
- Review focus: Picks use exact scene geometry, not the depth buffer; readout formatting per
  UIG-124..126; tool follows the tool framework (UIG-055..058).

#### T4.159 Folded rigid-flex 3D view [M]
- Requirements: REQ_BRD_025, REQ_LIB_130
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/fold.rs (new); crates/ticad-3d/tests/fold.rs (new)
- Do: Fold the board in the 3D view according to its bend lines (the bend definitions of the
  rigid-flex model: line, radius, angle, fold order): split the scene at bend lines, transform each
  rigid section and its components along the chain of bends, and curve the flex section over the
  bend radius. `view3d.fold fraction=0..1` folds and unfolds, with a slider; the folded state is
  used by the collision check when requested.
- Tests: req_brd_025_fold_and_unfold_board_in_3d_by_bend_lines (fraction 0 equals the flat scene;
  fraction 1 places a section at the expected transform for a 90 degree bend);
  req_lib_130_rigid_flex_board_shown_folded_per_bend_definitions (two bends in order; components
  move with their section).
- Review focus: Bends applied in fold order; flex length is preserved over the bend radius; folding
  is view state, not a board edit.

#### T4.160 Selection shared between 2D and 3D views [S]
- Requirements: REQ_UI_020
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-ui/src/view3d_select.rs (new); crates/ticad-ui/tests/view3d_select.rs (new)
- Do: Picking in the 3D view (ray cast to the scene node, back to its object UUID) changes the
  editor's selection, and the 3D view draws the selection halo for whatever is selected, so the 2D
  and 3D views stay synchronised through editor state without talking to each other; Zoom to
  Selection works in both.
- Tests: req_ui_020_3d_view_selection_synchronised_with_2d (select U3 in 2D: highlighted in 3D;
  click a component in 3D: selected in 2D and in the Properties panel).
- Review focus: UIG-048 (selection halo), UIG-087 (same modifiers as the canvas), UIG-106 (pick
  answered within budget); no direct coupling between the two views.

#### T4.161 3D image export [S]
- Requirements: REQ_LIB_131, REQ_OUT_064
- Architecture: ARCH_3D_001
- Depends on: T4.088
- Files: crates/ticad-3d/src/image.rs (new); crates/ticad-3d/tests/image.rs (new)
- Do: `Scene3d::render_image(size, view) -> Image` offscreen, and on it: `view3d.export_image FILE
  [size=] [format=png|jpeg]` and copy to clipboard at a user-chosen resolution; and a `render3d`
  generator with size, side or preset view, zoom, background (colour or transparent) and quality
  (sample count, JPEG quality) for jobs and the command line. Agents get the image in the reply.
- Tests: req_lib_131_3d_images_as_png_jpeg_and_clipboard_at_chosen_resolution;
  req_out_064_3d_render_to_png_or_jpeg_with_size_side_zoom_background_quality (headless on lavapipe:
  image dimensions, background pixels and side as set).
- Review focus: Works without a window; large sizes render in tiles; same scene and materials as the
  viewer.

#### T4.162 Counterbore and countersink in the 3D view [S]
- Requirements: REQ_BRD_045
- Architecture: ARCH_OUT_003, ARCH_3D_001
- Depends on: T4.007, T4.028
- Files: crates/ticad-3d/src/holes.rs (new); crates/ticad-3d/tests/holes.rs (new)
- Do: Cut counterbores (cylindrical recess of given diameter and depth) and countersinks (cone of
  given angle and diameter) into the board body of the 3D scene on the side each is defined for.
- Tests: req_brd_045_counterbore_and_countersink_shown_in_3d (scene mesh has the recess: section
  profile through each hole matches diameter, depth and angle).
- Review focus: Same hole data as the drill outputs; body mesh stays watertight.

#### T4.163 3D model alignment preview and aids [M]
- Requirements: REQ_LIB_116, REQ_LIB_117
- Architecture: ARCH_3D_002
- Depends on: T4.087, T4.088
- Files: crates/ticad-ui/src/model_align.rs (new); crates/ticad-3d/src/align.rs (new);
  crates/ticad-ui/tests/model_align.rs (new)
- Do: In the footprint editor, a 3D preview that updates live while the user edits a model's offset,
  rotation and scale, with the pads and outline drawn under the model; and alignment aids: align a
  picked model face to the board surface, snap a picked model vertex to a footprint point, and
  automatic mapping that chooses the top, bottom, XY and Z orientation from the model's bounding box
  and lead positions. Commands `model.align_face`, `model.snap_vertex`, `model.auto_align`.
- Tests: req_lib_116_live_3d_preview_while_aligning_model (UI test: change rotation, next frame
  shows it); req_lib_117_align_face_to_board_snap_to_vertices_and_auto_mapping (a model stored lying
  on its side is seated by auto-align: leads on pads within 0.05 mm).
- Review focus: UIG-098 (numeric fields), UIG-106 (preview follows input within budget; heavy
  meshing off the UI thread), UIG-057..058 (tool prompts for picks).

#### T4.164 3D collision checks [M]
- Requirements: REQ_BRD_205, REQ_BRD_206
- Architecture: ARCH_DRC_005, ARCH_3D_002
- Depends on: T4.087, T4.092
- Files: crates/ticad-drc/src/collision3d.rs (new); crates/ticad-drc/tests/collision3d.rs (new)
- Do: Register two checks: overlaps between the 3D models of components, and overlaps between
  component models and imported mechanical bodies, each reported with the overlapping pair, the
  location and their vertical clearance (negative when interpenetrating; near misses below a rule's
  minimum are reported too). Broad phase on bounding boxes in the spatial index, then mesh or solid
  intersection through `intersect`.
- Tests: req_brd_205_component_model_overlaps_with_vertical_clearance (two parts overlapping in XY
  with bodies 0.3 mm apart vertically, and two interpenetrating: both reported with the figures);
  req_brd_206_component_to_mechanical_body_overlaps (a tall capacitor against an enclosure lid).
- Review focus: Runs as tiled parallel work with identical results at every thread count; mesh-based
  fallback works without the `occt` feature; violations are ordinary DRC markers.

#### T4.165 STEP board assembly export [M]
- Requirements: REQ_LIB_137
- Architecture: ARCH_3D_002
- Depends on: T4.087
- Files: crates/ticad-3d/src/export_step.rs (new); crates/ticad-3d/tests/export_step.rs (new)
- Do: The STEP generator: board body and component models as an assembly in AP214 or AP242, with
  options to include copper, mask and silkscreen as solids, to include or exclude DNP, virtual and
  unmodelled parts, to substitute models (a mapping file; primitive bodies for missing models), to
  set the origin (absolute, grid, drill or place origin, board centre), and to fuse shapes or keep
  them separate. Command `export.step`.
- Tests: req_lib_137_step_assembly_ap214_or_ap242_with_content_origin_and_fuse_options (file re-read
  through the kernel: part count, bounding box and board volume equal expectations for each option;
  compared with kicad-cli's STEP export on corpus boards for bounding box and component count).
- Review focus: A job with progress and cancel; component names are the reference designators; needs
  the `occt` feature and says so; deterministic entity order.

#### T4.166 3D mesh export: VRML, glTF, STL, PLY [M]
- Requirements: REQ_LIB_138
- Architecture: ARCH_3D_002
- Depends on: T4.087
- Files: crates/ticad-3d/src/export_mesh.rs (new); crates/ticad-3d/tests/export_mesh.rs (new)
- Do: Native writers for the 3D board (scene meshes with materials and transforms): VRML 2.0, glTF
  2.0 (also the binary GLB form), STL (binary and ASCII) and PLY, with the same content options as
  the STEP export and a units option. Commands `export.vrml`, `export.gltf`, `export.stl`,
  `export.ply`; all generators.
- Tests: req_lib_138_3d_board_exported_as_vrml_gltf_stl_ply (each file read back by a test reader:
  triangle count and bounding box equal the scene's; glTF passes the reference validator where
  installed).
- Review focus: No kernel feature needed; deterministic output; STEP-only component models are
  meshed through the kernel when available and otherwise reported as omitted.

#### T4.167 Generated 3D body with a footprint [S]
- Requirements: REQ_LIB_068
- Architecture: ARCH_LIB_004, ARCH_3D_002
- Depends on: T4.008, T4.090
- Files: crates/ticad-lib/src/gen_body.rs (new); crates/ticad-lib/tests/gen_body.rs (new)
- Do: On request, the land-pattern generators of ARCH_LIB_004 also produce a 3D body from the same
  package parameters (body length, width, height, standoff, lead span and size): as basic primitive
  bodies in the footprint, or as a parametric STEP file with body and leads, aligned to the
  footprint. Option `body=primitive|step` of each generator.
- Tests: req_lib_068_generator_produces_aligned_primitive_or_step_body (SOIC-8 and 0603 chip: body
  dimensions equal the parameters; leads over pads within 0.05 mm; STEP form re-read through the
  kernel).
- Review focus: Off unless requested; STEP form needs the `occt` feature, primitive form does not;
  regenerates with the footprint.

#### T4.168 IDX change review [S]
- Requirements: REQ_LIB_145
- Architecture: ARCH_MCAD_001
- Depends on: T4.097
- Files: crates/ticad-ui/src/panels/mcad.rs (new); crates/ticad-ui/tests/mcad_panel.rs (new)
- Do: A Mechanical Changes panel for a received proposal: a table of items (kind, object, change,
  before and after), each previewed on the canvas with the before and after outlines when selected,
  with Accept and Reject per item and for all; Apply commits the accepted items as one commit and
  writes the response file. The same through `mech.accept ITEM`, `mech.reject ITEM`, `mech.apply`.
- Tests: req_lib_145_accept_or_reject_each_received_idx_change_item_by_item (proposal with three
  items: accept two, reject one; the board has the two; the response lists all three with their
  states).
- Review focus: UIG-089 (panel), UIG-100..102, UIG-060-style before and after preview, UIG-119; one
  undo step for the applied items.

#### T4.169 IDX transaction history [S]
- Requirements: REQ_LIB_146
- Architecture: ARCH_MCAD_001
- Depends on: T4.097
- Files: crates/ticad-interop/src/idx/history.rs (new); crates/ticad-interop/tests/idx_history.rs
  (new)
- Do: Keep a history of IDX exchanges with the project (`mcad/history.toml` plus the exchanged
  files): each baseline, proposal sent or received and response, with date, author, direction, item
  count and per-item outcome, and the agreed state after it; `mech.history` lists it and any entry
  can be opened for inspection.
- Tests: req_lib_146_transaction_history_of_idx_exchanges (baseline, one sent and one received
  proposal: three entries with outcomes; survives reload; merges under version control).
- Review focus: Text files written deterministically; history is append-only.

#### T4.170 Git merge, rebase, stash-pop and revert through the board merge [M]
- Requirements: REQ_UI_240, REQ_UI_291
- Architecture: ARCH_IO_007, ARCH_IO_010
- Depends on: T4.098, T4.100
- Files: crates/ticad-project/src/vcs_merge.rs (new); apps/ticad/src/merge_driver.rs (new);
  apps/ticad/src/main.rs (one match arm); crates/ticad-project/tests/vcs_merge.rs (new)
- Do: `git.merge`, `git.rebase`, `git.stash pop` and `git.revert` for commits touching board,
  footprint or rule files: ticad does not let Git merge the text; for each such file it takes the
  three versions, runs the board merge and stages the result, leaving the operation in progress when
  conflicts remain (`git.merge_continue`, `git.merge_abort`); other files merge as Git does. `ticad
  merge-driver BASE OURS THEIRS` runs the same merge for command-line Git, registered through
  `.gitattributes` by `git.install_merge_driver`.
- Tests: req_ui_240_merge_rebase_stash_pop_revert (scripted on a temporary project);
  req_ui_291_git_merge_of_two_board_branches_uses_object_merge (two branches with independent edits
  merge cleanly where a text merge would conflict; a real conflict leaves the merge in progress with
  the conflict listed); merge_driver_gives_same_result_as_in_app_merge.
- Review focus: A merge cannot be committed while conflicts remain; abort restores the pre-merge
  state exactly; rebase replays commit by commit through the same routine.

#### T4.171 Merge conflict resolution commands [S]
- Requirements: REQ_UI_291
- Architecture: ARCH_IO_010
- Depends on: T4.100
- Files: crates/ticad-project/src/merge_resolve.rs (new);
  crates/ticad-project/tests/merge_resolve.rs (new)
- Do: The merge state as a document mode: the conflict list, and commands `merge.take_ours`,
  `merge.take_theirs`, `merge.take_both` (where both objects can coexist) and `merge.edit` (resolve
  by an ordinary edit of the object), per conflict or for all, each an undoable commit; DRC and
  connectivity run on the merged board and their findings are part of the merge status.
- Tests: req_ui_291_each_conflict_resolved_by_ours_theirs_both_or_edit (four conflicts resolved four
  ways; the result is as chosen; `merge.status` reports none left and the DRC findings).
- Review focus: Usable entirely from tl and MCP; resolving is undoable; take-both gives the second
  object a new UUID deterministically.

#### T4.172 Commit history panel with branch graph [M]
- Requirements: REQ_UI_292
- Architecture: ARCH_IO_007, ARCH_IO_009
- Depends on: T4.101, T4.102
- Files: crates/ticad-ui/src/panels/git_history.rs (new); crates/ticad-project/src/vcs_graph.rs
  (new); crates/ticad-ui/tests/git_history_panel.rs (new)
- Do: A Commits panel (panel ID `git_history`; the History panel of the UI guide is the undo history
  of stage 2) drawing the project's commit history as a branch graph (lanes for branches, merge
  edges, refs and tags as labels, author, date and subject per row), loaded incrementally by a job
  for long histories; selecting one commit shows its changed files; selecting two and Compare Boards
  opens the board comparison between them; Compare With Working Board for one.
- Tests: req_ui_292_commit_history_as_branch_graph_and_compare_any_two_commits (UI test on a
  repository with two merged branches: lanes and merge edge drawn as the stored layout; pick two
  commits, the Differences panel lists the edits between them); graph_layout_is_deterministic.
- Review focus: UIG-089, UIG-100..103, UIG-107 and UIG-110 (history walked off the UI thread,
  incrementally), UIG-133 (branches distinguished by lane and label, not colour alone), UIG-102
  (keyboard use).

#### T4.173 Git panel and menu [M]
- Requirements: REQ_UI_240
- Architecture: ARCH_IO_007
- Depends on: T4.098, T4.099
- Files: crates/ticad-ui/src/panels/git.rs (new); crates/ticad-ui/tests/git_panel.rs (new)
- Do: A Git panel: changed files with staging check cells, the commit message field and Commit, the
  current branch with a branch switcher, Fetch, Pull and Push with ahead and behind counts, stash
  and tag lists; menu entries and palette commands for every `git.*` command; Clone and Init from
  the File menu. Every control invokes a registry command.
- Tests: req_ui_240_all_git_operations_reachable_in_gui (UI test: init, stage, commit, branch,
  switch, tag, stash through the panel; a generated check that every operation named in the
  requirement has a registry command with a menu path).
- Review focus: UIG-002 (every command reachable from the menu and palette), UIG-066 (console echo),
  UIG-110, UIG-114 (push rejected says why and what to do), UIG-119..120, UIG-089.

#### T4.174 Violation history across revisions [S]
- Requirements: REQ_RUL_208
- Architecture: ARCH_DRC_008, ARCH_IO_009
- Depends on: T4.101
- Files: crates/ticad-drc/src/history.rs (new); crates/ticad-drc/tests/history.rs (new)
- Do: `drc.compare A B`: obtain the DRC results of two revisions (stored results where the report of
  ARCH_DRC_008 exists for that revision, otherwise run DRC on the board loaded from the commit, as a
  job) and classify violations as new, fixed or persisting by matching on check, objects (UUIDs) and
  location; shown in the violation browser with a state column and filter.
- Tests: req_rul_208_drc_results_compared_between_revisions_new_fixed_persisting (revision 2 fixes
  one clearance error and adds one: one fixed, one new, the rest persisting).
- Review focus: Matching survives a violation that moved slightly with its objects; uses the common
  comparison routine's matching; state shown as text and icon (UIG-133).

#### T4.175 Session: host, join and live co-editing [M]
- Requirements: REQ_UI_244
- Architecture: ARCH_NET_001, ARCH_NET_003, ARCH_NET_005
- Depends on: T4.104, T4.105, T4.106
- Files: crates/ticad-collab/src/session.rs (new); crates/ticad-collab/src/join.rs (new);
  apps/ticad/src/collab_cmd.rs (new); apps/ticad/src/main.rs (one match arm);
  crates/ticad-collab/tests/session.rs (new)
- Do: `Session::host(options) -> Invitation` and `Session::join(invitation)`: wire the sequencer,
  the prediction client and the transport to a board session. Join: the host sends the board at a
  sequence number as compressed board text on the bulk stream (written from a snapshot by a worker,
  so the session does not pause), with the project files the board needs, then the commits accepted
  since; the joiner loads, applies and is live. Commands `collab.host`, `collab.join`,
  `collab.leave`, `collab.remove_peer`; `ticad collab host BOARD` and `ticad collab join INVITATION`
  headless for agents and tests. No central server anywhere.
- Tests: req_ui_244_peers_connect_directly_to_host_and_edit_same_board (multi-process: a host and
  two peers on loopback through the impaired link at 40 ms and 1 % loss each run a scripted edit
  sequence; all three end with identical board hashes at the same sequence number);
  join_during_editing_does_not_pause_host; version_mismatch_refused_with_reason.
- Review focus: Derived data (connectivity, DRC, fills) is never sent, recomputed per peer and
  identical (ARCH_CORE_009); zone refill replicated as an instruction; an agent joins as an ordinary
  peer; no address other than the invitation's is contacted.

#### T4.176 Claims on regions and objects [S]
- Requirements: REQ_UI_245
- Architecture: ARCH_NET_001
- Depends on: T4.104
- Files: crates/ticad-collab/src/claim.rs (new); crates/ticad-collab/tests/claim.rs (new)
- Do: `Claim { region or object set }` as a commit kind ordered by the host like any other: the host
  rejects edits by other authors inside a claimed region or to claimed objects with the claim's
  owner named; claims are released by their owner, by the host, or when the owner leaves. Commands
  `collab.claim`, `collab.release`.
- Tests: req_ui_245_claim_prevents_conflicting_edits_by_others (peer B's move of a footprint claimed
  by A is rejected naming A; after release it is accepted; two overlapping claims: the first in host
  order wins).
- Review focus: Claims are ephemeral session state, never saved in the board; a departed peer's
  claims cannot be left dangling.

#### T4.177 Presence on datagrams [M]
- Requirements: REQ_UI_247
- Architecture: ARCH_NET_004
- Depends on: T4.106
- Files: crates/ticad-collab/src/presence.rs (new); crates/ticad-collab/tests/presence.rs (new)
- Do: `Presence { peer, pointer, view rectangle, selection, tool, preview geometry }` sent as
  numbered, self-contained datagrams at up to 30 per second while changing and once per second
  otherwise; large selections go once on the reliable stream when they change. The host relays each
  peer's presence only to peers whose view rectangle overlaps it or who follow that peer. Receivers
  keep the newest per peer and interpolate pointer positions.
- Tests: req_ui_247_name_pointer_selection_tool_and_route_in_progress_reach_other_peers (through the
  impaired link with 10 % loss: the receiver's presence state converges to the sender's within 100
  ms of each change); presence_late_datagram_never_overwrites_newer;
  presence_not_relayed_to_peers_looking_elsewhere;
  presence_never_enters_commits_undo_or_saved_board.
- Review focus: Datagram size bounded below the path MTU (preview geometry simplified or truncated);
  rate limiting on the sender and the relay; presence from an unadmitted source is ignored.

#### T4.178 Host port mapping request [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_NET_003
- Depends on: T4.106
- Files: crates/ticad-collab/src/portmap.rs (new); crates/ticad-collab/tests/portmap.rs (new)
- Do: When hosting, ask the router for a UDP port mapping through PCP, NAT-PMP or UPnP where it
  offers one, add the mapped public address to the invitation's address list beside the LAN, IPv6
  and VPN addresses, renew while hosting and remove on leave. Off by a host option. No relay and no
  hole punching.
- Tests: portmap_requests_and_releases_mapping (against a fake gateway on loopback);
  portmap_absent_gateway_times_out_quietly; invitation_lists_all_reachable_addresses.
- Review focus: Only the local gateway is contacted and only when the user hosts; bounded timeouts
  on a service thread; failure is a status message, not an error dialog (UIG-113).

#### T4.179 Comments on the canvas and Comments panel [M]
- Requirements: REQ_UI_250
- Architecture: ARCH_UI_018
- Depends on: T4.107
- Files: crates/ticad-ui/src/panels/comments.rs (new); crates/ticad-ui/src/overlays/comments.rs
  (new); crates/ticad-ui/tests/comments.rs (new)
- Do: Show comments on the canvas as constant-size glyphs at their anchors (open and resolved
  distinguished by shape, with the reply count), with a hover card of the first lines, and in a
  Comments panel: a filterable table of threads (status, author, assignee, date, first line) with
  the selected thread's replies below and a reply field; selecting a row zooms to the anchor and
  selecting a glyph selects the row. A Comment tool places a new comment.
- Tests: req_ui_250_comments_shown_on_canvas_and_in_panel (UI test: three threads, one resolved:
  glyphs at anchors, panel rows, row selection zooms, glyph selection selects the row).
- Review focus: UIG-045..046 (overlay glyph distinct by shape, constant size), UIG-054 (hover card
  rules), UIG-089, UIG-100..103, UIG-133, UIG-021 (panel toggle and palette command).

#### T4.180 Read-only viewer mode [S]
- Requirements: REQ_UI_252
- Architecture: ARCH_UI_018
- Depends on: T4.021, T4.107
- Files: crates/ticad-ui/src/viewer_mode.rs (new); apps/ticad/src/main.rs (`view --read-only` arm);
  crates/ticad-ui/tests/viewer_mode.rs (new)
- Do: `ticad view BOARD` and File ▸ Open Read-Only: the same program with a read-only session:
  navigation, layer control, measurement, search and go-to, inspection, and comments and markup
  work; every editing command is disabled with the reason; the title and status bar show a permanent
  Read-Only indicator; the board file is never written (comments go to the review files).
- Tests: req_ui_252_viewer_mode_offers_navigation_measurement_search_comments_but_no_editing
  (generated test: every registry command flagged as editing is disabled with the reason; measure,
  search and comment succeed; the board file's bytes are unchanged afterwards).
- Review focus: UIG-024 (permanent indicator), UIG-067 (reason in tooltip and palette), UIG-018
  (title); enforcement is the session flag, the UI only reflects it.

#### T4.181 Signal integrity simulation export [M]
- Requirements: REQ_RUL_191, REQ_RUL_141
- Architecture: ARCH_SIG_005
- Depends on: T4.036, T4.037, T4.109
- Files: crates/ticad-signal/src/simexport/si.rs (new); crates/ticad-signal/tests/simexport_si.rs
  (new)
- Do: The signal-integrity export kind: for the chosen nets, package their extracted interconnect
  (segments with width, layer, length and per-segment impedance and delay from ARCH_SIG_001, vias
  with spans and stubs, coupled neighbours within the margin), the layer stack, the IBIS model and
  pin assignments of their drivers and receivers from `SimSetup`, port definitions, and the resolved
  signal-integrity limits (overshoot, undershoot, slope, flight time) per net, written in the
  configured format with a JSON index of the run.
- Tests: req_rul_191_nets_with_interconnect_stack_ibis_assignments_and_ports_exported (two coupled
  nets on a corpus board: every segment and via present; model assignments and ports as set);
  req_rul_141_si_limits_written_into_simulation_export (limits in the index equal the resolved
  rules).
- Review focus: ticad computes no waveform; IBIS files are referenced or copied, not interpreted
  beyond listing models; index format documented and vendor-neutral.

#### T4.182 DC voltage drop simulation export [S]
- Requirements: REQ_RUL_193
- Architecture: ARCH_SIG_005
- Depends on: T4.109
- Files: crates/ticad-signal/src/simexport/dc.rs (new); crates/ticad-signal/tests/simexport_dc.rs
  (new)
- Do: The DC-drop export kind: chosen power nets with their copper geometry on every layer (tracks,
  filled zones, pads, vias with plating thickness), the stack with copper thickness and
  conductivity, and the source and sink definitions (pins, voltages, currents) from `SimSetup`.
- Tests: req_rul_193_power_nets_with_copper_stack_sources_and_sinks_exported (a 3.3 V net with one
  source and three sinks: geometry area equals the net's copper area; the definitions are in the
  index).
- Review focus: Needs current fills: refills or refuses with the reason; sum of sink currents
  checked against sources and reported.

#### T4.183 Power plane impedance simulation export [S]
- Requirements: REQ_RUL_195
- Architecture: ARCH_SIG_005
- Depends on: T4.109
- Files: crates/ticad-signal/src/simexport/pdn.rs (new); crates/ticad-signal/tests/simexport_pdn.rs
  (new)
- Do: The plane-impedance export kind: chosen power and ground planes with their shapes and the vias
  joining them, the stack, the decoupling components on those nets (reference, value, position,
  mounting pads and vias, model reference where assigned) and port definitions.
- Tests: req_rul_195_planes_with_stack_decoupling_components_and_ports_exported (plane pair with ten
  capacitors: all ten listed with positions and values; ports as set).
- Review focus: Decoupling components are found by connectivity to the chosen nets, with an override
  list in `SimSetup`.

#### T4.184 Thermal simulation export [S]
- Requirements: REQ_RUL_196
- Architecture: ARCH_SIG_005
- Depends on: T4.109
- Files: crates/ticad-signal/src/simexport/thermal.rs (new);
  crates/ticad-signal/tests/simexport_thermal.rs (new)
- Do: The thermal export kind: the copper distribution of every layer (geometry, or a copper density
  raster at a chosen cell size), the stack with thicknesses and materials, component power
  dissipation with positions, outlines and heights, and track currents per net from `SimSetup`.
- Tests: req_rul_196_copper_distribution_stack_component_power_and_track_currents_exported (density
  raster sums to the copper coverage report's figures; powers and currents as set).
- Review focus: Raster is deterministic at every thread count; units stated in the index.

#### T4.185 One-command external simulation [S]
- Requirements: REQ_RUL_219
- Architecture: ARCH_SIG_005
- Depends on: T4.109
- Files: crates/ticad-signal/src/simrun.rs (new); crates/ticad-signal/tests/simrun.rs (new)
- Do: `sim.run NAME`: export the data for the configured simulator into a new run folder and start
  its command line (argument vector with placeholders for the export path, run folder, project and
  revision) as a background job beside ticad; when it ends, load the optional result file in an open
  format (a CSV of limits exceeded as markers, a field raster as an overlay). One command, also a
  button per configured simulator in the Tools menu.
- Tests: req_rul_219_export_and_start_configured_simulator_with_one_command (a fake simulator script
  configured in ticad.toml receives the export and writes a result CSV: the run folder holds the
  export, the job reports the exit status, markers appear for the listed nets).
- Review focus: No simulator named or built in; arguments passed as a vector, never through a shell;
  the child is stopped by handle on cancel; a configuration from a newly opened project asks before
  its first run.

#### T4.186 Design references to library item revisions [S]
- Requirements: REQ_LIB_094, REQ_LIB_071
- Architecture: ARCH_LIB_006
- Depends on: T4.111
- Files: crates/ticad-lib/src/managed/reference.rs (new);
  crates/ticad-lib/tests/managed_reference.rs (new)
- Do: A footprint placed from a managed library records the item and the revision it came from
  (stored with the footprint's library link); `lib.pin_revision` and `lib.update_to_revision` change
  it; the library synchronisation of earlier stages compares against the pinned revision and reports
  newer ones without applying them.
- Tests: req_lib_094_design_references_specific_revision_of_managed_item (place at revision 2,
  publish revision 3: the board still resolves revision 2 and reports that 3 exists; update moves to
  3); req_lib_071_placed_footprint_records_library_nickname_item_name_and_managed_revision (placed
  from a plain library: nickname and name, no revision; placed from the managed library: also the
  revision; all three survive save and reload and are shown read-only in the properties panel).
- Review focus: Reference survives save, reload and archive; resolving an old revision reads the
  repository, not the working copy.

#### T4.187 Lifecycle states and enforcement [S]
- Requirements: REQ_LIB_095, REQ_LIB_096
- Architecture: ARCH_LIB_006
- Depends on: T4.111
- Files: crates/ticad-lib/src/managed/lifecycle.rs (new); crates/ticad-drc/src/lifecycle.rs (new);
  crates/ticad-lib/tests/managed_lifecycle.rs (new)
- Do: User-defined lifecycle states per managed library (a list in the library's configuration, for
  example new, in design, released, deprecated, obsolete, each marked allowed or disallowed for
  design use and for release), assigned per item with `lib.set_lifecycle`; and a check, registered
  with DRC and as a job validation step, that applies the user-selected action, block or warn, when
  a design or release uses an item in a disallowed state.
- Tests: req_lib_095_user_defined_lifecycle_state_assigned_to_item;
  req_lib_096_block_or_warn_when_design_or_release_uses_disallowed_state (obsolete part on the
  board: warn policy gives a warning; block policy fails placement of new instances and the release
  step).
- Review focus: State names are data, none hard-coded; state changes are recorded in the item's
  history.

#### T4.188 Where-used query [S]
- Requirements: REQ_LIB_097
- Architecture: ARCH_LIB_006
- Depends on: T4.111
- Files: crates/ticad-lib/src/managed/where_used.rs (new);
  crates/ticad-lib/tests/managed_where_used.rs (new)
- Do: `lib.where_used ITEM`: report in which components, libraries and boards, with revisions, a
  footprint, padstack or 3D model is used: within the managed library (components referring to
  footprints, footprints to padstacks and models), across the libraries of the library table, and
  across the boards of a user-configured list of project locations (indexed by a background job and
  cached).
- Tests: req_lib_097_where_used_reports_components_libraries_boards_with_revisions (a padstack used
  by two footprints, used by three components on two boards at different revisions: all listed).
- Review focus: Index is a job with progress; board locations are user configuration; results as a
  table (UIG-100).

#### T4.189 Shared library permissions and edit locking [M]
- Requirements: REQ_LIB_098, REQ_LIB_099
- Architecture: ARCH_LIB_006
- Depends on: T4.111
- Files: crates/ticad-lib/src/managed/access.rs (new); crates/ticad-lib/tests/managed_access.rs
  (new)
- Do: Per-user and per-role read and write permissions for a shared library, held in a permissions
  file in the library that an owner role edits, enforced by the client before check-out, check-in
  and lifecycle changes, and documented as a server-side rule so that the hosting side can enforce
  the same file. Edit locking: check-out takes a lock on the item (a lock record pushed atomically
  to the repository; a second check-out fails naming the holder and time), released by check-in, by
  undoing the check-out, or by an owner.
- Tests: req_lib_098_per_user_and_per_role_read_write_permissions (reader cannot check in; writer
  can; role change takes effect); req_lib_099_item_locked_against_others_while_checked_out (two
  clients race for one item: exactly one gets it, the other is told who holds it).
- Review focus: The lock is taken by an atomic push (no window for two holders); user identity is
  the Git identity, with the limits of client-side enforcement stated in the documentation; no named
  hosting service.

#### T4.190 Cross-select with an external schematic tool over the API [S]
- Requirements: REQ_LIB_166, REQ_LIB_167
- Architecture: ARCH_API_004
- Depends on: T4.112, T4.116
- Files: crates/ticad-api/src/cross_select.rs (new); crates/ticad-api/tests/cross_select.rs (new)
- Do: The documented cross-probe exchange on the inter-process API, replacing nothing earlier (no
  stage builds another connector): an external schematic tool subscribes to selection events and
  receives the selected components (references), pins and nets; it sends `select.by_ref`,
  `select.by_pin`, `select.by_net`, `highlight.net` and `view.zoom_to` to make ticad select,
  highlight and show the matching objects. The preference `cross_select.enabled` (off by default)
  turns both directions on or off. The message reference is a page of the API documentation; a small
  reference client (a script) is included for tests, and any schematic tool can implement the same
  messages.
- Tests: req_lib_166_external_selection_selects_and_highlights_components_pins_and_nets_and_own_selection_is_reported
  (reference client as the schematic tool, both directions, then with the option off: nothing is
  selected and nothing is sent);
  req_lib_167_documented_local_interface_carries_cross_probe_and_selection_messages (the client
  exercises every message of the reference page for components, pins and nets; the page is generated
  from the same message definitions); cross_select_unknown_reference_reports_error.
- Review focus: Tool-neutral message set with no product-specific fields; uses existing selection
  and view commands; a looping echo between the two sides is suppressed.

#### T4.212 Edge plating, castellation, bevel and flex layers in fabrication outputs [M]
- Requirements: REQ_BRD_018, REQ_BRD_019, REQ_BRD_020, REQ_BRD_026
- Architecture: ARCH_OUT_004, ARCH_OUT_002, ARCH_MODEL_002
- Depends on: T4.037, T4.038
- Files: crates/ticad-fab/src/board_attrs.rs (new); crates/ticad-fab/src/ipc2581/board_attrs.rs
  (new); crates/ticad-fab/src/odb/board_attrs.rs (new); crates/ticad-fab/tests/board_attrs.rs (new)
- Do: Carry the stage 1 board and pad attributes into every fabrication output from the `FabModel`:
  plated board edge (the Gerber profile file function with its plated flag, the job file, and the
  IPC-2581 and ODB++ profile attributes), castellated pads (the Gerber X2 castellated pad and
  castellated drill aperture functions, and the matching IPC-2581 and ODB++ pad attributes), the
  edge-connector bevel with its angle (job file and the IPC-2581 and ODB++ edge attributes; a note
  line for the fabrication drawing), and the flex layer types of each region (coverlay, stiffener,
  adhesive, bend area and pressure-sensitive adhesive as their own Gerber files with a file
  function, and as typed layers of the region's stack in IPC-2581 and ODB++). The comment lines
  stage 1 wrote into the outline Gerber are replaced by these forms.
- Tests: req_brd_018_plated_edge_attribute_stored_and_in_fabrication_outputs;
  req_brd_019_castellated_pad_attribute_stored_and_in_fabrication_outputs;
  req_brd_020_edge_bevel_attribute_stored_and_in_fabrication_outputs;
  req_brd_026_flex_layer_types_per_region_written_to_fabrication_outputs (each: set through the
  stage 1 command, save and reload, then read back from Gerber, IPC-2581 and ODB++ with the readers
  of this stage); boards_without_these_attributes_give_byte_identical_outputs.
- Review focus: attribute and layer-type names per the published specifications, none invented where
  a standard one exists; one source (FabModel) for the three formats; flex layers are clipped to
  their region.

#### T4.213 Drill map in PDF, DXF and SVG [S]
- Requirements: REQ_OUT_026
- Architecture: ARCH_OUT_003, ARCH_OUT_005
- Depends on: T4.042, T4.043, T4.044
- Files: crates/ticad-fab/src/drill/map_plot.rs (new); crates/ticad-fab/tests/drill_map_plot.rs
  (new)
- Do: Draw the primitive list of the stage 2 drill map (outline, a symbol per tool size at each
  hole, legend table) through the `Plotter` trait, so that the drill map generator's `format`
  setting takes `gerber` (stage 2), `pdf`, `dxf` and `svg`. No drawing code beyond the traversal of
  the primitive list; text in the PDF legend is searchable.
- Tests: req_out_026_drill_map_marks_each_hole_with_a_symbol_per_tool_size_in_pdf_gerber_dxf_and_svg
  (a board with five tool sizes and slots: each of the four files is read back or structurally
  validated; the symbol count per tool equals the hole count of the drill table; the legend lists
  every tool); drill_map_plots_identical_at_1_and_8_threads.
- Review focus: symbols distinguishable in monochrome and the same in all four formats; no second
  PDF, DXF or SVG writer; the Gerber form of stage 2 is byte-identical.

#### T4.214 Bill of materials as PDF [S]
- Requirements: REQ_OUT_075
- Architecture: ARCH_OUT_006, ARCH_OUT_005
- Depends on: T4.042
- Files: crates/ticad-fab/src/bom_pdf.rs (new); crates/ticad-fab/tests/bom_pdf.rs (new)
- Do: Add `pdf` to the formats of the BOM generator: the rows the stage 2 generator builds are laid
  out as a paginated table (repeated header row, column widths from content, page numbers) through
  the PDF plotter. With the CSV, XLSX and HTML writers of stage 2 this completes the four formats.
- Tests: req_out_075_bom_written_in_csv_xlsx_html_and_pdf (the same BOM in the four formats: each
  file read back in the test; rows and cells equal in all four; the PDF text is searchable and a BOM
  longer than one page repeats its header); bom_pdf_is_byte_deterministic.
- Review focus: one row source for all formats; text escaped in every format; no timestamps unless
  the settings ask for one.

#### T4.215 Not-fitted components in IPC-2581 and ODB++ [S]
- Requirements: REQ_OUT_081
- Architecture: ARCH_OUT_004, ARCH_MODEL_005
- Depends on: T4.037, T4.038
- Files: crates/ticad-fab/src/ipc2581/components.rs; crates/ticad-fab/src/odb/components.rs;
  crates/ticad-fab/tests/not_fitted_outputs.rs (new)
- Do: Make the IPC-2581 and ODB++ writers take their components from the stage 2 function
  `components_for_output(snapshot, settings)`, as the placement, BOM and Gerber X3 generators
  already do: with `not_fitted omit` the components the selected variant marks not fitted are left
  out of the component and BOM sections, with `not_fitted flag` they are kept and carry the format's
  not-populated attribute.
- Tests: req_out_081_not_fitted_components_omitted_or_flagged_in_placement_bom_ipc2581_odb_and_x3
  (one variant with two not-fitted parts: all five outputs generated in omit mode and in flag mode,
  each read back; the same two references are absent or flagged in every one);
  default_variant_outputs_unchanged.
- Review focus: no generator decides on its own which components are fitted; the flag uses the
  attribute each specification defines.

#### T4.216 3D preview in the library browser [S]
- Requirements: REQ_LIB_072
- Architecture: ARCH_LIB_001, ARCH_3D_001
- Depends on: T4.087, T4.088
- Files: crates/ticad-ui/src/panels/library_3d.rs (new); crates/ticad-ui/tests/libraries_3d.rs
  (new)
- Do: Fill the 3D tab of the stage 3 Libraries panel: the selected footprint, with its pads,
  silkscreen and associated 3D models, drawn by the 3D viewer's renderer into the preview pane with
  orbit and fit, rebuilt off the UI thread when the selection changes. A footprint without a model
  shows its pads and outline in 3D with a line saying that no model is attached.
- Tests: req_lib_072_browser_tree_with_live_2d_preview_3d_preview_and_metadata (UI test: the tree
  lists libraries and footprints; selecting a footprint shows its 2D preview, its metadata and, on
  the 3D tab, its model, compared with a stored image; selecting another replaces all three);
  preview_3d_never_blocks_the_ui_thread.
- Review focus: the viewer's renderer is reused, no second 3D path; the preview is cancelled when
  the selection moves on; UIG-107.

### Wave 4

#### T4.191 Realistic views in drawings [S]
- Requirements: REQ_OUT_100
- Architecture: ARCH_OUT_007
- Depends on: T4.051, T4.161
- Files: crates/ticad-doc/src/view_realistic.rs (new); crates/ticad-doc/tests/view_realistic.rs
  (new)
- Do: `drawing.place_realistic_view [preset=isometric] [side=]`: a drawing view whose content is a
  render of the 3D scene from `render_image` at the resolution the sheet scale and output need,
  re-rendered on drawing update and embedded as an image in PDF output.
- Tests: req_out_100_realistic_isometric_render_placed_on_drawing_sheet (view present, non-empty,
  follows a board change after update; PDF page contains the image at the view's rectangle).
- Review focus: Rendering is a job; the view records the board revision like other views; works
  headless on lavapipe.

#### T4.192 Callouts to notes and BOM items [S]
- Requirements: REQ_OUT_112, REQ_OUT_113
- Architecture: ARCH_OUT_007
- Depends on: T4.054, T4.130
- Files: crates/ticad-doc/src/callout.rs (new); crates/ticad-doc/tests/callout.rs (new)
- Do: Callout objects (a leader of ARCH_MODEL_006 with a balloon or flag): one kind references a
  note by identity and shows its current number; the other references a parts-list item and shows
  its BOM item number, picked by pointing at a component in a view. Both follow renumbering on
  update.
- Tests: req_out_112_callout_references_note_number (reorder notes: the callout shows the new
  number); req_out_113_callout_references_bom_item_number (regroup the parts list: the callout
  follows its component's item).
- Review focus: A callout to a deleted note or removed component is flagged, not silently
  renumbered.

#### T4.193 Drawing printing at scale [S]
- Requirements: REQ_OUT_129
- Architecture: ARCH_OUT_007
- Depends on: T4.124, T4.134
- Files: crates/ticad-doc/src/print.rs (new); crates/ticad-doc/tests/print.rs (new)
- Do: `drawing.print [sheets=] [scale=1:1|fit|N]`: print drawing sheets through the print path at a
  user-selected scale, tiling over several pages with overlap marks when a sheet at that scale
  exceeds the paper.
- Tests: req_out_129_drawings_printed_at_selected_scale (fake spooler: at 1:1 a 100 mm dimension
  measures 100 mm on the page; an A2 sheet on A4 at 1:1 gives the expected tiles).
- Review focus: Same dialog and options as board printing (UIG-090..092); scale stated in the print
  job name.

#### T4.194 Release generation and freeze [M]
- Requirements: REQ_OUT_172, REQ_OUT_173, REQ_OUT_174
- Architecture: ARCH_OUT_009
- Depends on: T4.010, T4.138, T4.140
- Files: crates/ticad-project/src/release.rs (new); crates/ticad-project/tests/release.rs (new)
- Do: `release(number)` / `release.make NUMBER`: warn first when the design has unsaved changes or,
  under Git, uncommitted changes (proceed or cancel); run all configured release jobs into a new,
  empty output folder; then freeze the outputs under the release number: the folder made read-only
  with its manifest, the release recorded in the project (number, date, project revision, board
  content hash, commit), and under Git an annotated tag. An existing release number is refused.
  `release.list` shows releases.
- Tests: req_out_172_all_release_outputs_generated_into_clean_folder (stale files from an earlier
  run are not present); req_out_173_outputs_frozen_under_release_number (re-running the same number
  is refused; the manifest verifies; the tag exists);
  req_out_174_warning_when_release_starts_with_unsaved_or_uncommitted_changes.
- Review focus: A failed validation leaves no release behind; a release is reproducible from its
  commit (same bytes: gate check); UIG-004 and UIG-114 for the warning.

#### T4.195 Project revision in output metadata [S]
- Requirements: REQ_OUT_176
- Architecture: ARCH_OUT_009
- Depends on: T4.006, T4.037, T4.038, T4.062, T4.122
- Files: crates/ticad-fab/src/revision_attrs.rs (new); crates/ticad-plot/src/pdf_extras.rs;
  crates/ticad-fab/tests/revision_attrs.rs (new)
- Do: Carry the project revision in `JobCtx` to every generator and write it into each format's file
  attributes and metadata: Gerber X2 `.ProjectId` (name, GUID, revision) and the job file, Excellon
  header comment attributes, IPC-2581 history and revision fields, ODB++ misc/info, PDF metadata,
  SVG metadata, DXF header comment and the manifest.
- Tests: req_out_176_project_revision_in_attributes_and_metadata_of_outputs (set revision "C1", run
  a job with every generator of this stage: each output that has a metadata field carries "C1"; a
  registry-driven check lists generators that write none, and each has a stated reason).
- Review focus: Revision text escaped per format; outputs without a revision set are byte-identical
  to before.

#### T4.196 Presentation rendering: physically based and raytraced [M]
- Requirements: REQ_LIB_124
- Architecture: ARCH_3D_001
- Depends on: T4.155, T4.161
- Files: crates/ticad-3d/src/pbr.rs (new); crates/ticad-3d/src/pbr.wgsl (new);
  crates/ticad-3d/tests/pbr.rs (new)
- Do: A presentation render mode for images: physically based shading in the rasteriser (metallic
  and roughness per material from the stack, environment lighting, soft shadows and ambient
  occlusion, anti-aliasing), using hardware ray queries for shadows and reflections where the driver
  offers them and the rasterised path otherwise. `render3d quality=presentation`.
- Tests: req_lib_124_presentation_images_with_raytracing_or_physically_based_shading (reference
  scenes on lavapipe: image statistics within tolerance of stored references; gold finish is
  specular, mask is not; with ray queries unavailable the fallback path runs and says so).
- Review focus: A cancellable job in tiles, never on the UI thread; no hard requirement for
  ray-tracing hardware; lighting environment is a small bundled procedural one (no downloaded
  assets).

#### T4.197 3D B-rep export: BREP, XAO, IGES [S]
- Requirements: REQ_LIB_139
- Architecture: ARCH_3D_002
- Depends on: T4.165
- Files: crates/ticad-3d/src/export_brep.rs (new); crates/ticad-3d/tests/export_brep.rs (new)
- Do: Write the board assembly built for the STEP export in the BREP, XAO and IGES
  boundary-representation formats through the kernel, with the same content options. Commands
  `export.brep`, `export.xao`, `export.iges`; all generators.
- Tests: req_lib_139_3d_board_exported_as_brep_xao_iges (each re-read through the kernel: solid
  count and bounding box equal the STEP export's; XAO carries the group names).
- Review focus: Shares the assembly builder with STEP (no second traversal); needs the `occt`
  feature and says so.

#### T4.198 Per-footprint STEP export [S]
- Requirements: REQ_LIB_140
- Architecture: ARCH_3D_002
- Depends on: T4.165, T4.167
- Files: crates/ticad-3d/src/export_fp_step.rs (new); crates/ticad-3d/tests/export_fp_step.rs (new)
- Do: `footprint.export_step FILE`: export a single footprint as STEP: its models, or where none
  exists a generated body, plus pads as thin solids on their layers (with holes for through-hole
  pads), positioned in the footprint's coordinates.
- Tests: req_lib_140_single_footprint_with_generated_pads_and_body_as_step (SOIC-8 without a model:
  re-read file has one body and eight pad solids at the pad positions).
- Review focus: Uses the board export's builders on a footprint document; pad solids take thickness
  from a stated default.

#### T4.199 3D PDF export [M]
- Requirements: REQ_OUT_049
- Architecture: ARCH_3D_002, ARCH_OUT_005
- Depends on: T4.042, T4.166
- Files: crates/ticad-3d/src/export_pdf3d.rs (new); crates/ticad-3d/src/prc.rs (new);
  crates/ticad-3d/tests/export_pdf3d.rs (new)
- Do: An interactive 3D PDF of the assembled board: the scene meshes with materials and a product
  tree named by reference designator, encoded as a PRC stream (tessellated, per ISO 14739-1) in a 3D
  annotation of a one-page PDF with a default view and a poster image from `render_image`. Command
  `export.pdf3d`; a generator.
- Tests: req_out_049_interactive_3d_pdf_of_assembled_board (PDF validates; it holds one 3D
  annotation whose stream decodes with the test's reader to the scene's part count and triangle
  count; poster image present).
- Review focus: Written natively (no proprietary library); stream compressed; large boards decimate
  copper detail by an option that is stated in the output's metadata.

#### T4.200 MCAD round-trip synchronisation [S]
- Requirements: REQ_LIB_147
- Architecture: ARCH_MCAD_001
- Depends on: T4.096, T4.168
- Files: crates/ticad-interop/src/idx/sync.rs (new); crates/ticad-interop/tests/idx_sync.rs (new)
- Do: Complete the item coverage of the exchange in both directions: board shape, cut-outs,
  components, holes, copper (as copper shapes per layer, opt-in because of size) and rigid-flex
  bends; `mech.sync DIR` watches a user-chosen exchange folder for incoming proposals and writes
  outgoing ones there, so that any MCAD tool speaking the documented exchange can take part. No
  tool-specific bridge.
- Tests: req_lib_147_board_shape_cutouts_components_holes_copper_bends_synchronised_both_ways (a
  scripted counterpart built on the IDX reader and writer plays the MCAD side through three rounds:
  both sides agree on every item kind after each).
- Review focus: Only the documented schema; the folder is user configuration; nothing applies
  without review.

#### T4.201 Merge conflicts on the canvas [M]
- Requirements: REQ_UI_291
- Architecture: ARCH_IO_010
- Depends on: T4.102, T4.171
- Files: crates/ticad-ui/src/panels/merge.rs (new); crates/ticad-ui/src/overlays/merge.rs (new);
  crates/ticad-ui/tests/merge_panel.rs (new)
- Do: While a merge is in progress: a Merge Conflicts panel listing each conflicting object with
  what each side did, and on the canvas both versions of the selected conflict drawn with distinct
  patterns and labels (Ours, Theirs); Take Ours, Take Theirs, Keep Both and Edit per conflict or for
  all; next and previous conflict navigation; the DRC and connectivity findings of the merged board
  listed with the conflicts; a message bar that says a merge is in progress and offers Finish Merge
  (disabled with the reason while conflicts remain) and Abort Merge.
- Tests: req_ui_291_each_conflicting_object_shown_on_canvas_for_user_to_resolve (UI test: merge two
  branches with two conflicts; both versions drawn; resolve one each way; Finish Merge enabled only
  then; the result commits).
- Review focus: UIG-023-style message bar, UIG-045 and UIG-133 (ours and theirs by pattern and
  label), UIG-067, UIG-089, UIG-100..103, UIG-119.

#### T4.202 Rejoining a session [M]
- Requirements: REQ_UI_290
- Architecture: ARCH_NET_005, ARCH_IO_010
- Depends on: T4.100, T4.175
- Files: crates/ticad-collab/src/rejoin.rs (new); crates/ticad-collab/tests/rejoin.rs (new)
- Do: A disconnected peer keeps working, its commits accumulating in `pending`. On reconnecting it
  sends `Join { last_seq }`; if the host's bounded log reaches back that far it receives `Deltas`
  and its pending commits go through the ordinary prediction path, each accepted or rejected and
  reported. If the gap exceeds the log, or more pending commits are rejected than a threshold, fall
  back to the three-way board merge with the last confirmed board as ancestor, the host's board as
  one side and the peer's as the other; conflicts go to the merge state and the resolved result is
  submitted as one commit.
- Tests: req_ui_290_peer_rejoins_and_keeps_offline_edits_reconciled_with_host (multi-process: the
  link is cut for a peer that then makes 20 edits while the host makes 20 others, two on the same
  object; after rejoin both boards are identical, 18 offline edits are present, the two conflicts
  were shown); rejoin_beyond_log_uses_three_way_merge; rejoin_discards_nothing_without_reporting.
- Review focus: Nothing the user did offline is discarded without being shown; reconnection attempts
  back off and stop on request; the merge fallback reuses the Git merge routine unchanged.

#### T4.203 Host hand-over [S]
- Requirements: REQ_UI_244
- Architecture: ARCH_NET_005
- Depends on: T4.175
- Files: crates/ticad-collab/src/handover.rs (new); crates/ticad-collab/tests/handover.rs (new)
- Do: A host leaving on purpose names a successor at a sequence boundary (`collab.handover PEER`):
  it stops accepting, sends `Handover { new_host, seq }` with the successor's invitation, the
  successor starts sequencing from its confirmed board and peers reconnect to it. If the host
  vanishes, peers stop submitting, keep their confirmed board and pending edits, and any peer can
  host again from its confirmed state with the others rejoining. No automatic election.
- Tests: req_ui_244_session_continues_after_host_hands_over (multi-process: host hands over
  mid-session; the remaining peers keep editing and converge);
  vanished_host_loses_no_confirmed_or_pending_work.
- Review focus: The successor must be reachable by the others (stated to the user before hand-over);
  sequence numbers continue without a gap.

#### T4.204 Collaborators on the canvas [S]
- Requirements: REQ_UI_247
- Architecture: ARCH_NET_004
- Depends on: T4.175, T4.177
- Files: crates/ticad-ui/src/overlays/collab.rs (new); crates/ticad-ui/tests/collab_overlay.rs (new)
- Do: Draw each collaborator through the overlay renderer in the peer's colour and pattern: pointer
  with name label, selection outline, the active tool's name beside the pointer, and the tool's
  preview geometry (route head and pending segments, a dragged outline), with pointer positions
  interpolated between updates; a route in progress disappears when its commit arrives. A peer whose
  updates stop fades after a few seconds.
- Tests: req_ui_247_collaborator_name_pointer_selection_tool_and_route_in_progress_drawn_on_canvas
  (UI test with a scripted presence feed: all five elements in the screenshot; nothing of it in the
  board, DRC input or undo history).
- Review focus: UIG-045 (distinct from layer graphics and other overlays), UIG-046 (constant-size
  glyphs), UIG-133 (peers distinguished by label and pattern as well as colour), UIG-117 (fade
  within 200 ms rules), overlay cost within the frame budget with 8 peers.

#### T4.205 Per-user undo in a session [S]
- Requirements: REQ_UI_295
- Architecture: ARCH_NET_001, ARCH_CORE_001
- Depends on: T4.175
- Files: crates/ticad-collab/src/undo.rs (new); crates/ticad-collab/tests/undo.rs (new)
- Do: Connect the per-user undo of ARCH_CORE_001 (a stage 1 capability) to sessions: undo and redo
  act on the invoking author's own commits only, are sent as ordinary commits (the inverse
  operations) through prediction and host validation, and are rejected with the reason when another
  author has since changed the same objects.
- Tests: session_undo_reverts_only_own_commits (A and B edit alternately; A's undo leaves B's
  edits); session_undo_conflicting_with_later_foreign_edit_is_rejected_with_reason;
  session_redo_after_foreign_commit;
  req_ui_295_undo_reverts_only_own_changes_and_refusal_names_the_collaborator (multi-process run of
  the co-editing test kit, host and two peers: A's undo removes only A's last change on every peer;
  after B has moved the object A changed, A's undo is refused on A's screen with a message naming B
  and the objects, and no board changes).
- Review focus: Agents joined as peers have their own stack; the undo history survives a rejoin.

#### T4.206 Co-editing interface [M]
- Requirements: REQ_UI_244, REQ_UI_245
- Architecture: ARCH_NET_001, ARCH_NET_002, ARCH_NET_003
- Depends on: T4.175, T4.176
- Files: crates/ticad-ui/src/panels/collab.rs (new); crates/ticad-ui/src/dialogs/collab.rs (new);
  crates/ticad-ui/tests/collab_panel.rs (new)
- Do: Host Session… (options, then the invitation as a string to copy and a file to save) and Join
  Session… (paste or open an invitation) from the File menu; a Collaborators panel listing peers
  with name, colour, state and latency, Follow, and for the host Accept Once, Accept Always and
  Remove; claims shown on the canvas with the owner's name and listed in the panel; a status bar
  indicator while in a session; and a message bar when an own edit was undone by the host, saying
  which edit and why, with the objects highlighted and Show.
- Tests: req_ui_244_host_and_join_session_from_gui (UI test against a scripted peer);
  req_ui_245_rejected_edit_reported_with_reason_and_objects_highlighted;
  admission_prompt_shown_to_host_for_unknown_peer.
- Review focus: UIG-024 (permanent session indicator), UIG-090..092 and UIG-120 (the two dialogs),
  UIG-113 and UIG-114 (message bar for rejections), UIG-059-style highlighting, UIG-133, UIG-089.

#### T4.207 Remote edit latency path [S]
- Requirements: REQ_UI_287
- Architecture: ARCH_NET_002, ARCH_NET_003, ARCH_NET_004
- Depends on: T4.175
- Files: crates/ticad-collab/src/fastpath.rs (new); crates/ticad-collab/tests/latency.rs (new)
- Do: Make and prove the remote-edit budget: the host forwards an accepted commit before running its
  own derived-data pipeline; a receiving peer applies it on the commit thread, patches render
  buffers from its change set and presents it in the first frame after arrival, with connectivity,
  DRC and fills following behind. Add timestamps (commit made, host accepted, peer applied, peer
  presented) to a latency probe readable by the test harness.
- Tests: req_ui_287_collaborator_edit_shown_within_50_ms_plus_one_way_latency (multi-process through
  the impaired link at 0, 20 and 80 ms one-way delay, on the largest reference board with the worker
  pool busy: time from the author's commit to the frame presented on the other peer, minus the
  injected peer-to-peer delay, is at most 50 ms at the 99th percentile).
- Review focus: Measured peer to peer through the host relay (both hops counted as network latency
  only for their injected delay); no derived-data work before present; clocks compared on one
  machine, so no clock-sync assumption.

#### T4.217 Layer stack cross-section in 2D and in 3D from the board model [S]
- Requirements: REQ_BRD_054
- Architecture: ARCH_UI_019, ARCH_3D_001
- Depends on: T4.088, T4.157
- Files: crates/ticad-ui/src/dialogs/stack_preview_3d.rs (new); crates/ticad-3d/src/stack_section.rs
  (new); crates/ticad-ui/tests/stack_section.rs (new)
- Do: Complete the cross-section of the layer stack: beside the 2D section of stage 2 on the Layer
  Stack page (and as the command `view.stack_section [at]`), show the 3D cross-section, which is the
  board's own 3D scene cut by the cutting plane of the 3D viewer through a chosen place (by default
  a place that crosses one via of every span in use), with capped cut faces in each material's
  colour, the layer slabs at their stack heights with an adjustable thickness exaggeration, and the
  via barrels in section. It is the real scene, so orbit, zoom and the animated switch to it from
  the 2D view work, and an edit of the stack in the page updates both sections.
- Tests: req_brd_054_2d_and_3d_cross_section_of_layer_stack_with_via_spans_from_3d_model (a board
  with through, blind, buried and micro vias: the 2D section draws each span between the right
  layers; the 3D section is rendered from `Scene3d` (node IDs of the board's own layers and vias are
  in the picked image), shows each barrel between the same layers, and is compared with a stored
  image; changing a dielectric thickness changes both).
- Review focus: no second geometry for the 3D section: the scene and the clip plane only; legible
  for 2 to 50 layers through the thickness exaggeration, which is stated on the view; scene work off
  the UI thread (UIG-107).

#### T4.218 Animated switch between the 2D and 3D views [M]
- Requirements: REQ_UI_299
- Architecture: ARCH_3D_001, ARCH_UI_005, ARCH_UI_001
- Depends on: T4.088, T4.156, T4.157, T4.160
- Files: crates/ticad-3d/src/transition.rs (new); crates/ticad-ui/src/view_switch.rs (new);
  crates/ticad-edit/src/commands/view_switch.rs (new); crates/ticad-3d/tests/transition.rs (new);
  crates/ticad-ui/tests/view_switch.rs (new)
- Do: `view.toggle_3d` (and `view.mode 2d|3d`) switches the board view between 2D and 3D as one
  continuous camera move on the shared camera model: from the pose that equals the current 2D view
  to the last 3D pose over the same target (or a default tilt), and back, interpolating pose and the
  orthographic-to-perspective blend with an ease curve in at most 400 ms (a preference, 0 for an
  instant switch; the bound is enforced). During the move the 3D renderer draws every frame, and the
  2D layer images are cross-faded on the board plane so nothing pops. The viewed region is kept (the
  centre of the view and the visible extent on the board plane are the same before and after), as
  are the selection and its halo, net and object highlighting and dimming, layer visibility, and the
  cross-section plane (a plane set in either mode is the same plane in the other). The transition is
  interruptible: any view input (pan, zoom, orbit), a second toggle or Escape takes over from the
  pose reached, with no jump. The animation is frame work only; the scene is built ahead as a
  background job when a board is opened and kept current by change sets, so the first switch does
  not wait.
- Tests: req_ui_299_2d_3d_switch_is_continuous_and_within_400_ms (UI test: frames captured through a
  switch each way; the pose is monotonic along the path, the first frame equals the 2D image and the
  last the 3D pose, and the time from the key to the final frame is at most 400 ms);
  req_ui_299_viewed_region_selection_highlight_and_section_plane_kept (the board point at the view
  centre, the selected set with its halo, the highlighted net with dimming and the cutting plane are
  the same before and after, both ways); req_ui_299_transition_interruptible_without_jump (a pan, an
  orbit and a reverse toggle injected mid-move: the next frame continues from the current pose);
  transition_duration_zero_switches_in_one_frame.
- Review focus: one camera model, no second view state; no engine call and no scene build on the UI
  thread during the move (UIG-107); redraw stops when the move ends (UIG-109); reduced-motion
  preference gives the instant switch.

### Wave 5

#### T4.208 Release comparison [S]
- Requirements: REQ_OUT_169
- Architecture: ARCH_IO_009, ARCH_OUT_010
- Depends on: T4.011, T4.068, T4.194
- Files: crates/ticad-project/src/release_compare.rs (new);
  crates/ticad-project/tests/release_compare.rs (new)
- Do: `release.compare A B [report=FILE]`: compare two releases: the designs (board comparison
  between their recorded commits or archived boards) and the outputs (manifest differences by
  checksum, then per changed fabrication layer the geometric difference, per changed BOM or
  placement file the row differences), and write a change report as text and CSV; the differences
  open in the comparison view.
- Tests: req_out_169_two_releases_and_their_outputs_compared_with_change_report (release 1, move a
  connector and change a resistor value, release 2: the report lists the design changes, the changed
  layers with locations, and the changed BOM and placement rows; identical releases give an empty
  report).
- Review focus: Uses the board comparison and the output comparison, no third diff; report is
  deterministic.

#### T4.209 Mechanical model export generators [S]
- Requirements: REQ_OUT_190
- Architecture: ARCH_MCAD_001, ARCH_3D_002
- Depends on: T4.025, T4.165, T4.166, T4.197
- Files: crates/ticad-3d/src/export_registry.rs (new); crates/ticad-3d/tests/export_registry.rs
  (new)
- Do: One `export.mechanical format=step|glb|brep|xao|ply|stl|idf` command and generator family over
  the writers of this stage, with common options (content, origin, units) declared once, so that
  every format is a job step and a command-line export with the same parameters.
- Tests: req_out_190_mechanical_model_exported_as_step_glb_brep_xao_ply_stl_idf (one job with seven
  steps on a corpus board: seven files, each re-read with matching bounding box).
- Review focus: No new writer code; formats needing the `occt` feature report its absence per step
  without failing the others.

#### T4.210 Eight-user session [S]
- Requirements: REQ_UI_288, REQ_UI_286
- Architecture: ARCH_NET_001, ARCH_NET_003, ARCH_NET_002
- Depends on: T4.202, T4.203, T4.204, T4.207
- Files: crates/ticad-collab/tests/session8.rs (new); crates/ticad-collab/src/limits.rs (new)
- Do: The 8-peer acceptance run and whatever tuning it needs (relay batching, presence rate under
  load, bounded queues): a host and seven peers, as separate processes on loopback through the
  impaired link (30 ms one-way, 1 % loss, one peer cut and restored once), each running a scripted
  mix of routing, moves and presence at an interactive rate on the largest reference board for two
  minutes.
- Tests: req_ui_288_eight_users_coedit_within_local_and_remote_latency_limits (all eight boards
  identical at the end; every peer's local input-to-present latency within the limit of REQ_UI_281
  on the GPU machine, identity-checked on CI; remote edits within 50 ms plus one-way latency at the
  99th percentile); req_ui_286_local_edits_within_response_limit_while_coediting (latency probe on
  each peer during the run; a rejected edit is corrected and reported).
- Review focus: Presence traffic stays bounded as peers are added (interest management effective);
  the harness stops only its own child processes; the run does not use more threads than the
  user-set limit per process.

#### T4.211 Stage 4 end-to-end scenarios and neutrality checks [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_009, ARCH_IO_007, ARCH_IO_003
- Depends on: T4.143, T4.149, T4.170, T4.194
- Files: tests/stage4_e2e.rs (new, in apps/ticad/tests); scripts/check_neutral.py (new)
- Do: The gate's scripted scenarios as tests driven through tl: (1) release: on a corpus board under
  Git, run a release job (validation, Gerber, drill, IPC-2581, ODB++, placement, BOM, PDF drawing,
  STEP where the feature is on, zip and manifest), compare the outputs with the board, reconstruct a
  board from the Gerber set and compare connectivity; (2) branch, edit both sides, merge with one
  conflict, resolve, commit; (3) import each sample foreign board, run DRC, export DSN. And
  `check_neutral.py`: fail on any manufacturer, distributor, simulator or hosting-service name in
  code, defaults and shipped configuration outside format names, and on any network call outside
  ticad-collab, the Git remote operations and user-configured endpoints.
- Tests: stage4_release_scenario; stage4_merge_scenario; stage4_import_export_scenario;
  neutrality_check_passes.
- Review focus: Scenarios use only registry commands (so they also prove tl coverage); the name list
  in the check is reviewed by the owner; corpus boards are copied, never modified.

#### T4.219 Input latency during the 2D and 3D transition [S]
- Requirements: REQ_UI_299
- Architecture: ARCH_CORE_010, ARCH_UI_001
- Depends on: T4.218
- Files: apps/ticad/src/bench_transition.rs (new); apps/ticad/tests/req_view_transition_latency.rs
  (new)
- Do: `ticad bench transition BOARD [--check]`: on the largest reference board, with the latency
  probe, run switches both ways while injecting every input class (pointer move, click, wheel, key,
  a toggle that interrupts) during the move, idle and with a full DRC and a zone fill saturating the
  worker pool, and report the transition time and the maximum input-to-present time. `--check` fails
  when a transition exceeds 400 ms or an input event exceeds the 5 ms of REQ_UI_281. The hardware
  run is on the RTX 4070 Ti and RTX 4070 machine under the quiet-machine wait of stage 1; CI runs it
  on lavapipe for the event coverage and the interruption behaviour only.
- Tests: req_ui_299_input_during_transition_answered_within_5_ms_and_transition_within_400_ms
  (hardware, largest reference board, idle and under load; the maximum is asserted);
  transition_bench_covers_every_input_class (CI, lavapipe).
- Review focus: the maximum is reported, never a percentile; the run waited for a quiet machine or
  is recorded as not measured, and touched no other process; first-switch time (scene already built)
  is reported separately.

#### T4.222 Altium round trip [S]
- Requirements: REQ_LIB_190, REQ_LIB_191
- Architecture: ARCH_IO_003, ARCH_IO_008
- Depends on: T4.151, T4.221
- Files: crates/ticad-interop/tests/altium_round_trip.rs (new); docs/user/altium.md (new)
- Do: Test the whole flow: import an Altium sample, edit it (move a part, route a net, add a via),
  save and reopen in ticad's format, export ASCII PcbDoc, read that back with the T4.082 reader and
  import it again. Write a short user guide for the flow: in Altium, Update PCB into an empty
  PcbDoc; `import.board` in ticad; lay out; `export.altium`; open the file in Altium and check the
  component links.
- Tests: req_lib_190_altium_round_trip_keeps_geometry (counts, positions, nets and outline equal
  after export and re-import, within one Altium unit); req_lib_191_altium_round_trip_keeps_identities
  (every component's UNIQUEID and SOURCE* properties equal those of the original file).
- Review focus: The comparison is exact, not a count check alone; the guide matches the commands as
  built.

### Gate

The stage ends when all of the following hold on `main`:

- [ ] `python3 scripts/stage_gate.py 4` reports **pass** for every requirement of stages 1 to 4
      (no *fail*, no *missing*); the 246 requirements of this stage each have at least one
      acceptance test tagged `// req: REQ_...`.
- [ ] `python3 scripts/plan_check.py` reports 0 problems.
- [ ] `cargo test --workspace` passes with default features, with `--features occt`, and a
      headless build without them links no C++ (`headless_build_does_not_link_occt`).
- [ ] The command parity test passes for every command added in this stage (registry, tl and MCP
      give identical boards; UIG-065), and every new command has a menu path and a palette entry
      (UIG-002, UIG-063).
- [ ] **Release scenario** (`stage4_release_scenario`): on a corpus board under Git, one
      `release.make` runs DRC and netlist validation, writes Gerber, drill, IPC-2581, ODB++,
      IPC-D-356, placement, BOM, a fabrication drawing as PDF, a STEP assembly, the zip archive and
      the manifest; `output.compare` finds no difference between the outputs and the board; the
      board reconstructed from the Gerber and drill files has the same connectivity; kicad-cli
      parity checks pass for the formats it writes; generating the release again from its commit
      gives byte-identical files; `release.compare` of the two is empty.
- [ ] **Merge scenario** (`stage4_merge_scenario`): two branches of a board with independent
      edits merge without conflict; a third with a competing edit gives one conflict that is shown
      on the canvas, resolved and committed; `ticad merge-driver` gives the same board; an
      unchanged board is an empty diff.
- [ ] **Exchange scenario** (`stage4_import_export_scenario`): every sample foreign board
      imports with a translation report and passes the integrity check; DSN out and SES in routes
      a board in one commit; IDF and IDX round trips leave the board unchanged; a three-round IDX
      exchange with the scripted counterpart converges.
- [ ] **Co-editing scenario** (`req_ui_288_...` in `session8.rs`): a host and seven peers as
      separate processes over the impaired loopback link (30 ms one-way, 1 % loss, one
      disconnection and rejoin, one host hand-over in a second run) end with identical boards;
      local input-to-present latency stays within the limit of REQ_UI_281 on the GPU machine;
      remote edits appear within 50 ms plus the one-way latency; a packet capture contains no
      plaintext commit data; a peer without an accepted invitation is refused.
- [ ] **3D scenario**: on the largest reference board, `view.toggle_3d` moves the board view from
      2D to 3D and back as one continuous camera move of at most 400 ms that keeps the viewed
      region, the selection, the highlighting and the cross-section plane, can be interrupted at
      any frame, and answers input within 5 ms throughout (`ticad bench transition --check` on the
      GPU machine after the quiet-machine wait of stage 1); the 3D view follows an edit in the
      next frame and shares selection with the 2D view; the Layer Stack page shows the 2D
      cross-section and the 3D cross-section rendered from the board's 3D model; wire bonds are
      drawn in 3D; and `render3d` writes the image headless on lavapipe.
- [ ] **API scenario**: an external process connects, reads the API version, selects objects,
      runs commands by ID inside one commit group, sets the view, and the user's undo reverts the
      group in one step; the cross-select reference client follows and drives the selection.
- [ ] `python3 scripts/check_neutral.py` passes: no vendor-specific logic or names, and no
      network access outside co-editing, Git remotes and user-configured endpoints.
- [ ] Review checks (Fable, against screenshots): the new panels (3D View, Output Jobs, Git,
      History, Differences, Merge Conflicts, Comments, Review, Collaborators, Mechanical Changes,
      fabrication data viewer) and dialogs (Import Board, Print, Host Session, Join Session)
      against UIG-019 to UIG-021, UIG-089 to UIG-104, UIG-113 to UIG-124 and UIG-128 to UIG-133.
- [ ] All tests of stages 1 to 3 are still green, including the 5 ms latency and scaling checks.
