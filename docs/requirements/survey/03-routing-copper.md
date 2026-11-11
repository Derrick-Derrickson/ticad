# Interactive routing and copper editing: requirements

Scope: interactive routing, differential/multi-trace routing, fanout, length/delay tuning, track editing, vias, copper pours/zones/planes, autorouting, net-aware display, high-speed routing helpers.

Notes on the "Found in" column:
- KiCad = KiCad 10 PCB editor, verified against source in `third_party/kicad` (paths are relative to `/home/tom/dev/ticad/`).
- OrCAD X shares the Allegro database and editing engine (OrCAD X Presto is the newer UI). Features that Cadence sells in the Allegro High-Speed Option are marked "partial" for OrCAD X where they are only in higher tiers, and "unknown" where tiering could not be confirmed.
- "unknown" means it could not be verified from public documentation. It does not mean the feature is absent.

Frequently cited sources:
- [KR] `third_party/kicad/pcbnew/router/` (PNS router), `third_party/kicad/pcbnew/tools/pcb_actions.cpp`
- [AIR] https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- [ALT] https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- [ABR] Allegro PCB Design Solution brochure: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- [PDT] OrCAD X Presto delay tuning: https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
- [PRT] OrCAD X Presto routing: https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

---

## Interactive routing core

### Interactive single-track router
- Statement: The editor shall provide an interactive router that lays a track from a pad, via, track end or ratsnest line to the cursor, with a live preview checked against clearance rules.
- Detail: KiCad "Route Single Track" (pcbnew.InteractiveRouter.SingleTrack, PNS router); Altium Route » Interactive Routing; Allegro/OrCAD "Add Connect"; Presto route command.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] router_tool.cpp, pns_line_placer.cpp; [AIR]; [ABR]; [PRT]

### Highlight-collisions (ignore obstacles) mode
- Statement: The editor shall provide a routing mode that ignores obstacles, places the track as drawn, and visibly marks every clearance violation it creates.
- Detail: KiCad "Highlight collisions" (RM_MarkObstacles) with an optional "allow DRC violations" setting; Altium "Ignore Obstacles"; Allegro add-connect with DRC markers left in place.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_routing_settings.h (AllowDRCViolations); [AIR]

### Walkaround mode
- Statement: The editor shall provide a routing mode in which the new track routes around existing obstacles without moving them and stops where no legal path exists.
- Detail: KiCad "Walk around" (RM_Walkaround, pns_walkaround.cpp); Altium "Walkaround"; Allegro "hug-only" style behaviour.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_walkaround.cpp; [AIR]; [ABR]

### Push-and-shove mode
- Statement: The editor shall provide a routing mode in which the new track pushes existing tracks (and optionally vias) of other nets aside while keeping every pushed item DRC-clean.
- Detail: KiCad "Shove" (pns_shove.cpp) with a "shove vias" option; Altium "Push" and "Allow Via Pushing"; Allegro "shove-preferred" real-time shape-based shove; Presto "Shove" mode with optional via shove.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_shove.cpp, pns_routing_settings.h (ShoveVias); [AIR]; [ABR]; [PRT]

### Hug-and-push mode
- Statement: The editor shall provide a routing mode that hugs existing copper at minimum clearance and pushes obstacles only where hugging cannot complete the route.
- Detail: Altium "Hug & Push"; Allegro "hug-preferred" and "hug-only"; Presto "Hug". KiCad's walkaround hugs obstacles (WalkaroundHugLengthThreshold) but has no separate hug-then-push mode.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_routing_settings.h; [AIR]; [ABR]; [PRT]

### Stop-at-first-obstacle mode
- Statement: The editor shall provide a routing mode that stops the route at the last legal point before the first obstacle.
- Detail: Altium "Stop at First Obstacle". Others approximate this with walkaround that ends at the furthest legal point.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: [AIR]

### Mode cycling while routing
- Statement: The editor shall let the user switch the routing conflict mode with one shortcut while a route is in progress.
- Detail: KiCad CycleRouterMode; Altium Shift+R.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (pcbnew.InteractiveRouter.CycleRouterMode); [AIR]

### 45-degree corner style
- Statement: The editor shall constrain routed segments to multiples of 45 degrees by default, with a toggle for the posture (diagonal-first or straight-first) of the two-segment preview.
- Detail: KiCad DIRECTION_45 with posture switching ("/" key) and auto-posture; Altium Track 45 with Spacebar toggle; Allegro/Presto 45° line lock.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_routing_settings.h (CornerMode, AutoPosture); [AIR]

### 90-degree corner style
- Statement: The editor shall offer an orthogonal-only corner style.
- Detail: Altium Track 90; Allegro line lock 90; KiCad CORNER_MODE includes orthogonal 90° modes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] DIRECTION_45::CORNER_MODE; [AIR]

### Any-angle routing
- Statement: The editor shall offer an any-angle (free-angle) routing style.
- Detail: KiCad free-angle mode (FreeAngleMode, DragFreeAngle); Altium "Any Angle"; Allegro any-angle shape-based routing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_routing_settings.h (m_freeAngleMode); [AIR]; [ABR]

### Arc corners while routing
- Statement: The editor shall offer corner styles that insert true arcs at bends (45° with arc and 90° with arc), with an adjustable arc radius while routing.
- Detail: KiCad rounded 45/90 corner modes (PNS_ARC); Altium "Line 45 With Arc", "Line 90 With Arc", radius set with , and . keys; Allegro/Presto arc line lock.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_arc.cpp, DIRECTION_45::CORNER_MODE; [AIR]

### Track width source during routing
- Statement: The editor shall set the routed track width from the applicable rule (net class, custom rule or layer) by default and let the user override it from a predefined list or a typed value during routing.
- Detail: KiCad "Use net class values" plus predefined sizes, with trackWidthInc/Dec and autoTrackWidth; Altium Width constraint with key 3 to cycle and Shift+W for the Choose Width dialog; Allegro Constraint Manager physical rules plus the Options panel width.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (trackWidthInc, autoTrackWidth), pns_sizes_settings.cpp; [AIR]

### Via size and type selection during routing
- Statement: The editor shall let the user choose via size and via type (through, blind/buried, micro) during routing, constrained to the rule-permitted set.
- Detail: KiCad viaSizeInc/Dec plus hotkeys for blind/buried and micro vias; Altium key 4 for size, 6 or 8 for type, Shift+V for the dialog, limited by Routing Via Style; Allegro via list from the physical constraint set.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (viaSizeInc), pns_sizes_settings.cpp; [AIR]

### Layer change with automatic via
- Statement: The editor shall, on a layer-change command during routing, insert a rule-compliant via at the route head and continue the route on the target layer.
- Detail: KiCad layer hotkeys and changeTrackLayerNext/Prev; Altium keypad +/-, Ctrl+Shift+Wheel and auto via; Allegro double-click/via-to-layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (changeTrackLayerNext); [AIR]

### Layer pair presets
- Statement: The editor shall support named layer pairs so that a via command toggles between the two layers of the active pair.
- Detail: KiCad layer pair presets (layerPairPresetCycle, SelectLayerPair); Allegro "Working layers" in Options; Altium layer sets plus drill-pair-based via types.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: [KR] pcb_actions.cpp (layerPairPresetCycle, SelectLayerPair)

### Undo last segment during routing
- Statement: The editor shall let the user remove the last committed segment of the active route without leaving the routing tool.
- Detail: KiCad UndoLastSegment (Backspace); Altium Backspace; Allegro "Oops".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (UndoLastSegment); [AIR]

### Auto-complete / attempt finish
- Statement: The editor shall provide a command that completes the active route to its target pad automatically when a legal path exists.
- Detail: KiCad AttemptFinish and the "suggest finish" option; Altium Ctrl+click auto-complete; Allegro scribble/auto-interactive completion.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_routing_settings.h (SuggestFinish), pcb_actions.cpp (AttemptFinish); [AIR]

### Route-to-nearest target and snapping
- Statement: The editor shall snap the route end to the nearest unconnected same-net pad or track and show the remaining ratsnest from the route head.
- Detail: KiCad snap to pads/tracks and dynamic ratsnest; Altium object snapping and connection line from the head; Allegro rat-to-nearest.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_routing_settings.h (SnapToPads, SnapToTracks); [AIR]

### Start routing from a ratsnest line or existing track
- Statement: The editor shall let the user start a route from a ratsnest line, from the middle or end of an existing track, or from free space (unassigned net).
- Detail: Altium starts from a pad, connection line, object or free space; KiCad starts from pad, track or via, with ContinueFromEnd; Allegro add-connect from cline or rat.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (ContinueFromEnd); [AIR]

### Route selected connections
- Statement: The editor shall route a selected set of pads or ratsnest lines in one command, one connection after another, using the interactive router's rules.
- Detail: KiCad "Route Selected" and "Attempt Finish Selected (Autoroute)" (Shift+F); Altium ActiveRoute; Allegro auto-interactive routing on selected nets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (RouteSelected, Autoroute); https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute

### Automatic loop removal
- Statement: The editor shall, when a new route duplicates an existing connection of the same net, remove the redundant old copper automatically, with a per-net or global option to disable this.
- Detail: KiCad "Remove redundant tracks" (RemoveLoops); Altium Automatic Loop Removal, per-net in the PCB panel, Shift+D, with options for loops containing vias and net antennas; Allegro "Replace etch".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_routing_settings.h (RemoveLoops); [AIR]

### Smart pad entry and exit
- Statement: The editor shall optimise how tracks enter and leave pads (centre-line entry, corner/side entry options, no acute entry) according to configurable pad-entry rules.
- Detail: KiCad "Optimize pad connections" (SmartPads); Altium SMD Pad Entry and SMD To Corner rules plus the Pad Entry Stability slider; Allegro Gloss "Improve line entry into pads".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_routing_settings.h (SmartPads); [AIR]

### Live glossing / optimisation while routing
- Statement: The editor shall optimise the route being placed in real time (shorten, remove unnecessary corners, smooth around obstacles) with an adjustable effort level.
- Detail: KiCad PNS optimizer with optimisation effort and "optimize entire dragged track"; Altium glossing Off/Weak/Strong (Ctrl+Shift+G) with separate routed and neighbour effort and hugging style 45/Mixed/Rounded.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_optimizer.cpp, pns_routing_settings.h (OptimizerEffort); [AIR]; [ABR]

### Mouse-trail posture inference
- Statement: The editor shall infer the intended corner posture from the cursor trail so that the preview follows the user's movement without manual posture toggling.
- Detail: KiCad mouse trail tracer and auto-posture; Altium look-ahead segment. Allegro equivalent unknown.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: [KR] pns_mouse_trail_tracer.cpp

### Sketch (scribble) routing
- Statement: The editor should let the user sketch a freehand path for one or more connections and have the router place legal tracks that follow it.
- Detail: Allegro "Scribble" mode; Altium ActiveRoute "Route Guide"; Altium "Follow" mode (Shift+F) traces existing contours.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://video.pcb.cadence.com/watch/9DAN8z4cJ4j6ZrEh4bxgTo; https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute; [AIR]

### Contour routing
- Statement: The editor should provide a routing mode that follows a board edge, flex outline or existing route at a set offset.
- Detail: Allegro "Contour" route and "hug-contour" for flex; Altium Follow mode.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [ABR]; [AIR]

### Auto-shrink (neck down) through tight gaps
- Statement: The editor shall be able to reduce track width automatically to a rule-permitted minimum where the route passes through a gap too narrow for the preferred width.
- Detail: Altium Auto-shrinking (and area-based width via rooms); Allegro neck mode and neck constraints in Constraint Manager; KiCad applies rule-area width constraints but does not neck automatically during routing.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AIR]; [ABR]

### Region-specific routing rules
- Statement: The router shall apply width and clearance rules that depend on region (room, rule area or constraint region) as the route crosses it.
- Detail: KiCad custom rules with insideArea() and rule areas; Altium TouchesRoom/InRoom scoped rules; Allegro Constraint Manager region rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_kicad_iface.cpp (DRC engine queries); [AIR]; [ABR]

### Real-time clearance boundary display
- Statement: The editor shall display the clearance envelope of the routed track and nearby obstacles while routing.
- Detail: KiCad shows clearance outlines for the track being routed; Altium Ctrl+W clearance boundaries; Allegro DRC display while routing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] router_preview_item.cpp; [AIR]

### Routing status heads-up display
- Statement: The editor shall show a heads-up readout during routing with net, layer, width, via, mode and routed or target length.
- Detail: KiCad router status view item; Altium Length Gauge (Shift+G) and net info in the Properties panel; Allegro heads-up timing-slack display.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] router_status_view_item.cpp; [AIR]; [ABR]

### Routing settings dialog
- Statement: The editor shall expose all router behaviour options (mode, shove vias, loop removal, pad optimisation, snapping, optimisation effort) in a single settings panel available during routing.
- Detail: KiCad Interactive Router Settings (SettingsDialog); Altium Preferences » PCB Editor » Interactive Routing; Allegro design parameters Route/Slide tabs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (SettingsDialog), pns_routing_settings.h; https://altium.com/documentation/altium-designer/pcb-editor-interactive-routing-preferences

### Net-tie aware routing
- Statement: The router shall allow routing into net-tie footprints from either net without reporting a short.
- Detail: Altium routes from the net-tie pad or with Ignore Obstacles; KiCad net-tie pad groups are honoured by the router and DRC.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [AIR]; [KR] pns_kicad_iface.cpp

### Subnet jumpers and pin/gate swap during routing
- Statement: The editor could let the router change the target to an equivalent swappable pin, or insert subnet jumpers, to simplify routing.
- Detail: Altium Pin Swapping option and Add Subnet Jumpers; KiCad has swapPadNets and swapGateNets edit actions but not router-integrated swapping; Allegro pin/function swap.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: [AIR]; [KR] pcb_actions.cpp (swapPadNets, swapGateNets)

## Differential pairs, multi-trace routing and fanout

### Differential pair definition
- Statement: The editor shall recognise differential pairs from net-name suffixes (for example _P/_N, +/-) or explicit definitions, and carry pair width, gap and uncoupled-length rules.
- Detail: KiCad naming convention plus net-class or custom rules for diff_pair_gap and diff_pair_uncoupled; Altium differential pair objects and rules; Allegro Constraint Manager differential pairs, with auto-assign in OrCAD X 25.1.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_diff_pair.cpp; https://resources.pcb.cadence.com/orcad-x-251-release/auto-assign-differential-pairs-in-orcad-x-25-1

### Coupled differential pair routing
- Statement: The editor shall route both nets of a differential pair together at the rule gap, including through vias (as a coupled via pair) and with shove and walkaround behaviour.
- Detail: KiCad "Route Differential Pair" (pns_diff_pair_placer.cpp); Altium Interactive Differential Pair Routing; Allegro/Presto diff pair add-connect.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_diff_pair_placer.cpp; [AIR]; [PRT]

### Differential pair gap and width override while routing
- Statement: The editor shall allow the differential pair width, gap and via gap to be changed during routing within rule limits.
- Detail: KiCad DiffPairDialog (dialog_pns_diff_pair_dimensions); Altium Tab properties; Allegro Constraint Manager primary/neck gap.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] dialog_pns_diff_pair_dimensions.cpp

### Single-trace mode within a pair
- Statement: The editor shall allow one leg of a differential pair to be routed or edited independently (for breakout or skew fixes) while still reporting uncoupled length.
- Detail: Presto "Diff Pair Single Trace Mode (Alt)"; KiCad routes a single leg with the single-track router; Altium routes the net alone.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/59528/adjust-timing-requirements-of-nets-with-delay-tune-in-orcad-x-presto

### Coupled drag of differential pairs
- Statement: The editor shall keep the two legs of a differential pair coupled when dragging their segments or vias.
- Detail: KiCad drag of diff pair segments; Altium "Keep Coupled" drag option; Allegro slide keeps pairs together.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_dragger.cpp; [AIR]

### Multi-trace (bus) routing
- Statement: The editor shall route several selected connections simultaneously as a bus with a configurable track-to-track spacing.
- Detail: Altium Interactive Multi-Routing with bus spacing (B, Shift+B); Allegro "Multi-Line Routing" with hug-contour option; KiCad has no multi-trace router (only multi-track drag).
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AIR]; [ABR]

### Multi-track drag
- Statement: The editor shall allow several selected tracks to be dragged together with shove.
- Detail: KiCad multi dragger (pns_multi_dragger.cpp); Altium drag of multiple selected tracks; Allegro slide of multiple clines.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_multi_dragger.cpp

### Interactive fanout
- Statement: The editor shall generate fanout (short stub plus via) for a selected component, net or pad according to configurable direction, via and pattern rules.
- Detail: Altium Route » Fanout (All, Power Plane Nets, Signal Nets, Net, Connection, Component, Selected Components, Pad, Room) with Fanout Control rules (inline, staggered, BGA options); Allegro "Create Fanout" and Allegro PCB Router fanout; KiCad has no fanout command.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AIR]; [ABR]

### BGA escape routing
- Statement: The editor shall generate escape routes from dense BGA pads to the package perimeter on chosen layers, respecting differential pairs and via rules.
- Detail: Altium Fanout options "Escape Routes", "Blind Vias", "Diff Pair escape first"; Allegro AiBT (Auto-interactive Breakout Technology), which plans breakout at both ends of a bundle.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: [AIR]; [ABR]

### Bundle and flow planning
- Statement: The editor could support planning of routing bundles (abstract flows of many nets through channels) that a route engine then turns into tracks.
- Detail: Allegro Global Route Environment and interconnect flow planning (Design Planning Option); Altium ActiveRoute route guides.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [ABR]; https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute

### Component drag with attached routing
- Statement: The editor shall move a component while keeping its connected tracks attached (rubber-banding) and re-legalising them with the router.
- Detail: KiCad "Drag" of footprints (pns_component_dragger.cpp); Altium move with relevant routing (Shift+Tab) and Component Re-route; Allegro move with stretch etch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_component_dragger.cpp; [AIR]

### Routing reuse across channels
- Statement: The editor should replicate routing from one channel or block onto other identical channels.
- Detail: KiCad multichannel tool (repeat layout including routing); Altium Copy Room Formats and multi-channel; Allegro placement replication including routing.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/tools/multichannel_tool.cpp`; [ABR]

## Length and delay tuning

### Single-track length tuning
- Statement: The editor shall interactively add meander patterns to a routed single track until its length reaches a target, showing current, target and tolerance during placement.
- Detail: KiCad "Tune length of a single track" (generator object PCB_TUNING_PATTERN); Altium Interactive Length Tuning; Allegro/Presto "Delay Tune".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_meander_placer.cpp, `third_party/kicad/pcbnew/generators/pcb_tuning_pattern.cpp`; [ALT]; [PDT]

### Differential pair length tuning
- Statement: The editor shall tune a differential pair's length with coupled meanders on both legs.
- Detail: KiCad TuneDiffPair (pns_dp_meander_placer.cpp); Altium Interactive Diff Pair Length Tuning; Allegro delay tune on pairs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_dp_meander_placer.cpp; [ALT]

### Differential pair skew (phase) tuning
- Statement: The editor shall tune intra-pair skew by adding compensation to the shorter leg, with static (end-to-end) and dynamic (along-the-route) phase matching.
- Detail: KiCad TuneDiffPairSkew (pns_meander_skew_placer.cpp); Altium phase tuning with sawtooth patterns (static and dynamic, open beta); Allegro/Presto "Phase Tune" with bump pattern, lead length and bump compensation, plus AiPT.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_meander_skew_placer.cpp; [ALT]; [PDT]

### Meander pattern styles
- Statement: The editor shall offer accordion (serpentine), trombone and sawtooth tuning patterns.
- Detail: Altium Accordion, Trombone and Sawtooth; Presto Trombone, Sawtooth and Accordion ("eighteen" variants); KiCad offers accordion-style meanders only, with single-sided and centred options.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pns_meander.h (MEANDER_TYPE); [ALT]; [PDT]

### Meander geometry parameters
- Statement: The editor shall let the user set minimum and maximum amplitude, spacing, corner style (chamfer, arc/fillet, 90°), corner radius and single-sided or centred placement for tuning patterns, adjustable with shortcuts while placing.
- Detail: KiCad min/max amplitude, spacing, chamfer/fillet corner, radius %, single-sided; Altium Max Amplitude, Space, Miter, Single Side, styles Mitered Lines/Arcs/Rounded; Presto gap, Arc/45/90 corners, centring.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/dialogs/dialog_tuning_pattern_properties_base.cpp`; [ALT]; [PDT]

### Tuning patterns as editable objects
- Statement: The editor shall store tuning patterns as parametric objects that can be selected, moved, resized and re-parameterised, and regenerated when the underlying route changes, with an option to explode them into plain tracks.
- Detail: KiCad generator objects with regenerateAllTuning; Altium patterns with sleeves (move/resize/slide) and "Explode Length Tuning to Free Primitives".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [KR] pcb_actions.cpp (pcbnew.Generator.regenerateAllTuning); [ALT]

### Tuning targets from rules
- Statement: The editor shall take the tuning target and tolerance from length, delay or matched-group rules by default, with a manual override and an option to stop adding meanders once within tolerance.
- Detail: KiCad length/skew/delay DRC constraints with "Override custom rules"; Altium target from rules, from net, or manual, with "Clip to Target"; Allegro Constraint Manager propagation and relative delay.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_tuning_pattern.cpp (SetTargetLengthDelay from constraint); [ALT]; [ABR]

### Matched-length groups
- Statement: The editor shall support matched groups of nets or pairs whose lengths or delays must agree within a tolerance relative to the longest member or a set target.
- Detail: Altium Matched Lengths rule (group, pair-to-pair, within pair); Allegro relative propagation delay match groups; KiCad skew constraint in custom rules (skew within a rule's scope, including SKEW_WITHIN_DIFF_PAIRS).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/drc/drc_rule.h` (SKEW_CONSTRAINT); [ALT]; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

### Time-domain (delay) tuning
- Statement: The editor shall tune to propagation delay as well as length, using per-layer propagation velocity derived from the stackup.
- Detail: KiCad 10 time-domain tuning profiles (TIME_DOMAIN, "Target Delay"); Altium Delay units in rules and xSignals; Allegro propagation delay constraints and Timing Vision.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/dialogs/panel_setup_tuning_profile_info.cpp`; https://www.altium.com/documentation/altium-designer/managing-xsignals; [ABR]

### Via and layer-transition length in tuning
- Statement: The editor shall include via barrel (z-axis) length or delay in routed length and delay calculations.
- Detail: Altium Signal Length includes via lengths; Allegro "Z-axis delay" setting; KiCad length/delay calculation includes via height from the stackup.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/length_delay_calculation/length_delay_calculation.cpp`; [ALT]

### Pin-package length and delay
- Statement: The editor shall include a per-pad package length or delay in net length and delay totals.
- Detail: KiCad pad-to-die length and delay (SetPadToDieLength/Delay); Altium Pin Package Length and Propagation Delay on pads; Allegro pin delay.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/pad.h`; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/xsignals/pin-package-delay

### Extended nets through series components (xNets / xSignals)
- Statement: The editor shall compute length and delay along signal paths that pass through series passive components (xNets), and apply tuning rules to such paths and pin pairs.
- Detail: Altium xSignals (xSignals Wizard, PCB panel xSignals mode); Allegro Xnets via component signal models and pin-pair constraints; KiCad 10 has no xNet concept.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/managing-xsignals; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

### Pin-pair length constraints
- Statement: The editor shall constrain and tune length or delay between specific pin pairs of a multi-pin net, not just the whole net.
- Detail: Allegro pin-pair propagation delay; Altium xSignal pin-to-pin; KiCad measures whole net only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/13860/how-to-specify-the-pin-pair-in-pro-delay-constraints

### Live length/timing gauge
- Statement: The editor shall display live routed length or delay against min, max and target, colour-coded, while routing and tuning.
- Detail: Altium Length Tuning Gauge (Shift+G) and colour-coded PCB panel; Allegro Timing Vision, which colours traces on the canvas by slack; KiCad router status overlay and net inspector.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] router_status_view_item.cpp; [ALT]; https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html

### Automatic group tuning
- Statement: The editor should tune a selected set of routed nets (for example a byte lane) to its matched-group target automatically, shoving neighbours as needed.
- Detail: Allegro AiDT (Auto-interactive Delay Tuning) with controlled shove; Altium Auto Length Tuning (Ctrl+Alt+T) and Tools » Equalize Net Lengths; KiCad tunes one pattern at a time.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: [ABR]; [ALT]

### Tuning DRC: length, skew, uncoupled length
- Statement: The editor shall check length, delay, skew and differential-pair uncoupled-length rules and report violations against the tuning targets.
- Detail: KiCad LENGTH_CONSTRAINT, SKEW_CONSTRAINT, DIFF_PAIR_MAX_UNCOUPLED; Altium Matched Lengths and Length rules; Allegro Constraint Manager electrical DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/drc/drc_rule.h`; [ALT]

## Track editing and cleanup

### Drag segment with shove
- Statement: The editor shall drag a track segment or corner while keeping attached segments at 45° or 90°, and shove or walk around other copper according to the router mode.
- Detail: KiCad interactive drag (pns_dragger.cpp, InlineDrag, smoothing dragged segments); Altium Interactive Sliding with conflict modes and Vertex Action Deform/Scale/Smooth; Allegro "Slide".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_dragger.cpp, pcb_actions.cpp (InlineDrag); [AIR]

### Free-angle drag
- Statement: The editor shall offer a drag mode that moves a track corner freely without enforcing 45° geometry.
- Detail: KiCad DragFreeAngle; Altium Ctrl-drag (move instead of slide); Allegro "Vertex" move.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (DragFreeAngle); [AIR]

### Via drag with shove
- Statement: The editor shall drag vias with attached tracks following and other copper being shoved.
- Detail: KiCad via drag in the PNS dragger; Altium via dragging and Allow Via Pushing; Allegro slide of vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_dragger.cpp; [AIR]

### Break track
- Statement: The editor shall split a track segment at a chosen point into two connected segments.
- Detail: KiCad BreakTrack; Altium "Break Track" / drag from segment centre; Allegro "Cut" / Split Via Stacks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (BreakTrack); [AIR]

### Merge collinear segments
- Statement: The editor shall merge collinear connected segments of the same width and net into one segment.
- Detail: KiCad "Merge co-linear tracks" in Cleanup Tracks & Vias; Altium Merge Parallel and Gloss; Allegro Gloss line smoothing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp`

### Batch glossing of existing routes
- Statement: The editor shall re-optimise selected existing routes (shorten, smooth, remove redundant corners and vias) without changing connectivity.
- Detail: Altium Gloss Selected (Ctrl+Alt+G) and Retrace Selected; Allegro Route » Gloss (line smoothing, via eliminate, centre lines between pads); KiCad optimises only during route and drag.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AIR]; [ABR]

### Track and via cleanup
- Statement: The editor shall provide a cleanup command that removes redundant vias, dangling tracks, tracks inside pads and tracks shorting different nets, filtered by net, net class, layer or selection, with a preview list.
- Detail: KiCad Cleanup Tracks & Vias dialog; Altium Clean Single Nets / Clean All Nets; Allegro Gloss via eliminate and dangling-line reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp`; [AIR]

### Convert corners to arcs and fillet tracks
- Statement: The editor shall convert selected track corners into tangent arcs of a given radius, and convert arcs back into segments.
- Detail: KiCad "Fillet Tracks" (filletTracks) and convertToArc/convertToTracks; Allegro Gloss "Convert corner to arc"; Altium arc hugging style and corner styles.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (filletTracks, convertToArc)

### Teardrops
- Statement: The editor shall add and remove teardrops at pad, via and track-width-change junctions, with configurable length, width, curved or straight edges and size-ratio thresholds, and update them automatically when routing changes.
- Detail: KiCad teardrops (via/pad and track-to-track, curved edges, "Prefer zone connection", span two segments, global edit); Altium Tools » Teardrops with Force option; Allegro Route » Gloss » Fillet and dynamic fillets; Presto "Teardrops and Tapers".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/teardrop/teardrop.cpp`, `third_party/kicad/pcbnew/dialogs/panel_setup_teardrops_base.cpp`; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

### Tapered track width transitions
- Statement: The editor should create tapered transitions where tracks of different widths meet.
- Detail: KiCad track-to-track teardrops (TD_TRACKEND); Allegro "tapered trace" in Gloss; Altium track-to-track teardrops.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/teardrop/teardrop_types.h`

### Global track and via property edit
- Statement: The editor shall change width, via size, layer or net class values for tracks and vias in bulk, filtered by net, net class, layer or selection.
- Detail: KiCad Edit Track & Via Properties (editTracksAndVias); Altium PCB Inspector / Find Similar Objects; Allegro Change command with find filter.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/dialogs/dialog_global_edit_tracks_and_vias_base.cpp`

### Swap layers of routing
- Statement: The editor shall move all routing on one copper layer to another layer in one operation.
- Detail: KiCad Swap Layers (swapLayers); Altium layer change via Inspector; Allegro Change layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (pcbnew.GlobalEdit.swapLayers)

### Unroute commands
- Statement: The editor shall remove routing for a selected segment, connection, net, component, room or the whole board.
- Detail: KiCad unrouteSelected and unrouteSegment; Altium Route » Unroute (All, Net, Connection, Component, Room) and Ctrl+Delete; Allegro Route » Unroute.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (unrouteSelected); [AIR]

### Select connected copper and select net
- Statement: The editor shall select all copper physically connected to an item and, separately, all copper on a net.
- Detail: KiCad select connection/net (SelectNet); Altium Select Physical Connection and Ctrl+H; Allegro find by net.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (SelectNet); [AIR]

### Trace centring between obstacles
- Statement: The editor could centre a track between adjacent obstacles, such as between pads, to balance clearance.
- Detail: Altium Trace Centering (open beta); Allegro Gloss "Centre lines between pads".
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: [AIR]

## Vias

### Through, blind, buried and micro vias
- Statement: The editor shall support through, blind, buried and microvia types with start and end layers defined against the stackup and drill pairs.
- Detail: KiCad VIATYPE THROUGH/BLIND/BURIED/MICROVIA; Altium Via Types tab in the Layer Stack Manager; Allegro padstack-based via definitions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/pcb_track_types.h`; https://www.altium.com/documentation/altium-designer/configuring-stackup-controlled-depth-drilling-back-drilling

### Stacked and staggered microvias (HDI)
- Statement: The editor shall allow microvias to be stacked or staggered across build-up layers and check the HDI rules for them.
- Detail: Allegro HDI/Miniaturization Option; Altium via types with microvia rules; KiCad microvias with DRC but limited stack rules.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: [ABR]

### Per-layer via padstack
- Statement: The editor shall allow via pad size to vary per copper layer, and remove unconnected inner-layer pads optionally.
- Detail: KiCad padstack modes with UNCONNECTED_LAYER_MODE (keep all / remove all / keep start-end); Altium via per-layer sizes; Allegro padstack per layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/padstack.h`

### Back-drilled vias
- Statement: The editor shall define back-drilling (from top, bottom or both) for vias and through-hole pads to a maximum stub length, show it, check it and output it to drill files.
- Detail: KiCad 10 BACKDRILL_MODE and Gerber backdrill aperture attribute; Altium back drills in the Layer Stack Manager plus the Max Via Stub Length rule; Allegro Backdrill Setup and Analysis with dynamic update.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/padstack.h`; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-max-via-stub-length-back-drilling; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/update-blog-url-first-what-s-good-about-allegro-pcb-editor-backdrill-capability-new-capabilities-in-17-2

### Via protection (tenting, plugging, filling, capping)
- Statement: The editor shall record IPC-4761 via protection (tented, covered, plugged, filled, capped) per side and output it to fabrication data.
- Detail: KiCad padstack covering, plugging, filling and capping flags plus tenting modes; Altium IPC-4761 via types; Allegro via attributes. Allegro's level of support is unverified.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: `third_party/kicad/pcbnew/padstack.h`, `third_party/kicad/pcbnew/pcb_track.h`

### Via-in-pad
- Statement: The editor shall allow vias to be placed inside SMD pads where rules permit and flag them for fill or cap.
- Detail: Supported by all tools via rules (Altium SMD rules, KiCad DRC allows same-net via in pad, Allegro via-at-SMD settings).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_kicad_iface.cpp; [AIR]

### Free (stitching) vias assigned to zone nets
- Statement: The editor shall allow free-standing vias to be placed and automatically take the net of the zone they sit in.
- Detail: KiCad stand-alone vias bind to the zone net (findStitchedZoneNet); Altium free vias; Allegro free via with net assignment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/tools/drawing_tool.cpp`

### Area via stitching
- Statement: The editor shall fill a selected area or zone with a grid of stitching vias of a chosen net at a set pitch, honouring clearances.
- Detail: Altium Tools » Via Stitching/Shielding » Add Stitching to Net; Allegro Place » Via Arrays » Matrix (Allegro PCB Designer tier and above, not OrCAD licences per user reports); KiCad only via the array tool on a single via.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

### Via fencing / shielding along routes
- Statement: The editor shall place rows of ground vias alongside a selected route or net at a set offset and pitch.
- Detail: Altium Add Shielding to Net; Allegro Via Arrays "Parallel" along clines; KiCad has no via fence tool.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

### Via arrays
- Statement: The editor shall place rectangular or circular arrays of vias in one operation.
- Detail: KiCad Create Array on vias; Allegro Via Arrays (Matrix, Boundary, Parallel); Altium via stitching to a region or array paste.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/tools/array_tool.h`; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

### Via structures (via plus return vias as one object)
- Statement: The editor should support reusable via structures (a signal via or via pair plus return-path vias, tracks and anti-pad voids) that the router places as one unit on layer change.
- Detail: Allegro via structures with return-path via patterns (In Line, Equidistant, Offset, Diamond, Rectangular) and grouped voiding; also usable as the via in physical constraints. No direct equivalent in KiCad or Altium.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

### Via stitching groups
- Statement: The editor should group stitching or shielding vias so they can be selected, edited and removed together.
- Detail: Altium stitching unions (VSn); Allegro via groups. KiCad has groups but no stitching-specific grouping.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding

### Via count limits
- Statement: The editor shall enforce maximum via count rules per net or class during routing and in DRC.
- Detail: KiCad VIA_COUNT_CONSTRAINT; Altium Max Via Count rule; Allegro max via count in Constraint Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/drc/drc_rule.h`; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

### Remove redundant or unconnected vias and pads
- Statement: The editor shall remove vias connected on only one layer, and optionally strip unused inner-layer via and pad annulars.
- Detail: KiCad "Delete vias connected on only one layer" and "Remove unused pads"; Altium Tools » Remove Unused Pad Shapes; Allegro unused pad suppression.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (removeUnusedPads); https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

## Copper pours, zones and planes

### Polygon copper pours
- Statement: The editor shall create copper pours from a polygon outline on one or more layers and assign them a net, filling around other-net copper with clearance.
- Detail: KiCad zones; Altium Polygon Pour; Allegro dynamic shapes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zone_filler.cpp`; https://altium.com/documentation/node/312655/printable/print; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

### Pour priority and order
- Statement: The editor shall let the user set a fill priority for overlapping pours and manage the order from a list.
- Detail: KiCad zone priority raise/lower/top/bottom and Zone Manager; Altium Polygon Pour Manager pour order; Allegro shape priority by void rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (zonePriorityRaise, zonesManager); https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD

### Thermal relief connection styles
- Statement: The editor shall connect pads to pours with a selectable style (solid, thermal relief, none, or thermal for PTH only), with configurable spoke width, count, angle and gap, overridable per pad, footprint, zone or rule.
- Detail: KiCad ZONE_CONNECTION (thermal, solid, none, PTH-only), spoke width/angle per padstack, minimum resolved spokes; Altium Polygon Connect Style rule; Allegro Thermal Relief Connects (orthogonal, diagonal, full contact, 8-way) per pin and via type.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zones.h`, `third_party/kicad/pcbnew/padstack.h`, `third_party/kicad/include/board_design_settings.h`; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50860/thermal-relief-connects-settings

### Starved thermal check
- Statement: The editor shall flag pad connections where fewer than a minimum number of thermal spokes actually connect.
- Detail: KiCad minimum resolved spokes DRC; Allegro thermal connection checks; Altium polygon connect rule reports.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/include/board_design_settings.h` (DEFAULT_MINRESOLVEDSPOKES)

### Island (dead copper) removal
- Statement: The editor shall remove isolated pour islands not connected to the pour net, with modes always, never, or below an area threshold.
- Detail: KiCad ISLAND_REMOVAL_MODE ALWAYS/NEVER/AREA; Altium Remove Dead Copper; Allegro Shape » Delete Islands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zone_settings.h`; https://altium.com/documentation/node/312655/printable/print

### Minimum copper width (neck removal)
- Statement: The editor shall remove pour regions narrower than a minimum width.
- Detail: KiCad zone minimum width; Altium Remove Necks When Copper Width Less Than; Allegro minimum aperture gap in Void Controls.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zone.h` (GetMinThickness); https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/62814/shape-won-t-connect-to-pad

### Hatched fills
- Statement: The editor shall offer hatched (cross-hatch) pour fills with configurable line width, gap, orientation and offset, as well as solid fills.
- Detail: KiCad hatch fill with width, gap, orientation, smoothing and per-layer hatch offset; Altium Hatched polygons; Allegro crosshatch shapes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/zone_settings.h` (HATCH_PATTERN), `third_party/kicad/pcbnew/dialogs/panel_zone_properties_base.cpp`

### Pour corner smoothing
- Statement: The editor should chamfer or fillet pour outline corners by a set amount.
- Detail: KiCad zone corner smoothing (chamfer/fillet, radius); Altium arc approximation; Allegro shape smoothing (unverified).
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: `third_party/kicad/pcbnew/dialogs/panel_zone_properties_base.cpp`

### Fill on demand vs live (dynamic) fill
- Statement: The editor shall support both automatic refill of affected pours after edits and explicit fill-all or fill-selected commands, with an option to unfill or shelve pours.
- Detail: KiCad zoneFill, zoneFillAll, zoneFillDirty, zoneUnfill and an auto-refill option; Altium Repour (Modified, Selected, Violating), Shelve, Repour after edit; Allegro dynamic shape fill modes (Smooth, Rough, Disabled).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (ZoneFiller.*); https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

### Fill performance on large boards
- Statement: The editor shall fill all pours on a large multilayer board quickly enough for interactive use, using multithreading and incremental refill of changed regions only.
- Detail: KiCad multithreaded zone filler with dirty-zone refill; Allegro "Rough" fast fill mode for editing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zone_filler.cpp`

### Pour cut-outs and keepouts
- Statement: The editor shall support cut-outs inside pours and keepout or rule areas that exclude copper, tracks, vias or pads per layer.
- Detail: KiCad zoneCutout and rule areas; Altium Polygon Pour Cutout and keepouts; Allegro shape voids and route keepouts.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (zoneCutout)

### Pour outline editing, merge and duplicate
- Statement: The editor shall allow pour outlines to be edited by vertex, merged, duplicated to other layers, and created from selected graphics.
- Detail: KiCad zoneMerge, zoneDuplicate, similarZone, convertToZone; Altium polygon vertex editing and Polygon Actions; Allegro Shape » Merge/Edit Boundary.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (zoneMerge, zoneDuplicate, convertToZone)

### Split planes
- Statement: The editor shall support splitting a plane layer into regions of different nets with a defined split gap.
- Detail: Altium split planes on plane layers; Allegro Edit » Split Plane; KiCad uses multiple zones on one layer with priorities (no dedicated split-plane object).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] zone_filler.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

### Negative planes
- Statement: The editor could support negative plane layers whose artwork is generated from anti-pads and thermals.
- Detail: Altium internal plane layers (negative); Allegro negative planes using padstack thermal and anti-pad geometry; KiCad has no negative planes.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/17286/help-with-thermal-reliefs/1244195

### Named pours usable in rules
- Statement: The editor shall allow pours to be named and referenced in design rules.
- Detail: KiCad zone name used in DRC rules; Altium polygon names in rule queries; Allegro shape properties.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/dialogs/panel_zone_properties_base.cpp`

### Pour display modes
- Statement: The editor shall offer display modes for pours: filled, outline only, and hidden, with selectable outline hatch styles.
- Detail: KiCad zoneDisplayEnable/Disable/Outlines; Altium polygon display options; Allegro shape fill display.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (zoneDisplay*)

### Copper thieving / balancing
- Statement: The editor should generate non-functional copper thieving patterns (dots, squares or lines) in empty areas within boundaries and clearances, to balance copper for plating.
- Detail: Allegro Manufacture » Thieving (circle, rectangle, line); KiCad has none; Altium native support unverified (usually done with hatched polygons).
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-39-s-good-about-allegro-pcb-editor-thieving-16-6-has-several-new-enhancements

### Copper area / balance report
- Statement: The editor could report copper coverage per layer to support stackup balance.
- Detail: Allegro thieving and density analysis; others via scripts. Unverified for most tools.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: none verified

### Shape degassing
- Statement: The editor could add degassing voids to large solid copper areas.
- Detail: Allegro shape degassing (Manufacturing Option; not confirmed in public docs for this survey).
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: none verified

### Same-net copper merge and connectivity
- Statement: The editor shall treat overlapping same-net pours, tracks and pads as connected for connectivity and DRC, and pour over same-net tracks.
- Detail: Universal behaviour (KiCad connectivity, Altium "Pour Over Same Net Polygons Only", Allegro dynamic shapes).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/zone_filler.cpp`

## Autorouting

### Built-in autorouter
- Statement: The editor should include a batch autorouter that routes all or selected unrouted connections under the design rules.
- Detail: Altium Situs autorouter; Allegro PCB Router (Routing Option) with batch strategies, DFM passes and test-point insertion; Allegro X AI routing; KiCad has sequential "Attempt Finish Selected (Autoroute)" only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (InteractiveRouter.Autoroute); [ABR]; https://www.ema-eda.com/ema-resources/product-guide/x-ai/setup-required-design-inputs-routing/

### SPECCTRA DSN/SES exchange
- Statement: The editor shall export the board to SPECCTRA DSN and import routed SES sessions so that external autorouters can be used.
- Detail: KiCad specctra_export/specctra_import; Allegro PCB Router is SPECCTRA-based (native); Altium SPECCTRA support unverified.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/specctra_import_export/`; [ABR]

### Route-by-selection scopes
- Statement: The editor shall autoroute by scope: all, net, net class, connection, component, area/room, or selection.
- Detail: Altium Situs Route » Auto Route (All, Net, Net Class, Connection, Area, Room, Component); Allegro Auto-route » Route selected; KiCad selection-based.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AIR]; [ABR]

### Autorouter strategies and passes
- Statement: The editor could let the user configure autorouting passes (fanout, memory, main route, clean, spread, miter).
- Detail: Altium routing strategies; Allegro PCB Router routing strategy control and DFM passes.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: [ABR]

### Protect pre-routed tracks
- Statement: The editor shall let tracks and vias be locked so that the autorouter, shove and cleanup never modify them.
- Detail: KiCad locked items, which the router treats as fixed; Altium Lock Pre-routes; Allegro fixed property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_kicad_iface.cpp

### High-speed-aware autorouting
- Statement: The editor could autoroute differential pairs, length-matched groups and layer-set constraints.
- Detail: Allegro PCB Router high-speed rules (diff pairs, net scheduling, timing, crosstalk, layer sets); Altium Situs honours diff pair rules.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: [ABR]

### Autorouter progress and abort
- Statement: The editor shall show progress during automated routing, allow it to be aborted, and allow the whole result to be undone in one step.
- Detail: KiCad time-limited routing (time_limit.cpp); Altium Messages panel; Allegro router progress.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] time_limit.cpp

## Net-aware display and navigation

### Net classes drive routing
- Statement: The router shall take width, clearance, via and differential pair values from the net class of the routed net and from rules that target net classes.
- Detail: KiCad net classes and assignNetclass; Altium net classes in rule scopes; Allegro Constraint Manager physical and spacing CSets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pns_sizes_settings.cpp, pcb_actions.cpp (assignNetclass)

### Net and net class colours
- Statement: The editor shall assign display colours to nets and net classes and apply them to tracks, pads, zones and ratsnest lines, independent of layer colour.
- Detail: KiCad net colour mode (netColorMode); Altium net colour override (F5); Allegro custom net and cline colouring.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (netColorMode)

### Net highlighting
- Statement: The editor shall highlight a net (or several nets) and dim others, with a toggle to the last highlighted net.
- Detail: KiCad highlightNet and toggleLastNetHighlight; Altium net highlight in the PCB panel; Allegro Assign Color/highlight.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (highlightNet)

### Ratsnest show/hide per net or class
- Statement: The editor shall show or hide ratsnest lines globally, per net and per net class.
- Detail: KiCad showRatsnest, hideNet/showNet; Altium connection show/hide per net/class; Allegro rats show/hide.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (hideNet, showNet, showRatsnest)

### Ratsnest optimisation and curved display
- Statement: The editor shall compute ratsnest as a minimum spanning tree to the nearest connectable copper, updated dynamically while moving items, with an optional curved line display.
- Detail: KiCad ratsnest MST, dynamic ratsnest while moving, curved mode (ratsnestLineMode), per-layer mode (ratsnestModeCycle); Altium connection lines; Allegro rats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (ratsnestLineMode, ratsnestModeCycle, localRatsnestTool)

### Local ratsnest
- Statement: The editor should show ratsnest only for a selected footprint or pad.
- Detail: KiCad localRatsnestTool; Altium show connections of component; Allegro rats per component.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (localRatsnestTool)

### Unrouted net navigation and status
- Statement: The editor shall list unrouted connections with a count, let the user step to the next unrouted connection, and select all unconnected items.
- Detail: KiCad SelectUnconnected and Net Inspector; Altium PCB panel and Connections; Allegro Unrouted Nets report and status.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (SelectUnconnected, showNetInspector)

### Net inspector with routed statistics
- Statement: The editor shall provide a net browser listing per-net routed length, delay, via count, pad count and unrouted count, sortable and filterable, cross-probing to the canvas.
- Detail: KiCad Net Inspector; Altium PCB panel Nets/xSignals mode; Allegro Constraint Manager worksheets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KR] pcb_actions.cpp (showNetInspector); https://www.altium.com/documentation/altium-designer/managing-xsignals

### Single-layer and dim display while routing
- Statement: The editor shall offer single-layer, active-layer-highlight and dim-others display modes and track/via outline modes to aid routing.
- Detail: KiCad layer alpha and high-contrast mode, trackDisplayMode/viaDisplayMode; Altium Single Layer Mode (Shift+S) and Dim/Mask; Allegro visibility controls.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KR] pcb_actions.cpp (trackDisplayMode, layerAlphaInc); [AIR]

### Net names on tracks and pads
- Statement: The editor shall display net names on tracks and pads, scaled with zoom.
- Detail: KiCad net names on tracks and pads; Altium net name display; Allegro net name labels.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AIR]

## High-speed routing helpers

### Impedance-controlled width per layer
- Statement: The editor shall compute track width (and differential gap) for a target impedance per layer from the stackup, and have the router use it.
- Detail: KiCad 10 tuning profiles calculate width and diff-pair gap from target impedance, reference layers and dielectric data; Altium Impedance Profiles in the Layer Stack Manager drive Width and Differential Pair rules; Allegro 24.1 impedance-based rules (secondhand report).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: `third_party/kicad/pcbnew/dialogs/panel_setup_tuning_profile_info.cpp`; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path

### Reference plane awareness
- Statement: The editor shall know each signal layer's reference planes from the stackup and use them in impedance, delay and return-path calculations.
- Detail: KiCad tuning profile top/bottom reference layers; Altium impedance profile reference layers; Allegro return-path reference nets and layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: `third_party/kicad/pcbnew/dialogs/panel_setup_tuning_profile_info.cpp`; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path

### Return-path continuity check
- Statement: The editor shall check that routes over a reference plane have a continuous return path and flag plane gaps, splits or voids crossed by the route.
- Detail: Altium High Speed » Return Path rule (minimum gap to return path); Allegro return path DRC with reference nets and layers; KiCad has none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

### Return vias at layer transitions
- Statement: The editor should prompt for or automatically add ground return vias (or stitching capacitors) near signal vias when a route changes reference plane.
- Detail: Allegro via structures with return-path vias; no automatic equivalent found in Altium or KiCad.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/ema-resources/blog/allegro-x-high-speed-routing-best-practices-emd/; https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias

### Layer restrictions per net class
- Statement: The router shall restrict nets or net classes to permitted routing layers (layer sets).
- Detail: KiCad custom rules with layer conditions; Altium Routing Layers rule; Allegro allowed layer sets in Constraint Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AIR]; [ABR]

### Parallel segment / crosstalk spacing
- Statement: The editor should enforce parallel-length-dependent spacing between nets during routing and in DRC.
- Detail: Altium Parallel Segment rule; Allegro parallelism constraints and crosstalk; KiCad custom rule spacing only (no parallel-length limit).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [ABR]

### Real-time timing visualisation on canvas
- Statement: The editor could colour routes on the canvas by timing slack or skew status against their constraints.
- Detail: Allegro Timing Vision; Altium colour-coded length in panels only.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html

### Anti-pad / via voiding control for high-speed vias
- Statement: The editor should let high-speed vias carry enlarged anti-pads (including oblong or pair-shared voids) on plane layers, overriding the default clearance.
- Detail: Allegro via structure grouped voiding and anti-pad padstack definitions; KiCad per-layer padstack clearance; Altium per-layer via plane clearance.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58361/how-to-reduce-drc-for-high-speed-transition-via-anti-pad
