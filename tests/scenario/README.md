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
