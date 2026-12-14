# Stage 2 gate: third UI guide review

- Date: 2026-12-14
- Main: 1eead44b
- Shots: `/tmp/gate2/shots3` (180 PNGs, 36 screens x `_dark`, `_light`, `_150`, `_200`, `_qps`)
- Checked against: `docs/plan/checklists/stage2a-uig.md`, `docs/requirements/ui_design_guide.rst`,
  tasks T2.592-T2.598 in `docs/plan/stages/stage2b.md`
- Evidence crops and contact sheets: `/tmp/gate2/rev3/*.png`

## Verdict: FAIL

Six blocking findings. T2.596 (pseudo-locale coverage) is only partly fixed and T2.592 left the
tool hint unreadable in English. Three of the six were missed by the second review.

How this was checked: every `_dark` shot was opened at full size; `_light` and `_qps` were viewed
as 2 x 3 contact sheets with full-size crops where something looked wrong; `_150` and `_200` were
compared against `_dark` by pixel difference (all under 1 % after rescaling, so they show the same
logical layout) and spot-checked for crisp rendering. Source causes were checked with grep only;
nothing was built or run.

## Status of the second-review tasks

| Task | Result | Notes |
|---|---|---|
| T2.592 Status bar layout and length format | Partly fixed | No cells overlap; lengths are "24.0000 mm". The tool hint is cut to about 12 characters (blocking 1). In qps the dX/dY/D cell is dropped. |
| T2.593 Drag and move readouts | Fixed | "ΔX 0.0000 mm, ΔY +5.0000 mm"; the readout is clear of the cursor glyph and snap label. |
| T2.594 Tool options bar | Fixed in English | Labels are translated title case, enumerations are combos, booleans are checkboxes, route has Track Width, Via Size and Layer Pair. In qps the route bar runs off the window (blocking 5). |
| T2.595 Canvas overlays in the light theme | Fixed | Cursor, snap label, readouts and lasso are visible on the dark canvas in every `_light` shot. |
| T2.596 Pseudo-locale coverage | Not fixed | Box glyphs are gone, tab titles follow the locale and the Preferences body goes through `tr!`. Properties, five tables and the tool hints are still English, and Netlist Changes still loses its buttons (blocking 2 and 5). |
| T2.597 Second-review polish | Fixed | Cross-section names, dialog fade, dock width, insets, console alignment, Route Settings labels, drag button, panel titles, Object List kinds and the Violations filter are all correct. The new drag error text is in `crates/ticad-route/src/drag.rs:815`; it is not visible in any shot. |
| T2.598 Scenario on hardware GPUs | Not a screenshot item | `TICAD_GPU` is read in `crates/ticad-ui/src/testkit.rs:307` and asserted in `tests/scenario/stage2a_shell.rs:334`. Not run here. |

## Blocking findings

### 1. The tool hint is unreadable in the status bar (UIG-058, UIG-015)

- Screens: `route_*`, `drag_*`, `move_*`, `draw_*`, `vertex_*`, `measure_*`, `select_*`,
  `violation_marker_*` in `_dark`, `_light`, `_150` and `_200`. Strip: `rev3/status_dark.png`.
- The hint cell gets about 70 px, so the hint reads "Click to add …", "Drag to posi…",
  "Move selecti…", "Click end poi…", "Moving vert…". UIG-058 requires the next expected input and
  the main keys in one line.
- The fixed cells are sized for their longest possible value and leave wide empty gaps (after
  F.Cu, after the tool name), and the hint only gets what is left.
- In `_qps` the longer strings push out the dX/dY/D cell entirely (`rev3/status_qps.png`), so a
  field UIG-015 requires is missing in a longer locale.
- Cells also abut with no gap: "Unrouted: 4Click to add", "DRC: HighlightUnrouted: 4", "mmSelect".
- Source: `crates/ticad-ui/src/status.rs` (cell widths around lines 182-205, drop loop around
  line 490, hint around line 560).

### 2. Pseudo-locale: strings still English (UIG-127; T2.596 not complete)

- Tool hints, in `route_qps`, `drag_qps`, `move_qps`, `draw_qps`: "Click to add a corner · V via ·
  / posture", "Drag to position · ctrl free-angle · Esc c…", "Move selection · Esc cancel",
  "Click end point · Backspace undo · Esc…".
  - Cause: `i18n::tool_hint` returns any hint containing "·" untranslated
    (`crates/ticad-ui/src/i18n.rs:192-195`). The hints are literals in
    `crates/ticad-edit/src/tools/route.rs:859`, `drag.rs:558`, `move_tool.rs:745`, `draw.rs:738`.
  - The test `qps_screens_have_no_english_words` cannot see this: `is_allowed_non_qps_string`
    (`crates/ticad-ui/tests/conformance.rs`, around line 2515) accepts any string containing "·".
- Properties panel body, in `properties_qps`: "Board settings", "Units:", "Active grid:",
  "Grid spacing:", "Board size:", "Layers:", "Board statistics", "Footprints:", "Tracks:".
  Crop: `rev3/qps_docks.png`.
- Table headers:
  - `nets_qps`, `main_window_qps`: "Net Name"
  - `search_qps`: "Reference", "Value"
  - `versions_qps`: "Time"
  - `shortcuts_qps`: "Command", "ID", "Shortcut", "Notes", and the command titles "New Board",
    "Open Board", "Save Board"
  - `violations_qps`: "Type", "Rule", "Severity", "Objects", "Location (mm)", "Waived", "Group",
    and the cell text "Error"
- Likely cause for Properties and the tables: these strings do go through `tr!`
  (`panels/properties.rs:335-455`, `panels/nets.rs:238`) but are built once and kept across a
  language change. Object List and Netlist Changes track the locale (`panels/object_list.rs:1090`,
  `panels/eco_review.rs:446`) and are localised in the shots. The test passes because it sets qps
  before opening each panel, while the screenshots switch language on a running session.
- Sources: `crates/ticad-ui/src/panels/properties.rs`, `nets.rs`, `search.rs`,
  `history_versions.rs`, `violations.rs`, `crates/ticad-ui/src/dialogs/shortcuts.rs`,
  `crates/ticad-ui/src/i18n.rs`.
- Other status texts still English in qps: the select hover summary "Pad: U1.1 (SIG_A) ·
  F.Cu–F.Paste · …" (`select_qps`) and "shorting items (SIG_A, SIG_B)" (`violation_marker_qps`).

### 3. No violation marker glyph on the canvas (UIG-061, UIG-133) — missed by review 2

- Screens: `violation_marker_*`, `violations_*`, `main_window_*`, `design_status_*`.
- Design Status reports 6 errors and 7 warnings, and the Violations panel lists them, but no
  marker is drawn anywhere on the board.
- In `violation_marker_*` the only thing at the violation is a blue ring. The second review took
  that ring for the marker. It scales with zoom and looks like the highlight outline of the object
  under it, not a marker.
- Measured: the error overlay colour `canvas_error` (#F06674) appears in no pixel of the
  `violation_marker` shots. Crops: `rev3/vm_zoom.png`, `rev3/vm_zoom200.png`.
- Cause: `build_marker_overlay` in `crates/ticad-edit/src/overlays/markers.rs:104` draws a diamond,
  triangle or circle by severity, but its only callers are in
  `crates/ticad-edit/tests/marker_overlay.rs`. Nothing under `crates/ticad-ui/src` calls it; the
  call belongs in the overlay pass of `crates/ticad-ui/src/canvas.rs` or
  `crates/ticad-ui/src/overlays/mod.rs`.
- When wired in, the error diamond is #F06674 on F.Cu #C83434, which is low contrast; check it
  against copper, not only against the canvas background.

### 4. Violations filter chips fail text contrast (UIG-128) — missed by review 2

- Screens: `violations_*`, `main_window_*`.
- Measured from the rendered pixels, checked chip text against the chip fill:
  - dark: Errors #F06674 on #1E5774 = 2.57:1; Warnings #F57300 on #1E5774 = 2.75:1
  - light: Errors #B03745 on #A3D4FA = 3.84:1; Warnings about 3.7:1 (text colour taken as
    #A34C00, the same token as "Software renderer")
- UIG-128 requires 4.5:1 for text this size. The CI contrast check covers token pairs against
  panel backgrounds, not status colours on the selection fill.
- Source: `draw_severity_chip` in `crates/ticad-ui/src/panels/violations.rs:480` (called from
  lines 240-264 with `fg_negative` and `fg_neutral`).

### 5. Pseudo-locale layouts clip controls (UIG-121)

- `route_qps`, `tool_options_qps`: the route options bar runs off the right edge; "Shove Vias" is
  cut at "[Şħøvē V" and its checkbox is off screen. Crop: `rev3/toolbars_strip.png`.
  Source: `crates/ticad-ui/src/tool_options.rs` (no wrap or overflow menu).
- `netlist_changes_qps`: Apply Changes and Discard are pushed below the bottom of the dock; only
  the top edge of one button shows. T2.596 asked for this row to wrap.
  Source: `crates/ticad-ui/src/panels/eco_review.rs`.
- `query_builder_qps`: the Save button is cut at the panel edge and the Name field runs past it.
  Source: `crates/ticad-ui/src/panels/query_builder.rs`.
- `layers_qps`: the column headers shrink to "[A…", "[Vi…", "[Č…".
  Source: `crates/ticad-ui/src/panels/layers.rs`.
- `object_list_qps`: header "[Łøčķēđ…" and the Kind cells "[Footprint …" are elided.
  Source: `crates/ticad-ui/src/panels/object_list.rs`.

### 6. No toolbox button is checked while the Vertex Editor is active (UIG-011, UIG-055) — missed by review 2

- Screens: `vertex_*`.
- The status bar names "Vertex Editor" as the active tool but no toolbox button is checked
  (0 accent pixels in the toolbox, against about 400 for every other tool screen).
- The test `active_tool_button_checked_for_every_tool` loops over `menus.tools()`, which has no
  vertex entry, so it does not cover this.
- Fix either way: give the tool a toolbox button, or keep Select checked while vertex editing is a
  mode of it. Source: `crates/ticad-ui/src/menus.rs` (tool list), `crates/ticad-ui/src/app.rs:1486`.

## Minor findings

Text and terms
- `board_setup_*`: "Stackup cross-section". The glossary lists "stackup" as a synonym not to use
  for "layer stack" (UIG-122). One word, but a rule breach.
  Source: `crates/ticad-ui/src/dialogs/stack_preview.rs` or `locales/en.ftl`.
- `preferences_*`: combo value "high" is lower case (T2.590 asked for capitalised combo values);
  "Cursor Readout Overlay:" is title case among sentence-case form labels (UIG-118); the page
  heading and the section heading are both "Display".
- `preferences_qps`: several strings are bracketed but not accented ("[Canvas antialiasing ···]",
  "[Selection ···]", "[Editor ··]", "[View ··]"), and the colon sits outside the bracket, so it is
  concatenated in code.
- `properties_*`: section headings "Board settings" and "Board statistics" are sentence case;
  Route Settings uses title case ("Routing Behaviour") (UIG-118).
- `route_*`, `tool_options_*`: Track Width, Via Size and Layer Pair show the raw tokens "rule" and
  "none" in free-text fields, untranslated (the qps test exempts them).
- `draw_*`: the options bar shows both "Layer" and "Layers", plus empty "Net" and "Settings"
  free-text fields while Target is Graphic (UIG-012: only the active tool's parameters).
- `violations_*`: the raw check id "shorting_items" is shown in the Type column and group header;
  Objects uses "12,20->33,20" with an ASCII arrow; Location shows 2 decimals ("22.50, 20.00")
  where UIG-126 gives 4 for mm; the Group column repeats the group header.
- `violation_marker_*`: the status message starts with a raw "[ERR]" tag.
- `shortcuts_*`: "Preset: custom" is lower case.
- `versions_*`: the time is "12/14/26 13:59:56" (US order, two-digit year); the recovery bar uses
  "2023-11-14 22:13:20 UTC".
- `netlist_changes_*`: the empty-state text is justified, which leaves wide gaps between words,
  and names the command in sentence case ("File > Plan netlist update").
- Status bar: zoom is "351%" with no space (UIG-124 only exempts degrees).

Layout and drawing
- `overview_dark`, `overview_150`, `overview_200`: the thumbnail is blank (only the viewport
  rectangle); `overview_light` and `overview_qps` show the board. Probably the thumbnail is not
  ready on the first frames after the panel opens or the scale changes.
  Source: `crates/ticad-ui/src/panels/overview.rs`. Crop: `rev3/overview_zoom2.png`.
- Toolbox, all screens: Select and Lasso Select have the same arrow icon
  (`rev3/toolbox_zoom.png`), and it is a filled shape, not line art.
  Source: `crates/ticad-ui/src/icons.rs`.
- `measure_*`: the readout text is drawn across the measure line (the line strikes through "d:").
- `move_*`: the "Grid" snap label is crossed by the dashed move vector and touches the footprint
  outline.
- `violation_marker_*`: the net-name labels of the two overlapping tracks ("SIG_A", "SIG_B") are
  drawn on top of each other.
- `violations_*`: the last visible row is cut in half at the command line.
- `nets_*`: the "Group:" label sits on the count line, apart from its combo; "Groups…" has no
  button frame; the filter field stops short of the panel width (same in `shortcuts_*`).
- `object_list_*`: the UUID column is elided while the rest of the row is empty.
- `empty_window_*`: the placeholder card sits against the tool options bar, not centred in the
  canvas.
- Status bar: Grid and zoom use a larger mono size than X/Y/dX/dY/D.
- `drc_prefill_*`, `close_confirmation_*`: action buttons are left-aligned; the larger dialogs
  put them on the right.
- `board_setup_*`: the dialog has Cancel, Apply and Save. UIG-093 allows Apply only where a
  change is expensive; worth confirming this is intended.

Harness and documents
- `main_window_*` at 1280 x 800: the canvas is 1064 x 576 px, 59.85 % of the window. UIG-013 is
  defined at the default size of 1500 x 950, where it passes, and `shell.rs` measures it without
  the default panels. No action unless 1280 x 800 becomes the default.
- The `_150` and `_200` shots render the same 1280 x 800 logical layout at a higher pixel
  density. They show crisp rendering, but they do not show the UI at 200 % in a fixed-size
  window, which is what UIG-132 is about.
- `main_toolbar_dark.png` and `main_toolbar_qps.png` are byte-identical. That is correct (two
  icon-only buttons), but the duplicate rule only compares within a variant.
- `docs/plan/checklists/stage2a-uig.md`: the catalogue lists `object_list` as "Objects" (the UI
  and `conformance.rs` say "Object List") and lacks the 12 screens added since (design_status,
  violations, route, draw, move, drag, vertex, measure, select.lasso, recovery_bar,
  file_change_bar, violation_marker). Several rule lines paraphrase a different rule from the one
  the guide gives that number (for example UIG-061, UIG-093, UIG-099), so the guide text was used.
- The drag error text (T2.597) and its remedy appear in no screenshot; it was checked in source
  only.

## Passed

- Light theme: every panel, dialog and message bar has light fills and readable text; canvas
  overlays stay visible.
- No box glyphs in any variant; qps characters all render.
- Dialogs sit inside the window clear of the menubar and docks, with whole buttons, in every
  variant; titles start with a verb; no dialog is caught mid-fade.
- Window anatomy order, menubar order, empty tool options bar, empty-state placeholders, message
  bars and their buttons, Board Setup cross-section names and fixed-precision lengths.
