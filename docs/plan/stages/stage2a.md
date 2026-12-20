## Stage 2 (part A): the application, canvas and interaction

**Goal.** Turn today's single-panel viewer into the application a person works in: the KDE-style
main window with docking panels, menus, toolbars, status bar and messages; a canvas that pans,
zooms and shows the board through a per-view appearance (layers, visibility, opacity, colours,
overlays); the tool framework, grids, snapping and typed coordinates; selection, highlighting,
inspection and measurement; the generic properties, list and search panels; preferences; the
command line and console; the violation browser; board setup; the query language; and the
keymap with shortcut presets. Part A builds no editing operation: part B (T2.400 onwards) adds
them as registry commands and tools, and they appear in the menus, palette, tool options bar and
generic panels built here without further UI code.

**Entry condition.** The stage 1 gate has passed: the command registry with its menu, toolbar,
context-menu and palette models (ARCH_UI_003), tl and MCP generated from it, the commit thread
and snapshots (ARCH_CORE_005, ARCH_CORE_008), the job scheduler (ARCH_CORE_004), the rule
scope language (ARCH_RULE_002), the software-renderer fallback (ARCH_REND_001) and the
measurement tools (ARCH_CORE_010) exist.

**Exit condition.** Every requirement in `docs/plan/parts/stage2a.txt` (241) has a passing
acceptance test, the 5 ms and 30 fps measurements pass on the GPU machine, and the end-to-end
scenario in the Gate section runs. The stage 2 gate itself needs part B as well.

**How the tasks are arranged.** Waves 1 and 2 hold the foundations (the six anchor tasks
T2.001 to T2.006, tokens, appearance, keymap, preferences, property table, grid, picking, the
layered renderer, docking, the canvas widget, the generic form and table). Later waves are wide:
one module per task, mostly new files. Headless logic goes in `crates/ticad-edit` and is tested
without a window; presentation goes in `crates/ticad-ui`. Each task adds its `mod` line to the
crate's `lib.rs` and its commands to the registry list; those merges are mechanical. Every
capability is a registry command first (named in the task by its tl long name) and a control
second.

**Seams with part B.** Where a part A requirement shows something part B produces, the task
defines a small interface, tests against a scripted source, and part B implements the same
interface: `RouteStatus` (T2.089), `ViolationSource` (T2.156), the tool option schema
(T2.134), the snap move context (T2.133), the rotation step (T2.057), the selection
edit command `edit.set` used by the Properties and List panels (T2.111, T2.112; a single object
is edited with stage 1's `object.set`) and the set-up commands behind Board Setup (T2.126). A control
whose command is not registered yet is shown disabled with its reason (UIG-067), so part A can be
merged and tested before part B.

**Whole-application requirements.** REQ_UI_260 (every string translatable), REQ_UI_263 (every
command by keyboard alone), REQ_UI_280 (every screen follows the guide), REQ_UI_284 (shortcut
presets over all commands) and REQ_UI_277/278 (MCP and tl for every command) grow with every
stage and are allocated to stage 5. Part A builds their machinery as infrastructure tasks
(T2.016, T2.017, T2.124, T2.141 to T2.144, T2.158, T2.161) whose tests run over everything that
exists and stay in CI, so each later stage keeps them green for its own screens and commands;
stage 5 writes the tagged acceptance tests over the final application.

**Built on stage 1, not repeated.** The property table is stage 1's `Reflect` (T2.012 adds
titles and sections), properties are edited with `object.set`, the latency probe is T1.011, the
large reference board is `ticad bench refboard`, the menu, toolbar, context-menu, palette and
tooltip models and `history.list` are stage 1 data that this part draws.

**Main risks.**

- *Latency.* The 5 ms rule (REQ_UI_281) constrains every task: no engine call in the frame, table
  and query work off the UI thread, overlays bounded. It is measured late (T2.150); to keep
  the late surprise small, every review checks UIG-107 and the latency probe (T2.030) runs
  in the UI test kit from wave 2.
- *Frame rate on large boards.* Cached layer textures for 50 layers must fit in GPU memory;
  T2.022, T2.024 and T2.025 carry this and T2.127 measures it.
- *GPU measurements.* They need the RTX 4070 Ti / 4070 machine, which is shared with other
  long-running jobs. Every timed run uses the quiet-machine wait of stage 1 (T1.151): it waits
  until CPU load and GPU utilisation have been below the thresholds for the settling period,
  repeats a run that foreign load made void, reports *not measured* if the machine never
  becomes quiet, and never stops, signals or re-prioritises anything.
- *Shortcut presets.* The four tools' default shortcuts must be tabulated from their published
  documentation before the presets can be written (T2.018 to T2.021); the
  presets bind part B's commands too, so they are complete only at the gate.
- *Generic panels.* Properties, lists and search depend on the property table being complete
  for every item kind; a kind missing there is missing everywhere.
- *egui limits.* Docking with floating native windows, AccessKit on a custom canvas and
  touchpad gesture events are the least proven parts of the toolkit; T2.031, T2.036 and
  T2.128 are early enough to change approach.

### Wave 1

#### T2.001 Application shell and frame loop skeleton [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001, ARCH_UI_002
- Depends on: none
- Files: crates/ticad-ui/src/app.rs (new), crates/ticad-ui/src/lib.rs
- Do: Replace the single-panel GUI with the application shell: winit window, egui on wgpu, the
  frame loop that redraws on input or change only (UIG-109), the empty menubar, toolbar, tool
  options bar, toolbox, status bar and egui_tiles dock area. Each later task fills one region.
  The UI thread holds only editor state and the latest board snapshot; every board change is a
  registry command sent to the commit thread (ARCH_CORE_005).
- Tests: shell_starts_headless_on_lavapipe (window regions present in a screenshot);
  redraw_only_on_input (no frames presented while idle).
- Review focus: no engine call on the UI thread; region layout matches the UI guide's window
  structure; later tasks can add panels without editing this file.

#### T2.002 Editor state crate and tool framework core [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_006
- Depends on: none
- Files: crates/ticad-edit/src/tool.rs (new), crates/ticad-edit/src/state.rs (new)
- Do: Add to ticad-edit (created in stage 1 for the command registry) the headless editor state: the Tool trait (activate, input event,
  preview geometry, cancel, finish to a command), the active-tool stack, and EditorState
  holding view, selection and tool. No egui dependency, so agents and tests drive it directly.
- Tests: tool_lifecycle (activate, input, cancel and finish produce the expected commands);
  editor_state_is_headless (crate builds without ticad-ui).
- Review focus: the trait suits every tool listed in ARCH_UI_006; previews are data, not drawing.

#### T2.003 Selection model core [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_008
- Depends on: none
- Files: crates/ticad-edit/src/selection.rs (new)
- Do: The selection set over object UUIDs with add, remove, toggle, replace, the change event
  and a filter hook, kept valid across snapshots (objects deleted by a commit leave the set).
- Tests: selection_survives_commit; deleted_objects_leave_selection.
- Review focus: deterministic ordering; no board mutation.

#### T2.004 Canvas view controller core [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_005
- Depends on: none
- Files: crates/ticad-edit/src/view.rs (new)
- Do: The view transform (centre, scale, rotation, mirror), board-to-screen and screen-to-board
  in integer nanometres, and pan and zoom operations as pure functions of the view.
- Tests: view_round_trip_is_exact_at_grid_points; zoom_about_cursor_keeps_point_fixed.
- Review focus: no floating point drift in board coordinates.

#### T2.005 Overlay renderer core [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_004
- Depends on: none
- Files: crates/ticad-render/src/overlay.rs (exists: extend)
- Do: An overlay pass drawn over cached layer images: primitives (line, polyline, rectangle,
  circle, text label, glyph marker) with stroke patterns and the overlay colour tokens of the
  UI guide, submitted per frame from editor state. Later tasks add overlay kinds.
- Tests: overlay_pass_draws_primitives (offscreen image compare); overlay_redraw_does_not_rerender_layers.
- Review focus: drawing cost per frame stays within the 5 ms budget on the largest reference board.

#### T2.007 Theme tokens and system light or dark theme [S]
- Requirements: REQ_UI_091
- Architecture: ARCH_UI_011
- Depends on: none
- Files: crates/ticad-ui/src/tokens.rs (new); crates/ticad-ui/tests/tokens.rs (new)
- Do: Add `Tokens`: the colour, spacing, size and text-style tokens of the UI guide for the dark
  and light themes, and `Tokens::apply(ctx)` which sets the egui style from them. Follow the
  desktop light or dark preference (XDG settings portal) unless the user chose a theme; `ui.theme`
  command with values system, light, dark. Replaces the hard-coded dark visuals; no widget code is
  changed here.
- Tests: req_ui_091_follows_system_theme (a faked portal value switches the token set; the
  override wins); tokens_meet_contrast (every text token pair is at least 4.5:1, UIG-128).
- Review focus: UIG-027 to UIG-033, UIG-128, UIG-129; token values equal the guide's tables; no
  colour literal outside this file.

#### T2.008 Appearance state core [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_003
- Depends on: none
- Files: crates/ticad-edit/src/appearance.rs (new); crates/ticad-edit/tests/appearance.rs (new)
- Do: Add the `Appearance` value held per view: visible layers and object classes, active layer,
  layer order, opacity per layer and class, filled or outline mode per class, emphasis mode, zone
  display mode, colour theme name and net colour table. It is plain serialisable data with a
  revision counter; later tasks add the commands that change it. No renderer dependency.
- Tests: appearance_round_trips_toml; appearance_revision_changes_only_on_change.
- Review focus: Covers every field ARCH_REND_003 lists; two views can hold different values;
  deterministic serialisation order.

#### T2.009 Canvas colour themes: Standard dark and light [S]
- Requirements: REQ_UI_283, REQ_UI_088
- Architecture: ARCH_REND_003
- Depends on: none
- Files: crates/ticad-edit/src/canvas_theme.rs (new);
  crates/ticad-edit/assets/themes/standard-dark.toml, standard-light.toml (new);
  crates/ticad-edit/tests/canvas_theme.rs (new)
- Do: Add `CanvasTheme` (layer colours, overlay and system-item colours) loaded from TOML, with
  the built-in Standard dark and Standard light themes. Standard dark uses the layer colours of
  the KiCad default theme, as tabulated in the UI guide's Standard palette; boards with more than
  ten inner layers reuse inner colours in order (UIG-044). `view.theme NAME` selects the theme.
  Today's fixed `copper_color` palette in ticad-render stays until T2.022 switches to the colour
  table.
- Tests: req_ui_283_default_colours_match_kicad_theme (every layer colour equals the guide's
  table); req_ui_088_light_and_dark_canvas_themes (both load, background luminance differs as
  expected, command switches).
- Review focus: UIG-042, UIG-044; colours copied exactly; no colour literal elsewhere.

#### T2.010 Keymap core: bindings, single keys and sequences [M]
- Requirements: REQ_UI_201, REQ_UI_206, REQ_UI_207
- Architecture: ARCH_UI_004
- Depends on: none
- Files: crates/ticad-edit/src/keymap.rs (new); crates/ticad-edit/tests/keymap.rs (new)
- Do: Add `Keymap`: (context, key sequence) to command ID, more than one binding per command,
  sequences of up to four presses, unmodified single keys, bindings matched on the character the
  key produces. `Keymap::resolve(event, context)` returns a command, a pending sequence (with the
  possible next keys) or nothing; a binding may not be both complete and a prefix (UIG-070). Text
  file format with load and save; `keys.bind` and `keys.unbind` commands. A keymap is a named
  preset plus the user's overrides.
- Tests: req_ui_201_bind_any_command_to_any_key (bind, resolve, rebind, unbind for a sample of
  commands); req_ui_206_single_unmodified_key; req_ui_207_multi_key_sequence (pending then
  command; timeout and Escape clear it); prefix_conflict_refused.
- Review focus: UIG-068 to UIG-073; resolve is allocation-free and far below 1 ms; contexts
  (canvas, text field, panel) keep bare keys out of text fields.

#### T2.011 Preferences schema and store [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_012
- Depends on: none
- Files: crates/ticad-edit/src/prefs.rs (new); crates/ticad-edit/tests/prefs.rs (new)
- Do: Add `Prefs`: a typed tree where each setting has a path, type, default, title, description
  and page; modules register their settings in one `register(&mut Schema)` function each. Store as
  TOML in the XDG configuration directory with a schema version and migration on load; unknown
  keys are kept. `prefs.get`, `prefs.set` and `prefs.reset` commands. Changes notify subscribers
  and apply at once (UIG-093).
- Tests: prefs_round_trip; prefs_migrates_older_version; prefs_unknown_keys_survive;
  prefs_set_is_a_registry_command.
- Review focus: A setting cannot exist without title, description and default; no file I/O on the
  UI thread beyond a queued write; design settings (grids, net colours) are not stored here.

#### T2.012 Property table: descriptors over the stage 1 reflection [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_EDIT_004
- Depends on: none
- Files: crates/ticad-edit/src/props.rs (new); crates/ticad-edit/tests/props.rs (new)
- Do: Build the presentation side of the property table on the stage 1 `Reflect` tables
  (ticad-model, T1.003), which already give every item kind its property names, types, units,
  getters and setters and which the `object.*` commands use: per item kind a list of `PropertyDesc`
  (the `Reflect` name, a translatable title, section, order and read-only flag) and `get(snapshot,
  item, name)` delegating to `Reflect`. No second table of names, types, getters or setters is
  written here; a `Reflect` property without a descriptor fails a test. Derived read-only properties
  (length, area, net class, resolved clearance) are added as descriptors with their own getters.
  Editing goes through the stage 1 command `object.set` and, for a selection, part B's `edit.set`.
- Tests: props_describe_every_reflect_property_of_every_item_kind;
  props_names_match_rule_scope_names; props_getters_read_corpus_board (values agree with
  `object.get` on a corpus board).
- Review focus: One table serves panels, lists, query and API, and it is the stage 1 one; names
  stable; getters are bounded and safe to call from the UI thread for one item.

#### T2.013 Grid model and grid list [S]
- Requirements: REQ_UI_043, REQ_BRD_068
- Architecture: ARCH_UI_007
- Depends on: none
- Files: crates/ticad-edit/src/grid.rs (new); crates/ticad-edit/tests/grid.rs (new)
- Do: Add `Grid` (name, X spacing, Y spacing, origin, kind) and the board's ordered grid list with
  one active grid, in integer nanometres. Commands `grid.add`, `grid.edit`, `grid.remove`,
  `grid.move` and `grid.set` change the list as design settings through a commit.
  `Grid::nearest(point)` gives the grid point for a Cartesian grid.
- Tests: req_ui_043_edit_grid_list (add, edit, reorder, remove through commands; undo restores);
  req_brd_068_separate_x_and_y_spacing (nearest point uses each axis spacing).
- Review focus: Exact integer arithmetic; grid list saved with the board, not in preferences;
  commands visible to tl and MCP.

#### T2.014 Picking and candidate ranking [S]
- Requirements: REQ_UI_107
- Architecture: ARCH_UI_008, ARCH_GEOM_002
- Depends on: none
- Files: crates/ticad-edit/src/pick.rs (new); crates/ticad-edit/tests/pick.rs (new)
- Do: Add `pick(point, radius, &Filter, &Appearance-visible layers, &Snapshot) -> Vec<Candidate>`
  using the spatial index, ranked so the most likely object is first: visible and unlocked before
  others, active layer first, smaller objects before the larger ones they sit on, pads before
  their footprint. Today's click-to-probe in the GUI is replaced by this in the Select tool task.
- Tests: req_ui_107_click_selects_most_likely_object (table of overlapping cases on a corpus
  board: via on track, pad in zone, text on footprint).
- Review focus: Deterministic order for equal rank; bounded query (no full scan); hidden layers
  never picked.

#### T2.015 Repeat last command [S]
- Requirements: REQ_UI_211
- Architecture: ARCH_UI_006, ARCH_UI_003
- Depends on: none
- Files: crates/ticad-edit/src/repeat.rs (new); crates/ticad-edit/tests/repeat.rs (new)
- Do: Record the last repeatable command invoked through the registry with its parameters and add
  `edit.repeat`, which invokes it again (a tool command restarts the tool). View, selection and
  the repeat command itself are not recorded.
- Tests: req_ui_211_repeat_last_command (invoke, repeat, board equals invoking twice; view
  commands do not replace the remembered command).
- Review focus: Works for commands invoked from tl and MCP too; one undo step per repeat
  (UIG-065).

#### T2.016 Translatable strings and language switch [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: none
- Files: crates/ticad-ui/src/i18n.rs (new); crates/ticad-ui/locales/en.ftl, qps.ftl (new);
  crates/ticad-ui/tests/i18n.rs (new)
- Do: Add `tr!` with context and plural forms, the English catalogue and a pseudo-locale
  (lengthened strings) used by tests. `ui.language` switches language at run time without restart;
  registry command titles and descriptions go through the same catalogue. Numbers keep "." and no
  grouping in every locale (UIG-125).
  Groundwork for REQ_UI_260 (stage 5), whose acceptance test is written there.
- Tests: switch_language_at_run_time (switch to the pseudo-locale, every visible string
  in a shell screenshot tree changes; switch back); plural_forms_resolve.
- Review focus: UIG-121, UIG-125, UIG-127; no user-visible literal bypasses `tr!` in this crate's
  existing code.

#### T2.017 UI guide lint for colours and strings [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: none
- Files: scripts/uig_lint.py (new); .github/workflows (CI step)
- Do: Add a lint over crates/ticad-ui and crates/ticad-edit that fails on colour literals outside
  the token and theme files, user-visible string literals outside `tr!`, labels named "Advanced",
  and menu or button labels that break the ellipsis and length rules. Print file, line and the UIG
  rule.
- Tests: uig_lint_selftest (a fixture file with one violation of each rule is reported; a clean
  fixture passes).
- Review focus: UIG-027, UIG-104, UIG-120, UIG-121, UIG-127; false positives can be waived only
  with a comment naming the rule.

#### T2.018 Tabulate the default board-editor shortcuts of KiCad [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: none
- Files: crates/ticad-edit/assets/keymaps/sources/kicad.csv (new)
- Do: Write a table of every documented default board-editor shortcut of KiCad: the tool's command
  name, its key or sequence, the context (general, routing, placement, 3D and so on), a one-line
  meaning and the source reference, taken from the KiCad source hotkey definitions fetched by
  scripts/fetch-kicad.sh and the KiCad PCB editor manual. Record the tool version. This is a data
  task: no code, no mapping to ticad commands yet, and nothing is fetched at run time.
- Tests: shortcut_table_kicad_is_well_formed (CSV parses, no duplicate key within a context, every
  row has a source, keys parse with the keymap key syntax).
- Review focus: Every row traceable to its source; version stated; no guessed bindings: a shortcut
  that is not documented is left out, not invented.

#### T2.019 Tabulate the default board-editor shortcuts of Altium Designer [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: none
- Files: crates/ticad-edit/assets/keymaps/sources/altium.csv (new)
- Do: Write a table of every documented default board-editor shortcut of Altium Designer: the
  tool's command name, its key or sequence, the context (general, routing, placement, 3D and so
  on), a one-line meaning and the source reference, taken from Altium's published PCB editor
  shortcut documentation. Record the tool version. This is a data task: no code, no mapping to
  ticad commands yet, and nothing is fetched at run time.
- Tests: shortcut_table_altium_is_well_formed (CSV parses, no duplicate key within a context,
  every row has a source, keys parse with the keymap key syntax).
- Review focus: Every row traceable to its source; version stated; no guessed bindings: a shortcut
  that is not documented is left out, not invented.

#### T2.020 Tabulate the default board-editor shortcuts of OrCAD X [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: none
- Files: crates/ticad-edit/assets/keymaps/sources/orcad.csv (new)
- Do: Write a table of every documented default board-editor shortcut of OrCAD X: the tool's
  command name, its key or sequence, the context (general, routing, placement, 3D and so on), a
  one-line meaning and the source reference, taken from Cadence's published OrCAD X Presto
  shortcut documentation. Record the tool version. This is a data task: no code, no mapping to
  ticad commands yet, and nothing is fetched at run time.
- Tests: shortcut_table_orcad_is_well_formed (CSV parses, no duplicate key within a context, every
  row has a source, keys parse with the keymap key syntax).
- Review focus: Every row traceable to its source; version stated; no guessed bindings: a shortcut
  that is not documented is left out, not invented.

#### T2.021 Tabulate the default board-editor shortcuts of Allegro X [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: none
- Files: crates/ticad-edit/assets/keymaps/sources/allegro.csv (new)
- Do: Write a table of every documented default board-editor shortcut of Allegro X: the tool's
  command name, its key or sequence, the context (general, routing, placement, 3D and so on), a
  one-line meaning and the source reference, taken from Cadence's published Allegro X PCB Editor
  default function-key and alias documentation. Record the tool version. This is a data task: no
  code, no mapping to ticad commands yet, and nothing is fetched at run time.
- Tests: shortcut_table_allegro_is_well_formed (CSV parses, no duplicate key within a context,
  every row has a source, keys parse with the keymap key syntax).
- Review focus: Every row traceable to its source; version stated; no guessed bindings: a shortcut
  that is not documented is left out, not invented.

#### T2.022 Renderer: cached layer textures and compositing [M]
- Requirements: REQ_UI_001
- Architecture: ARCH_REND_002, ARCH_REND_001
- Depends on: none
- Files: crates/ticad-render/src/composite.rs (new); crates/ticad-render/src/gpu.rs;
  crates/ticad-render/src/shaders.wgsl; crates/ticad-render/tests/composite.rs (new)
- Do: Render each board layer to its own cached texture at the current zoom and composite the
  textures to the target with a `CompositeParams` table (per layer: colour, opacity, visible,
  order). Pan and small zoom changes re-composite without redrawing geometry; while a layer
  re-render is pending the previous texture is drawn shifted and scaled (UIG-108). The existing
  instanced-capsule pipeline and the offscreen `render` path are kept and must give the same image
  as before for the default parameters.
- Tests: req_ui_001_canvas_renders_on_gpu_device (draw on the wgpu device, image matches the
  golden; no CPU rasteriser in the path); composite_equals_direct_render;
  pan_recomposites_without_geometry_pass (pass counter).
- Review focus: Texture memory bounded for 50 layers (tiles or reduced resolution when zoomed
  out); identical output on lavapipe and GPU within tolerance; offscreen views unchanged.

### Wave 2

#### T2.006 Status bar and message bar API [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_013
- Depends on: T2.001
- Files: crates/ticad-ui/src/status.rs (new)
- Do: The status bar
  fields API (cursor, layer, grid, units, mode, background job progress) and the message bar
  API (info, warning, error, with actions) that any panel or command uses.
- Tests: message_bar_shows_and_dismisses; status_fields_update_from_editor_state.
- Review focus: UIG rules on messages; no modal dialogs for status.

#### T2.024 Renderer: incremental scene update and bounded uploads [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_002, ARCH_CORE_005
- Depends on: T2.022
- Files: crates/ticad-render/src/update.rs (new); crates/ticad-render/src/scene.rs;
  crates/ticad-render/tests/update.rs (new)
- Do: Update instance and triangle buffers from the commit's change set instead of rebuilding the
  scene; build tessellation per layer and tile on the worker pool; upload from the UI thread in
  pieces bounded per frame. Only layers touched by the change are re-rendered to their cached
  textures.
- Tests: incremental_scene_equals_full_rebuild (after a scripted edit sequence on a corpus board);
  upload_per_frame_is_bounded; untouched_layers_not_rerendered.
- Review focus: ARCH_CORE_009 determinism; no engine call or unbounded work on the UI thread
  (UIG-107).

#### T2.025 Renderer: view culling and level of detail [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_002, ARCH_GEOM_002
- Depends on: T2.022
- Files: crates/ticad-render/src/cull.rs (new); crates/ticad-render/tests/cull.rs (new)
- Do: Draw only the tiles that intersect the view and, when zoomed out, drop primitives smaller
  than a fraction of a pixel and replace dense text by nothing, so a layer render on the largest
  reference board stays within a frame. Culling uses per-tile bounds built with the scene.
- Tests: culled_render_equals_full_render_in_view (pixel compare);
  zoomed_out_primitive_count_is_bounded.
- Review focus: No visible popping at the thresholds; thresholds are constants in one place;
  offscreen agent views unaffected at their sizes.

#### T2.026 Antialiasing levels [S]
- Requirements: REQ_UI_003
- Architecture: ARCH_REND_002
- Depends on: T2.011, T2.022
- Files: crates/ticad-render/src/shaders.wgsl; crates/ticad-render/src/aa.rs (new);
  crates/ticad-render/tests/aa.rs (new)
- Do: Compute coverage antialiasing in the fragment shader from the primitive's distance function
  and add the setting `display.antialiasing` with off, fast and high quality; today's fixed MSAA
  count is replaced by this setting. Changing it re-renders the layer textures.
- Tests: req_ui_003_antialiasing_levels_including_off (edge pixels are binary when off and graded
  at the other levels; the setting switches at run time).
- Review focus: Off really costs less; output deterministic on a given device.

#### T2.027 Renderer: object classes, visibility and outline modes [M]
- Requirements: REQ_UI_080, REQ_UI_006, REQ_RTE_167
- Architecture: ARCH_REND_003, ARCH_REND_002
- Depends on: T2.008, T2.022
- Files: crates/ticad-render/src/classes.rs (new); crates/ticad-render/src/shaders.wgsl;
  crates/ticad-edit/src/appearance_cmds.rs (new); crates/ticad-render/tests/classes.rs (new)
- Do: Give every instance an object class (track, via, pad by side, zone, text, reference, value,
  footprint graphics by side, graphic, image and others) and draw from a per-class table: visible,
  opacity and filled or outline. Add `view.show CLASS on|off` and `view.fill CLASS
  filled|outline`. A change re-renders only the layers holding that class.
- Tests: req_ui_080_object_class_visibility (each class hidden alone leaves the others; pads by
  side); req_ui_006_filled_or_outline_per_class; req_rte_167_track_and_via_outline_mode (outline
  width one pixel, centre line visible).
- Review focus: Class list matches the requirement's list; ratsnest and DRC markers are overlay
  classes with the same switch; hidden classes are not pickable.

#### T2.028 Vulkan 1.2 baseline [S]
- Requirements: REQ_UI_282
- Architecture: ARCH_REND_001, ARCH_PLAT_001
- Depends on: T2.022
- Files: crates/ticad-render/src/gpu.rs; crates/ticad-gpu/src/lib.rs;
  crates/ticad-render/tests/vk12.rs (new)
- Do: Restrict the features and limits requested from wgpu to what Vulkan 1.2 core guarantees,
  with optional features only as checked upgrades, and report the adapter, driver and API version
  at start-up and in `ticad --version --verbose`. Any GPU with a Vulkan 1.2 driver must reach the
  same render path.
- Tests: req_ui_282_runs_on_vulkan_1_2_baseline (device created with only the baseline feature set
  renders the golden image; run on lavapipe in CI and on both GPUs of the GPU machine).
- Review focus: No feature requested unconditionally beyond the baseline; clear error text when no
  Vulkan 1.2 device exists.

#### T2.029 UI test kit [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001
- Depends on: T2.001
- Files: crates/ticad-ui/tests/common/mod.rs (new); crates/ticad-ui/src/testkit.rs (new)
- Do: Add helpers for UI tests: start the real app headless on lavapipe with a corpus board, feed
  input events, step frames, query the widget tree by accessible name, take a screenshot and
  compare a region with a golden image within a tolerance. All later UI tests use it.
- Tests: testkit_drives_shell (click a menu by name, assert the opened menu in the tree);
  screenshot_compare_detects_change.
- Review focus: Tests are deterministic (fixed size, scale 1.0, fixed fonts); goldens are small
  regions, not whole windows.

#### T2.030 Latency probe in the shell and present mode [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001, ARCH_CORE_010
- Depends on: T2.001
- Files: crates/ticad-ui/src/latency.rs (exists from stage 1: extend);
  crates/ticad-ui/src/present.rs (new); crates/ticad-ui/tests/latency_probe.rs (new)
- Do: Hook the stage 1 `LatencyProbe` (T1.011, kept as it is) into the new shell's frame loop:
  `input(event_id)` on receipt of each event and `presented(event_id)` for the first frame showing
  its response; add a debug overlay of its histogram. The report format is stage 1's. Choose the
  lowest-latency present mode the driver offers: mailbox, else immediate, else FIFO with one frame
  of latency (UIG-109).
- Tests: shell_events_reach_probe_from_receipt_to_present (synthetic events, monotone times, report
  written); present_mode_preference_order.
- Review focus: UIG-106, UIG-109; the probe itself costs microseconds; times use one monotonic
  clock.

#### T2.031 Docking workspace and panel trait [M]
- Requirements: REQ_UI_189, REQ_UI_191
- Architecture: ARCH_UI_002
- Depends on: T2.001
- Files: crates/ticad-ui/src/workspace.rs (new); crates/ticad-ui/src/panels/mod.rs (new);
  crates/ticad-ui/tests/workspace.rs (new)
- Do: Add `trait Panel { id, title, ui }` and the `Workspace` over the shell's egui_tiles tree:
  every panel can dock on any edge, tab with others, float as an egui viewport (a native window)
  and hide. Each panel gets a View > Panels toggle and a `panel.show ID` command from its
  registration; `workspace.reset` restores the default layout of the UI guide. The canvas area
  keeps at least 60 % of the window in the default layout (UIG-013).
- Tests: req_ui_189_dock_float_tab_hide_every_panel (for each registered panel: dock to each edge,
  tab, float, hide, show); req_ui_191_reset_panel_layout (after rearranging, reset equals the
  default tree).
- Review focus: UIG-013, UIG-019 to UIG-021; adding a panel needs no edit to this file; floating
  windows can move to another monitor.

#### T2.032 Menubar, toolbars, toolbox and context menus in the shell [S]
- Requirements: REQ_UI_195, REQ_UI_268
- Architecture: ARCH_UI_003, ARCH_UI_002
- Depends on: T2.001
- Files: crates/ticad-ui/src/menus.rs (new); crates/ticad-ui/tests/menus.rs (new)
- Do: Present the stage 1 menu, toolbar and context-menu models (data over the registry) in the
  shell's regions: the nine top-level menus in the guide's order, the main toolbar, the toolbox with
  one button per registered tool, right-click context menus on the canvas and in panels, and the
  menu button shown when the menubar is hidden. A disabled command shows its reason. No command is
  defined here. A right-click, the Menu key or Shift+F10 opens the context menu built by the stage 1
  context model for the object under the cursor, the selection and the active tool; hovering a
  command's control shows the stage 1 tooltip (description and current binding).
- Tests: menubar_has_guide_menus_in_order; every_registry_command_is_in_exactly_one_menu;
  disabled_command_shows_reason;
  req_ui_195_right_click_and_hotkey_open_context_menu_for_object_selection_and_tool (UI test: over a
  track, with a footprint selected and during an active route, by right-click and by the Menu key;
  each menu holds the commands of that context and not the others);
  req_ui_268_hover_shows_tooltip_with_description_and_hotkey (a toolbar button and a menu entry;
  rebinding the command changes the tooltip).
- Review focus: UIG-007 to UIG-011, UIG-035, UIG-038, UIG-067, UIG-118 to UIG-120; menus are data,
  so part B's commands appear without edits here.

#### T2.033 Command palette overlay and parameter stepping [S]
- Requirements: REQ_UI_198
- Architecture: ARCH_UI_003
- Depends on: T2.001
- Files: crates/ticad-ui/src/palette.rs (new); crates/ticad-ui/tests/palette.rs (new)
- Do: Present the stage 1 palette model as the overlay of the UI guide: centred at the top of the
  canvas area, focused on open, rows with icon, title, menu path, bindings and tl form, disabled
  commands last with their reason. Running a command with parameters steps through them in the
  palette, one field each with its default (UIG-079). Results are computed in the frame of the
  keystroke.
- Tests: palette_opens_filters_and_runs; palette_steps_through_parameters;
  palette_first_results_within_budget (time per keystroke on the full command set);
  req_ui_198_palette_fuzzy_finds_any_command_shows_hotkey_and_runs_it (UI test: typed text with a
  typo finds a command by name, by description and by keyword; the row shows its binding; Enter runs
  it and the board changes).
- Review focus: UIG-076 to UIG-079, UIG-081; no command reachable only here.

#### T2.034 Icon set and run-time recolouring [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T2.007
- Files: crates/ticad-ui/src/icons.rs (new); crates/ticad-ui/assets/icons/ (new);
  crates/ticad-ui/tests/icons.rs (new)
- Do: Add the icon loader: monochrome SVG icons following the Breeze rules, recoloured from the
  tokens and rasterised at the display scale, in the sizes the guide gives for menus, toolbars and
  lists. Supply icons for the tools and panels of this part; a command without an icon falls back
  to none in menus and to its initials in toolbars.
- Tests: icons_rasterise_at_scale (1.0, 1.5, 2.0 give crisp pixel-aligned output);
  icons_follow_theme_tokens.
- Review focus: UIG-035 to UIG-038; no bitmap icons; icon-only buttons carry tooltip and
  accessible name.

#### T2.035 High-DPI rendering, UI scale and font scale [S]
- Requirements: REQ_UI_004, REQ_UI_005, REQ_UI_266
- Architecture: ARCH_UI_011, ARCH_UI_001
- Depends on: T2.001, T2.007, T2.011
- Files: crates/ticad-ui/src/scale.rs (new); crates/ticad-ui/tests/scale.rs (new)
- Do: Take the window scale factor for canvas and chrome so both render at native pixels, and add
  the settings `display.canvas_scale`, `display.icon_scale` and `display.font_scale` (each
  automatic or a factor). The canvas target is sized in physical pixels; icons re-rasterise; text
  styles scale from the tokens.
- Tests: req_ui_004_native_resolution_on_high_dpi (at scale factor 2 the canvas target and an icon
  have twice the pixels and one-pixel lines stay one physical pixel);
  req_ui_005_canvas_and_icon_scale_override; req_ui_266_font_scale (text height follows the
  factor; layout has no clipped text at 200 %).
- Review focus: UIG-032, UIG-033, UIG-132; hit targets stay at least 24 logical pixels.

#### T2.036 Keyboard focus and accessibility basics [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T2.001, T2.007
- Files: crates/ticad-ui/src/a11y.rs (new); crates/ticad-ui/tests/a11y.rs (new)
- Do: Add the 2 px focus ring, Tab and Shift+Tab order, F6 and Shift+F6 between canvas, panels and
  command line, and AccessKit roles, names and states for the shell's regions and the canvas
  (name, active tool, selection count). Give later widgets a helper to label themselves.
- Tests: tab_order_reaches_every_shell_control; f6_cycles_regions;
  accesskit_tree_has_named_canvas.
- Review focus: UIG-039, UIG-041, UIG-130, UIG-131, UIG-134.

#### T2.037 Canvas widget: board image, overlay pass and tool input [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001, ARCH_UI_005, ARCH_REND_002
- Depends on: T2.001, T2.002, T2.004, T2.005, T2.022
- Files: crates/ticad-ui/src/canvas.rs (new); crates/ticad-ui/tests/canvas.rs (new)
- Do: Add the canvas widget: it draws the composited layer textures for the view with the overlay
  pass on top in the shell's frame, requests layer re-renders when the view or snapshot changes,
  and passes pointer positions through the view transform to the active tool. Mouse wheel zoom and
  drag pan of today's GUI move here and act on `View` only. It shows the focus frame (UIG-041) and
  never waits for a render.
- Tests: canvas_shows_board_and_overlay (screenshot); canvas_pan_presents_shifted_previous_image;
  canvas_tool_receives_board_coordinates.
- Review focus: UIG-041, UIG-107, UIG-108; nothing here blocks on the commit thread or the
  renderer.

#### T2.038 Zoom commands, preset levels and zoom settings [S]
- Requirements: REQ_UI_022, REQ_UI_025, REQ_UI_033
- Architecture: ARCH_UI_005, ARCH_UI_004
- Depends on: T2.004, T2.011
- Files: crates/ticad-edit/src/view_zoom.rs (new); crates/ticad-edit/tests/view_zoom.rs (new)
- Do: Add `view.zoom_in`, `view.zoom_out` (about the cursor when it is over the canvas, else the
  centre), `view.zoom LEVEL` with a list of preset levels, and the settings zoom speed, zoom
  acceleration and scroll direction used by wheel zoom. Wheel zoom about the cursor exists in the
  GUI today; it is moved onto these functions.
- Tests: req_ui_022_zoom_about_cursor_by_wheel_key_and_button (the board point under the cursor is
  unchanged by each route); req_ui_025_preset_zoom_levels;
  req_ui_033_zoom_speed_acceleration_and_direction.
- Review focus: UIG-085; view changes never reach the commit thread; zoom limits prevent overflow
  in nanometre maths.

#### T2.039 Zoom to fit, to selection and to a dragged rectangle [S]
- Requirements: REQ_UI_023, REQ_UI_024
- Architecture: ARCH_UI_005
- Depends on: T2.003, T2.004
- Files: crates/ticad-edit/src/view_fit.rs (new); crates/ticad-edit/tests/view_fit.rs (new)
- Do: Add `view.zoom_fit_board` (outline), `view.zoom_fit_all` (all objects),
  `view.zoom_fit_selection` and the zoom-rectangle tool `view.zoom_rect`, with a margin setting.
  Bounds come from the snapshot's cached extents and the spatial index.
- Tests: req_ui_023_zoom_fit_board_all_and_selection (resulting view contains the bounds with the
  margin and no more than one step looser); req_ui_024_zoom_to_dragged_rectangle.
- Review focus: Empty board and empty selection give a status-bar message, not a silent no-op
  (UIG-115).

#### T2.040 View history and named views [S]
- Requirements: REQ_UI_026, REQ_UI_038
- Architecture: ARCH_UI_005
- Depends on: T2.004
- Files: crates/ticad-edit/src/view_history.rs (new); crates/ticad-edit/tests/view_history.rs
  (new)
- Do: Keep a bounded history of view extents (a new entry when a pan or zoom settles) with
  `view.back` and `view.forward`, and named views with `view.save NAME`, `view.restore NAME`,
  `view.delete NAME`, stored with the board's view state.
- Tests: req_ui_026_view_history_back_and_forward; req_ui_038_named_views_save_and_restore
  (location and zoom restored exactly).
- Review focus: Continuous wheel zoom makes one entry, not one per notch.

#### T2.041 Pan by mouse button, hotkey and modified wheel [S]
- Requirements: REQ_UI_027, REQ_UI_028, REQ_UI_029
- Architecture: ARCH_UI_005, ARCH_UI_004
- Depends on: T2.004, T2.010, T2.011
- Files: crates/ticad-edit/src/view_pan.rs (new); crates/ticad-edit/tests/view_pan.rs (new)
- Do: Add `view.pan_left|right|up|down` (a fraction of the view per press) and the mouse map:
  which button drags to pan, which modifier with the wheel pans, and in which direction, as
  settings resolved by the input dispatch. Middle-drag pan exists today and moves here.
- Tests: req_ui_027_pan_with_assigned_mouse_button (each assignable button);
  req_ui_028_pan_by_hotkey; req_ui_029_wheel_pan_with_modifier_and_direction.
- Review focus: UIG-084, UIG-085, UIG-088 (no Alt+drag default).

#### T2.042 Automatic pan at the window edge [S]
- Requirements: REQ_UI_034
- Architecture: ARCH_UI_005
- Depends on: T2.002, T2.004, T2.011
- Files: crates/ticad-edit/src/view_autopan.rs (new); crates/ticad-edit/tests/view_autopan.rs
  (new)
- Do: While a tool reports an operation in progress (move, route, draw), pan the view when the
  cursor is within a margin of the canvas edge, at the user-set speed, scaled by how close it is;
  setting to switch it off.
- Tests: req_ui_034_autopan_at_edge_during_operation (pans during a tool operation at the set
  speed; not when idle).
- Review focus: Frame-rate independent speed; stops at once when the cursor leaves the margin.

#### T2.043 Flipped view [S]
- Requirements: REQ_UI_010, REQ_UI_011, REQ_UI_014
- Architecture: ARCH_UI_005, ARCH_REND_003
- Depends on: T2.002, T2.004, T2.008
- Files: crates/ticad-edit/src/view_flip.rs (new); crates/ticad-edit/tests/view_flip.rs (new)
- Do: Add `view.flip`: mirror the view about the vertical axis and reverse the layer order so the
  board is seen from the bottom, keeping same-side layers in a consistent order. All tool input
  goes through `View::to_board`, so every tool and command works unchanged; text stays mirrored as
  it is on the real board.
- Tests: req_ui_010_flip_shows_board_from_bottom (screenshot is the mirror image with the bottom
  layer on top); req_ui_011_commands_work_while_flipped (a scripted tool sequence by screen input
  gives the same board flipped and unflipped after mapping);
  req_ui_014_layer_order_consistent_when_flipped.
- Review focus: No tool reads screen coordinates directly; snap and pick results identical in both
  views.

#### T2.044 Active layer commands and layer hotkeys [S]
- Requirements: REQ_UI_081, REQ_UI_082
- Architecture: ARCH_REND_003
- Depends on: T2.008, T2.010
- Files: crates/ticad-edit/src/layer_cmds.rs (new); crates/ticad-edit/tests/layer_cmds.rs (new)
- Do: Add `layer.set NAME`, `layer.next`, `layer.prev` and `layer.toggle_pair` (the other layer of
  the current pair), with default bindings for top, bottom and each inner layer. During routing
  the layer change is passed to the active tool as input.
- Tests: req_ui_081_layer_hotkeys_set_active_layer (top, bottom and every inner layer of a 6-layer
  corpus board); req_ui_082_next_previous_and_pair_layer.
- Review focus: Next and previous skip hidden layers only if the setting says so; works for 50
  layers.

#### T2.045 Layer visibility presets [S]
- Requirements: REQ_UI_083, REQ_UI_084, REQ_UI_085
- Architecture: ARCH_REND_003
- Depends on: T2.008, T2.010
- Files: crates/ticad-edit/src/vis_presets.rs (new); crates/ticad-edit/tests/vis_presets.rs (new)
- Do: Add named presets of layer and object visibility: built-in ones (all layers, front, back,
  copper only, inner layers) and user-defined, with `view.preset NAME`, `view.preset_save NAME`,
  bindable per preset, and import and export as files.
- Tests: req_ui_083_builtin_and_user_presets; req_ui_084_preset_by_hotkey;
  req_ui_085_preset_import_export_round_trip.
- Review focus: A preset names layers by role so it applies to boards with other layer counts.

#### T2.046 View configuration files [S]
- Requirements: REQ_UI_086, REQ_UI_087
- Architecture: ARCH_REND_003
- Depends on: T2.008, T2.009
- Files: crates/ticad-edit/src/view_config.rs (new); crates/ticad-edit/tests/view_config.rs (new)
- Do: Add `view.config_save FILE` and `view.config_load FILE`: the full set of layer colours,
  visibilities, opacities and display modes as one named file that loads into any board, mapping
  layers by name and role and reporting those that do not exist.
- Tests: req_ui_086_save_colours_and_visibilities; req_ui_087_load_into_another_board (saved from
  a 4-layer board, loaded into a 6-layer one).
- Review focus: Versioned file; partial matches reported in a message bar, never silently dropped.

#### T2.047 User colour themes and system item colours [S]
- Requirements: REQ_UI_089, REQ_UI_090, REQ_UI_094
- Architecture: ARCH_REND_003
- Depends on: T2.009
- Files: crates/ticad-edit/src/canvas_theme_edit.rs (new);
  crates/ticad-edit/tests/canvas_theme_edit.rs (new)
- Do: Add `theme.new NAME [from]`, `theme.set NAME ITEM COLOUR` for every layer and system item
  (background, grid, cursor, selection, highlight, DRC markers, ratsnest, origin), `theme.delete`,
  `theme.import` and `theme.export`. Built-in themes are read-only; editing one makes a copy.
- Tests: req_ui_089_create_and_edit_theme; req_ui_090_theme_import_export_round_trip;
  req_ui_094_system_item_colours (each listed item takes its colour on the canvas).
- Review focus: UIG-135; user themes live in the configuration directory.

#### T2.048 Colour-blind canvas presets [S]
- Requirements: REQ_UI_265
- Architecture: ARCH_REND_003
- Depends on: T2.009
- Files: crates/ticad-edit/assets/themes/colour-blind-dark.toml, colour-blind-light.toml (new);
  crates/ticad-edit/tests/colour_blind.rs (new)
- Do: Add a dark and a light colour-blind preset. The test simulates protanopia, deuteranopia and
  tritanopia and requires every pair of copper layer colours to differ by at least ΔE00 10 and
  every pair of layer colours by the guide's minimum.
- Tests: req_ui_265_layer_colours_distinguishable_under_cvd (pairwise ΔE00 under the three
  simulations for both presets).
- Review focus: UIG-043, UIG-133; the simulation matrices and ΔE00 code are checked against
  published reference values.

#### T2.049 Overlay providers and label threshold [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_004
- Depends on: T2.002, T2.005
- Files: crates/ticad-ui/src/overlays/mod.rs (new); crates/ticad-ui/tests/overlays.rs (new)
- Do: Add the per-frame overlay assembly: `trait OverlayProvider { fn build(&self, &Snapshot,
  &EditorState, &View, &mut OverlayList) }`, a registration list, a budget per provider, and
  helpers for labels that are drawn only when at least 8 pixels high and for constant-size glyphs.
  Tool previews are one provider. Offscreen views call the same assembly so agents see the same
  overlays.
- Tests: overlay_assembly_is_bounded (primitive count capped on the largest reference board);
  labels_hidden_below_8_px.
- Review focus: UIG-045, UIG-046; providers are pure functions of their inputs; each new overlay
  is one new file.

#### T2.050 Grid presets and quick switching [S]
- Requirements: REQ_BRD_067, REQ_UI_044, REQ_UI_045
- Architecture: ARCH_UI_007
- Depends on: T2.010, T2.013
- Files: crates/ticad-edit/src/grid_switch.rs (new); crates/ticad-edit/tests/grid_switch.rs (new)
- Do: Add user-defined grid presets with `grid.next`, `grid.prev` and `grid.fast1`, `grid.fast2`
  (two user-chosen grids, one key each), all bindable.
- Tests: req_brd_067_grid_presets_switch_by_shortcut; req_ui_044_next_and_previous_grid;
  req_ui_045_two_fast_grids.
- Review focus: Status bar grid field updates in the same frame.

#### T2.051 Per-object-type grids and override switch [S]
- Requirements: REQ_BRD_069, REQ_UI_046, REQ_UI_047
- Architecture: ARCH_UI_007
- Depends on: T2.013
- Files: crates/ticad-edit/src/grid_types.rs (new); crates/ticad-edit/tests/grid_types.rs (new)
- Do: Let a different grid apply to each of components, connected copper (routing), vias, text and
  graphics, chosen by the snap context a tool passes, with `grid.override TYPE GRID|none` and
  `grid.overrides on|off` to disable and re-enable all at once.
- Tests: req_brd_069_separate_grids_per_object_type; req_ui_046_snap_grid_per_object_type;
  req_ui_047_disable_and_enable_all_overrides.
- Review focus: The context comes from the tool, not from guessing the selection.

#### T2.052 Regional and rotated local grids with priority [S]
- Requirements: REQ_BRD_070, REQ_UI_049, REQ_UI_050
- Architecture: ARCH_UI_007
- Depends on: T2.013
- Files: crates/ticad-edit/src/grid_region.rs (new); crates/ticad-edit/tests/grid_region.rs (new)
- Do: Add local Cartesian grids confined to a user-defined region with their own origin and
  rotation and a priority; where regions overlap the highest priority wins, and outside every
  region the board grid applies.
- Tests: req_brd_070_local_rotated_grid_over_region; req_ui_049_grid_confined_to_region;
  req_ui_050_highest_priority_grid_wins.
- Review focus: Rotated grid points are rounded to the nanometre deterministically; region lookup
  is bounded.

#### T2.053 Polar grids [S]
- Requirements: REQ_BRD_071, REQ_UI_048
- Architecture: ARCH_UI_007
- Depends on: T2.013
- Files: crates/ticad-edit/src/grid_polar.rs (new); crates/ticad-edit/tests/grid_polar.rs (new)
- Do: Add the polar grid kind: origin, angular step and radial step, with nearest-point snapping
  on both radial and angular lines, usable as a board grid or a regional grid.
- Tests: req_brd_071_polar_grid_origin_and_steps; req_ui_048_radial_and_angular_snap.
- Review focus: Rounding rule documented and deterministic; the centre is a grid point.

#### T2.054 Grid origin, relative origin and coordinate display [S]
- Requirements: REQ_UI_053, REQ_UI_054, REQ_UI_055, REQ_UI_056
- Architecture: ARCH_UI_007
- Depends on: T2.011, T2.013
- Files: crates/ticad-edit/src/origin.rs (new); crates/ticad-edit/tests/origin.rs (new)
- Do: Add `grid.origin_set POINT`, `grid.origin_reset`, `origin.relative_set POINT`, the setting
  for Y increasing upward or downward, and the setting for readouts relative to the page,
  auxiliary or grid origin. Provide `display_coords(point)` used by every readout and by typed
  input.
- Tests: req_ui_053_set_and_reset_grid_origin; req_ui_054_relative_origin;
  req_ui_055_y_axis_direction; req_ui_056_readout_origin_choice.
- Review focus: The model keeps its coordinates; only display and input convert; typed input uses
  the same convention as the readout.

#### T2.055 Snapper core and grid snapping [S]
- Requirements: REQ_BRD_099, REQ_UI_062
- Architecture: ARCH_UI_007
- Depends on: T2.002, T2.013
- Files: crates/ticad-edit/src/snap.rs (new); crates/ticad-edit/tests/snap.rs (new)
- Do: Add `Snapper::snap(raw, context, &Snapshot) -> SnapResult { point, kind, guides }` with a
  fixed priority order of sources; this task supplies the grid source for the cursor and for moved
  objects (by their anchor) and the modifier that suspends grid snapping while held. Every tool
  takes its points through the snapper.
- Tests: req_brd_099_cursor_and_moved_objects_snap_to_grid;
  req_ui_062_modifier_disables_grid_snap.
- Review focus: One function decides; later sources plug in without changing tools; under 100 µs
  per call.

#### T2.056 Angle constraint modes [S]
- Requirements: REQ_UI_064, REQ_UI_065, REQ_BRD_084
- Architecture: ARCH_UI_007
- Depends on: T2.002, T2.011
- Files: crates/ticad-edit/src/angle.rs (new); crates/ticad-edit/tests/angle.rs (new)
- Do: Add the angle constraint free, 90 degrees and 45 degrees applied to the segment from a
  tool's previous point to the cursor, separately settable for placement and for graphics, with
  `snap.angle MODE` and `snap.angle_cycle`.
- Tests: req_ui_064_free_90_45_constraint; req_ui_065_cycle_constraint_by_hotkey;
  req_brd_084_angle_mode_for_placement_and_graphics.
- Review focus: The constrained point is still on the grid where possible; rule documented.

#### T2.057 Rotation increment setting [S]
- Requirements: REQ_BRD_083, REQ_UI_069
- Architecture: ARCH_UI_007
- Depends on: T2.011
- Files: crates/ticad-edit/src/rotation.rs (new); crates/ticad-edit/tests/rotation.rs (new)
- Do: Add the settings for the rotation increment of placement and of graphics and
  `rotation_step(context)`; the rotate commands take their default angle from it. This task
  supplies the setting, the function and `edit.rotation_step ANGLE`; the rotate commands belong to
  part B.
- Tests: req_brd_083_default_rotation_increment (placement and graphics);
  req_ui_069_rotate_command_angular_increment (the step function feeds a rotate invocation with no
  angle given).
- Review focus: Angles in exact tenths of a millidegree or the model's unit; any angle allowed,
  not only divisors of 90.

#### T2.058 Select tool, Escape and drag behaviour [M]
- Requirements: REQ_UI_209, REQ_UI_210, REQ_UI_125, REQ_UI_126
- Architecture: ARCH_UI_006, ARCH_UI_008
- Depends on: T2.002, T2.003, T2.011, T2.014
- Files: crates/ticad-edit/src/tools/select.rs (new); crates/ticad-edit/src/tools/mod.rs (new);
  crates/ticad-edit/tests/tool_select.rs (new)
- Do: Add the Select tool as the default: click picks through `pick`, Escape cancels the current
  operation of any tool and, pressed again, returns to Select; Select is active whenever no other
  tool is. Settings choose whether a left-drag starts a selection rectangle or moves the object
  under the cursor, and whether dragging an unselected object moves it; the move itself is
  requested as the registry's move command.
- Tests: req_ui_209_escape_cancels_then_leaves_tool; req_ui_210_select_tool_when_no_other_tool;
  req_ui_125_left_drag_rectangle_or_move; req_ui_126_drag_unselected_object_setting.
- Review focus: UIG-055, UIG-056, UIG-084; exactly one active tool; the tool is headless.

#### T2.059 Multi-step operations: remove the last point [S]
- Requirements: REQ_UI_179
- Architecture: ARCH_UI_006
- Depends on: T2.002
- Files: crates/ticad-edit/src/tools/steps.rs (new); crates/ticad-edit/tests/tool_steps.rs (new)
- Do: Add `StepList`, the helper multi-point tools use for their confirmed points and segments,
  with `tool.back` (Backspace) removing the last one without cancelling the operation, and a hint
  line of the next expected input for the status bar.
- Tests: req_ui_179_remove_last_point_keeps_operation (three points, back, continue; result equals
  never having placed the removed point).
- Review focus: UIG-058; the route tool's existing undo-step maps onto the same command.

#### T2.060 Selection-first and command-first editing [S]
- Requirements: REQ_UI_123, REQ_UI_124
- Architecture: ARCH_UI_008, ARCH_UI_006
- Depends on: T2.002, T2.003
- Files: crates/ticad-edit/src/tools/target.rs (new); crates/ticad-edit/tests/tool_target.rs (new)
- Do: Add `Targets`: a tool or command that needs objects takes the current selection if there is
  one, else enters a pick phase asking for its objects and continues when the user confirms.
  Commands declare in their registry entry that they act on a selection.
- Tests: req_ui_123_command_acts_on_existing_selection; req_ui_124_command_then_pick_objects.
- Review focus: UIG-057; the pick phase respects the selection filter; agents can pass objects as
  a parameter instead.

#### T2.061 Online DRC mode for interactive edits [S]
- Requirements: REQ_RUL_172
- Architecture: ARCH_UI_006, ARCH_DRC_001
- Depends on: T2.002, T2.011
- Files: crates/ticad-edit/src/online_drc.rs (new); crates/ticad-edit/tests/online_drc.rs (new)
- Do: Add the mode block, highlight or ignore, selectable per session with `drc.online_mode MODE`,
  and `check_step(step, &Snapshot)`, which tools call before confirming a route, move or placement
  step: it runs the engine's single-edit check and returns allow, allow with violations to
  highlight, or reject with the blocking item.
- Tests: req_rul_172_block_highlight_or_ignore_violating_edits (a violating step under each mode:
  rejected; accepted and marked; accepted silently).
- Review focus: UIG-059; the check is the bounded single-edit check, safe within the frame; the
  mode is visible in the status bar.

#### T2.062 Selection filter [S]
- Requirements: REQ_UI_114, REQ_BRD_119, REQ_UI_170
- Architecture: ARCH_UI_008
- Depends on: T2.003, T2.014
- Files: crates/ticad-edit/src/select_filter.rs (new); crates/ticad-edit/tests/select_filter.rs
  (new)
- Do: Add the persistent `Filter` applied to every pick: object types (footprints, tracks, vias,
  pads, zones, rule areas, text, graphics, dimensions, points, locked items, other), side, layer
  and locked state, with `select.filter` commands and the setting for whether locked objects can
  be selected.
- Tests: req_ui_114_filter_restricts_picking_by_type (each type);
  req_brd_119_filter_by_type_side_locked_layer; req_ui_170_locked_objects_selectable_setting.
- Review focus: Applies to every selection route: click, rectangle, lasso and select commands.

#### T2.063 Select connected copper, widening on repeat [S]
- Requirements: REQ_UI_116
- Architecture: ARCH_UI_008, ARCH_CONN_001
- Depends on: T2.003
- Files: crates/ticad-edit/src/select_connected.rs (new);
  crates/ticad-edit/tests/select_connected.rs (new)
- Do: Add `select.connected`: from a selected item, each repeated invocation widens the selection
  from segment to track (to the next junction or pad), to the full connection between pads, to the
  whole net, using the connectivity graph of the snapshot.
- Tests: req_ui_116_select_connected_widens_segment_track_connection_net (four invocations on a
  corpus board net give the four expected sets).
- Review focus: Level is remembered only while the selection is the one the command made.

#### T2.064 Select and deselect by net [S]
- Requirements: REQ_UI_117, REQ_UI_118, REQ_RTE_092
- Architecture: ARCH_UI_008
- Depends on: T2.003
- Files: crates/ticad-edit/src/select_net.rs (new); crates/ticad-edit/tests/select_net.rs (new)
- Do: Add `select.net [NAME]` and `select.net_remove [NAME]` for every item of the nets of the
  current selection or of a named net, and `select.net_copper NAME` for all copper of a net.
- Tests: req_ui_117_select_items_of_nets; req_ui_118_deselect_items_of_nets;
  req_rte_092_select_all_copper_on_net.
- Review focus: Respects the selection filter; unknown net reports in the status bar.

#### T2.065 Select by footprint, group, block, sheet and class [S]
- Requirements: REQ_UI_119, REQ_BRD_129, REQ_BRD_130, REQ_BRD_131
- Architecture: ARCH_UI_008
- Depends on: T2.003
- Files: crates/ticad-edit/src/select_structure.rs (new);
  crates/ticad-edit/tests/select_structure.rs (new)
- Do: Add `select.footprint_items`, `select.group`, `select.block NAME`, `select.sheet NAME` and
  `select.component_class NAME`, using the sheet path, hierarchy and component class data of the
  model.
- Tests: req_ui_119_select_footprint_group_block; req_brd_129_select_by_sheet;
  req_brd_130_select_by_hierarchical_block; req_brd_131_select_by_component_class (on the
  complex_hierarchy corpus board).
- Review focus: Names complete in the palette and command line; nested blocks include their
  children.

#### T2.066 Select all, on layer, inside outline and unconnected [S]
- Requirements: REQ_UI_120, REQ_UI_106
- Architecture: ARCH_UI_008
- Depends on: T2.003
- Files: crates/ticad-edit/src/select_all.rs (new); crates/ticad-edit/tests/select_all.rs (new)
- Do: Add `select.all`, `select.all_on_layer`, `select.inside_outline` and `select.unconnected`
  (every item with an unrouted connection or a dangling end, from the connectivity data).
- Tests: req_ui_120_select_all_layer_and_inside_outline; req_ui_106_select_unconnected_items.
- Review focus: Large results are computed off the UI thread and swapped in.

#### T2.067 Selection memory slots [S]
- Requirements: REQ_UI_121, REQ_UI_122
- Architecture: ARCH_UI_008
- Depends on: T2.003
- Files: crates/ticad-edit/src/select_slots.rs (new); crates/ticad-edit/tests/select_slots.rs
  (new)
- Do: Add numbered slots: `select.store N`, `select.recall N`, `select.recall_add N` and
  `select.filter_by N` (keep only what is also in the slot). Slots hold item IDs and drop deleted
  items.
- Tests: req_ui_121_store_selection_in_slot; req_ui_122_recall_add_and_filter_by_slot.
- Review focus: Slots survive commits and undo; per board, per session.

#### T2.068 Query language [M]
- Requirements: REQ_UI_151
- Architecture: ARCH_QUERY_001
- Depends on: T2.012
- Files: crates/ticad-edit/src/query.rs (new); crates/ticad-edit/tests/query.rs (new)
- Do: `Query::parse(text)` and `Query::run(&Snapshot) -> Vec<ItemId>` on top of the stage 1 rule
  scope expression language: object type, layer, net, class and property comparisons combined with
  and, or, not and parentheses, with property names from the property table. Add `select.query
  EXPR` and `filter.query EXPR`. Evaluation is chunked over the worker pool and deterministic in
  order.
- Tests: req_ui_151_query_selects_by_type_layer_net_class_property_with_boolean_logic (a table of
  expressions against a corpus board with known answers); query_error_names_position.
- Review focus: One language with rules; errors say what and where (UIG-114); results identical at
  1 and 8 threads.

#### T2.069 Distance between selected objects [S]
- Requirements: REQ_UI_141, REQ_BRD_229
- Architecture: ARCH_UI_009, ARCH_GEOM_001
- Depends on: T2.003
- Files: crates/ticad-edit/src/measure_objects.rs (new);
  crates/ticad-edit/tests/measure_objects.rs (new)
- Do: Add `inspect.distance`: for two selected objects report the minimum edge-to-edge distance of
  their copper or graphic shapes, from the geometry kernel's exact gap, and the centre-to-centre
  distance, with the two closest points for the overlay.
- Tests: req_ui_141_minimum_edge_to_edge_between_selected (round pad to track, zone to via; equals
  the kernel value); req_brd_229_edge_to_edge_and_centre_to_centre.
- Review focus: Works across layers with a note when the objects share no layer; available to tl
  and MCP with the same numbers.

#### T2.070 Object information report [S]
- Requirements: REQ_UI_144, REQ_UI_145
- Architecture: ARCH_UI_009
- Depends on: T2.003, T2.012
- Files: crates/ticad-edit/src/inspect_report.rs (new); crates/ticad-edit/tests/inspect_report.rs
  (new)
- Do: Add `inspect.report`: a text report for the selected object with geometry, layer, net,
  resolved rule values and connectivity, built from the property table and the engine's existing
  probe and net replies, and `inspect.report_copy`, which puts it on the clipboard as text.
- Tests: req_ui_144_object_report_covers_geometry_layer_net_rules_connectivity;
  req_ui_145_copy_report_to_clipboard.
- Review focus: Same text for GUI, tl `?p` and MCP `probe` where they overlap; values follow
  UIG-124 to UIG-126.

#### T2.071 Generic property form widget [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_010
- Depends on: T2.007, T2.012
- Files: crates/ticad-ui/src/widgets/property_form.rs (new); crates/ticad-ui/src/widgets/fields.rs
  (new); crates/ticad-ui/tests/property_form.rs (new)
- Do: Add `PropertyForm`: a two-column form generated from property or settings descriptors, with
  sections, typed fields (number with unit and expression, text, choice, check, colour, layer,
  net), the "(mixed)" placeholder, apply on Enter or focus loss, revert on Escape and an inline
  message for an invalid value. An edit is returned as (name, value text) for the caller to turn
  into a command.
- Tests: form_generates_fields_from_descriptors; numeric_field_accepts_units_and_expressions;
  mixed_value_placeholder; invalid_value_shows_inline_message.
- Review focus: UIG-030, UIG-031, UIG-095 to UIG-099, UIG-124 to UIG-126; no board access inside
  the widget.

#### T2.072 Generic item table widget [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_010
- Depends on: T2.007
- Files: crates/ticad-ui/src/widgets/item_table.rs (new); crates/ticad-ui/tests/item_table.rs
  (new)
- Do: Add `ItemTable`: a virtualised table (only visible rows laid out) with sort by any column, a
  filter field, grouping with collapsible group rows, alternate row backgrounds, right-aligned
  tabular numbers, in-cell editing, full keyboard use, row copy as tab-separated text and an
  empty-state line. Rows come from a model computed off the UI thread and swapped in.
- Tests: table_200k_rows_costs_like_20 (frame time); table_sort_filter_group;
  table_keyboard_navigation_and_edit; table_copy_rows_as_tsv.
- Review focus: UIG-034, UIG-040, UIG-100 to UIG-103; selection in the table is given by the
  caller, not owned by the widget.

#### T2.073 Record and replay interactions [S]
- Requirements: REQ_UI_234
- Architecture: ARCH_UI_014, ARCH_API_002
- Depends on: T2.002
- Files: crates/ticad-edit/src/macro_rec.rs (new); crates/ticad-edit/tests/macro_rec.rs (new)
- Do: Add `macro.record`, `macro.stop`, `macro.save FILE` and `macro.play FILE`: recording keeps
  the registry's echo lines, including tool point inputs as coordinates, and the saved file is a
  plain tl script.
- Tests: req_ui_234_record_and_replay_gives_same_board (record a session of selects, a move and a
  tool with typed and clicked points; replay on a fresh copy gives an identical board).
- Review focus: Pointer picks are recorded as resolved coordinates or item names, never as screen
  positions.

#### T2.074 Default ticad keymap [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.010
- Files: crates/ticad-edit/assets/keymaps/ticad.keymap (new);
  crates/ticad-edit/tests/keymap_default.rs (new)
- Do: Write the ticad preset from the default shortcut scheme table of the UI guide, binding the
  commands of this part; part B adds its lines to the same file. A test checks every bound ID
  exists in the registry.
- Tests: default_keymap_loads_without_conflicts; default_keymap_ids_exist;
  function_key_defaults_have_alternative.
- Review focus: UIG-068, UIG-073, UIG-074; KDE standard shortcuts kept.

#### T2.075 Shortcut import, export and printable list [S]
- Requirements: REQ_UI_204, REQ_UI_205
- Architecture: ARCH_UI_004
- Depends on: T2.010
- Files: crates/ticad-edit/src/keymap_io.rs (new); crates/ticad-edit/tests/keymap_io.rs (new)
- Do: Add `keys.export FILE`, `keys.import FILE` (with a report of conflicts and unknown commands)
  and `keys.list FILE`, which writes a printable table of all assignments sorted by menu as HTML
  and plain text.
- Tests: req_ui_204_shortcut_import_export_round_trip; req_ui_205_printable_shortcut_list (every
  binding present once, sorted by menu).
- Review focus: UIG-075; import never silently overwrites.

#### T2.076 Preferences export, import and profiles [S]
- Requirements: REQ_UI_217, REQ_UI_218, REQ_UI_219
- Architecture: ARCH_UI_012
- Depends on: T2.010, T2.011
- Files: crates/ticad-edit/src/prefs_profiles.rs (new); crates/ticad-edit/tests/prefs_profiles.rs
  (new)
- Do: Add `prefs.export FILE` (all preferences, keymap and themes in one archive), `prefs.import
  FILE` accepting files from another machine or an older or newer schema version (migrating,
  keeping unknown keys, reporting what was skipped), and named profiles holding layout, shortcuts
  and colours with `profile.switch NAME` at run time.
- Tests: req_ui_217_export_all_preferences; req_ui_218_import_from_other_machine_and_version
  (fixture files of an older and a newer version); req_ui_219_switch_profile_at_run_time (layout,
  keymap and colours change without restart).
- Review focus: No absolute paths of the source machine survive import; switching profile does not
  touch the board.
- Follow-up: Saved profiles currently live in memory and persist across restarts only via
  `prefs.export` / `prefs.import`, not automatic disk storage.

### Wave 3

#### T2.077 Renderer: net table for colours, highlight and dimming [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_003, ARCH_REND_002
- Depends on: T2.027
- Files: crates/ticad-render/src/nets.rs (new); crates/ticad-render/src/shaders.wgsl;
  crates/ticad-render/tests/nets.rs (new)
- Do: Give every copper instance its net index and add a small per-net table texture (colour
  override, flags for highlighted, dimmed, masked) and a global dim intensity, read by the shader.
  Replaces the single `highlight_net` of `ViewRequest`, which stays as a wrapper for offscreen
  views. Updating the table does not rebuild geometry.
- Tests: net_table_highlight_matches_old_highlight_net (image equal);
  net_table_update_does_not_rebuild_buffers.
- Review focus: UIG-047, UIG-048; table update cost independent of board size.

#### T2.078 Input dispatch from events to keymap, tools and commands [S]
- Requirements: REQ_UI_071
- Architecture: ARCH_UI_004
- Depends on: T2.001, T2.002, T2.006, T2.010
- Files: crates/ticad-ui/src/input.rs (new); crates/ticad-ui/tests/input.rs (new)
- Do: Route window events: keys go through `Keymap::resolve` with the focus context and invoke
  registry commands; a pending sequence shows in the status bar with its next keys in the same
  frame; pointer and wheel events over the canvas become abstract tool input stamped with the state
  they were aimed at (UIG-140). Removes the inline key reads of today's canvas handler. The
  single-key default binding of the stage 1 `view.toggle_units` command is the acceptance case for a
  bare key.
- Tests: key_sequence_shows_pending_then_runs; bare_keys_type_in_text_fields;
  click_lands_on_state_at_press_time (a commit arriving between press and frame does not retarget
  the click); req_ui_071_single_hotkey_switches_unit_system (UI test: one key press over the canvas
  cycles mm, mil and inch; the status bar and the cursor readout change in the same frame; the board
  revision does not).
- Review focus: UIG-071, UIG-072, UIG-084, UIG-088, UIG-140; no engine call here.

#### T2.079 Layer opacity, order and active layer on top [S]
- Requirements: REQ_UI_007, REQ_UI_013
- Architecture: ARCH_REND_003
- Depends on: T2.008, T2.027, T2.037
- Files: crates/ticad-ui/src/canvas/appearance_map.rs (new);
  crates/ticad-edit/src/appearance_opacity.rs (new); crates/ticad-ui/tests/appearance_map.rs (new)
- Do: Map `Appearance` and the canvas theme to the renderer's composite and class tables each time
  its revision changes. Add `view.opacity LAYER|CLASS VALUE`. The compositing order puts the
  active layer above all others, then layers by side and stack order.
- Tests: req_ui_007_layer_and_class_opacity (a 50 % layer blends as expected over another; a class
  opacity affects only that class); req_ui_013_active_layer_drawn_on_top (overlapping tracks: the
  active layer's pixel wins for each choice of active layer).
- Review focus: UIG-050; a change is a re-composite where possible, not a geometry rebuild;
  ticad-edit does not depend on ticad-render.

#### T2.080 Go to coordinate, reference, net, pad or marker [S]
- Requirements: REQ_UI_039
- Architecture: ARCH_UI_005
- Depends on: T2.004, T2.033
- Files: crates/ticad-edit/src/goto.rs (new); crates/ticad-ui/src/palette_goto.rs (new);
  crates/ticad-edit/tests/goto.rs (new)
- Do: Add `view.goto TARGET` accepting a coordinate, a reference designator, a net name, a pad
  (U3.7) or a marker ID: it frames the target and puts the cursor on it. In the palette, typing
  `@` first switches to go-to mode with matching names (UIG-080).
- Tests: req_ui_039_goto_coordinate_ref_net_pad_marker (each target kind moves view and cursor;
  unknown name reports in the status bar).
- Review focus: UIG-080; name matching runs off the UI thread for large boards.

#### T2.081 Overview pane [M]
- Requirements: REQ_UI_035, REQ_UI_036, REQ_UI_037
- Architecture: ARCH_UI_005, ARCH_REND_005
- Depends on: T2.004, T2.031, T2.037
- Files: crates/ticad-ui/src/panels/overview.rs (new); crates/ticad-ui/tests/overview.rs (new)
- Do: Add the Overview panel: a small image of the whole board from the offscreen view service
  (ARCH_REND_005), refreshed after commits at low priority, with the current view rectangle drawn
  over it. Dragging the rectangle pans; resizing it zooms; clicking centres the view.
- Tests: req_ui_035_overview_shows_board_and_view_rectangle; req_ui_036_drag_rectangle_pans;
  req_ui_037_resize_rectangle_zooms.
- Review focus: The overview render never delays the main canvas; rectangle follows a flipped view
  correctly.

#### T2.082 Canvas scrollbars [S]
- Requirements: REQ_UI_042
- Architecture: ARCH_UI_005
- Depends on: T2.011, T2.037
- Files: crates/ticad-ui/src/canvas/scrollbars.rs (new); crates/ticad-ui/tests/scrollbars.rs (new)
- Do: Add optional horizontal and vertical scrollbars to the canvas whose range is the board
  extents plus a margin and whose thumb is the view; `view.scrollbars on|off`.
- Tests: req_ui_042_scrollbars_toggle (shown and hidden by the command; dragging a thumb pans).
- Review focus: Canvas area rule UIG-013 holds with scrollbars on.

#### T2.083 Zone display modes [S]
- Requirements: REQ_RTE_131
- Architecture: ARCH_REND_003
- Depends on: T2.027
- Files: crates/ticad-render/src/zone_display.rs (new); crates/ticad-render/tests/zone_display.rs
  (new)
- Do: Add the zone display modes filled, outline only and hidden, with outline hatch styles (none,
  edge hatch, full hatch), as a field of the class table; `view.zones MODE [HATCH]`.
- Tests: req_rte_131_zone_display_modes_and_hatch_styles (each mode and hatch style against golden
  regions).
- Review focus: Outline mode shows the zone boundary, not the fill triangles; hatch spacing
  constant on screen.

#### T2.084 Layers panel [M]
- Requirements: REQ_UI_079, REQ_UI_092, REQ_UI_093
- Architecture: ARCH_UI_010, ARCH_REND_003
- Depends on: T2.007, T2.008, T2.031
- Files: crates/ticad-ui/src/panels/layers.rs (new); crates/ticad-ui/tests/layers_panel.rs (new)
- Do: Add the Layers panel: one row per layer with visibility toggle, colour swatch, user-defined
  name, type and side marker and the active-layer selector, and a second section for object
  classes. Every action is an appearance command; the colour swatch opens the theme colour for
  that layer.
- Tests: req_ui_079_layer_panel_visibility_colour_active; req_ui_092_user_layer_names_shown;
  req_ui_093_layer_type_and_side_indicated.
- Review focus: UIG-040, UIG-100, UIG-103, UIG-133 (type and side not by colour alone); 50 layers
  scroll smoothly.

#### T2.085 Net names, pad numbers and via spans on the canvas [M]
- Requirements: REQ_UI_016, REQ_UI_017, REQ_UI_018, REQ_RTE_168
- Architecture: ARCH_REND_004
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/labels.rs (new); crates/ticad-ui/tests/overlay_labels.rs
  (new)
- Do: Draw net names along tracks (repeated at intervals), on pad copper and on vias, pad numbers
  on pads and the layer span on vias, each scaled with zoom and shown only when at least 8 pixels
  high, for the objects in view. A setting switches each label kind.
- Tests: req_ui_016_net_names_on_tracks_pads_vias; req_ui_017_pad_numbers;
  req_ui_018_via_layer_span; req_rte_168_net_names_scale_with_zoom (label height follows zoom;
  absent below 8 px).
- Review focus: Label count bounded per frame; text readable in a flipped view; labels fit inside
  their copper.

#### T2.086 Clearance outlines [S]
- Requirements: REQ_UI_015, REQ_RTE_042
- Architecture: ARCH_REND_004
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/clearance.rs (new);
  crates/ticad-ui/tests/overlay_clearance.rs (new)
- Do: Draw clearance outlines around pads, tracks and vias according to the setting never, while
  routing, while routing and editing, or always; while routing, draw the envelope of the track
  being routed and of obstacles near the head, using the resolved clearance from the rules engine
  for bounded neighbours only.
- Tests: req_ui_015_clearance_outline_modes (four modes against tool states);
  req_rte_042_clearance_envelope_while_routing (envelope offset equals the rule clearance).
- Review focus: Only bounded queries per frame; outline pattern differs from copper outline mode
  (UIG-045).

#### T2.087 Locked and not-fitted display [S]
- Requirements: REQ_UI_019, REQ_BRD_109, REQ_BRD_196
- Architecture: ARCH_REND_004
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/state_marks.rs (new);
  crates/ticad-ui/tests/overlay_state_marks.rs (new)
- Do: Mark locked items with a lock glyph and a distinct outline pattern, and components not
  fitted in the active variant with a hatched cross and reduced intensity, for items in view and
  above a size threshold.
- Tests: req_ui_019_locked_objects_drawn_differently; req_brd_109_lock_state_shown;
  req_brd_196_not_fitted_components_distinguished (switching the active variant changes the
  marks).
- Review focus: UIG-045, UIG-133: by shape or pattern, not colour alone.

#### T2.088 Ratsnest display [M]
- Requirements: REQ_UI_095, REQ_UI_096, REQ_RTE_162, REQ_RTE_164
- Architecture: ARCH_REND_004
- Depends on: T2.008, T2.049
- Files: crates/ticad-ui/src/overlays/ratsnest.rs (new); crates/ticad-edit/src/ratsnest_view.rs
  (new); crates/ticad-ui/tests/overlay_ratsnest.rs (new)
- Do: Draw the ratsnest from the connectivity data of the snapshot as one overlay: `view.ratsnest
  on|off` and a toggle command, straight or curved lines, user-set thickness, and visibility
  globally, per net and per net class. Today's egui-painted ratsnest is replaced.
- Tests: req_ui_095_ratsnest_toggle; req_ui_096_straight_or_curved_and_thickness;
  req_rte_162_ratsnest_visibility_per_net_and_class; req_rte_164_ratsnest_line_mode.
- Review focus: Line count in view bounded (culling); no connectivity computation on the UI
  thread.

#### T2.089 Routing heads-up readout [S]
- Requirements: REQ_RTE_043
- Architecture: ARCH_REND_004, ARCH_ROUTE_001
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/route_hud.rs (new); crates/ticad-edit/src/route_status.rs
  (new); crates/ticad-ui/tests/overlay_route_hud.rs (new)
- Do: Add `RouteStatus` in editor state (net, layer, width, via, mode, routed and target length)
  and draw it as a readout near the route head. The interactive router of part B fills
  `RouteStatus`; this task defines it, draws it and tests with a scripted status.
- Tests: req_rte_043_routing_readout_shows_net_layer_width_via_mode_length (each field shown and
  updated).
- Review focus: UIG-034 (tabular digits), UIG-124, UIG-126; the readout never covers the head.

#### T2.090 Back-drill display [S]
- Requirements: REQ_RTE_107
- Architecture: ARCH_REND_004
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/backdrill.rs (new);
  crates/ticad-ui/tests/overlay_backdrill.rs (new)
- Do: For each back-drilled via (padstack back-drill definition of the model), draw a marker with
  the drilled depth and remaining stub as a label when large enough, and a distinct ring pattern
  on the drilled side.
- Tests: req_rte_107_backdrill_depth_and_stub_shown (a board with back-drilled vias shows depth
  and stub equal to the model values).
- Review focus: Values formatted by the unit rules (UIG-124, UIG-126); pattern distinct from the
  via span label.

#### T2.091 Crosshair cursors and snap glyph [S]
- Requirements: REQ_UI_076, REQ_UI_077
- Architecture: ARCH_REND_004
- Depends on: T2.011, T2.049
- Files: crates/ticad-ui/src/overlays/cursor.rs (new); crates/ticad-ui/tests/overlay_cursor.rs
  (new)
- Do: Draw ticad's own cursor at the snapped position as a small, full-window or 45-degree
  crosshair, with a setting for whether it stays visible whenever the pointer is over the canvas,
  and a glyph naming the snap target when a snap is active.
- Tests: req_ui_076_small_full_and_45_degree_crosshair;
  req_ui_077_crosshair_always_visible_setting.
- Review focus: UIG-046, UIG-051; the cursor is drawn in the frame of the pointer event.

#### T2.092 Cursor readout overlay [S]
- Requirements: REQ_UI_075
- Architecture: ARCH_REND_004
- Depends on: T2.014, T2.049
- Files: crates/ticad-ui/src/overlays/readout.rs (new); crates/ticad-ui/tests/overlay_readout.rs
  (new)
- Do: Add a switchable overlay near the cursor with position, delta from the relative origin,
  layer, grid and a one-line description of the object under the cursor; `view.cursor_readout
  on|off`.
- Tests: req_ui_075_cursor_readout_toggle_and_content.
- Review focus: UIG-034, UIG-054 (never covers the cursor, never takes focus).

#### T2.093 Canvas rulers [S]
- Requirements: REQ_UI_146
- Architecture: ARCH_REND_004
- Depends on: T2.049
- Files: crates/ticad-ui/src/overlays/rulers.rs (new); crates/ticad-ui/tests/overlay_rulers.rs
  (new)
- Do: Draw rulers along the top and leading canvas edges, graduated in the current units relative
  to the active origin with 1-2-5 steps (the existing `nice_step`), with a cursor tick;
  `view.rulers on|off`.
- Tests: req_ui_146_rulers_in_units_relative_to_origin (labels change with units, origin, zoom and
  flip).
- Review focus: UIG-034, UIG-124; rulers do not count against the canvas area rule.

#### T2.094 Drawing-sheet border display [S]
- Requirements: REQ_UI_021
- Architecture: ARCH_REND_004
- Depends on: T2.008, T2.049
- Files: crates/ticad-ui/src/overlays/sheet.rs (new); crates/ticad-ui/tests/overlay_sheet.rs (new)
- Do: Draw the drawing-sheet border and title block of the board's sheet settings as an overlay
  class with `view.sheet on|off`. The title block shows the stage 1 title fields; a sheet editor
  belongs to a later stage.
- Tests: req_ui_021_drawing_sheet_toggle (border and title block appear and disappear; size
  follows the board's sheet size).
- Review focus: Not pickable; excluded from zoom-to-fit-all unless shown.

#### T2.095 On-screen indicator for display toggles [S]
- Requirements: REQ_UI_078
- Architecture: ARCH_UI_013
- Depends on: T2.006, T2.037
- Files: crates/ticad-ui/src/osd.rs (new); crates/ticad-ui/tests/osd.rs (new)
- Do: Show a brief indicator of the new state, centred near the bottom of the canvas for one
  second, when a display mode is changed by hotkey (emphasis, ratsnest, flip, grid, outline
  modes); commands declare an indicator text in their reply.
- Tests: req_ui_078_indicator_on_display_toggle (appears in the frame of the key, gone after 1 s,
  takes no input).
- Review focus: UIG-062, UIG-117; shown only for hotkey invocations.

#### T2.096 Grid display [S]
- Requirements: REQ_UI_051, REQ_UI_052
- Architecture: ARCH_UI_007, ARCH_REND_004
- Depends on: T2.011, T2.013, T2.049
- Files: crates/ticad-ui/src/overlays/grid.rs (new); crates/ticad-ui/tests/overlay_grid.rs (new)
- Do: Draw the active grid as dots, lines or small crosses with user-set thickness, only when its
  on-screen spacing is at least the user-set minimum (default 8 px, else every Nth line),
  including regional, rotated and polar grids; `view.grid on|off` and a toggle command.
- Tests: req_ui_051_grid_style_thickness_and_minimum_spacing; req_ui_052_grid_toggle.
- Review focus: UIG-052; drawn in the shader or with a bounded primitive count, never one
  primitive per dot on a large view.

#### T2.097 Object hotspot snapping [M]
- Requirements: REQ_UI_057, REQ_BRD_100, REQ_UI_063
- Architecture: ARCH_UI_007, ARCH_GEOM_002
- Depends on: T2.011, T2.055
- Files: crates/ticad-edit/src/snap_objects.rs (new); crates/ticad-edit/tests/snap_objects.rs
  (new)
- Do: Add the object source: pad centres, component origins, track ends and midpoints, line ends
  and midpoints, arc and circle centres, graphic points and intersections, found in the spatial
  index within a user-set distance, on the active layer, all layers or off, each type switchable,
  with a modifier that suspends object snapping.
- Tests: req_ui_057_snap_to_hotspots_within_distance_by_layer_scope;
  req_brd_100_snap_types_individually_switchable (one test case per type);
  req_ui_063_modifier_disables_object_snap.
- Review focus: Bounded neighbour count; intersections only among the nearest few objects;
  deterministic choice between equidistant hotspots.

#### T2.098 Named guide lines, snap points and reference points [M]
- Requirements: REQ_UI_060, REQ_UI_061, REQ_BRD_231
- Architecture: ARCH_UI_007, ARCH_MODEL_006
- Depends on: T2.055
- Files: crates/ticad-edit/src/guides.rs (new); crates/ticad-edit/tests/guides.rs (new)
- Do: Add commands to place, name, move and delete horizontal, vertical and 45-degree guide lines
  and snap points, stored with the board as reference items of the model (ARCH_MODEL_006), and
  make them a snap source. Named reference points are also offered as anchors: `ref:NAME` is
  accepted wherever a point is typed.
- Tests: req_ui_060_named_guide_lines_snap; req_ui_061_named_snap_points_snap;
  req_brd_231_reference_points_as_snap_dimension_and_placement_anchor (snap to it, use `ref:NAME`
  as a typed point).
- Review focus: They are saved, undoable and visible to tl and MCP; never part of fabrication
  output.

#### T2.099 Typed coordinates as tool input [S]
- Requirements: REQ_UI_066
- Architecture: ARCH_UI_007
- Depends on: T2.002, T2.054
- Files: crates/ticad-edit/src/coord.rs (new); crates/ticad-edit/tests/coord.rs (new)
- Do: Parse absolute (`X,Y`), relative (`+DX,+DY`) and polar (`R<ANGLE`, relative to the previous
  point) coordinates with unit suffixes, in the displayed coordinate convention, and feed the
  result to the active tool as the same abstract point input a click gives, bypassing snapping.
- Tests: req_ui_066_typed_absolute_relative_polar_points (each form drives a multi-point tool to
  the exact nanometre).
- Review focus: UIG-083, UIG-098; the same parser is used by tl so the forms agree.

#### T2.100 Keyboard cursor movement and key click [S]
- Requirements: REQ_UI_040, REQ_UI_041
- Architecture: ARCH_UI_007
- Depends on: T2.010, T2.055
- Files: crates/ticad-edit/src/kbd_cursor.rs (new); crates/ticad-edit/tests/kbd_cursor.rs (new)
- Do: Add `cursor.left|right|up|down` moving the canvas cursor one grid step, or a larger step
  with a modifier, and `cursor.click` and `cursor.double_click`, which send a click at the cursor
  to the active tool.
- Tests: req_ui_040_arrow_keys_move_cursor_by_grid_step;
  req_ui_041_key_acts_as_click_and_double_click.
- Review focus: The view follows the cursor when it leaves the canvas; works in a flipped view.

#### T2.101 Component placement editing mode [S]
- Requirements: REQ_BRD_120
- Architecture: ARCH_UI_006
- Depends on: T2.058
- Files: crates/ticad-edit/src/tools/place_mode.rs (new);
  crates/ticad-edit/tests/tool_place_mode.rs (new)
- Do: Add the placement mode tool: a single click selects and drags a component, tracks and other
  copper are ignored by picking, and the context menu lists the placement commands registered for
  components.
- Tests: req_brd_120_placement_mode_click_drags_component_ignores_tracks (click on a pad over a
  track picks the component; the context menu model holds placement commands only).
- Review focus: Shown as a tool in the toolbox and status bar (UIG-055); uses the selection
  filter, not a second pick path.

#### T2.102 Tool options bar [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_006, ARCH_UI_002
- Depends on: T2.001, T2.002, T2.071
- Files: crates/ticad-ui/src/tool_options.rs (new); crates/ticad-ui/tests/tool_options.rs (new)
- Do: Fill the tool options bar from the active tool's `options()` schema with the generic form
  controls, show the tool's hint line in the status bar and the checked tool in the toolbox. The
  bar shows nothing else and keeps its height when the tool changes.
- Tests: tool_options_bar_follows_active_tool; tool_option_edit_reaches_tool.
- Review focus: UIG-012, UIG-055, UIG-058.

#### T2.103 Rectangle selection and selection modifiers [S]
- Requirements: REQ_UI_110, REQ_UI_109
- Architecture: ARCH_UI_008
- Depends on: T2.058
- Files: crates/ticad-edit/src/tools/select_rect.rs (new); crates/ticad-edit/tests/select_rect.rs
  (new)
- Do: Add the drag rectangle to the Select tool: left to right selects enclosed objects, right to
  left selects touched objects, with a different rectangle pattern for each. Settings assign the
  modifiers for add, remove and toggle (defaults Shift, Ctrl+Shift, Ctrl).
- Tests: req_ui_110_enclosing_and_touching_rectangle;
  req_ui_109_assignable_add_remove_toggle_modifiers.
- Review focus: UIG-084, UIG-087; the query runs on the spatial index and off the UI thread above
  a size threshold.

#### T2.104 Lasso, line and outside-area selection [S]
- Requirements: REQ_UI_111, REQ_UI_112, REQ_UI_113
- Architecture: ARCH_UI_008
- Depends on: T2.058
- Files: crates/ticad-edit/src/tools/select_shapes.rs (new);
  crates/ticad-edit/tests/select_shapes.rs (new)
- Do: Add `select.lasso` (objects enclosed by a freehand polygon), `select.line` (objects crossed
  by a drawn line) and `select.outside` (objects outside a drawn area) as tools, each also
  accepting its shape as a parameter for tl and MCP.
- Tests: req_ui_111_lasso_selects_enclosed; req_ui_112_line_selects_crossed;
  req_ui_113_selects_outside_area.
- Review focus: Exact geometry tests from the kernel, not bounding boxes.

#### T2.105 Selection Filter panel [S]
- Requirements: REQ_UI_114
- Architecture: ARCH_UI_008, ARCH_UI_010
- Depends on: T2.031, T2.062
- Files: crates/ticad-ui/src/panels/select_filter.rs (new);
  crates/ticad-ui/tests/select_filter_panel.rs (new)
- Do: Add the Selection Filter panel: a check box per object type plus side, layer and locked
  controls, an All button, and the active filter summarised in the status bar when it is not the
  default.
- Tests: req_ui_114_filter_panel_toggles_types (toggling a box changes what a click picks).
- Review focus: UIG-089, UIG-103, UIG-119; panel state is the editor-state filter, not a copy.

#### T2.106 Narrow the current selection [S]
- Requirements: REQ_UI_115
- Architecture: ARCH_UI_008, ARCH_QUERY_001
- Depends on: T2.062, T2.068
- Files: crates/ticad-edit/src/select_narrow.rs (new); crates/ticad-edit/tests/select_narrow.rs
  (new)
- Do: Add `select.narrow` keeping only the selected objects that match given types, layers or a
  query expression, and `select.exclude` for the inverse.
- Tests: req_ui_115_narrow_selection_by_type_layer_attribute.
- Review focus: One change event for the whole operation.

#### T2.107 Find similar objects [S]
- Requirements: REQ_UI_150
- Architecture: ARCH_QUERY_001
- Depends on: T2.003, T2.068
- Files: crates/ticad-edit/src/select_similar.rs (new); crates/ticad-edit/tests/select_similar.rs
  (new)
- Do: Add `select.similar`: for a reference object and a choice of same, different or any per
  attribute, build a query expression and run it on the whole board or the current selection. The
  built expression is echoed so it can be reused.
- Tests: req_ui_150_select_similar_same_different_any (reference via: same net, different size,
  any layer).
- Review focus: It only builds a query; no second matching engine.

#### T2.108 Query history and saved queries [S]
- Requirements: REQ_UI_153
- Architecture: ARCH_QUERY_001
- Depends on: T2.011, T2.068
- Files: crates/ticad-edit/src/query_store.rs (new); crates/ticad-edit/tests/query_store.rs (new)
- Do: Keep a bounded history of run queries and named saved queries (user-level, with
  project-level ones in the project file), with `query.save NAME`, `query.run NAME` and
  `query.delete NAME`.
- Tests: req_ui_153_query_history_save_and_reload.
- Review focus: History de-duplicated; saved queries are text files a person can edit.

#### T2.109 Query builder [M]
- Requirements: REQ_UI_152
- Architecture: ARCH_QUERY_001, ARCH_UI_010
- Depends on: T2.031, T2.068, T2.071
- Files: crates/ticad-ui/src/panels/query_builder.rs (new); crates/ticad-ui/tests/query_builder.rs
  (new)
- Do: Add the Query panel: rows of property, operator and value chosen from menus and fields
  generated from the property table, combined with all or any and nested groups, showing the
  resulting expression as editable text, with Select, Filter and Save buttons and the history
  list.
- Tests: req_ui_152_builder_composes_expression (built rows give the expected text; edited text
  parses back into rows).
- Review focus: UIG-089, UIG-098, UIG-103; the text is always the truth, the rows a view of it.

#### T2.110 Hover pre-highlight [S]
- Requirements: REQ_UI_133
- Architecture: ARCH_UI_009
- Depends on: T2.014, T2.037, T2.049
- Files: crates/ticad-ui/src/overlays/hover.rs (new); crates/ticad-ui/tests/overlay_hover.rs (new)
- Do: Outline the object, or by setting the net, that a click would pick, before the click, and
  show its type, reference or net, layer and key dimension in the status bar; a hover card after
  500 ms. A setting switches pre-highlight on and off.
- Tests: req_ui_133_hover_highlight_object_or_net_toggle.
- Review focus: UIG-049, UIG-053, UIG-054; the pick per pointer move is bounded and inside the
  frame budget.

#### T2.111 Properties panel [M]
- Requirements: REQ_UI_147, REQ_UI_148, REQ_UI_149
- Architecture: ARCH_UI_010
- Depends on: T2.003, T2.031, T2.071
- Files: crates/ticad-ui/src/panels/properties.rs (new); crates/ticad-ui/tests/properties_panel.rs
  (new)
- Do: Add the Properties panel over the selection: the shared properties of the selected objects in
  a `PropertyForm`, a mixed-value marker where they differ, and an edit applied to every selected
  object as one `edit.set` invocation (part B's command over the stage 1 reflection; one undo step).
  With nothing selected it shows board settings and statistics: units, grids, size and object
  counts. Until `edit.set` is registered the panel edits a single object with stage 1's `object.set`
  and a multi-object edit is disabled with the reason.
- Tests: req_ui_147_properties_panel_shows_and_edits_selection;
  req_ui_148_mixed_values_and_edit_applies_to_all_types (a track and a via selected: layer shown as
  mixed, width edit reaches both where it applies);
  req_ui_149_board_settings_and_statistics_when_nothing_selected.
- Review focus: UIG-095 to UIG-099; values for large selections are computed off the UI thread;
  edits are registry commands only.

#### T2.112 Object list panel [M]
- Requirements: REQ_UI_154, REQ_UI_155, REQ_UI_156
- Architecture: ARCH_UI_010
- Depends on: T2.003, T2.012, T2.031, T2.072
- Files: crates/ticad-ui/src/panels/object_list.rs (new); crates/ticad-ui/tests/object_list.rs (new)
- Do: Add the List panel: an `ItemTable` of the selected or filtered objects with a column per
  property and sortable columns, in-cell editing through `object.set` (stage 1), copy of rows to the
  clipboard and paste of cell values from it onto the selected cells, as one commit per paste.
- Tests: req_ui_154_object_list_sortable_columns; req_ui_155_edit_property_in_cell;
  req_ui_156_copy_rows_and_paste_cells.
- Review focus: UIG-101, UIG-102; a paste that fails validation changes nothing and names the cell.

#### T2.113 Search panel [M]
- Requirements: REQ_UI_162, REQ_UI_163
- Architecture: ARCH_UI_010
- Depends on: T2.031, T2.072
- Files: crates/ticad-ui/src/panels/search.rs (new); crates/ticad-ui/tests/search_panel.rs (new)
- Do: Add the Search panel with a tab for each of footprints, nets, text, zones, groups, drills
  and ratsnest, each an `ItemTable` with the columns that suit it, filtered as the user types. The
  row models are built off the UI thread from the snapshot and refreshed on change sets.
- Tests: req_ui_162_search_tabs_for_each_object_kind (each tab lists the corpus board's items of
  that kind); req_ui_163_rows_filter_as_user_types.
- Review focus: UIG-020 (tab count is seven here by requirement: confirm the tab bar still fits at
  200 %), UIG-101, UIG-103.

#### T2.114 Nets panel: sorting, filtering and grouping [M]
- Requirements: REQ_RUL_177
- Architecture: ARCH_UI_010
- Depends on: T2.031, T2.072
- Files: crates/ticad-ui/src/panels/nets.rs (new); crates/ticad-edit/src/net_rows.rs (new);
  crates/ticad-ui/tests/nets_panel.rs (new)
- Do: Add the Nets panel (net inspector): a row per net with name, net class, pad count, via
  count, routed length and unrouted count, sortable, filterable and groupable by any column, and
  by net class, by a design rule constraint value and by user-defined groups (name patterns).
  Further statistics columns arrive with a later stage and need no change here.
  Groundwork for REQ_UI_103 (stage 3), whose acceptance test is written there.
- Tests: net_rows_sort_filter_group_by_any_column;
  req_rul_177_group_by_class_constraint_and_user_groups.
- Review focus: Row model built off the UI thread and updated from change sets; 50,000 nets stay
  responsive.

#### T2.115 Layout persistence and workspace presets [S]
- Requirements: REQ_UI_190
- Architecture: ARCH_UI_002
- Depends on: T2.011, T2.031
- Files: crates/ticad-ui/src/workspace_store.rs (new); crates/ticad-ui/tests/workspace_store.rs
  (new)
- Do: Save the panel layout, window geometry and floating windows on change and restore them at
  the next start; ship the five workspace presets of the UI guide and let the user save and switch
  named workspaces with `workspace.save` and `workspace.switch`. Switching changes no board,
  selection, tool or view.
- Tests: req_ui_190_layout_restored_next_session (rearrange, restart the app in the test kit, same
  tree); workspace_switch_keeps_editor_state.
- Review focus: UIG-005, UIG-025, UIG-026; a layout naming an unknown panel still loads.

#### T2.116 Several open boards [M]
- Requirements: REQ_UI_192
- Architecture: ARCH_UI_002
- Depends on: T2.001, T2.037
- Files: crates/ticad-ui/src/documents.rs (new); crates/ticad-ui/tests/documents.rs (new)
- Do: Add `Documents`: each open board has its own commit thread, editor state and canvas; board
  tabs above the canvas (hidden with one board), the placeholder with Open Board, Import Netlist
  and New Board when none is open, the window title rule, and the unsaved-changes confirmation on
  close. `board.open` adds a document; `board.close` and `board.switch` are added.
- Tests: req_ui_192_two_boards_open_at_once (edit one, the other is unchanged; undo stacks
  separate); placeholder_when_no_board; window_title_shows_modified.
- Review focus: UIG-016 to UIG-018, UIG-004; no shared mutable state between documents; commands
  address the active document or a named one.

#### T2.117 Status bar readouts [S]
- Requirements: REQ_UI_073, REQ_UI_074
- Architecture: ARCH_UI_013
- Depends on: T2.006, T2.054
- Files: crates/ticad-ui/src/status_fields.rs (new); crates/ticad-ui/tests/status_fields.rs (new)
- Do: Fill the status bar fields from editor state: absolute cursor position, position relative to
  the user origin (dx, dy, distance), active grid, zoom, active layer, units, active tool, pending
  keys and messages, in the guide's order, with a setting to show the relative readout as radius
  and angle.
- Tests: req_ui_073_status_bar_position_relative_grid_zoom_layer;
  req_ui_074_cartesian_or_polar_relative_readout.
- Review focus: UIG-015, UIG-034, UIG-124, UIG-126; fields do not shift as digits change; updated
  in the frame of the pointer event.

#### T2.118 Unrouted connection count [S]
- Requirements: REQ_RUL_104
- Architecture: ARCH_UI_013, ARCH_CORE_003
- Depends on: T2.006
- Files: crates/ticad-ui/src/status_unrouted.rs (new); crates/ticad-ui/tests/status_unrouted.rs
  (new)
- Do: Show the count of unrouted connections in the status bar from the connectivity data
  published with each snapshot (ARCH_CORE_003), so it is correct after each edit; clicking it runs
  the next-unrouted command.
- Tests: req_rul_104_unrouted_count_updates_after_each_edit (route one connection by a command,
  the count drops by one; undo restores it).
- Review focus: No connectivity computation on the UI thread; the count shown belongs to the
  snapshot drawn.

#### T2.119 Notification bars for stale zone fills and changed files [S]
- Requirements: REQ_UI_212
- Architecture: ARCH_UI_013
- Depends on: T2.006
- Files: crates/ticad-ui/src/notifications.rs (new); crates/ticad-ui/tests/notifications.rs (new)
- Do: Show a non-modal message bar when the snapshot marks zone fills out of date (with a Refill
  button invoking the fill command) and when the file watcher reports the board file changed on
  disk (Reload, Keep Mine). One bar per condition, removed when the condition ends.
- Tests: req_ui_212_non_modal_bars_for_stale_fill_and_changed_file (set each condition; the bar
  appears, editing continues, the action button invokes the command).
- Review focus: UIG-113, UIG-114, UIG-116; never a dialog; the stale flag is read from the
  snapshot, whoever sets it.

#### T2.120 Progress and cancel for long operations [S]
- Requirements: REQ_UI_255, REQ_UI_256
- Architecture: ARCH_UI_013, ARCH_CORE_004
- Depends on: T2.006
- Files: crates/ticad-ui/src/progress.rs (new); crates/ticad-ui/tests/progress.rs (new)
- Do: Show each job of the scheduler's job list (zone fill, DRC, board load, connectivity update)
  in the status bar with its name, progress and a cancel button; board load shows progress on the
  canvas area. Cancel calls the scheduler's cancel for that job. Progress appears in the frame of
  the input that started the job.
- Tests: req_ui_255_progress_for_fill_drc_load_connectivity (a job of each class shows and
  completes); req_ui_256_cancel_each_long_operation (cancelled job ends, board unchanged, status
  says cancelled).
- Review focus: UIG-110 to UIG-112, UIG-115; no modal progress dialog.

#### T2.121 Software renderer notice [S]
- Requirements: REQ_UI_285
- Architecture: ARCH_UI_013, ARCH_REND_001
- Depends on: T2.006
- Files: crates/ticad-ui/src/sw_notice.rs (new); crates/ticad-ui/tests/sw_notice.rs (new)
- Do: When the device layer reports the software fallback, show a message bar at start-up naming
  the reason (no Vulkan 1.2 device, driver error) and keep a status-bar indicator for the whole
  session.
- Tests: req_ui_285_software_renderer_notice_and_indicator (forced fallback: bar at start with the
  reason, indicator present after dismissing; absent on a GPU).
- Review focus: UIG-024, UIG-113; indicator has text or a glyph, not colour alone.

#### T2.122 Console panel with command echo [S]
- Requirements: REQ_UI_200
- Architecture: ARCH_UI_014
- Depends on: T2.031
- Files: crates/ticad-ui/src/panels/console.rs (new); crates/ticad-ui/tests/console_panel.rs (new)
- Do: Add the Console panel: every command the registry runs, whatever invoked it, is echoed as
  the tl line that would repeat it (long names by default, short by setting), followed by its
  messages and errors. The log is virtualised and can be copied or saved.
- Tests: req_ui_200_commands_echoed_with_messages (a menu action, a hotkey and a typed line each
  appear as tl with their replies).
- Review focus: UIG-066, UIG-139; view-only commands can be hidden by a filter, not dropped.

#### T2.123 Shortcut editor with search and conflict warning [M]
- Requirements: REQ_UI_202, REQ_UI_203
- Architecture: ARCH_UI_004
- Depends on: T2.001, T2.010, T2.072
- Files: crates/ticad-ui/src/dialogs/shortcuts.rs (new); crates/ticad-ui/tests/shortcuts_dialog.rs
  (new)
- Do: Add Configure Keyboard Shortcuts: an `ItemTable` of every command with its bindings,
  searchable by command name or by key, a capture field for a new binding or sequence, and a
  warning naming the existing command when the assignment conflicts or is a prefix of another,
  with Reassign and Cancel.
- Tests: req_ui_202_search_by_command_name_or_key;
  req_ui_203_conflict_warning_names_existing_assignment.
- Review focus: UIG-069, UIG-070, UIG-090 to UIG-093, UIG-138; Meta accepted with a warning
  (UIG-068).

#### T2.124 Shortcut preset switching [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.010, T2.074
- Files: crates/ticad-edit/src/keymap_preset.rs (new); crates/ticad-edit/tests/keymap_preset.rs
  (new)
- Do: Add `keys.preset NAME`: the user's keymap becomes the chosen preset plus the user's own
  overrides; overrides that now collide with the preset are listed, and a single command can be
  reset to the preset's binding. Preset files are discovered from the assets directory.
  Groundwork for REQ_UI_284 (stage 5), whose acceptance test is written there.
- Tests: switch_preset_keeps_user_bindings (switch among two test presets; overrides
  kept; collisions listed; reset one command).
- Review focus: UIG-136 to UIG-138.

#### T2.125 Preferences dialog with search and page reset [M]
- Requirements: REQ_UI_214, REQ_UI_215, REQ_UI_216
- Architecture: ARCH_UI_012
- Depends on: T2.001, T2.011, T2.071
- Files: crates/ticad-ui/src/dialogs/preferences.rs (new);
  crates/ticad-ui/tests/preferences_dialog.rs (new)
- Do: Add Configure ticad: one dialog generated from the preferences schema with a searchable
  sidebar of pages for display, editing, mouse, grids, colours, shortcuts and plugins, a search
  field that finds a setting by name or description and shows it on its page, and Reset Page to
  Defaults on each page. Settings apply as soon as they change.
- Tests: req_ui_214_one_dialog_covers_all_pages (each named page exists and holds its registered
  settings); req_ui_215_search_finds_setting_by_name; req_ui_216_reset_one_page (other pages
  untouched).
- Review focus: UIG-090 to UIG-094, UIG-104, UIG-105; a setting registered in the schema appears
  with no code here.

#### T2.126 Board Setup dialog frame [M]
- Requirements: REQ_BRD_060
- Architecture: ARCH_UI_019
- Depends on: T2.001, T2.071
- Files: crates/ticad-ui/src/dialogs/board_setup.rs (new); crates/ticad-ui/tests/board_setup.rs
  (new)
- Do: Add the Board Setup dialog: a searchable sidebar of pages and a page trait; edits collect
  into one commit applied when the dialog is confirmed (one undo step), with Apply because the
  change is expensive. Pages register themselves; a page whose set-up commands (ARCH_EDIT_001) are
  not registered shows its values read-only with the reason. `board.setup [PAGE]` opens it at a
  page.
- Tests: req_brd_060_single_board_setup_dialog_lists_all_pages (layer stack, layers, text and
  graphics defaults, design rules, net classes, mask and paste, predefined sizes, formatting);
  board_setup_applies_as_one_commit.
- Review focus: UIG-090 to UIG-094; no nested dialogs; the same settings reachable by tl.

#### T2.127 Frame rate on the large board [S]
- Requirements: REQ_UI_253
- Architecture: ARCH_UI_001, ARCH_REND_002, ARCH_CORE_005, ARCH_GEOM_002
- Depends on: T2.024, T2.025, T2.030, T2.037
- Files: apps/ticad/src/main.rs (`ticad bench fps`); crates/ticad-ui/tests/fps.rs (new);
  scripts/gpu_bench.sh (new)
- Do: Add `ticad bench fps BOARD`: a scripted pan and zoom tour on the large reference board in the
  real app, reporting frame times in the stage 1 report format; `--check` fails below 30 frames per
  second (99th percentile frame time above 33.3 ms). The acceptance run is on the GPU machine (RTX
  4070 Ti and RTX 4070) under the stage 1 quiet-machine wait (`--wait-quiet`), which
  `scripts/gpu_bench.sh` applies to every timed run; CI runs the same tour on lavapipe for
  correctness only. The large reference board is the one `ticad bench refboard` of stage 1 writes
  (20,000 components, 200,000 track segments, 50 layers by default); the test asserts those counts
  before measuring.
- Tests: req_ui_253_pan_zoom_30_fps_on_large_board (GPU machine, both cards);
  fps_tour_images_match_reference (CI, lavapipe); fps_board_meets_required_size (the stage 1
  reference board has at least 20,000 components, 200,000 track segments and 50 layers).
- Review focus: The run waited for a quiet machine, was not void (load samples in the report) and
  touched no other process; no frame in the tour redraws geometry on the UI thread.

#### T2.162 Undo History panel [S]
- Requirements: REQ_UI_177
- Architecture: ARCH_CORE_001, ARCH_UI_010
- Depends on: T2.031, T2.072
- Files: crates/ticad-ui/src/panels/history.rs (new); crates/ticad-ui/tests/history_panel.rs (new)
- Do: Add the History panel of the UI guide (panel ID `history`, in the bottom tab group of the
  default layout): the list of the stage 1 `history.list` entries, newest first, each with its
  command title and author, the current position marked, undone entries shown dimmed below it, and
  the stage 1 checkpoints as labelled rows. Activating a row invokes `history.jump`; a checkpoint
  row offers Restore. The panel follows commit events and holds no state of its own.
- Tests: req_ui_177_undo_history_shown_as_list (UI test: after five named commands the panel lists
  their titles in order; undo moves the marker; activating the second row restores that state and
  the canvas shows it); history_panel_scroll_cost_at_depth_limit.
- Review focus: UIG-019 to UIG-021 (panel rules), UIG-100 to UIG-103 (list rules), UIG-133 (undone
  entries not marked by colour alone); the list is read from the snapshot's history off the UI
  thread.

#### T2.163 Configure Toolbars and Menus [S]
- Requirements: REQ_UI_196, REQ_UI_197
- Architecture: ARCH_UI_003, ARCH_UI_012
- Depends on: T2.011, T2.032
- Files: crates/ticad-edit/src/commands/ui_customise.rs (new);
  crates/ticad-ui/src/dialogs/toolbars.rs (new); crates/ticad-ui/tests/toolbars_dialog.rs (new)
- Do: Register `ui.toolbar.add|remove|move|reset` and `ui.menu.add|remove|move|reset` over the stage
  1 `ToolbarModel` and `MenuModel`, storing the customisation in the preferences. Add the Configure
  Toolbars dialog: the list of every registry command with a search field on the left, the chosen
  toolbar or menu on the right, add, remove, move up and move down, and Reset to Defaults; the shell
  redraws from the models at once.
- Tests: req_ui_196_user_adds_removes_and_reorders_toolbar_buttons_for_any_command (UI test: add a
  command registered by a test plugin, move it first, remove another; the toolbar shows it; the
  layout survives a restart);
  req_ui_197_user_adds_removes_and_reorders_menu_entries_for_any_command;
  customise_commands_agree_through_registry_tl_and_mcp.
- Review focus: UIG-089 to UIG-094 (dialog rules), UIG-008 (a command removed from its menu stays
  reachable from the palette); an entry whose command no longer exists is shown as missing, not
  dropped.

### Wave 4

#### T2.128 Touchpad pan, pinch zoom and touchpad defaults [S]
- Requirements: REQ_UI_030, REQ_UI_031, REQ_UI_032
- Architecture: ARCH_UI_005, ARCH_UI_004
- Depends on: T2.038, T2.041, T2.078
- Files: crates/ticad-ui/src/touchpad.rs (new); crates/ticad-ui/tests/touchpad.rs (new)
- Do: Map two-finger scroll to pan and pinch to zoom about the gesture centre, telling a touchpad
  from a wheel by the event source, and add `input.touchpad_defaults`, which sets the mouse and
  gesture settings to the touchpad set in one step.
- Tests: req_ui_030_two_finger_scroll_pans; req_ui_031_pinch_zooms;
  req_ui_032_touchpad_defaults_command (settings equal the documented set; one undoable
  preferences change).
- Review focus: UIG-085, UIG-086 (no gesture of three or more fingers).

#### T2.129 Layer emphasis and routing display modes [S]
- Requirements: REQ_UI_008, REQ_UI_009, REQ_RTE_166
- Architecture: ARCH_REND_003
- Depends on: T2.079
- Files: crates/ticad-edit/src/emphasis.rs (new); crates/ticad-edit/tests/emphasis.rs (new)
- Do: Add the emphasis mode normal, dim (other layers at the dim intensity) and hide (single
  layer), `view.emphasis MODE` and `view.emphasis_cycle` for the hotkey. The mode follows the
  active layer as it changes during routing.
- Tests: req_ui_008_dim_or_hide_other_layers; req_ui_009_emphasis_cycles_on_hotkey (normal, dim,
  hide, normal); req_rte_166_single_layer_highlight_and_dim_modes.
- Review focus: UIG-050; hidden layers are not pickable; the selection halo stays visible when
  dimmed (UIG-048).

#### T2.130 Net and net class colours [M]
- Requirements: REQ_RTE_159, REQ_UI_100, REQ_UI_101
- Architecture: ARCH_REND_003, ARCH_IO_002
- Depends on: T2.077, T2.079
- Files: crates/ticad-edit/src/net_colours.rs (new); crates/ticad-edit/tests/net_colours.rs (new)
- Do: Add net and net class colour and pattern assignments with a mode per assignment: ratsnest
  only, ratsnest and copper (tracks, pad copper, zones), or off. `net.colour NET|CLASS COLOUR
  [MODE]`. They are design settings stored in the project file (ARCH_IO_002) and feed the
  renderer's net table.
- Tests: req_rte_159_net_colours_on_tracks_pads_zones_ratsnest; req_ui_100_net_colour_modes;
  req_ui_101_net_colours_survive_close_and_reopen.
- Review focus: A net colour overrides its class colour; layer colour unchanged when mode is off;
  saved file is deterministic.

#### T2.131 Live ratsnest, layer colouring and local ratsnest [S]
- Requirements: REQ_UI_098, REQ_UI_099, REQ_RTE_165, REQ_BRD_106, REQ_RTE_163
- Architecture: ARCH_REND_004, ARCH_CONN_001
- Depends on: T2.003, T2.088
- Files: crates/ticad-ui/src/overlays/ratsnest_live.rs (new);
  crates/ticad-ui/tests/overlay_ratsnest_live.rs (new)
- Do: While objects move, draw live lines from the moved items to their nearest connection points
  using the stage 1 `dynamic_ratsnest` query (bounded per moved pad; no second implementation here),
  fed by the move context of the tool framework so that part B's move and drag tools drive it;
  optionally colour each line by the layers it starts and ends on; optionally show the ratsnest only
  for the selected footprint or pad.
- Tests: req_ui_098_live_ratsnest_while_moving (lines follow a moved footprint preview each frame);
  req_ui_099_colour_by_layers; req_rte_165_ratsnest_for_selection_only;
  req_brd_106_ratsnest_updates_live_while_component_moves (UI test: drag a footprint through several
  positions; at every frame the drawn lines equal the ratsnest of the board with the footprint at
  that position); req_rte_163_ratsnest_drawn_by_shortest_total_length_and_updated_during_move (the
  idle ratsnest drawn for each net equals its minimum spanning tree; it follows a moved track end
  and a moved footprint).
- Review focus: Cost bounded for a 1,000-pin component (cap and fall back to nearest few); within
  the frame budget.

#### T2.132 Dynamic alignment guides for the cursor [S]
- Requirements: REQ_UI_058, REQ_UI_059
- Architecture: ARCH_UI_007
- Depends on: T2.097
- Files: crates/ticad-edit/src/snap_guides.rs (new); crates/ticad-edit/tests/snap_guides.rs (new)
- Do: When the cursor lines up horizontally or vertically with a nearby hotspot within a
  tolerance, return a guide line in `SnapResult.guides` and snap the cursor onto it; the overlay
  draws the guides.
- Tests: req_ui_058_guide_drawn_when_aligned; req_ui_059_cursor_snaps_onto_guide.
- Review focus: Guide pattern differs from grid and selection (UIG-045); candidates limited to
  objects in view.

#### T2.133 Component alignment guides while moving [S]
- Requirements: REQ_BRD_098
- Architecture: ARCH_UI_007
- Depends on: T2.097
- Files: crates/ticad-edit/src/snap_align.rs (new); crates/ticad-edit/tests/snap_align.rs (new)
- Do: For a moved component, compare its edges, centre and pad centres with those of nearby
  components and return guides and a snapped offset when they line up. It is a snap source used
  with the move context; the move tool itself belongs to part B.
- Tests: req_brd_098_alignment_guides_and_snap_for_moved_component (edge, centre and pad-centre
  cases through the snapper with a move context).
- Review focus: Bounded to the nearest components; guide and snap agree exactly.

#### T2.134 Routing settings panel [S]
- Requirements: REQ_RTE_044
- Architecture: ARCH_UI_006
- Depends on: T2.031, T2.102
- Files: crates/ticad-ui/src/panels/route_settings.rs (new);
  crates/ticad-ui/tests/route_settings.rs (new)
- Do: Add the Routing Settings panel, available while routing: router mode, via shoving, loop
  removal, pad optimisation, snapping and optimisation effort, as a form over the route tool's
  option schema and the router preferences, each edit a `route.options` command. The panel is
  generated from the schema, so options part B adds appear without changes here.
- Tests: req_rte_044_routing_settings_panel_exposes_options (each listed option present, editable
  during an active route, and the change reaches the tool).
- Review focus: UIG-089, UIG-093, UIG-104, UIG-105; an option not yet registered is shown disabled
  with its reason.

#### T2.135 Net highlight [S]
- Requirements: REQ_UI_127, REQ_UI_128, REQ_UI_129, REQ_RTE_161
- Architecture: ARCH_UI_009
- Depends on: T2.002, T2.077
- Files: crates/ticad-edit/src/highlight.rs (new); crates/ticad-edit/tests/highlight.rs (new)
- Do: `Highlight` in editor state: a set of nets or items and a mode, with `highlight.net NAMES`,
  `highlight.toggle` (switch the most recent highlight off and on, and back to the last
  highlighted net), `highlight.clear`, and a dim intensity setting. Net highlight exists today as
  one optional net; it moves here and feeds the renderer's net table.
- Tests: req_ui_127_highlight_nets_dim_others; req_ui_128_toggle_last_highlight;
  req_ui_129_clear_highlight; req_rte_161_toggle_back_to_last_highlighted_net.
- Review focus: UIG-047, UIG-048; highlight is view state, never a board change.
- Note: `Highlight` provides `to_net_table` / `apply_to_net_table` and stores the item highlight
  set; wiring `EditorState::highlight()` into `canvas.rs` (`ViewRequest.highlight_net`) and
  rendering item highlights is deferred to UI wiring.

#### T2.136 Measure tool [S]
- Requirements: REQ_UI_139, REQ_UI_140, REQ_RUL_184
- Architecture: ARCH_UI_009
- Depends on: T2.059, T2.097
- Files: crates/ticad-edit/src/tools/measure.rs (new); crates/ticad-edit/tests/tool_measure.rs
  (new)
- Do: Add the Measure tool: pick two points (snapping to hotspots) and report distance, dx, dy and
  angle on the canvas and in the status bar; a mode picks two objects and reports their minimum
  gap, and track-to-track gap when both are tracks. The measurement stays until Escape and changes
  nothing on the board.
- Tests: req_ui_139_two_point_distance_dx_dy_angle; req_ui_140_measure_snaps_to_hotspots;
  req_rul_184_point_object_and_track_gap_measurement.
- Review focus: UIG-124, UIG-126; values exact from integer coordinates.

#### T2.137 Board views as tabs, tiles or separate windows [S]
- Requirements: REQ_UI_193
- Architecture: ARCH_UI_002
- Depends on: T2.031, T2.116
- Files: crates/ticad-ui/src/view_arrange.rs (new); crates/ticad-ui/tests/view_arrange.rs (new)
- Do: Let board views be arranged as tabs, tiled side by side or stacked in the canvas area, or
  moved to separate top-level windows (egui viewports) that can sit on other monitors;
  `window.tile`, `window.tabs`, `window.detach`.
- Tests: req_ui_193_views_as_tabs_tiles_and_windows (each arrangement; a detached view keeps
  working and returns on close).
- Review focus: Each window has its own canvas focus and keymap context; the menubar acts on the
  focused view.

#### T2.138 Synchronised views of one board [S]
- Requirements: REQ_UI_194
- Architecture: ARCH_UI_002, ARCH_CORE_008
- Depends on: T2.116
- Files: crates/ticad-ui/src/multi_view.rs (new); crates/ticad-ui/tests/multi_view.rs (new)
- Do: Add `view.new`: a second or further view of the same board with its own `View` and
  `Appearance` over the same snapshot, sharing the selection, highlight and commit thread, so an
  edit in one appears in the others in the next frame.
- Tests: req_ui_194_two_views_own_zoom_and_layers_same_board (different zoom and visible layers;
  an edit and a selection made in one show in the other).
- Review focus: No second copy of the board; layer texture caches are per view and bounded.

#### T2.139 Command line [S]
- Requirements: REQ_UI_199, REQ_UI_279
- Architecture: ARCH_UI_014, ARCH_API_002
- Depends on: T2.001, T2.099
- Files: crates/ticad-ui/src/cmdline.rs (new); crates/ticad-ui/tests/cmdline.rs (new)
- Do: Add the single-line monospace command line below the bottom dock: Enter runs the line as tl
  through the registry, with history on Up and Down and completion of command, layer, net and
  reference names; while a tool is active a typed coordinate is taken as the tool's next point.
  The tl console of today's bottom panel is replaced by this and the Console panel.
- Tests: req_ui_199_command_line_accepts_commands_and_coordinates;
  req_ui_279_tl_line_runs_on_enter (a tl line changes the board exactly as `ticad exec` does).
- Review focus: UIG-014, UIG-082, UIG-083; execution on the commit thread, never in the frame.

#### T2.140 Mouse stroke gestures [S]
- Requirements: REQ_UI_208
- Architecture: ARCH_UI_004
- Depends on: T2.010, T2.078
- Files: crates/ticad-edit/src/gesture.rs (new); crates/ticad-edit/tests/gesture.rs (new)
- Do: Recognise a stroke drawn with a configured button held as a sequence of the eight directions
  and resolve it through the keymap as a gesture binding to a command; the stroke is drawn while
  in progress and the matched command named in the status bar.
- Tests: req_ui_208_stroke_gesture_runs_mapped_command (synthetic strokes with jitter resolve; an
  unknown stroke does nothing and says so).
- Review focus: UIG-003 (accelerator only), UIG-088, UIG-115.

#### T2.141 KiCad shortcut preset [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.018, T2.124
- Files: crates/ticad-edit/assets/keymaps/kicad.keymap (new);
  crates/ticad-edit/assets/keymaps/sources/kicad-map.csv (new);
  crates/ticad-edit/tests/keymap_kicad.rs (new)
- Do: Map every row of the KiCad shortcut table to the ticad command that does the same thing, or
  mark it "no equivalent" with a reason, and generate the preset file from the mapping. Where the
  tool's key collides with a KDE standard shortcut the tool's binding wins in this preset.
  Commands of part B that are not yet registered are mapped by their planned ID and listed by the
  test as pending, which the gate requires to be empty.
  Groundwork for REQ_UI_284 (stage 5), whose acceptance test is written there.
- Tests: kicad_preset_reproduces_defaults (every mapped row resolves in the preset to
  its command with the tabulated key; no row unmapped without a reason; no pending IDs at the
  gate).
- Review focus: UIG-136, UIG-138; mapping is by meaning, not by name; sequences and
  context-specific keys (routing only) keep their context.

#### T2.142 Altium Designer shortcut preset [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.019, T2.124
- Files: crates/ticad-edit/assets/keymaps/altium.keymap (new);
  crates/ticad-edit/assets/keymaps/sources/altium-map.csv (new);
  crates/ticad-edit/tests/keymap_altium.rs (new)
- Do: Map every row of the Altium Designer shortcut table to the ticad command that does the same
  thing, or mark it "no equivalent" with a reason, and generate the preset file from the mapping.
  Where the tool's key collides with a KDE standard shortcut the tool's binding wins in this
  preset. Commands of part B that are not yet registered are mapped by their planned ID and listed
  by the test as pending, which the gate requires to be empty.
  Groundwork for REQ_UI_284 (stage 5), whose acceptance test is written there.
- Tests: altium_preset_reproduces_defaults (every mapped row resolves in the preset to
  its command with the tabulated key; no row unmapped without a reason; no pending IDs at the
  gate).
- Review focus: UIG-136, UIG-138; mapping is by meaning, not by name; sequences and
  context-specific keys (routing only) keep their context.

#### T2.143 OrCAD X shortcut preset [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.020, T2.124
- Files: crates/ticad-edit/assets/keymaps/orcad.keymap (new);
  crates/ticad-edit/assets/keymaps/sources/orcad-map.csv (new);
  crates/ticad-edit/tests/keymap_orcad.rs (new)
- Do: Map every row of the OrCAD X shortcut table to the ticad command that does the same thing,
  or mark it "no equivalent" with a reason, and generate the preset file from the mapping. Where
  the tool's key collides with a KDE standard shortcut the tool's binding wins in this preset.
  Commands of part B that are not yet registered are mapped by their planned ID and listed by the
  test as pending, which the gate requires to be empty.
  Groundwork for REQ_UI_284 (stage 5), whose acceptance test is written there.
- Tests: orcad_preset_reproduces_defaults (every mapped row resolves in the preset to
  its command with the tabulated key; no row unmapped without a reason; no pending IDs at the
  gate).
- Review focus: UIG-136, UIG-138; mapping is by meaning, not by name; sequences and
  context-specific keys (routing only) keep their context.

#### T2.144 Allegro X shortcut preset [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004
- Depends on: T2.021, T2.124
- Files: crates/ticad-edit/assets/keymaps/allegro.keymap (new);
  crates/ticad-edit/assets/keymaps/sources/allegro-map.csv (new);
  crates/ticad-edit/tests/keymap_allegro.rs (new)
- Do: Map every row of the Allegro X shortcut table to the ticad command that does the same thing,
  or mark it "no equivalent" with a reason, and generate the preset file from the mapping. Where
  the tool's key collides with a KDE standard shortcut the tool's binding wins in this preset.
  Commands of part B that are not yet registered are mapped by their planned ID and listed by the
  test as pending, which the gate requires to be empty.
  Groundwork for REQ_UI_284 (stage 5), whose acceptance test is written there.
- Tests: allegro_preset_reproduces_defaults (every mapped row resolves in the preset to
  its command with the tabulated key; no row unmapped without a reason; no pending IDs at the
  gate).
- Review focus: UIG-136, UIG-138; mapping is by meaning, not by name; sequences and
  context-specific keys (routing only) keep their context.

#### T2.145 Colours page: theme editor [S]
- Requirements: REQ_UI_089
- Architecture: ARCH_UI_012, ARCH_REND_003
- Depends on: T2.047, T2.125
- Files: crates/ticad-ui/src/dialogs/prefs_colours.rs (new);
  crates/ticad-ui/tests/prefs_colours.rs (new)
- Do: Add the Colours page of Preferences: choose the canvas theme, duplicate it, edit the colour
  and opacity of each layer and system item with a colour field and live canvas preview, and
  import or export a theme, all through the theme commands.
- Tests: req_ui_089_edit_theme_in_colours_page (change a layer colour in a user theme; the canvas
  pixel follows; the built-in theme is unchanged).
- Review focus: UIG-093, UIG-135; swatches carry the layer name, not colour alone.

#### T2.146 Reopen the previous session [S]
- Requirements: REQ_UI_221, REQ_UI_222
- Architecture: ARCH_UI_012, ARCH_UI_002
- Depends on: T2.011, T2.040, T2.116
- Files: crates/ticad-ui/src/session_restore.rs (new); crates/ticad-ui/tests/session_restore.rs
  (new)
- Do: Save the list of open boards and, per board, its views, appearance and named views on exit
  and on change; at start reopen the files if the setting says so and restore their view and layer
  state if the second setting says so. A missing file gives a message bar, not a dialog.
- Tests: req_ui_221_reopen_previous_files_setting (on and off);
  req_ui_222_restore_view_and_layer_state_setting (on and off).
- Review focus: UIG-005; command-line file arguments take precedence over the saved session.

#### T2.147 Prompt to refill zones before DRC [S]
- Requirements: REQ_RUL_102
- Architecture: ARCH_UI_017, ARCH_ZONE_001
- Depends on: T2.006, T2.119
- Files: crates/ticad-ui/src/drc_prefill.rs (new); crates/ticad-ui/tests/drc_prefill.rs (new)
- Do: When the user starts DRC from the GUI while the snapshot marks zone fills out of date, ask
  whether to refill first (Refill and Run, Run Anyway, Cancel), with a setting to always refill.
  tl and MCP get the same choice as a parameter of the DRC command with a documented default.
- Tests: req_rul_102_prompt_to_refill_before_drc (stale: prompt and each answer; not stale: no
  prompt).
- Review focus: UIG-004, UIG-090, UIG-092: this is a decision ticad needs before continuing, so a
  dialog is allowed; buttons are verbs.

#### T2.148 Board Setup pages: layer stack and layers [M]
- Requirements: REQ_BRD_060
- Architecture: ARCH_UI_019
- Depends on: T2.072, T2.126
- Files: crates/ticad-ui/src/dialogs/board_setup_stack.rs (new);
  crates/ticad-ui/tests/board_setup_stack.rs (new)
- Do: Add the Layer Stack page (a table of copper, dielectric, mask and silk layers with material,
  thickness and type) and the Layers page (enabled layers, user names, types), reading
  `LayerStack` from the snapshot and invoking the set-up commands for edits.
- Tests: req_brd_060_layer_stack_and_layers_pages (values match a 6-layer corpus board; a rename
  round-trips through the commit).
- Review focus: UIG-098, UIG-101, UIG-124; thickness units and precision by the guide.

#### T2.149 Board Setup pages: defaults, rules, net classes, mask and paste, sizes, formatting [M]
- Requirements: REQ_BRD_060
- Architecture: ARCH_UI_019
- Depends on: T2.072, T2.126
- Files: crates/ticad-ui/src/dialogs/board_setup_pages.rs (new);
  crates/ticad-ui/tests/board_setup_pages.rs (new)
- Do: Add the remaining pages as forms and tables over the board settings: text and graphics
  defaults, design rules (a table of the rule set with scope and values), net classes, solder mask
  and paste, predefined track and via sizes, and formatting. The full rule and constraint editors
  come in a later stage; this rules page lists and edits values with the generic widgets.
- Tests: req_brd_060_remaining_pages_show_and_edit_settings (one value per page changed and
  committed).
- Review focus: UIG-094, UIG-104; nothing named "Advanced"; every field has a unit.

#### T2.150 Input latency under load [M]
- Requirements: REQ_UI_281
- Architecture: ARCH_UI_001, ARCH_CORE_005, ARCH_CORE_008, ARCH_CORE_004, ARCH_CORE_010
- Depends on: T2.024, T2.030, T2.037, T2.078
- Files: crates/ticad-ui/tests/latency.rs (new); apps/ticad/src/main.rs (`ticad bench latency`);
  scripts/gpu_bench.sh
- Do: Extend the stage 1 command `ticad bench latency BOARD` (its headless half measures snapshot
  queries and interactive jobs under load) with the GUI half, `--gui`: inject each input class
  (pointer move, click, drag, wheel, key, palette keystroke, panel edit, command start) into the
  real app and assert with the latency probe that a frame showing the response is presented within 5
  ms, on the corpus boards and the stage 1 reference board, idle and while a full DRC and a zone
  fill saturate the worker pool. Fix what the run exposes in the frame path within the files of this
  part; findings outside it are reported as issues.
- Tests: req_ui_281_visible_response_within_5_ms (GPU machine: maximum over all events and boards,
  idle and under load); latency_events_all_classes_covered; ui_thread_no_call_over_1_ms
  (instrumented frame sections).
- Review focus: UIG-106 to UIG-109, UIG-140; the maximum is asserted, not the mean; the hardware run
  waited for a quiet machine (stage 1 quiet-machine wait), was not void and touched no other
  process; lavapipe runs check the event coverage only.

### Wave 5

#### T2.151 Overlap chooser and under-cursor pop-ups [S]
- Requirements: REQ_UI_108, REQ_UI_134, REQ_UI_135
- Architecture: ARCH_UI_008, ARCH_UI_009, ARCH_UI_017
- Depends on: T2.014, T2.037, T2.135
- Files: crates/ticad-ui/src/canvas/pick_menu.rs (new); crates/ticad-ui/tests/pick_menu.rs (new)
- Do: When more than one candidate lies under a click, offer a list of them with a hover preview
  of each on the canvas. Add `inspect.under_cursor`, a pop-up listing all objects under the cursor
  with select, zoom and inspect actions, and `drc.under_cursor`, the same for rule violations
  there (read through the violation source of the Violations panel task's interface).
- Tests: req_ui_108_candidate_list_with_hover_preview;
  req_ui_134_objects_under_cursor_popup_actions; req_ui_135_violations_under_cursor_popup_actions.
- Review focus: UIG-054; keyboard operable; the pop-up is a transient overlay, not a dialog.

#### T2.152 Mask, dim and highlight of filter results [S]
- Requirements: REQ_UI_130, REQ_UI_131, REQ_UI_132
- Architecture: ARCH_UI_009
- Depends on: T2.068, T2.135
- Files: crates/ticad-edit/src/filter_display.rs (new); crates/ticad-edit/tests/filter_display.rs
  (new)
- Do: Add the display of objects that do not match a filter or query as masked (not pickable),
  dimmed (still editable) or with the matches highlighted, an intensity setting, and
  `filter.clear`.
- Tests: req_ui_130_mask_dim_or_highlight_non_matching (masked objects cannot be picked, dimmed
  ones can); req_ui_131_intensity_adjustable; req_ui_132_clear_filter_display.
- Review focus: Mask is enforced in `pick`, not only drawn.

#### T2.153 Go to next unrouted connection [S]
- Requirements: REQ_UI_105
- Architecture: ARCH_UI_009
- Depends on: T2.004, T2.135
- Files: crates/ticad-edit/src/next_unrouted.rs (new); crates/ticad-edit/tests/next_unrouted.rs
  (new)
- Do: Add `inspect.next_unrouted` and `inspect.prev_unrouted`: frame the next unrouted connection
  in a stable order (by net name, then position) and highlight its two ends.
- Tests: req_ui_105_next_unrouted_moves_view (visits every unrouted connection of a corpus board
  once, in order, then wraps).
- Review focus: Order stable across commits that do not touch the connection.

#### T2.154 List and canvas selection stay in step [S]
- Requirements: REQ_UI_136, REQ_UI_137, REQ_UI_138
- Architecture: ARCH_UI_009, ARCH_UI_010
- Depends on: T2.003, T2.004, T2.072, T2.135
- Files: crates/ticad-ui/src/widgets/table_sync.rs (new); crates/ticad-ui/tests/table_sync.rs
  (new)
- Do: Bind every `ItemTable` to the one selection and highlight in editor state: selecting a row
  selects or highlights the item on the canvas (nets highlight, objects select), a setting chooses
  whether that also zooms to the item, and a canvas selection marks and scrolls to the matching
  rows in every list that holds them.
- Tests: req_ui_136_list_selection_selects_or_highlights_on_canvas (net, component, search result
  and violation rows); req_ui_137_zoom_on_list_selection_setting;
  req_ui_138_canvas_selection_reflected_in_lists.
- Review focus: No panel-to-panel wiring: only the shared state; no feedback loop when both
  change.

#### T2.155 Nets panel: highlight and report export [S]
- Requirements: REQ_RUL_178, REQ_RUL_179
- Architecture: ARCH_UI_010
- Depends on: T2.114, T2.135
- Files: crates/ticad-ui/src/panels/nets_actions.rs (new); crates/ticad-ui/tests/nets_actions.rs
  (new)
- Do: Selecting nets in the panel highlights them on the board; `net.report FILE` exports the list
  as shown (columns, filter, grouping and order) to CSV or text.
- Tests: req_rul_178_selected_nets_highlighted_on_board; req_rul_179_net_list_export (file equals
  the visible table).
- Review focus: Export is a registry command with the same result from tl; numbers follow UIG-125.

#### T2.156 Violations panel [M]
- Requirements: REQ_RUL_154, REQ_RUL_155
- Architecture: ARCH_UI_017
- Depends on: T2.004, T2.031, T2.072, T2.135
- Files: crates/ticad-ui/src/panels/violations.rs (new); crates/ticad-edit/src/violation_view.rs
  (new); crates/ticad-ui/tests/violations_panel.rs (new)
- Do: Add the Violations panel: an `ItemTable` over a `ViolationSource` trait (rows with type,
  rule, severity, objects, location, waived flag), grouped by type and rule and filtered by
  severity; selecting a row frames and highlights the violation's objects. The source is
  implemented here over the DRC result list the engine has today; part B's violation store
  (ARCH_DRC_008) implements the same trait.
- Tests: req_rul_154_violations_grouped_by_type_and_rule_filtered_by_severity;
  req_rul_155_select_violation_zooms_and_highlights (on a corpus board with known violations).
- Review focus: UIG-061, UIG-089, UIG-101, UIG-103; severity shown by glyph as well as colour.

#### T2.157 Layer stack cross-section in 2D [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_019
- Depends on: T2.148
- Files: crates/ticad-ui/src/dialogs/stack_preview.rs (new); crates/ticad-ui/tests/stack_preview.rs
  (new)
- Do: Add to the Layer Stack page a 2D cross-section drawn to scale (with a minimum drawn thickness)
  showing each layer, its material and thickness and one column per via span in use. Groundwork for
  REQ_BRD_054 (stage 4): the 3D cross-section is rendered there from the board's 3D model, beside
  this 2D form, and the acceptance test is written there; no oblique or pseudo-3D drawing is made
  here.
- Tests: stack_cross_section_2d_shows_layers_and_via_spans (a board with through, blind and buried
  vias: each span drawn between the right layers; thickness labels equal the stack).
- Review focus: Legible for 2 to 50 layers; colours from the canvas theme; labels follow UIG-124.

#### T2.158 Keyboard-only operation [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_UI_007
- Depends on: T2.032, T2.033, T2.036, T2.099, T2.100, T2.139
- Files: crates/ticad-ui/tests/keyboard_only.rs (new); crates/ticad-ui/src/palette.rs
- Do: Make every registry command runnable with all its parameters from the keyboard: through the
  menubar by access keys, the palette's parameter stepping, the command line, and for point
  parameters the keyboard cursor or typed coordinates. The test walks the whole registry; fix the
  gaps it finds in the palette parameter fields.
  Groundwork for REQ_UI_263 (stage 5), whose acceptance test is written there.
- Tests: every_command_runs_by_keyboard_alone (for each registry command: reach it and
  supply each parameter kind using key events only).
- Review focus: UIG-002, UIG-003, UIG-130; part B's commands are covered by the same walk at the
  gate.

### Wave 6

#### T2.159 Violation stepping, severity and rule link [S]
- Requirements: REQ_RUL_157, REQ_RUL_164, REQ_RUL_165
- Architecture: ARCH_UI_017
- Depends on: T2.156
- Files: crates/ticad-ui/src/panels/violations_actions.rs (new);
  crates/ticad-ui/tests/violations_actions.rs (new)
- Do: Add `drc.next` and `drc.prev` (from the canvas and the panel, in the panel's order), a
  context menu on a violation with Set Severity (error, warning, ignore) invoking the rule
  severity command for that violation type, and Open Rule, which opens Board Setup at the rule
  that produced the violation.
- Tests: req_rul_157_next_and_previous_violation_from_canvas_and_panel;
  req_rul_164_set_severity_from_context_menu (rows regroup; ignore hides them);
  req_rul_165_open_producing_rule.
- Review focus: Severity change is a design-rule commit, undoable; stepping wraps and says so.

#### T2.160 Design status summary [S]
- Requirements: REQ_RUL_183
- Architecture: ARCH_UI_017
- Depends on: T2.031, T2.156
- Files: crates/ticad-ui/src/panels/design_status.rs (new); crates/ticad-ui/tests/design_status.rs
  (new)
- Do: Add the Design Status panel: unrouted connections, DRC counts by severity, out-of-date zones
  and waived items, each a link that opens the matching list or runs the matching command, updated
  from the snapshot and the violation source.
- Tests: req_rul_183_summary_of_unrouted_drc_counts_stale_zones_waived (counts equal those of the
  sources on a prepared board).
- Review focus: UIG-099, UIG-103; reads only published data; says "DRC not run since last change"
  when results are stale.

### Wave 7

#### T2.161 UI guide conformance check [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011, ARCH_UI_002
- Depends on: T2.016, T2.017, T2.035, T2.081, T2.084, T2.105, T2.109, T2.111, T2.112, T2.113,
  T2.114, T2.122, T2.123, T2.125, T2.126, T2.134, T2.156, T2.160, T2.162, T2.163
- Files: crates/ticad-ui/tests/conformance.rs (new); docs/plan/checklists/stage2a-uig.md (new)
- Do: Add the automated layout checks over every window, panel, dialog and toolbar of this part:
  spacing and inset tokens, 24-pixel targets, text styles, title case and label rules, no clipping
  at 100 % to 200 % scale and with the pseudo-locale, contrast, tab order and accessible names.
  Produce a screenshot set of every screen in both themes and the written checklist for the
  reviewer's pass over the rules that cannot be automated; fix findings in the owning file.
  Groundwork for REQ_UI_280 (stage 5), whose acceptance test is written there. The harness registers
  screens by panel, dialog and tool ID, so stages 3 and 4 add their screens to it and stage 5 runs
  it over the final catalogue.
- Tests: layouts_follow_ui_guide (the automated rules pass on every registered panel and dialog; the
  screenshot set is complete).
- Review focus: Every UIG rule marked test or lint for these screens is covered; the review
  checklist cites UIG-007 to UIG-134 by number; screens added by part B register with the same
  harness.

### Gate

Part A is complete when all of the following hold on `main`:

1. `python3 scripts/plan_check.py --reqs docs/plan/parts/stage2a.txt docs/plan/stages/stage2a.md`
   reports 0 problems, and every task above is merged.
2. Requirement tests: `python3 scripts/stage_gate.py 2 --reqs docs/plan/parts/stage2a.txt`
   reports *pass* for all 241 requirements of this part (none missing, none failing), and
   `python3 scripts/stage_gate.py 1` still reports every stage 1 requirement as *pass*.
3. `cargo test --workspace` passes on lavapipe in CI, including the UI tests and screenshot
   comparisons, and `python3 scripts/uig_lint.py` reports nothing.
4. GPU measurements, run with `scripts/gpu_bench.sh` on the GPU machine on both cards, each timed
   run after the quiet-machine wait of stage 1 (not void; *not measured* is not a pass), without
   touching other jobs on it:
   - `ticad bench latency --check` on the corpus boards and the large reference board: maximum
     input-to-present time at most 5 ms, idle and while DRC and zone fill run (REQ_UI_281);
     *Outcome 2026-12-20:* failed (160 ms idle, 859 ms loaded on the reference board); carried
     over to stage 3 by the maintainer's decision, as T3.195 and a stage 3 gate item;
   - `ticad bench fps --check` on the large reference board (at least 20,000 components,
     200,000 track segments, 50 layers): 30 frames per second or more (REQ_UI_253);
   - the Vulkan 1.2 baseline test passes on both cards (REQ_UI_282).
5. Command parity: every command added in this part is invoked through the registry, tl and MCP
   by the stage 1 parity test with identical results, and appears in exactly one menu, in the
   palette and in the keyboard-only walk (T2.158).
6. Shortcut presets: the four preset tests report no unmapped row without a reason. With part B
   merged they also report no pending command IDs.
7. UI guide: the conformance test (T2.161) passes and the reviewer has signed the
   checklist `docs/plan/checklists/stage2a-uig.md` against the screenshot set in both themes
   and at 100 % and 200 % scale.
8. End-to-end scenario, as a UI test driving the real app headless and run again on each
   hardware GPU of the GPU machine (`TICAD_GPU` set, no lavapipe), T2.591 and T2.598:
   start ticad with no board (placeholder shown); open `corpus/boards/pic_programmer` and a
   second board in another tab; dock, float and tab the Layers, Properties, Nets, Search and
   Violations panels, restart and find the layout and both boards restored; pan, zoom, flip,
   zoom to fit and step back through the view history; hide layers, change opacity, switch to
   the colour-blind preset and apply a visibility preset; set a 0.5 mm grid with a polar region
   and see the snap glyph follow pad centres and the grid; select by click, rectangle, lasso,
   net and a query (`type == via and net == GND`), store and recall the selection; highlight a
   net from the Nets panel and see the canvas dim the rest; measure two pads edge to edge; edit
   a property of a mixed selection in the Properties panel and undo it; run DRC from the
   command line, step through the violations and open the rule of one; switch to the KiCad
   shortcut preset and run a command by its KiCad key; record all of this as a macro, replay it
   on a fresh copy and get an identical board; the Console shows every step as a tl line.
9. With part B merged, the stage 2 gate scenario of the plan head (lay out a simple board end
   to end in the GUI; the same layout by tl and MCP gives an identical board with 0 DRC errors)
   is run through this part's shell, panels and tools with no control left disabled for a
   missing command.
