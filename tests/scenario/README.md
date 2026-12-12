# Stage 2 End-to-End Gate Scenario (`T2.579`)

This directory contains the stage 2 gate scenario (`stage2_layout`), which extracts the netlist and
footprints from the read-only corpus board `corpus/boards/ecc83/ecc83-pp.kicad_pcb` into a
temporary directory and lays the board out from nothing three ways:

1. **GUI (`UiTestKit` headless on lavapipe):** Driven through `UiTestKit` events (command line,
   `DrawTool` canvas clicks for the board outline and ground zone, `BoardSetupDialog` Save button
   for stack setup, `EcoReviewPanel` for netlist review/apply, `MoveTool` with `Snapper` for
   placement, a test-local `RouteCanvasTool` in `walkaround` and `shove` modes with `route.via`
   layer changes, `B` hotkey for `zone.fill_all`, `check.drc`, `fab.export`, and `board.save`).

   **Known UI coverage gaps (tracked in `T2.583`):**
   - **Route tool:** The application does not yet have an interactive route tool (only
     `ResumedRouteTool` for crash-recovery resume), so the GUI leg defines and pushes a test-local
     `RouteCanvasTool` (0.6 mm magnetic pad snap and 0.1 mm grid rounding) via `editor.push_tool`.
   - **Tool activation & setup shortcuts:** `DrawTool` and `MoveTool` are pushed straight onto
     `editor` rather than activated from a toolbar, menu, or hotkey; `DrawTool` parameters are
     configured via `on_input(Input::Value)`; `MoveTool` selections are built as `Selection`
     objects rather than canvas clicks; `BoardSetupDialog` stack changes use
     `board_setup.stage_edit(...)` rather than dialog widgets; and the viewport is positioned via
     `view.center` / `nm_per_px`. None of these shortcuts bypasses command execution via
     `Registry::invoke`, and the Console echo (`UIG-066`) matches `stage2_layout.tl` line for line.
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
