# Stage 2 gate: final UI guide review

- Date: 2026-12-19, completed 2026-12-20
- Build: main 4a73c79e (closeout tasks T2.584-T2.610 merged)
- Shots: `gate evidence shots` (183 PNGs: 36 screens x `_dark`, `_light`,
  `_150`, `_200`, `_qps`, plus `_200w` for main_window, preferences, board_setup)
- Conformance run: `gate evidence shots.txt` (36 passed, 0 failed)
- Checked against: `docs/plan/checklists/stage2a-uig.md`, the fourth review
  (`gate2/rev4/review.md`), tasks T2.606 and T2.608-T2.610 in `docs/plan/stages/stage2b.md`

## Verdict: PASS

No blocking findings. Both blocking findings of the fourth review are fixed in the shots.
Two leftovers of its finding 1 remain and are listed first under Minor findings. I judged them
non-blocking; the reasons are given there so the gate owner can overrule.

How this was checked: all 183 shots have now been opened and read by eye, in two passes.
- First pass (2026-12-19, machine kept quiet): about 80 shots at full size. Every `_qps` screen
  except three, the eight tool screens in `_dark` and `_qps`, most panels and dialogs in one
  theme, all three `_200w`, and five `_150`/`_200` shots.
- Second pass (2026-12-20, after the gate reviewer asked for full coverage): the remaining 17
  `_dark`, 22 `_light`, 67 `_150`/`_200` shots and `history_qps`, `overview_qps` and
  `main_toolbar_qps`.
- Contact sheets for the second pass are in `gate2/final/rev-final/`: `theme_<screen>.png`
  (dark over light, full size) and `scale_<screen>.png` (150 % over 200 %, each reduced to
  1280 px wide so the two can be compared with the 100 % shot).
- Limits: the `_150` and `_200` shots of the second pass were read at logical size, which shows
  layout, elision and overlap but not sharpness. Sharpness was checked at native size on five
  shots in the first pass and on four crops (`rev-final/crop_*.png`). Nothing was built or run,
  and there were no pixel comparisons or contrast measurements. Source causes by grep only.

## Coverage by catalogue screen

"pass" means opened and no blocking finding; "pass*" means opened, no blocking finding, and a
minor finding below names that variant. No cell is "fail" or "not-opened".

| Screen | Dark | Light | 150 %/200 % | qps |
|---|---|---|---|---|
| main_window | pass | pass | pass (and `_200w` pass*) | pass |
| empty_window | pass* | pass* | pass* | pass* |
| console | pass | pass | pass | pass |
| design_status | pass | pass | pass | pass |
| history | pass* | pass* | pass* | pass* |
| versions | pass* | pass* | pass* | pass* |
| layers | pass | pass* | pass | pass* |
| nets | pass | pass | pass | pass |
| object_list | pass* | pass* | pass* | pass* |
| overview | pass | pass | pass | pass |
| properties | pass* | pass* | pass* | pass* |
| query_builder | pass | pass | pass | pass |
| route_settings | pass | pass | pass | pass |
| search | pass | pass | pass | pass |
| select_filter | pass | pass | pass | pass |
| netlist_changes | pass | pass | pass | pass |
| violations | pass* | pass* | pass* | pass* |
| preferences | pass | pass | pass (and `_200w` pass*) | pass |
| shortcuts | pass | pass | pass | pass |
| toolbars | pass | pass | pass | pass |
| board_setup | pass | pass | pass (and `_200w` pass*) | pass* |
| drc_prefill | pass | pass | pass | pass |
| close_confirmation | pass | pass | pass | pass |
| main_toolbar | pass | pass | pass | pass |
| tool_options | pass | pass | pass | pass |
| select | pass* | pass* | pass* | pass* |
| select.lasso | pass* | pass* | pass* | pass* |
| move | pass* | pass* | pass* | pass* |
| route | pass* | pass* | pass* | pass |
| draw | pass* | pass* | pass* | pass* |
| drag | pass* | pass* | pass* | pass* |
| vertex | pass* | pass* | pass* | pass* |
| measure | pass* | pass* | pass* | pass* |
| recovery_bar | pass | pass | pass | pass |
| file_change_bar | pass | pass | pass | pass |
| violation_marker | pass* | pass* | pass* | pass* |

## Status of the fourth-review blocking findings

| # | Finding | Task | Result |
|---|---|---|---|
| 1a | Grid cell dropped in qps, and in English `drag_*`, `measure_*` | T2.608 | Fixed |
| 1b | Tool hint cut to one word in qps | T2.608 | Fixed for route, move, draw, vertex. Drag and measure still elided (one long part, as T2.608 allows). Select and violation_marker unchanged (minor 1) |
| 2a | Box glyph on the overflow button | T2.609 | Fixed |
| 2b | Headers elided in Search, Violations, Netlist Changes | T2.609 | Fixed |

Detail:
- 1a: "Grid: 1.0000 mm" is present in every shot with a cursor position that was opened:
  `route`, `drag`, `move`, `draw`, `vertex`, `measure`, `select`, `select.lasso`,
  `violation_marker`, `recovery_bar` and `file_change_bar` in `_qps`, and `drag_*` and
  `measure_*` in English. In English the cursor, dX/dY/D, Grid, zoom, layer, units and tool
  cells sit at the same x in every tool screen. `main_window_200w` now keeps Grid
  ("Grid: 1.0000 mm (hidden)").
- 1b: `route_qps` shows "[Čłīčķ ŧø åđđ å čøřňēř ········]· [V vīå ···]", `move_qps`
  "[Møvē şēłēčŧīøň ······]", `draw_qps` "[Čłīčķ ēňđ pøīňŧ ······]", `vertex_qps`
  "[Møvīňğ vēřŧēx 0 ······]", all whole. In qps the "Software renderer" and "Journal"
  indicators give way, and in `route_qps` the DRC indicator too.
- 2a: `route_qps` and `tool_options_qps` show "[Møřē ··]" with a drawn down arrow. No box glyph
  in any shot opened.
- 2b: `search_qps` "[Řēƒēřēňčē ···]", `violations_qps` "[Ŵåīvēđ ··]" and
  `netlist_changes_qps` "[Ĩňčłúđē ···]" are whole. The Netlist Changes empty-state text is
  whole and clear of Apply Changes and Discard. Headers are also whole in `layers_qps`,
  `object_list_qps`, `nets_qps`, `versions_qps` and `shortcuts_qps`.
- T2.610: in `drag_*` the "Grid" snap label sits left of the cursor, clear of the reject
  reason. In `violation_marker_*` the label reads "0.0000 mm" and is clear of the marker glyph.
- T2.606 (third-review minors), as seen in the shots: "Layer Stack Cross-Section", "High",
  "Cursor readout overlay:", "Preset: Custom", "Rule"/"None" in the route options, draw options
  without Net and Settings, ISO dates in Versions, left-aligned Netlist Changes empty state,
  centred empty-window card, "Group:" beside its combo, framed "Groups…", full-width filter
  fields, right-aligned buttons in Run DRC and Save Changes Before Closing?. Board Setup keeps
  Apply, with the reason recorded at `crates/ticad-ui/src/dialogs/board_setup.rs:625`.

## Blocking findings

None.

## Minor findings

Leftovers of fourth-review finding 1 (judgement calls)

1. `select_qps`, `violation_marker_qps`: the status message is still one word
   ("[[Påđ ·]: …", "[[Ēřřøř ·…"), exactly as in the fourth review, while "DRC: Highlight" and
   "Unrouted: 4" keep about 180 px. In English it is elided too: `select_*` "Pad: U1.1 (SIG_A)
   · F.C…", `violation_marker_*` "Error: shorting ite…", with "Software renderer" and "Journal"
   still shown (UIG-053, UIG-121).
   - Why not blocking: these are transient messages, not UIG-058 tool hints. All UIG-015 cells
     are present, and the fourth review itself asked that the message be elided before any
     UIG-015 cell is dropped. The qps padding on the numeric cells overstates what a real
     translation would need.
   - Source: `crates/ticad-ui/src/status.rs:463`. The give-way logic runs only for a tool hint
     with no transient message, so no indicator yields to a hover summary or marker message.
2. `measure_*` (all variants): the message is the readout followed by the next input, and the
   next input is the part that is cut: "… -33.7° | Click seco…" in English, not visible at all
   in `measure_qps` (UIG-058). The readout is already on the canvas and in the dX/dY/D cell.
   - Why not blocking: the fourth review recorded the same string as minor, and T2.608 allows a
     one-part hint to be elided.
   - Source: `crates/ticad-edit/src/tools/measure.rs:548-556`. The hint is built in English
     with " | " separators, so it is one part to `split_hint_parts`. Put "Click second point"
     first, or drop the readout from the hint.
3. The T2.608 check is weaker than the plan text. The plan names a test
   `status_bar_of_every_captured_screen`; the code has a helper
   `check_status_bar_for_captured_screen` (`crates/ticad-ui/tests/conformance.rs:1458`) called
   from `layouts_follow_ui_guide`. It checks the dark English and qps sessions only, accepts
   any one-part hint that is elided (so drag and measure pass by exemption), and never looks at
   transient messages (so finding 1 is not seen).

Found in the second pass (2026-12-20)

4. `violation_marker_150`, `violation_marker_200`: canvas label offsets do not follow the UI
   scale. At 200 % the "SIG_A" and "SIG_B" net labels overlap each other by about half their
   height (they are on separate lines at 100 %), an extra "SIG_A" label appears under the
   selected marker, and the "0.0000 mm" marker label touches the marker glyph (clear at 100 %,
   touching at 150 %). Crops: `rev-final/crop_vm200_left.png`, `crop_vm150_left.png`,
   `crop_vm100_left2x.png` (UIG-132, UIG-046).
   - Why not blocking: the labels stay readable, the two tracks are shorted on purpose and lie
     on top of each other, and earlier reviews did not count collisions between board text on
     the canvas under UIG-132. A stricter reading of UIG-132 ("without overlapping text from
     100 % to 200 %") would count it, so this is the item most open to being overruled.
   - Source: `crates/ticad-edit/src/overlays/markers.rs:274-333` (`emit_marker_label` uses a
     fixed 12 px offset and a 12 px font height in its clearance test, with no scale factor).
     `marker_label_clear_of_glyph` checks 100 % only. The net label code was not located.
5. `move_150`, `move_200`: the same cause puts the "Grid" snap label on the footprint outline
   corner, where at 100 % it only touches it. Crop: `rev-final/crop_move200.png`.
6. `empty_window_*` (all variants): with no board the zoom cell is gone and the layer cell
   shrinks to "–", so units, tool and DRC sit about 70 px left of where they are with a board
   (UIG-015). In qps Grid is at x = 608 here and 250 in the other shots without a cursor.
7. `layers_light`: the F.Mask swatch is pale lilac, where `layers_dark` shows dark purple. The
   translucent layer colour is blended with the panel fill, so the swatch differs between
   themes and from the canvas.
8. `history_*` (all variants): only the empty state is captured, so History rows (selection,
   current-step mark) have not been reviewed in any variant. Harness gap, not a UI finding.

Status bar
- At 1280 px no tool shows its main keys: Route shows only "Click to add a corner" in English
  (the fourth review saw "· V via" as well), Move "Move selection", Vertex "Moving vertex 0",
  Draw "Click end point". Lasso Select mid-lasso shows no hint (UIG-058).
- In qps the cells shift with state: Grid is at x = 250 with no cursor position, 608 with one,
  and 608 in `empty_window_qps`. English keeps Grid at 516 in every shot (UIG-015).
- `drag_*`: the status message repeats the reject reason and is elided at "… on [SIG…".

Canvas
- `drag_qps`: the reject reason runs to the canvas edge and its closing bracket is cut. Only
  padding is lost here, but a real string 50 % longer would lose words (UIG-121). The reason
  is still about 600 px long in English and gives no rule or required/actual value (UIG-059).
  Carried from the fourth review.
- `move_*`: the "Grid" snap label still touches the footprint outline corner. Carried.

Panels
- `object_list_*`: the third row is still cut in half by the command line. Carried.
- `violations_*`: the Rule and Objects cells are elided ("shorting items (SIG…", "track
  [SIG_A] F.Cu 12,20–33,20 w…") while about 480 px to the right of Waived is empty.
- `versions_*`: the only Time cell is elided ("2026-12-19 11:50:41 …") in English and qps.
- `layers_qps`: "B.Silkscre…" is elided because the wider qps headers push the name column
  right. It is whole in English now.
- `properties_*`: the form is stacked (label above value), not the two-column form of UIG-095.
  Earlier reviews passed it at this dock width; noting it so the choice is on record.
- `violations_*`: checked Waived is a solid fill, the other three chips are outlines. Carried.
- `board_setup_qps`: the search placeholder is elided, and "Dielectric 1" is not
  pseudo-localised. Carried.

`_200w` shots
- `main_window_200w`: the toolbox shows five of eight buttons with no scroll indicator.
  `preferences_200w` and `board_setup_200w` show 2 pages and one row. All buttons are whole.
  Carried, not counted as a UIG-132 failure (640 x 400 logical).

## Passed

- Window anatomy and menubar order in every shot opened; empty tool options bar of fixed
  height; one toolbox button checked per tool screen, including Vertex Editor and Lasso Select.
- Light theme: light chrome, panels, dialogs and message bars with readable text; overlays and
  markers visible on the canvas.
- qps: no English left apart from numbers, units, layer names, command ids, console output and
  DRC object text; no control outside its container; no elided header; no box glyph.
- 150 % and 200 % (all 36 screens): same logical layout as 100 % in the chrome, panels and
  dialogs, with no added elision; crisp text and icons where checked at native size. The
  canvas label offsets are the exception (minor 4 and 5).
- Dialogs: inside the window, verb-first titles, named confirm buttons, right-aligned buttons,
  searchable sidebar in Preferences and Board Setup, Reset to Defaults present.
- Markers: triangle for warnings, diamond for errors, same size at 351 % and 1392 % zoom.
- Fixed-precision readouts: 4 decimals for mm in the status bar, move, drag, measure and marker
  labels; 1 decimal for degrees.

## Sign-off paragraph

Reviewed on 2026-12-19, with the full set opened by 2026-12-20, against the 183 conformance
screenshots of main 4a73c79e (`ticad-diag/gate2/final/shots`: 36 screens in dark, light, 150 %,
200 % and the pseudo-locale, plus the 200 % fixed-window shots of the main window, Preferences
and Board Setup), with the conformance suite passing (36 tests). Every screen was opened in
every variant. The two blocking findings of the fourth review are fixed: the status bar keeps
the Grid cell and shows the first tool hint part whole in the pseudo-locale, the tool options
overflow button draws its arrow, and no table header is elided. The third-review minor items of
T2.606 are fixed. No blocking finding remains and the UI guide checklist is met for the
Stage 2A screens. Minor findings that stay open are recorded in
`ticad-diag/gate2/final/uig-review.md`; the main ones are the elided hover and marker messages
in the status bar, the Measure hint that cuts off its next expected input, and canvas label
offsets that do not follow the UI scale at 150 % and 200 %.
Verdict: Approved.
