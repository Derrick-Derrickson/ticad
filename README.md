# ticad

An AI-native PCB layout tool written in Rust and built for the GPU. It started from KiCad and now
runs without it. KiCad is still used as a correctness oracle: an optional headless bridge, plus
`kicad-cli`.

A model can drive ticad as a first-class user. It can:

- **look** at any region with any vision-token budget, from a 1-token (27×27 px) probe up to a full
  board, with an absolute-mm grid and the exact pixel↔mm transform;
- **draw** routes one segment at a time, each accepted or rejected against the design rules, with a
  rejection that names the blocker, the clearance needed and the furthest legal point;
- **write layout as text** (*tl*): lines run while the response is still streaming, and the stream
  stops at the first rejection or query;
- **auto-route** (walkaround A*), **push and shove** (blocking tracks are pushed aside, falling back to rip-up and re-route), and compare **parallel route
  variants** in one image;
- **check** with a native DRC (CPU, or GPU compute with a differential mode), **refill zones**,
  **import netlists** and **export Gerber X2 / Excellon / pick-and-place**.

Humans get the same engine in a GPU UI (winit + wgpu + egui) whose canvas is the renderer the AI uses:
layers, net highlight, inspector, route tool, move tool (drag, R to rotate, courtyard-overlap
ghost), DRC panel, checkpoints with restore/diff, undo history, placement heatmap and score,
and an agent pane that runs on a branch (pause/step/stop, accept or discard) and draws the
region the agent is looking at with its token budget.

ticad is built and tested on Linux only. CI type-checks the headless crates for Windows and macOS
so that those platforms stay possible, but nothing is built, tested or packaged for them and they
are not supported.

## Quick start

```bash
cargo build --release                          # no Python needed; scripting reports that it is disabled
# cargo build --release --features ticad-script/python   # with embedded Python scripting (needs a Python 3 dev package)
scripts/make-corpus.sh                         # demo boards -> corpus/boards
B=corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb

./target/release/ticad info $B
./target/release/ticad view $B /tmp/v.png 1500             # token-budgeted render
./target/release/ticad drc  $B
printf '@RV3.2\n> @C10.1\n.\nfill\ndrc\n' | ./target/release/ticad exec $B - /tmp/out.kicad_pcb
./target/release/ticad fab  /tmp/out.kicad_pcb /tmp/fab    # Gerbers + drill files
./target/release/ticad gui  $B                             # GPU UI (needs a display)
./target/release/ticad gui  $B --snapshot /tmp/ui.png      # headless UI render
```

### From a netlist to a placed board

```bash
ticad outline board.kicad_pcb 0,0 60,45 r2            # Edge.Cuts rectangle, 2 mm corners (or: poly X,Y X,Y ...)
ticad netlist board.kicad_pcb design.net --lib ./footprints
    # adds the footprints the board lacks (from --lib dirs, the board's folder, fp-lib-table and
    # KiCad's libraries; laid out beside the board), sets pad nets, copies netlist fields ([fields] in ticad.toml),
    # and reports netlist pins with no pad and pads the netlist never uses. Saves in place.
ticad place board.kicad_pcb placement.csv              # ref,x,y[,rot][,side] (KiCad .pos CSV works too)
ticad fab board.kicad_pcb fab/                         # Gerbers, drills, pos + outputs defined in ticad.toml
```

BOMs, placement lists and other tabular outputs are templates in a `ticad.toml` next to the
board (columns from placeholders such as `{refs}`, `{value}`, `{field:mpn}`, `{x:.4}`; grouping,
skipped attributes, quoting). No vendor format is built in: `examples/outputs/` has a plain BOM
and an assembly BOM/CPL as configs.

The same are tl commands (`outline`, `netlist FILE [lib DIR]`, `place FILE`) and MCP tools
(`board_outline`, `netlist_import`, `place_table`). Boards whose copied footprints share uuids
are repaired on load (with a warning) and saved with fresh ones.

### Planes, zones, rules and silkscreen

```bash
ticad new board.kicad_pcb --layers 4 --planes In1.Cu,In2.Cu --outline 0,0,60,45,r2
printf 'zone GND In1.Cu\nzone +5V In2.Cu priority=1\nnetclass GNDTIGHT clearance=0.15 nets=GND\nautolayers default\nfin 120\nrefs auto hide\nsave\n' \
  | ticad exec board.kicad_pcb -
```

Layers typed `power` stay free of auto-routed tracks (`autolayers` / `fin ... on L1,L2` to
choose); rule areas (`keepout`) are honoured per item kind; `zoneset` changes zone settings;
`?L` reports copper per layer; `ref` / `refs auto` place reference designators; `drc` also
checks silkscreen and lists footprints whose library is missing.

### Watch it live

```bash
ticad gui board.kicad_pcb --serve 7777    # the GUI is the engine: `ticad send 7777 < step.tl` edits what you see
ticad serve 7777 board.kicad_pcb &        # or: a headless engine ...
ticad gui --attach 7777                   # ... and a GUI that follows it after every change
ticad gui board.kicad_pcb                 # reloads when the file changes on disk (unless you have edits)
```

`scripts/ui-live-smoke.sh` checks all three on a virtual display.

### Use from Claude Code (MCP)

`.mcp.json` registers `ticad mcp` (stdio). Over MCP an accepted route step replies with only a 28×28 px image of the head (about 1 vision token) and no text; rejections keep the full reason (`route_options terse=false` for full replies); `ticad mcp BOARD --http 127.0.0.1:8080` serves the
same tools over streamable HTTP at `/mcp` (loopback only by default). Read-only resources:
`ticad://board/summary`, `ticad://board/rules`, `ticad://board/netlist`. Every command in the registry is also an MCP tool
(the client's tool list shows them all); the 0.2.0 tools keep their names, parameters and replies, for example `board_*`, `view`,
`probe`, `net`, `route_begin/to/via/commit`, `drc`, `fab_export`, `checkpoint/restore/diff`, and `exec` (a tl script in a single call).

### Native harness (Claude API)

```bash
export ANTHROPIC_API_KEY=...
./target/release/ticad agent $B --goal "Route all unrouted connections" --out /tmp/routed.kicad_pcb
./target/release/ticad bench                 # tl streaming harness vs JSON tool calls
./target/release/ticad bench --oracle        # offline: replays original routing (no API)
```

The harness uses `claude-opus-5-5` by default (adaptive thinking, explicit effort, prompt caching,
server-side refusal fallbacks), and the transcript is append-only. The model writes tl, and ticad
runs each line as soon as it arrives.

## tl — the ticad layout language

```
@U3.7 [LAYER] [w0.25]   start a route at a pad          > X,Y | > +DX,+DY | > @R12.1   segments
>> @R12.1               auto-route (A*, vias)           >! X,Y   segment that pushes blockers aside
v LAYER                 via                             u [N]  undo   .  commit   x  abort
?alt @A.1 @B.2 [N]      N route variants (one image)    pick K
mv REF X,Y [rDEG]       place      rot REF DEG          del X,Y      rip NET
?v X,Y WxH [tN] [cu] [hl NET] [on LAYER] [heat] | ?v fit:ref:U3 [tN]   view (heat = density map)
?p X,Y   ?n NET   ?u [N]   ?f [FILTER]   ?fp REF   ?i   ?s [N]         queries (?s = placement score)
drc [X0,Y0,X1,Y1]   fill   ck/rs/diff NAME   undo   redo   save   done
```

## Architecture

| crate | role |
|---|---|
| `ticad-sexpr` | Lossless s-expression reader. The writer is a faithful port of KiCad's `Prettify`, and every corpus board round-trips to KiCad's canonical output. |
| `ticad-model` | Board model in integer nanometres; KiCad layers, rules, netclasses, `.kicad_dru`, and stroke-font text. |
| `ticad-geom` | Exact primitives (capsules, polygons, arcs), distance kernels, per-layer spatial index, slab-indexed zone fills. |
| `ticad-conn` | Connectivity (union-find) and ratsnest (MST). |
| `ticad-drc` | DRC with KiCad's rule-resolution semantics, plus a `.kicad_dru` parser and condition evaluator. |
| `ticad-gpu` | WGSL compute: capsule broad phase + approximate narrow phase (CPU confirms exactly). |
| `ticad-zone` | Zone filler (Clipper2): knockouts, thermals and spokes, islands, min width, fracturing. |
| `ticad-route` | Strict route mode, walkaround A* auto-router, shove blockers. |
| `ticad-core` | Session: reversible ops, undo/redo, checkpoints, lossless save. |
| `ticad-render` | wgpu renderer (instanced SDF capsules + triangles, MSAA), token math, overlays. |
| `ticad-engine` | Every capability as text-plus-image replies (shared by MCP, tl, the harness and the UI). |
| `ticad-mcp` / `ticad-dsl` / `ticad-agent` | MCP server, tl language, Claude harness + benchmark. |
| `ticad-ui` | GPU UI, human route tool, agent branch preview (accept/discard). |
| `ticad-fab` | Gerber X2 + Excellon, and a Gerber rasteriser for verification. |
| `ticad-bridge` + `cpp/ticad_bridge` | Optional headless-KiCad C ABI (load, DRC, per-pair clearance oracle, fill, save). |

KiCad as an oracle: `scripts/fetch-kicad.sh && scripts/build-kicad.sh ticad_bridge`. The
patches live in `third_party/kicad-patches/` and the bridge source in `cpp/ticad_bridge/`.
`TICAD_DRC=gpu|both` uses or cross-checks the GPU DRC. `TICAD_GPU` / `TICAD_COMPUTE_GPU` pick
adapters, so rendering and compute can run on different GPUs.

## Verification (corpus = KiCad 10 demo boards)

| check | result |
|---|---|
| s-expression round trip | 18/18 boards byte-identical to KiCad's formatter |
| DRC vs KiCad (item-level) | **19/19 boards: 0 missed, 0 false positives** over 1,144 KiCad violations, including starved thermals, silk over copper and silk past the board edge (4 silkscreen differences listed with reasons in `scripts/compare-drc.py`); rule severities set to ignore are honoured (`scripts/compare-drc.py`) |
| connectivity | matches KiCad's unconnected count (e.g. 148/148) |
| incremental DRC vs full DRC (randomised edits: tracks across nets, removals, vias, footprint moves, undo/redo) | identical violation sets over 600 steps on 4 boards and 15 steps each on jetson, video, sonde xilinx, cm5_minima; jetson `drc` after one edit 664 ms → 139 ms; sharing zone fills between index rebuilds and a fill-aware connectivity search then cut index build ~2× and connectivity ~1.7× (CPU time), `drc` after an edit 309 → 197 ms on a loaded machine (`edit_drc_time` example); index rebuild = fresh build on 3 boards (`ticad-geom/tests/rebuild.rs`) |
| push and shove (`>!`, `route_shove`, UI Shift+click) | 76 parallel-segment attempts on interf_u, pic_programmer, multichannel_mixer: 36 pushed tracks aside (up to 5 lines at once); every change kept all connections, added no violations after refill, and undid exactly. Vias: segments drawn past 66 other-net vias (both layers) on 4 boards moved a via in 30+ attempts (up to 4 vias and 5 lines at once), same checks |
| route-mode false rejections | 0 of ~1,100 replayed original segments (`ticad bench --oracle`) |
| GPU vs CPU DRC | identical violation sets on every board; GPU faster on large boards (jetson 519→352 ms) |
| zone fill vs KiCad | 0.0–1.4% XOR area on all 18 boards, faster than KiCad's filler (`zone_cmp` example) |
| pick-and-place (`*-pos.csv`) vs KiCad | byte-identical to `kicad-cli pcb export pos --format csv --units mm` on 9 boards (up to 1,003 parts) |
| Gerbers vs KiCad | 99.87–100% IoU on every layer of 3 boards (`fab_cmp` example) |
| auto-router | unrouted mixer: 148 → 55 connections in 9.4 s, 0 DRC violations after refill |
| tl vs JSON tools (offline proxy) | same 1,102 routing actions: 6.0× fewer output tokens, 4.8× fewer total transcript tokens, 1 round trip per rejection/query instead of per action (`size_proxy` example) |
| live A/B with a real Claude model (sub-agents, pic_programmer, 6 ripped nets, auto-routing disallowed) | both routed 6/6 with 0 violations (KiCad-verified). tl scripts: 14 calls, 33.1k tokens, 60 s; one action per call: 50 calls, 38.0k tokens, 99 s → 3.6× fewer calls, 1.7× faster, 1.15× fewer tokens |
| live `ticad bench` (claude-opus-5-5, 4 boards × 2 runs, 28 connections per mode, manual routing, same commands in both modes) | both 28/28 routed, 0 violations. tl streaming (queries batched) used fewer total tokens than one-tool-per-action on 7 of 8 runs, often ~2-3×; overall 1.21× fewer total tokens and 1.70× fewer turns, with one outlier where the model spent 64 k thinking tokens in a single turn (`bench/live-parity-2026-11-07.txt`). Quality comparable: length +2.0% (tl) vs −2.0% (tools) against the original routing; tl stays on the 45° grid more |
| Phase 2 exit test (`ticad exittest views`): find named pads from views only, coordinate queries and fit-to-item disabled | 8/8 pads, max error 0.027 mm (pic_programmer) and 0.036 mm (multichannel_mixer); target < 0.1 mm |
| Phase 3 exit test (`ticad exittest route`): rip every track, model re-routes (fresh-context episodes of 30 turns) | ecc83-pp (8 nets, 14 connections): all routed in 5 turns, kicad-cli reports only the original 17 library/silkscreen warnings. interf_u (dense 2-layer, 110 nets, 169 connections): 155 routed (92%) in 240 turns (~7.6 M tokens, mostly cache reads), no clearance violations; kicad-cli: 15 unconnected and 2 more starved-thermal warnings than the original (`bench/exittest-route-interf_u.txt`) |
| finishing (`fin` / `route_finish`): auto-route what is left, ripping up and re-routing other nets where a connection has no free path, kept only if fewer connections stay unrouted (zones refilled) | interf_u after the model's Phase 3 run: 14 → 9 unrouted in ~250 s on a loaded machine; kicad-cli reports exactly the original violations (no clearance, dangling or new starved-thermal issues) and 9 unconnected |
| windowed UI | `scripts/ui-smoke.sh`: real window on Xvfb, xdotool inspects, routes RV3.2→C10.1, commits, zooms; `scripts/ui-smoke-edit.sh`: inspect (net highlighted), drag RV3 with the move tool, checkpoint, undo |
| canvas frame rate (largest board: jetson, 1.13 M capsules, 632 k triangles; RTX 4070 Ti, panning + zooming, GPU-synchronised) | 1600×1000: mean 264 fps, p99 7.0 ms; 3840×2160: mean 114 fps, p99 12.0 ms (`framerate` example) |

## Known gaps

- The Phase 4 target of ≥3× fewer tokens per routed net was dropped. Batching queries made the
  streaming harness cheaper than tool calls on most runs, but the cost is dominated by re-reading
  cached context each turn, not by per-call JSON overhead.
- The agent is the router; `>>`, `?alt` and `fin` are tools it can reach for. `fin` can't finish
  the most congested areas on its own (on interf_u it took the agent's last 14 connections to 9);
  those are left to the agent.
- After an edit the copper index reuses the zone fills (the bulk of it) but rebuilds tracks, vias
  and pads, and connectivity is recomputed for the whole board; together still ~100 ms on jetson.
- Push-and-shove refuses when a pad (or a locked or route item) is in the way, or when more than
  6 lines and vias would have to move; it then falls back to rip-up and re-route.
- On small boards the CPU DRC beats the GPU (fixed GPU overhead), so `TICAD_DRC=auto` picks the
  GPU only above 20k copper items.

## Contributing

The work still to do is in [docs/plan](docs/plan), and each open task is a GitHub issue labelled
`plan task`. Pick a `ready` one, claim it and open a pull request: see
[CONTRIBUTING.md](CONTRIBUTING.md).

Licensed GPL-3.0-or-later.
Licence notices for libraries linked from outside Cargo are in [third_party/LICENSES.md](third_party/LICENSES.md).
