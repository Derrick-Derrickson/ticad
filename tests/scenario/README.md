# Stage 2 End-to-End Gate Scenario (`T2.579`)

This directory contains the stage 2 gate scenario (`stage2_layout`), which extracts the netlist and
footprints from the read-only corpus board `corpus/boards/ecc83/ecc83-pp.kicad_pcb` into a
temporary directory and lays the board out from nothing three ways:

1. **GUI (`UiTestKit` headless on lavapipe):** Driven through `UiTestKit` events (command line,
   `DrawTool` activated from the toolbox and configured via Tool Options bar widgets with canvas
   clicks for the board outline and ground zone, `BoardSetupDialog` `Layers` table cell editing and
   Save button for stack setup, `EcoReviewPanel` for netlist review/apply, canvas-click selection
   and `MoveTool` activated from the toolbox for placement, interactive `RouteTool` activated from
   the toolbox in `walkaround` and `shove` modes with `V` for `route.via` layer changes, UI
   wheel/middle-drag pan/zoom for view positioning, `B` hotkey for `zone.fill_all`, `check.drc`,
   `fab.export`, and `board.save`).
2. **`tl` script (`stage2_layout.tl`):** Executed via `ticad_dsl::exec_script` using the exact
   canonical `tl` lines echoed to the GUI Console (`UIG-066`).
3. **MCP tool calls (`stage2_layout.mcp.json`):** Executed via `TicadServer` / `ticad_mcp::generated`
   using the same commands and parameters.

## Running

```bash
cargo test --release -p ticad --test stage2_layout -- --nocapture
```

## Assertions

- `scenario_gui_tl_and_mcp_give_identical_boards`: GUI Console echo equals `stage2_layout.tl` line
  for line, and all three legs produce byte-identical `board.kicad_pcb`, `board.kicad_pro`, and
  `board.kicad_dru`.
- `scenario_board_has_0_unrouted_and_0_drc_errors`: all three legs report 0 unrouted connections
  and 0 DRC violations in `ticad`.
- `scenario_board_passes_kicad_drc`: `kicad-cli pcb drc` reports 0 error-severity violations and 0
  unconnected items.
- `scenario_fab_outputs_identical_three_ways`: all three legs produce identical `fab/` Gerber X2,
  Excellon drill, and placement outputs.
- `scenario_gui_run_stays_within_input_latency_budget`: the GUI run attaches the latency probe,
  records every input event with 0 dropped events, reports the timings, and checks the 5 ms
  input-to-present budget on hardware GPUs.
- `stage2_layout_gui_uses_real_ui_paths`: verifies `tests/scenario/stage2_layout.rs` contains no
  test-local `Tool` implementation or direct `push_tool`/`stage_edit`/`view.center` shortcuts.

---

# Stage 2a End-to-End UI Scenario (`T2.591`, `T2.598`)

`stage2a_shell` (`tests/scenario/stage2a_shell.rs`) drives the real `ticad` application shell
headlessly through UI input events only (no `Registry::invoke` or `push_tool` shortcuts). By
default `UiTestKit` selects the software lavapipe adapter; setting `TICAD_GPU` runs the scenario
on that hardware GPU and asserts the opened adapter is not `DeviceKind::Software`.

## Running

```bash
# Default (lavapipe software adapter):
cargo test --release -p ticad --test stage2a_shell -- --nocapture

# Hardware GPUs (set TICAD_GPU to an adapter name, substring, or pci:<bdf>;
# use pci:<bdf> when multiple cards share a name or prefix):
TICAD_GPU="pci:0000:01:00.0" cargo test --release -p ticad --test stage2a_shell -- --nocapture # RTX 4070 Ti
TICAD_GPU="pci:0000:02:00.0" cargo test --release -p ticad --test stage2a_shell -- --nocapture # RTX 4070
TICAD_GPU="pci:0000:03:00.0" cargo test --release -p ticad --test stage2a_shell -- --nocapture # RTX 4070 Ti
TICAD_GPU="pci:0000:00:02.0" cargo test --release -p ticad --test stage2a_shell -- --nocapture # Intel UHD Graphics 630
```

## Steps

1. Start `ticad` with no board and verify the empty-canvas placeholder (`Open Board...`) is shown.
2. Open a temp copy of `corpus/boards/pic_programmer/pic_programmer.kicad_pcb`, then open a temp
   copy of `corpus/boards/ecc83/ecc83-pp.kicad_pcb` in a second tab.
3. Show, dock, float, and tab the `Layers`, `Properties`, `Nets`, `Search`, and `Violations`
   panels (`Violations` floating, `Layers` leading, `Properties`/`Nets`/`Search` tabbed);
   restart `ticad` with the same state directory and verify the panel layout and both open boards
   are restored.
4. Pan (middle-drag), zoom (mouse wheel), flip (`view.flip`), zoom to fit (`view.zoom_fit_board`),
   and step back through the view history (`view.back`).
5. Hide a layer (`layer.show F.SilkS off`), switch to the `colour-blind-dark` theme (`view.theme
   name=colour-blind-dark`), adjust opacity in `Settings -> Configure ticad… -> Colours`, and
   apply the `copper` visibility preset (`view.preset copper`).
6. Configure a `0.5 mm` polar grid (`grid.add polar05 0.5 0.5 kind=polar`, `grid.set polar05`)
   and verify the snap glyph engages on pad centres (`ObjectHotspot`) and empty grid points
   (`Grid` on the `0.5 mm` polar grid).
7. Select by click, rectangle drag, `Lasso Select` toolbox tool, net (`select.net GND`), and
   query (`select.query Type == Via and Net == GND`); store (`select.store 1`) and recall
   (`select.recall 1`) the selection.
8. Highlight a net from the `Nets` panel and verify the canvas highlights that net and dims the
   remaining nets.
9. Activate `Measure` from the toolbox, switch to `Object` mode, and measure two pads edge to edge.
10. Select a mixed set (`select.query Type == Track or Type == Via`), edit the shared `Net`
    property in `Properties`, and undo it with `Ctrl+Z`.
11. Run `check.drc` from the command line, step through violations in `Violations` (`Next
    Violation`), and open a producing rule via `Open Rule` (opening `Board Setup`).
12. Switch to the `kicad` shortcut preset (`keys.preset kicad`) and invoke `select.unconnected`
    using its KiCad key (`O`), plus lock a footprint (`edit.lock`) so the board has a persistent
    change.
13. Record the scenario's design-changing steps (`macro.record`, `grid.add`/`grid.set`,
    `select.query`, `Properties` net edit, `edit.lock`, `view.flip`, `macro.stop`, `macro.save`),
    replay the macro (`macro.play`) on a fresh copy of the board, and verify both saved boards are
    byte-identical (covered by `stage2a_macro_replay_gives_identical_board`).
14. Verify the `Console` echoes every executed step as a `tl` line.
