# Stage 2 gate: fourth UI guide review (preview)

- Date: 2026-12-16
- Build: local merge b52fb628 = main 70eeaff3 + plan/T2.600 + plan/T2.604 + plan/T2.607
  (worktree `.claude/worktrees/uig-preview`, read only)
- Shots: `gate evidence shots4` (183 PNGs: 36 screens x `_dark`, `_light`,
  `_150`, `_200`, `_qps`, plus `_200w` for main_window, preferences, board_setup)
- Checked against: `docs/plan/checklists/stage2a-uig.md` (the T2.607 version in the worktree,
  which quotes the guide), `docs/requirements/ui_design_guide.rst`, tasks T2.600-T2.607 in
  `docs/plan/stages/stage2b.md`
- Evidence crops: `gate evidence rev4/*.png`
- Not reported: anything in the T2.606 task block (not built yet). Those items are still
  visible in the shots, as expected.

## Verdict: FAIL

Two blocking findings, both in the pseudo-locale and both leftovers of third-review findings 1
and 5. Third-review findings 2, 3, 4 and 6 are fixed. Everything English at 100 %, 150 % and
200 % passes apart from the Grid cell in two tool screens (part of blocking 1).

How this was checked: 60 or so shots opened at full size (every `_qps` screen that the wave 12
tasks touch, every tool screen in `_dark`, all three `_200w`, samples of `_light`); status bars
and tool options bars of all tool screens compared as stacked strips in dark, light and qps;
`_150` and `_200` compared with `_dark` by pixel difference (all 34 full-window screens under
1.2 % mean difference after rescaling, so the same logical layout); chip contrast measured from
pixels. Source causes by grep only. Nothing was built or run. Not every `_light`, `_150` and
`_200` shot was opened at full size.

## Status of the third-review blocking findings

| # | Finding | Task | Result |
|---|---|---|---|
| 1 | Tool hint unreadable, cells abut, dX/dY/D dropped in qps | T2.600 | Fixed in English; not fixed in qps (blocking 1) |
| 2 | Pseudo-locale strings still English | T2.601 | Fixed |
| 3 | No violation marker on the canvas | T2.602 | Fixed |
| 4 | Violations chips fail text contrast | T2.603 | Fixed |
| 5 | Pseudo-locale layouts clip controls | T2.604 | The five named cases are fixed; the fix adds a box glyph and three more headers clip (blocking 2) |
| 6 | No toolbox button checked for Vertex Editor | T2.605 | Fixed |

Detail:
- 1: English hints now read "Click to add a corner · V via", "Move selection", "Click end
  point" at 1280 x 800 (trailing parts dropped whole, as T2.600 specifies). Cells have gaps.
  Zoom is "351 %". Grid and zoom use the same mono size as X/Y. Strip: `status_dark.png`.
- 2: Properties body, table headers of Nets, Search, Versions, Shortcuts and Violations, the
  Shortcuts command titles, the "Warning"/"Error" severity cell, tool hints, the select hover
  summary and the marker message are all pseudo-localised. Preferences strings are accented and
  the colon is inside the bracket.
- 3: Markers are drawn in `main_window_*`, `violations_*`, `design_status_*`,
  `violation_marker_*` and every other board screen: orange triangle for warnings, pink
  diamond for errors, each with a dark halo, readable on F.Cu copper and on the canvas in both
  themes. Size is the same at 351 % and 1392 % zoom. The SIG_A/SIG_B net labels are offset.
  Crops: `mw_markers3x.png`, `vm_mid4x.png`, `vm_left4x.png`.
- 4: Measured chip text against chip fill: dark Errors 4.58:1, Warnings 4.95:1, Ignored
  13.7:1, Waived 7.7:1; light 5.88, 5.50, 14.8, 9.7. All at or above 4.5:1 (dark Errors has
  almost no margin). Rows show "Shorting Items", an en dash and "22.5000, 20.0000"; the last
  row is whole; the marker message says "Error:", not "[ERR]".
- 5: `route_qps`/`tool_options_qps` have an overflow button, `netlist_changes_qps` shows Apply
  Changes and Discard, `query_builder_qps` wraps Save and Name, `layers_qps` and
  `object_list_qps` headers and Kind cells are whole.
- 6: `vertex_*` has the Vertex Editor button checked; Lasso Select has its own icon.
- T2.607: measure readout is clear of the line; the move snap label is clear of the vector;
  the Overview thumbnail is drawn in all five variants; `_200w` shots exist; the checklist
  catalogue has the 12 added screens and "Object List".

## Blocking findings

### 1. Status bar in the pseudo-locale: Grid cell dropped and hint cut to one word (UIG-015, UIG-058, UIG-121)

- Screens:
  - Grid cell missing: every `_qps` shot that has a cursor position, e.g. `select_qps`,
    `select.lasso_qps`, `route_qps`, `drag_qps`, `move_qps`, `draw_qps`, `vertex_qps`,
    `measure_qps`, `violation_marker_qps`, `recovery_bar_qps`, `file_change_bar_qps`.
    Also in English: `drag_dark`, `drag_light`, `drag_150`, `drag_200`, `measure_*`.
  - Hint cut: `route_qps` "[Čłīčķ …", `drag_qps` "[Đřåğ …", `move_qps` "[Møvē …",
    `draw_qps` "[Čłīčķ …", `vertex_qps` "[Møvī…", `measure_qps` "[đ: 14…",
    `select_qps` "[[Påđ ·]: …", `violation_marker_qps` "[[Ēřřø…".
  - Strips: `status_qps.png`, `status_qps_right2x.png`, `status_dark.png`,
    `status_dark_right2x.png`.
- UIG-015 lists the active grid as a status bar field and wants fixed fields that do not
  shift. In qps the Grid cell is gone as soon as dX/dY/D has a value, even with no hint
  (`recovery_bar_qps`), and zoom and layer move left by its width. Review 3 blocked on the
  dX/dY/D cell being dropped in qps; the drop has moved to Grid.
- UIG-058 wants the next expected input in one line. In qps the hint gets about 40 px, so
  Grid is dropped and the hint is still elided: both losses at once. T2.600's own test
  `tool_hint_first_part_whole_at_1280` requires the first part whole in qps at this size; the
  screenshots do not meet it. Correction (2026-12-16, after reading the test): the test already
  sets `software_renderer` and `journal_bytes` (`crates/ticad-ui/tests/status.rs`, around
  lines 1226-1227), so missing indicators are not the reason it passes. It differs from the
  screenshot session in other ways: only Route is tested mid-operation, the other tools are
  skipped when their idle hint is empty; it splits the hint on every "·", and the qps padding
  is the same character (U+00B7); it never asserts the Grid cell. Why it passes was not
  established (nothing was run).
- English `drag_*` and `measure_*`: the message is one long part ("Drag would break a required
  connection or layer …", "d: 14.4222 mm dx: 12.0000 mm dy: 8.0000 mm …"), so the code drops
  Grid to make room and the text is elided anyway.
- Cause, `crates/ticad-ui/src/status.rs`:
  - Lines 354-363: Grid has `drop_priority: 3`, the lowest of the UIG-015 cells.
  - Lines 493-502: the first loop drops cells whenever the left cells alone overflow.
  - Lines 507-527: for a tool hint, cells up to priority 3 (Grid) are dropped until the first
    hint part fits; when it can never fit, Grid is lost for nothing.
  - Reserved widths are still wider than the longest value: about 80 px empty after "F.Cu",
    70 px after the tool name, 30 px after the cursor cell (`status_dark.png`). In qps every
    cell also reserves the "····]" padding. `status_fields.rs` holds the width strings.
- Suggested fix: tighten the reserved widths; elide the message before dropping any UIG-015
  cell; drop "Unrouted", "DRC" and "Journal" (not UIG-015 fields) before Grid; do not drop a
  cell when the hint will be elided anyway. Assert Grid and the first hint part on the
  conformance screenshot sessions themselves, so the test and the shots cannot differ.

### 2. Pseudo-locale layouts: box glyph on the new overflow button, and three table headers clipped (UIG-121)

- `route_qps`, `tool_options_qps`: the overflow button reads "[Møřē ▯ ··]". The "▾" (U+25BE)
  in `tool-options-more` is not in the bundled font and renders as an empty box. Crop:
  `route_qps_more4x.png`, `bars_small.png`. It is in the English string too
  (`crates/ticad-ui/locales/en.ftl:1174`, `qps.ftl:1176`, used at
  `crates/ticad-ui/src/tool_options.rs:174`), so English shows the box whenever the bar
  overflows; no English shot overflows. Review 3 recorded "no box glyphs in any variant";
  this is a regression from T2.604. `violations.rs:568` already notes that the font lacks
  U+2192 and avoids it. Fix: draw the arrow with the painter as the combo boxes do, or use
  the dropdown icon. The existing glyph test does not catch this: `every_qps_glyph_is_in_the_font`
  (`crates/ticad-ui/tests/i18n.rs:186`) already scans `qps.ftl`, which has the "▾", and T2.604's
  CI is green; it compares against the U+FFFD glyph, which is probably not what the font draws
  for a missing character.
- `search_qps`: header "[Řēƒēřēñč…" (Reference) is elided.
  Source: `crates/ticad-ui/src/panels/search.rs:312` (fixed `default_width` 90).
- `violations_qps`: header "[Ŵåīv…" (Waived) is elided, with free width to its right.
  Source: column widths in `crates/ticad-ui/src/panels/violations.rs`.
- `netlist_changes_qps`: header "[Ĩñčłú…" (Include) is elided, and the list is squeezed to
  half a row so the empty-state text is cut off at the right and bottom by the buttons.
  Source: `crates/ticad-ui/src/panels/eco_review.rs`.
- Review 3 counted elided headers in Layers and Object List under this rule; T2.604 fixed
  those two panels one by one, and `headers_not_elided_in_qps` only covers those two. The
  shared table takes each column's fixed `default_width`
  (`crates/ticad-ui/src/widgets/item_table.rs:310`, `:674`). Fix it there: a column is never
  narrower than its translated header. Extend the test to every catalogue screen with a table.

## Minor findings

Canvas
- `drag_*` (all five variants): the "Grid" snap label is drawn on top of the first word of the
  reject reason, so it reads "Grid would break a required connection…". Crop: `drag4x.png`.
  T2.607 moved the snap label for move and measure only. Worth adding to T2.607 while it is
  still open. Source: `crates/ticad-ui/src/overlays/cursor.rs:227` (snap label),
  `crates/ticad-ui/src/overlays/readout.rs` or `tool_preview.rs` (reason text; text from
  `crates/ticad-route/src/drag.rs:815`). The reason is also about 600 px long and gives no
  rule or required/actual value (UIG-059).
- `violation_marker_*`: the clearance label "0.000 mm" has its first digit hidden under the
  marker glyph and uses 3 decimals where UIG-126 gives 4 for mm. Crop: `vm_left4x.png`.
  Source: `crates/ticad-edit/src/overlays/markers.rs:328` (`{:.3}`; the same format is at
  `crates/ticad-edit/src/overlays/route.rs:62`).
- `move_*`: the "Grid" label now touches the footprint outline corner and sits 2 px above the
  ΔX/ΔY readout. Clear of the vector, as asked. Crop: `move4x.png`.

Status bar
- `measure_*`: the message field repeats the canvas readout ("d: … dx: … dy: …") in place of
  the next expected input (UIG-058). Three notations for a delta are on screen at once: "dX:"
  (status cell), "dx:" (measure) and "ΔX" (drag and move readouts).
- `vertex_*`: "Moving vertex 0" describes state, gives no keys, and counts from zero.
- `select_*`: the hover summary is elided at "Pad: U1.1 (SIG_A…"; `violation_marker_*`: the
  message is elided at "Error: shorting items (SIG_…". Both would fit with tighter cells.
- "Unrouted: 4" comes and goes between screens (missing in `vertex_*`, `drag_*`, `measure_*`).

Panels
- `violations_*`: checked Errors, Warnings and Ignored chips are an outline on the panel fill;
  checked Waived is a solid selection fill with no outline. Two looks for the same state.
- `object_list_*`: the third row is cut in half by the command line (T2.603 fixed this for
  Violations only).
- `layers_*`: "B.Silkscre…" is elided in English; "F.Silkscreen" just fits.
- `board_setup_qps`: the search placeholder is elided ("[Şēåřčħ påğēş øř şēŧŧīñğş… ···…").
- `board_setup_qps`: "Dielectric 1" is not pseudo-localised (generated name; confirm whether
  it is data or UI text).

`_200w` shots (640 x 400 logical; no clipped buttons, but tight)
- `main_window_200w`: the toolbox shows five of eight buttons. It scrolls, but the scroll bar
  is `AlwaysHidden` (`crates/ticad-ui/src/app.rs:3219`), so nothing shows that Draw, Vertex
  Editor and Measure exist. The status bar keeps cursor, zoom, layer, units and tool; Grid,
  dX/dY/D and DRC are dropped (same code as blocking 1).
- `preferences_200w`, `board_setup_200w`: the dialog is confined to the canvas area, about
  175 logical px high, so the sidebar shows 2 of 10 pages and the page shows one row, with no
  visible scroll bar. All buttons are whole. Letting a dialog cover the docks at this size
  would help. 640 x 400 logical is an extreme case; not counted as a UIG-132 failure.

Harness
- "Software renderer" and "Journal: n" take 150 px (310 px in qps) of every status bar in the
  shots. They are real cells, but they make the shots the worst case for blocking 1.
- `violations_qps` shows a different group ("Via Dangling") from the English shots
  ("Shorting Items"), so the two cannot be compared row for row.
- `main_toolbar_dark.png` and `main_toolbar_qps.png` are still byte-identical (correct: two
  icon-only buttons).

## Passed

- Light theme: chrome, panels, dialogs and message bars have light fills and readable text;
  canvas overlays, markers and the drag reason stay visible on the dark canvas.
- No English left in any `_qps` shot viewed apart from numbers, units, layer names, command
  ids, the raw "rule"/"none"/"custom"/"auto" values (T2.606 or data) and DRC object text.
- 150 % and 200 %: same logical layout as 100 %, crisp text and icons.
- Dialogs sit inside the window, clear of menubar and docks, with whole buttons, in every
  variant including `_200w`; titles start with a verb.
- Toolbox: exactly one button checked in every tool screen; eight distinct icons.
- Window anatomy order, menubar order, empty tool options bar of fixed height, message bars
  with their buttons, Board Setup cross-section and fixed-precision lengths.
