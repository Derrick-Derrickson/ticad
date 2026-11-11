# Routing and copper

## Routing modes and geometry

### Interactive single-track routing
- ID: REQ_RTE_001
- Statement: ticad shall route a track from a pad, via, track end or ratsnest line to the cursor, with a live preview checked against the design rules.
- Detail: KiCad "Route Single Track" (pcbnew.InteractiveRouter.SingleTrack, PNS router); Altium Route » Interactive Routing; Allegro/OrCAD "Add Connect"; Presto route command.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/router_tool.cpp; kicad:pcbnew/router/pns_line_placer.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/
- Was: SRV_RTE_001

### Obstacle-ignoring routing mode
- ID: REQ_RTE_002
- Statement: ticad shall provide a routing mode that ignores obstacles, places the track as drawn and visibly marks every clearance violation it creates.
- Detail: KiCad "Highlight collisions" (RM_MarkObstacles) with an optional "allow DRC violations" setting; Altium "Ignore Obstacles"; Allegro add-connect with DRC markers left in place.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_002

### Walkaround routing mode
- ID: REQ_RTE_003
- Statement: ticad shall provide a routing mode in which the new track routes around existing obstacles without moving them and stops where no legal path exists.
- Detail: KiCad "Walk around" (RM_Walkaround, pns_walkaround.cpp); Altium "Walkaround"; Allegro "hug-only" style behaviour.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_walkaround.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_003

### Push-and-shove routing mode
- ID: REQ_RTE_004
- Statement: ticad shall provide a routing mode in which the new track pushes existing tracks of other nets aside while keeping every pushed item free of design rule violations.
- Detail: KiCad "Shove" (pns_shove.cpp); Altium "Push"; Allegro "shove-preferred" real-time shape-based shove; Presto "Shove" mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_shove.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/
- Was: SRV_RTE_004

### Via shoving option
- ID: REQ_RTE_005
- Statement: ticad shall let the user choose whether the push-and-shove routing mode also moves vias.
- Detail: KiCad "shove vias" option (ShoveVias); Altium "Allow Via Pushing"; Presto "Shove" mode with optional via shove.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/
- Was: SRV_RTE_004

### Hug-and-push routing mode
- ID: REQ_RTE_006
- Statement: ticad shall provide a routing mode that hugs existing copper at minimum clearance and pushes obstacles only where hugging cannot complete the route.
- Detail: Altium "Hug & Push"; Allegro "hug-preferred" and "hug-only"; Presto "Hug". KiCad's walkaround hugs obstacles (WalkaroundHugLengthThreshold) but has no separate hug-then-push mode.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/
- Was: SRV_RTE_005

### Stop-at-first-obstacle routing mode
- ID: REQ_RTE_007
- Statement: ticad shall provide a routing mode that stops the route at the last legal point before the first obstacle.
- Detail: Altium "Stop at First Obstacle". Others approximate this with walkaround that ends at the furthest legal point.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_006

### Routing mode cycling
- ID: REQ_RTE_008
- Statement: ticad shall let the user switch the routing conflict mode with one shortcut while a route is in progress.
- Detail: KiCad CycleRouterMode; Altium Shift+R.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_007

### 45-degree corner style
- ID: REQ_RTE_009
- Statement: ticad shall constrain routed segments to multiples of 45 degrees by default.
- Detail: KiCad DIRECTION_45 with auto-posture; Altium Track 45; Allegro/Presto 45° line lock.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_008

### Corner posture toggle
- ID: REQ_RTE_010
- Statement: ticad shall let the user toggle the two-segment route preview between diagonal-first and straight-first posture.
- Detail: KiCad posture switching ("/" key); Altium Spacebar toggle.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_008

### Mouse-trail posture inference
- ID: REQ_RTE_011
- Statement: ticad shall infer the intended corner posture from the cursor trail, so that the route preview follows the user's movement without manual posture toggling.
- Detail: KiCad mouse trail tracer and auto-posture; Altium look-ahead segment. Allegro equivalent unknown.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/router/pns_mouse_trail_tracer.cpp
- Was: SRV_RTE_024

### 90-degree corner style
- ID: REQ_RTE_012
- Statement: ticad shall offer an orthogonal-only corner style for routing.
- Detail: Altium Track 90; Allegro line lock 90; KiCad CORNER_MODE includes orthogonal 90° modes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:libs/kimath/include/geometry/direction45.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_009

### Any-angle routing
- ID: REQ_RTE_013
- Statement: ticad shall offer an any-angle routing style.
- Detail: KiCad free-angle mode (FreeAngleMode, DragFreeAngle); Altium "Any Angle"; Allegro any-angle shape-based routing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_010

### Arc corner styles while routing
- ID: REQ_RTE_014
- Statement: ticad shall offer routing corner styles that insert a true arc at each 45-degree or 90-degree bend.
- Detail: KiCad rounded 45/90 corner modes (PNS_ARC); Altium "Line 45 With Arc" and "Line 90 With Arc"; Allegro/Presto arc line lock.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_arc.cpp; kicad:libs/kimath/include/geometry/direction45.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_011

### Arc radius adjustment while routing
- ID: REQ_RTE_015
- Statement: ticad shall let the user adjust the arc radius of arc corners while routing.
- Detail: Altium radius set with the , and . keys.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_arc.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_011

### Net class values in routing
- ID: REQ_RTE_016
- Statement: ticad shall take track width, clearance, via size and differential pair values for a routed net from its net class and from the design rules that apply to it.
- Detail: KiCad "Use net class values" and assignNetclass; Altium Width constraint and net classes in rule scopes; Allegro Constraint Manager physical and spacing constraint sets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_sizes_settings.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_012, SRV_RTE_118

### Track width override while routing
- ID: REQ_RTE_017
- Statement: ticad shall let the user override the routed track width during routing from a predefined list or with a typed value.
- Detail: KiCad predefined sizes with trackWidthInc/Dec and autoTrackWidth; Altium key 3 to cycle and Shift+W for the Choose Width dialog; Allegro Options panel width.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/router/pns_sizes_settings.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_012

### Via size selection while routing
- ID: REQ_RTE_018
- Statement: ticad shall let the user choose the via size during routing from the sizes the design rules permit.
- Detail: KiCad viaSizeInc/Dec; Altium key 4 for size and Shift+V for the dialog, limited by Routing Via Style; Allegro via list from the physical constraint set.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/router/pns_sizes_settings.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_013

### Via type selection while routing
- ID: REQ_RTE_019
- Statement: ticad shall let the user choose the via type (through, blind, buried or micro) during routing from the types the design rules permit.
- Detail: KiCad hotkeys for blind/buried and micro vias; Altium key 6 or 8 for type; Allegro via list from the physical constraint set.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/router/pns_sizes_settings.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_013

### Layer change with automatic via
- ID: REQ_RTE_020
- Statement: ticad shall insert a via that complies with the design rules at the route head when the user issues a layer-change command during routing, and continue the route on the target layer.
- Detail: KiCad layer hotkeys and changeTrackLayerNext/Prev; Altium keypad +/-, Ctrl+Shift+Wheel and auto via; Allegro double-click/via-to-layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_014

### Layer pair presets
- ID: REQ_RTE_021
- Statement: ticad shall let the user define named layer pairs so that a via command toggles between the two layers of the active pair.
- Detail: KiCad layer pair presets (layerPairPresetCycle, SelectLayerPair); Allegro "Working layers" in Options; Altium layer sets plus drill-pair-based via types.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_015

## Route assistance

### Last segment undo while routing
- ID: REQ_RTE_022
- Statement: ticad shall let the user remove the last committed segment of the active route without leaving the routing tool.
- Detail: KiCad UndoLastSegment (Backspace); Altium Backspace; Allegro "Oops".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_016

### Route auto-completion
- ID: REQ_RTE_023
- Statement: ticad shall provide a command that completes the active route to its target pad automatically when a legal path exists.
- Detail: KiCad AttemptFinish and the "suggest finish" option; Altium Ctrl+click auto-complete; Allegro scribble/auto-interactive completion.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_routing_settings.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_017

### Route end snapping
- ID: REQ_RTE_024
- Statement: ticad shall snap the end of a route to the nearest unconnected pad or track of the same net.
- Detail: KiCad snap to pads and tracks; Altium object snapping; Allegro rat-to-nearest.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_018

### Remaining ratsnest from route head
- ID: REQ_RTE_025
- Statement: ticad shall show the remaining ratsnest line from the head of the route while the user routes.
- Detail: KiCad dynamic ratsnest; Altium connection line from the head.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_018

### Route start points
- ID: REQ_RTE_026
- Statement: ticad shall let the user start a route from a ratsnest line, from the middle or end of an existing track, or from free space on an unassigned net.
- Detail: Altium starts from a pad, connection line, object or free space; KiCad starts from pad, track or via, with ContinueFromEnd; Allegro add-connect from cline or rat.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_019

### Route selected connections
- ID: REQ_RTE_027
- Statement: ticad shall route every connection of a selected set of pad or ratsnest line objects in one command, one connection after another, applying the interactive router rules.
- Detail: KiCad "Route Selected" and "Attempt Finish Selected (Autoroute)" (Shift+F); Altium ActiveRoute; Allegro auto-interactive routing on selected nets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute
- Was: SRV_RTE_020

### Automatic loop removal
- ID: REQ_RTE_028
- Statement: ticad shall remove the redundant old copper when a new route duplicates an existing connection of the same net, unless the user has disabled loop removal for that net or for the whole board.
- Detail: KiCad "Remove redundant tracks" (RemoveLoops); Altium Automatic Loop Removal, per-net in the PCB panel, with options for loops containing vias and net antennas; Allegro "Replace etch".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_021

### Pad entry optimisation
- ID: REQ_RTE_029
- Statement: ticad shall optimise how tracks enter and leave a pad according to user-defined pad entry rules, covering centre-line entry, corner and side entry, and no acute entry angle.
- Detail: KiCad "Optimize pad connections" (SmartPads); Altium SMD Pad Entry and SMD To Corner rules plus the Pad Entry Stability slider; Allegro Gloss "Improve line entry into pads".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_022

### Live route optimisation
- ID: REQ_RTE_030
- Statement: ticad shall optimise the route being placed in real time by shortening it, removing unnecessary corners and smoothing it around obstacles, at a user-selected effort level.
- Detail: KiCad PNS optimizer with optimisation effort and "optimize entire dragged track"; Altium glossing Off/Weak/Strong (Ctrl+Shift+G) with separate routed and neighbour effort and hugging style 45/Mixed/Rounded.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_optimizer.cpp; kicad:pcbnew/router/pns_routing_settings.h; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_023

### Sketch routing
- ID: REQ_RTE_031
- Statement: ticad shall let the user sketch a freehand path for one or more connections and place legal tracks that follow it.
- Detail: Allegro "Scribble" mode; Altium ActiveRoute "Route Guide"; Altium "Follow" mode (Shift+F) traces existing contours.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://video.pcb.cadence.com/watch/9DAN8z4cJ4j6ZrEh4bxgTo; https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_025

### Contour routing
- ID: REQ_RTE_032
- Statement: ticad shall provide a routing mode that follows a board edge, flex outline or existing route at a set offset.
- Detail: Allegro "Contour" route and "hug-contour" for flex; Altium Follow mode.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_026

### Automatic neck-down through narrow gaps
- ID: REQ_RTE_033
- Statement: ticad shall reduce the track width automatically to the minimum the design rules permit where a route passes through a gap narrower than the preferred width.
- Detail: Altium Auto-shrinking (and area-based width via rooms); Allegro neck mode and neck constraints in Constraint Manager; KiCad applies rule-area width constraints but does not neck automatically during routing.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_027

### Net-tie aware routing
- ID: REQ_RTE_034
- Statement: ticad shall allow a route to enter a net-tie footprint from either of its nets without reporting a short.
- Detail: Altium routes from the net-tie pad or with Ignore Obstacles; KiCad net-tie pad groups are honoured by the router and DRC.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; kicad:pcbnew/router/pns_kicad_iface.cpp
- Was: SRV_RTE_032

### Pin swap during routing
- ID: REQ_RTE_035
- Statement: ticad shall let the router retarget a connection to an equivalent swappable pin to simplify routing.
- Detail: Altium Pin Swapping option; KiCad has swapPadNets and swapGateNets edit actions but not router-integrated swapping; Allegro pin/function swap.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_033

### Subnet jumper insertion
- ID: REQ_RTE_036
- Statement: ticad shall let the router insert a subnet jumper to complete a connection that cannot be routed directly.
- Detail: Altium Add Subnet Jumpers; KiCad has swapPadNets and swapGateNets edit actions but no jumper insertion; Allegro pin/function swap.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_033

## Rule-aware routing and feedback

### Region-dependent routing rules
- ID: REQ_RTE_037
- Statement: ticad shall apply width and clearance rules that depend on a rule area as the route crosses it.
- Detail: KiCad custom rules with insideArea() and rule areas; Altium TouchesRoom/InRoom scoped rules; Allegro Constraint Manager region rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_kicad_iface.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_028

### Layer restrictions per net class
- ID: REQ_RTE_038
- Statement: ticad shall restrict the routing of a net or net class to the copper layers permitted for it.
- Detail: KiCad custom rules with layer conditions; Altium Routing Layers rule; Allegro allowed layer sets in Constraint Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_132

### Via count enforcement while routing
- ID: REQ_RTE_039
- Statement: ticad shall stop the router from exceeding the maximum via count of a net or net class.
- Detail: KiCad VIA_COUNT_CONSTRAINT; Altium Max Via Count rule; Allegro max via count in Constraint Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_rule.h; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_089

### Parallel-length spacing while routing
- ID: REQ_RTE_040
- Statement: ticad shall enforce parallel-length-dependent spacing between nets during routing.
- Detail: Altium Parallel Segment rule; Allegro parallelism constraints and crosstalk; KiCad custom rule spacing only (no parallel-length limit).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_133

### Locked track and via protection
- ID: REQ_RTE_041
- Statement: ticad shall let the user lock tracks and vias so that the autorouter, the shove routing mode and the cleanup command never modify them.
- Detail: KiCad locked items, which the router treats as fixed; Altium Lock Pre-routes; Allegro fixed property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_kicad_iface.cpp
- Was: SRV_RTE_115

### Clearance boundary display while routing
- ID: REQ_RTE_042
- Statement: ticad shall display the clearance envelope of the routed track and of nearby obstacles while the user routes.
- Detail: KiCad shows clearance outlines for the track being routed; Altium Ctrl+W clearance boundaries; Allegro DRC display while routing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/router_preview_item.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_029

### Routing status readout
- ID: REQ_RTE_043
- Statement: ticad shall show a heads-up readout during routing with the net, layer, width, via, routing mode and routed or target length.
- Detail: KiCad router status view item; Altium Length Gauge (Shift+G) and net info in the Properties panel; Allegro heads-up timing-slack display.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/router_status_view_item.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_030

### Router settings panel
- ID: REQ_RTE_044
- Statement: ticad shall provide a single settings panel, available during routing, that exposes the router mode, via shoving, loop removal, pad optimisation, snapping and optimisation effort options.
- Detail: KiCad Interactive Router Settings (SettingsDialog); Altium Preferences » PCB Editor » Interactive Routing; Allegro design parameters Route/Slide tabs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/router/pns_routing_settings.h; https://altium.com/documentation/altium-designer/pcb-editor-interactive-routing-preferences
- Was: SRV_RTE_031

## Differential pair, multi-trace and fanout routing

### Differential pair definition
- ID: REQ_RTE_045
- Statement: ticad shall recognise a differential pair from net-name suffixes or from an explicit user definition.
- Detail: KiCad naming convention (for example _P/_N or +/-); Altium differential pair objects; Allegro Constraint Manager differential pairs, with auto-assign in OrCAD X 25.1.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_diff_pair.cpp; https://resources.pcb.cadence.com/orcad-x-251-release/auto-assign-differential-pairs-in-orcad-x-25-1
- Was: SRV_RTE_034

### Differential pair rule values
- ID: REQ_RTE_046
- Statement: ticad shall apply the width, gap and uncoupled-length values of a differential pair when routing it.
- Detail: KiCad net-class or custom rules for diff_pair_gap and diff_pair_uncoupled; Altium differential pair rules; Allegro Constraint Manager differential pair constraints.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_diff_pair.cpp
- Was: SRV_RTE_034

### Coupled differential pair routing
- ID: REQ_RTE_047
- Statement: ticad shall route both nets of a differential pair together at the rule gap, including through vias as a coupled via pair, in the shove and walkaround routing modes.
- Detail: KiCad "Route Differential Pair" (pns_diff_pair_placer.cpp); Altium Interactive Differential Pair Routing; Allegro/Presto diff pair add-connect.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_diff_pair_placer.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/
- Was: SRV_RTE_035

### Differential pair dimension override
- ID: REQ_RTE_048
- Statement: ticad shall let the user change the width, gap and via gap of a differential pair during routing within the limits of the design rules.
- Detail: KiCad DiffPairDialog (dialog_pns_diff_pair_dimensions); Altium Tab properties; Allegro Constraint Manager primary/neck gap.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_pns_diff_pair_dimensions.cpp
- Was: SRV_RTE_036

### Single-leg routing within a pair
- ID: REQ_RTE_049
- Statement: ticad shall let the user route or edit one leg of a differential pair independently of the other leg, for breakout or skew fixes.
- Detail: Presto "Diff Pair Single Trace Mode (Alt)"; KiCad routes a single leg with the single-track router; Altium routes the net alone.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/59528/adjust-timing-requirements-of-nets-with-delay-tune-in-orcad-x-presto
- Was: SRV_RTE_037

### Uncoupled length readout
- ID: REQ_RTE_050
- Statement: ticad shall show the uncoupled length of a differential pair while the user routes or edits one of its legs.
- Detail: Described for Presto single trace mode; the other tools report uncoupled length through their rule checks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/59528/adjust-timing-requirements-of-nets-with-delay-tune-in-orcad-x-presto
- Was: SRV_RTE_037

### Coupled drag of differential pairs
- ID: REQ_RTE_051
- Statement: ticad shall keep the two legs of a differential pair coupled when the user drags their segments or vias.
- Detail: KiCad drag of diff pair segments; Altium "Keep Coupled" drag option; Allegro slide keeps pairs together.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_dragger.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_038

### Multi-trace bus routing
- ID: REQ_RTE_052
- Statement: ticad shall route two or more selected connections simultaneously as a bus at a user-defined track-to-track spacing.
- Detail: Altium Interactive Multi-Routing with bus spacing (B, Shift+B); Allegro "Multi-Line Routing" with hug-contour option; KiCad has no multi-trace router (only multi-track drag).
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_039

### Interactive fanout
- ID: REQ_RTE_053
- Statement: ticad shall generate a fanout, being a short stub plus a via, for a selected component, net or pad according to user-defined direction, via and pattern rules.
- Detail: Altium Route » Fanout (All, Power Plane Nets, Signal Nets, Net, Connection, Component, Selected Components, Pad, Room) with Fanout Control rules (inline, staggered, BGA options); Allegro "Create Fanout" and Allegro PCB Router fanout; KiCad has no fanout command.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_041

### BGA escape routing
- ID: REQ_RTE_054
- Statement: ticad shall generate escape routes from the pads of a dense BGA footprint to the footprint perimeter on user-chosen layers, respecting differential pairs and via rules.
- Detail: Altium Fanout options "Escape Routes", "Blind Vias", "Diff Pair escape first"; Allegro AiBT (Auto-interactive Breakout Technology), which plans breakout at both ends of a bundle.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_042

### Bundle and flow planning
- ID: REQ_RTE_055
- Statement: ticad shall provide planning of routing bundles, being abstract flows of nets through channels, that a route engine then converts into tracks.
- Detail: Allegro Global Route Environment and interconnect flow planning (Design Planning Option); Altium ActiveRoute route guides.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute
- Was: SRV_RTE_043

## Length and delay tuning

### Single-track length tuning
- ID: REQ_RTE_056
- Statement: ticad shall add meander patterns interactively to a routed single track until its length reaches a target length.
- Detail: KiCad "Tune length of a single track" (generator object PCB_TUNING_PATTERN); Altium Interactive Length Tuning; Allegro/Presto "Delay Tune".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_meander_placer.cpp; kicad:pcbnew/generators/pcb_tuning_pattern.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
- Was: SRV_RTE_046

### Differential pair length tuning
- ID: REQ_RTE_057
- Statement: ticad shall tune the length of a differential pair with coupled meanders on both legs.
- Detail: KiCad TuneDiffPair (pns_dp_meander_placer.cpp); Altium Interactive Diff Pair Length Tuning; Allegro delay tune on pairs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_dp_meander_placer.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_047

### Differential pair skew tuning
- ID: REQ_RTE_058
- Statement: ticad shall tune the intra-pair skew of a differential pair by adding compensation to the shorter leg, with both static (end-to-end) and dynamic (along-the-route) phase matching.
- Detail: KiCad TuneDiffPairSkew (pns_meander_skew_placer.cpp); Altium phase tuning with sawtooth patterns (static and dynamic, open beta); Allegro/Presto "Phase Tune" with bump pattern, lead length and bump compensation, plus AiPT.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_meander_skew_placer.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
- Was: SRV_RTE_048

### Meander pattern styles
- ID: REQ_RTE_059
- Statement: ticad shall offer accordion (serpentine), trombone and sawtooth tuning patterns.
- Detail: Altium Accordion, Trombone and Sawtooth; Presto Trombone, Sawtooth and Accordion ("eighteen" variants); KiCad offers accordion-style meanders only, with single-sided and centred options.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_meander.h; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
- Was: SRV_RTE_049

### Meander geometry parameters
- ID: REQ_RTE_060
- Statement: ticad shall let the user set the amplitude limits, spacing, corner style (chamfer, arc or 90-degree), corner radius and single-sided or centred placement of a tuning pattern while placing it.
- Detail: KiCad min/max amplitude, spacing, chamfer/fillet corner, radius %, single-sided; Altium Max Amplitude, Space, Miter, Single Side, styles Mitered Lines/Arcs/Rounded; Presto gap, Arc/45/90 corners, centring. The parameters are adjustable with shortcuts while placing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_tuning_pattern_properties_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
- Was: SRV_RTE_050

### Parametric tuning patterns
- ID: REQ_RTE_061
- Statement: ticad shall store each tuning pattern as a parametric object that the user can select, move, resize and re-parameterise.
- Detail: KiCad generator objects; Altium patterns with sleeves (move/resize/slide).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_051

### Tuning pattern regeneration
- ID: REQ_RTE_062
- Statement: ticad shall regenerate a tuning pattern when its underlying route changes.
- Detail: KiCad regenerateAllTuning; Altium patterns follow edits to the underlying route.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_051

### Tuning pattern explosion
- ID: REQ_RTE_063
- Statement: ticad shall convert a tuning pattern into plain tracks when the user requests it.
- Detail: Altium "Explode Length Tuning to Free Primitives"; KiCad generator objects can be removed from their generator.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_051

### Tuning targets from rules
- ID: REQ_RTE_064
- Statement: ticad shall take the target and tolerance of a tuning pattern from the applicable length, delay or matched-group design rule, with a user override.
- Detail: KiCad length/skew/delay DRC constraints with "Override custom rules"; Altium target from rules, from net, or manual; Allegro Constraint Manager propagation and relative delay.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/generators/pcb_tuning_pattern.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_052

### Tuning stop within tolerance
- ID: REQ_RTE_065
- Statement: ticad shall provide an option to stop adding meanders once the length is within the tolerance of the target.
- Detail: Altium "Clip to Target".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_052

### Automatic group tuning
- ID: REQ_RTE_066
- Statement: ticad shall tune a selected set of routed nets to their matched-group target automatically, shoving neighbouring tracks where required.
- Detail: Allegro AiDT (Auto-interactive Delay Tuning) with controlled shove; Altium Auto Length Tuning (Ctrl+Alt+T) and Tools » Equalize Net Lengths; KiCad tunes one pattern at a time.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_060

### Live length and delay gauge
- ID: REQ_RTE_067
- Statement: ticad shall display the current routed length or delay against the minimum, maximum, target and tolerance values, colour-coded, while the user routes or places a tuning pattern.
- Detail: Altium Length Tuning Gauge (Shift+G) and colour-coded PCB panel; Allegro Timing Vision, which colours traces on the canvas by slack; KiCad router status overlay and net inspector.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/router_status_view_item.cpp; kicad:pcbnew/router/pns_meander_placer.cpp; kicad:pcbnew/generators/pcb_tuning_pattern.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto; https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html
- Was: SRV_RTE_046, SRV_RTE_059

### Timing slack colouring on canvas
- ID: REQ_RTE_068
- Statement: ticad shall colour routes on the canvas by their timing slack or skew status against their design rules.
- Detail: Allegro Timing Vision; Altium colour-coded length in panels only.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html
- Was: SRV_RTE_134

## Length and delay rules

### Matched-length groups
- ID: REQ_RTE_069
- Statement: ticad shall provide matched groups of nets or differential pairs whose lengths or delays are held within a tolerance of the longest member or of a set target.
- Detail: Altium Matched Lengths rule (group, pair-to-pair, within pair); Allegro relative propagation delay match groups; KiCad skew constraint in custom rules (skew within a rule's scope, including SKEW_WITHIN_DIFF_PAIRS).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule.h; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_053

### Delay-based tuning
- ID: REQ_RTE_070
- Statement: ticad shall tune to propagation delay as well as to length, using a per-layer propagation velocity derived from the layer stack.
- Detail: KiCad 10 time-domain tuning profiles (TIME_DOMAIN, "Target Delay"); Altium Delay units in rules and xSignals; Allegro propagation delay constraints and Timing Vision.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://www.altium.com/documentation/altium-designer/managing-xsignals; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_054

### Via barrel length in length calculation
- ID: REQ_RTE_071
- Statement: ticad shall include the via barrel (z-axis) length or delay in routed length and delay calculations.
- Detail: Altium Signal Length includes via lengths; Allegro "Z-axis delay" setting; KiCad length/delay calculation includes via height from the layer stack.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/length_delay_calculation/length_delay_calculation.cpp; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_055

### Pad package length and delay
- ID: REQ_RTE_072
- Statement: ticad shall include a per-pad package length or delay in net length and delay totals.
- Detail: KiCad pad-to-die length and delay (SetPadToDieLength/Delay); Altium Pin Package Length and Propagation Delay on pads; Allegro pin delay.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pad.h; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/xsignals/pin-package-delay
- Was: SRV_RTE_056

### Extended net length computation
- ID: REQ_RTE_073
- Statement: ticad shall compute length and delay along a signal path that passes through series passive components.
- Detail: Altium xSignals (xSignals Wizard, PCB panel xSignals mode); Allegro Xnets via component signal models; KiCad 10 has no xNet concept.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/managing-xsignals; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_057

### Extended net design rules
- ID: REQ_RTE_074
- Statement: ticad shall apply length and delay design rules to a signal path that passes through series passive components.
- Detail: Altium xSignals carry length and matched-length rules; Allegro Xnets carry electrical constraints; KiCad 10 has no xNet concept.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/managing-xsignals; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_057

### Pin-pair length rules
- ID: REQ_RTE_075
- Statement: ticad shall provide length and delay design rules between a chosen pin pair of a multi-pin net.
- Detail: Allegro pin-pair propagation delay; Altium xSignal pin-to-pin; KiCad measures whole net only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/13860/how-to-specify-the-pin-pair-in-pro-delay-constraints; https://www.altium.com/documentation/altium-designer/managing-xsignals; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_057, SRV_RTE_058

### Pin-pair length tuning
- ID: REQ_RTE_076
- Statement: ticad shall tune the length or delay between a chosen pin pair of a multi-pin net.
- Detail: Allegro pin-pair delay tuning; Altium xSignal pin-to-pin tuning; KiCad tunes whole nets only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/13860/how-to-specify-the-pin-pair-in-pro-delay-constraints; https://www.altium.com/documentation/altium-designer/managing-xsignals; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_057, SRV_RTE_058

### Length and skew rule check
- ID: REQ_RTE_077
- Statement: ticad shall check the length, delay, skew and differential pair uncoupled-length design rules and report each violation against its tuning target.
- Detail: KiCad LENGTH_CONSTRAINT, SKEW_CONSTRAINT, DIFF_PAIR_MAX_UNCOUPLED; Altium Matched Lengths and Length rules; Allegro Constraint Manager electrical DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule.h; https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
- Was: SRV_RTE_061

## Track editing

### Track segment drag with shove
- ID: REQ_RTE_078
- Statement: ticad shall drag a track segment or corner while keeping attached segments at 45 or 90 degrees, shoving or walking around other copper according to the routing mode.
- Detail: KiCad interactive drag (pns_dragger.cpp, InlineDrag, smoothing dragged segments); Altium Interactive Sliding with conflict modes and Vertex Action Deform/Scale/Smooth; Allegro "Slide".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_dragger.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_062

### Free-angle drag
- ID: REQ_RTE_079
- Statement: ticad shall offer a drag mode that moves a track corner freely without enforcing 45-degree geometry.
- Detail: KiCad DragFreeAngle; Altium Ctrl-drag (move instead of slide); Allegro "Vertex" move.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_063

### Via drag with shove
- ID: REQ_RTE_080
- Statement: ticad shall drag a via while its attached tracks follow and other copper is shoved aside.
- Detail: KiCad via drag in the PNS dragger; Altium via dragging and Allow Via Pushing; Allegro slide of vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_dragger.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_064

### Multi-track drag
- ID: REQ_RTE_081
- Statement: ticad shall let the user drag two or more selected tracks together with shove.
- Detail: KiCad multi dragger (pns_multi_dragger.cpp); Altium drag of multiple selected tracks; Allegro slide of multiple clines.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_multi_dragger.cpp
- Was: SRV_RTE_040

### Component drag with attached routing
- ID: REQ_RTE_082
- Statement: ticad shall move a component while its connected tracks stay attached and the router re-legalises them.
- Detail: KiCad "Drag" of footprints (pns_component_dragger.cpp); Altium move with relevant routing (Shift+Tab) and Component Re-route; Allegro move with stretch etch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/router/pns_component_dragger.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_044

### Break track
- ID: REQ_RTE_083
- Statement: ticad shall split a track segment at a chosen point into two connected segments.
- Detail: KiCad BreakTrack; Altium "Break Track" / drag from segment centre; Allegro "Cut" / Split Via Stacks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_065

### Collinear segment merge
- ID: REQ_RTE_084
- Statement: ticad shall merge collinear connected segments of the same width and net into one segment.
- Detail: KiCad "Merge co-linear tracks" in Cleanup Tracks & Vias; Altium Merge Parallel and Gloss; Allegro Gloss line smoothing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp
- Was: SRV_RTE_066

### Batch optimisation of existing routes
- ID: REQ_RTE_085
- Statement: ticad shall re-optimise selected existing routes by shortening them, smoothing them and removing redundant corners and vias, without changing connectivity.
- Detail: Altium Gloss Selected (Ctrl+Alt+G) and Retrace Selected; Allegro Route » Gloss (line smoothing, via eliminate, centre lines between pads); KiCad optimises only during route and drag.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_067

### Corner fillet with arcs
- ID: REQ_RTE_086
- Statement: ticad shall convert selected track corners into tangent arcs of a user-set radius.
- Detail: KiCad "Fillet Tracks" (filletTracks) and convertToArc; Allegro Gloss "Convert corner to arc"; Altium arc hugging style and corner styles.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_069

### Arc to segment conversion
- ID: REQ_RTE_087
- Statement: ticad shall convert selected track arcs back into straight segments.
- Detail: KiCad convertToTracks; Allegro Gloss and Altium corner styles offer the inverse operations.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_069

### Bulk track and via property edit
- ID: REQ_RTE_088
- Statement: ticad shall change the width, via size, layer or net class values of tracks and vias in bulk, filtered by net, net class, layer or selection.
- Detail: KiCad Edit Track & Via Properties (editTracksAndVias); Altium PCB Inspector / Find Similar Objects; Allegro Change command with find filter.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_global_edit_tracks_and_vias_base.cpp
- Was: SRV_RTE_072

### Unroute commands
- ID: REQ_RTE_090
- Statement: ticad shall remove the routing of a selected segment, connection, net, component, room or the whole board.
- Detail: KiCad unrouteSelected and unrouteSegment; Altium Route » Unroute (All, Net, Connection, Component, Room) and Ctrl+Delete; Allegro Route » Unroute.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_074

### Select net copper
- ID: REQ_RTE_092
- Statement: ticad shall select all copper on a chosen net.
- Detail: KiCad SelectNet; Altium Ctrl+H; Allegro find by net.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_075

### Track centring between obstacles
- ID: REQ_RTE_093
- Statement: ticad shall centre a track between adjacent obstacles, such as between two pads, to balance clearance.
- Detail: Altium Trace Centering (open beta); Allegro Gloss "Centre lines between pads".
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_076

### Routing reuse across channels
- ID: REQ_RTE_094
- Statement: ticad shall replicate the routing of one channel or block onto other identical channels.
- Detail: KiCad multichannel tool (repeat layout including routing); Altium Copy Room Formats and multi-channel; Allegro placement replication including routing.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/multichannel_tool.cpp; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_045

## Track cleanup and teardrops

### Track and via cleanup
- ID: REQ_RTE_095
- Statement: ticad shall provide a cleanup command that removes redundant vias, dangling tracks, tracks lying inside a pad and tracks shorting different nets, filtered by net, net class, layer or selection.
- Detail: KiCad Cleanup Tracks & Vias dialog; Altium Clean Single Nets / Clean All Nets; Allegro Gloss via eliminate and dangling-line reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_068

### Cleanup preview list
- ID: REQ_RTE_096
- Statement: ticad shall list every item a cleanup command would remove before the user confirms it.
- Detail: KiCad Cleanup Tracks & Vias dialog preview list; Altium and Allegro report items as part of their cleanup commands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_068

### Single-layer via removal
- ID: REQ_RTE_097
- Statement: ticad shall remove vias that connect copper on only one layer.
- Detail: KiCad "Delete vias connected on only one layer"; Altium and Allegro cleanup commands remove unused vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops
- Was: SRV_RTE_090

### Teardrop generation
- ID: REQ_RTE_098
- Statement: ticad shall add teardrops at pad, via and track-width-change junctions with user-defined length, width, edge shape and size-ratio thresholds.
- Detail: KiCad teardrops (via/pad and track-to-track, curved edges, "Prefer zone connection", span two segments, global edit); Altium Tools » Teardrops with Force option; Allegro Route » Gloss » Fillet, dynamic fillets and "tapered trace"; Presto "Teardrops and Tapers".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/teardrop/teardrop.cpp; kicad:pcbnew/teardrop/teardrop_types.h; kicad:pcbnew/dialogs/panel_setup_teardrops_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops
- Was: SRV_RTE_070, SRV_RTE_071

### Teardrop removal
- ID: REQ_RTE_099
- Statement: ticad shall remove teardrops from selected items or from the whole board on user command.
- Detail: KiCad global teardrop edit; Altium Tools » Teardrops remove option; Allegro fillet removal.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/teardrop/teardrop.cpp; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops
- Was: SRV_RTE_070

### Teardrop automatic update
- ID: REQ_RTE_100
- Statement: ticad shall update teardrops automatically when routing changes.
- Detail: KiCad updates teardrops when tracks change; Altium Teardrops update on re-run; Allegro dynamic fillets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/teardrop/teardrop.cpp; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops
- Was: SRV_RTE_070

## Vias

### Through, blind, buried and micro vias
- ID: REQ_RTE_101
- Statement: ticad shall provide through, blind, buried and micro via types with start and end layers defined against the layer stack and the drill pairs.
- Detail: KiCad VIATYPE THROUGH/BLIND/BURIED/MICROVIA; Altium Via Types tab in the Layer Stack Manager; Allegro padstack-based via definitions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_track_types.h; https://www.altium.com/documentation/altium-designer/configuring-stackup-controlled-depth-drilling-back-drilling
- Was: SRV_RTE_077

### Stacked and staggered microvias
- ID: REQ_RTE_102
- Statement: ticad shall allow microvias to be stacked or staggered across build-up layers.
- Detail: Allegro HDI/Miniaturization Option; Altium via types with microvia rules; KiCad microvias with DRC but limited stack rules.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_078

### Microvia stack rule check
- ID: REQ_RTE_103
- Statement: ticad shall check the high-density interconnect rules for stacked and staggered microvias.
- Detail: Allegro HDI/Miniaturization Option; Altium microvia rules; KiCad DRC offers limited stack rules.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_078

### Per-layer via pad size
- ID: REQ_RTE_104
- Statement: ticad shall let the pad size of a via vary per copper layer.
- Detail: KiCad padstack modes; Altium via per-layer sizes; Allegro padstack per layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_RTE_079

### Unused inner-layer pad removal
- ID: REQ_RTE_105
- Statement: ticad shall remove the inner-layer pad and annular copper of a via or pad that is not connected on that layer, when the user enables the option.
- Detail: KiCad UNCONNECTED_LAYER_MODE (keep all / remove all / keep start-end) and "Remove unused pads"; Altium Tools » Remove Unused Pad Shapes; Allegro unused pad suppression.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops
- Was: SRV_RTE_079, SRV_RTE_090

### Back-drill display
- ID: REQ_RTE_107
- Statement: ticad shall display the back-drilled depth and remaining stub of each back-drilled via on the board.
- Detail: Allegro Backdrill Analysis with dynamic update; Altium Layer Stack Manager back drill display.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/update-blog-url-first-what-s-good-about-allegro-pcb-editor-backdrill-capability-new-capabilities-in-17-2
- Was: SRV_RTE_080

### Via protection output
- ID: REQ_RTE_111
- Statement: ticad shall write the via protection of each via side to the fabrication outputs.
- Detail: KiCad and Altium write via protection to fabrication data; Allegro's level of support is unverified.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/pcb_track.h
- Was: SRV_RTE_081

### Via-in-pad placement
- ID: REQ_RTE_112
- Statement: ticad shall allow a via to be placed inside an SMD pad where the design rules permit.
- Detail: All tools permit this through rules (Altium SMD rules, KiCad DRC allows same-net via in pad, Allegro via-at-SMD settings).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_kicad_iface.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_082

### Via-in-pad fill flagging
- ID: REQ_RTE_113
- Statement: ticad shall flag a via placed inside a pad for fill or cap.
- Detail: Altium and KiCad record via protection per via; Allegro via-at-SMD settings.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/pns_kicad_iface.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_082

### Free vias taking zone net
- ID: REQ_RTE_114
- Statement: ticad shall allow a free-standing via to be placed and take automatically the net of the zone it sits in.
- Detail: KiCad stand-alone vias bind to the zone net (findStitchedZoneNet); Altium free vias; Allegro free via with net assignment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/drawing_tool.cpp
- Was: SRV_RTE_083

### High-speed via structures
- ID: REQ_RTE_115
- Statement: ticad shall provide reusable via structures, being a signal via or via pair plus return-path vias, tracks and anti-pad voids, that the router places as one unit on a layer change.
- Detail: Allegro via structures with return-path via patterns (In Line, Equidistant, Offset, Diamond, Rectangular) and grouped voiding; also usable as the via in physical constraints. No direct equivalent in KiCad or Altium.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_087

### Via anti-pad override
- ID: REQ_RTE_116
- Statement: ticad shall let a via carry an anti-pad on plane layers larger than the default clearance, including oblong anti-pads and anti-pads shared by a via pair.
- Detail: Allegro via structure grouped voiding and anti-pad padstack definitions; KiCad per-layer padstack clearance; Altium per-layer via plane clearance.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58361/how-to-reduce-drc-for-high-speed-transition-via-anti-pad
- Was: SRV_RTE_135

## Via stitching and arrays

### Area via stitching
- ID: REQ_RTE_118
- Statement: ticad shall fill a selected area or zone with a grid of stitching vias of a chosen net at a set pitch, honouring clearances.
- Detail: Altium Tools » Via Stitching/Shielding » Add Stitching to Net; Allegro Place » Via Arrays » Matrix (Allegro PCB Designer tier and above, not OrCAD licences per user reports); KiCad only via the array tool on a single via.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor
- Was: SRV_RTE_084

### Via fencing along routes
- ID: REQ_RTE_119
- Statement: ticad shall place rows of ground vias alongside a selected route or net at a set offset and pitch.
- Detail: Altium Add Shielding to Net; Allegro Via Arrays "Parallel" along clines; KiCad has no via fence tool.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor
- Was: SRV_RTE_085

### Via arrays
- ID: REQ_RTE_120
- Statement: ticad shall place rectangular or circular arrays of vias in one operation.
- Detail: KiCad Create Array on vias; Allegro Via Arrays (Matrix, Boundary, Parallel); Altium via stitching to a region or array paste.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/array_tool.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor
- Was: SRV_RTE_086

### Stitching via groups
- ID: REQ_RTE_121
- Statement: ticad shall group stitching or shielding vias so that the user can select, edit and remove them together.
- Detail: Altium stitching unions (VSn); Allegro via groups. KiCad has groups but no stitching-specific grouping.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding
- Was: SRV_RTE_088

## Copper zone creation and editing

### Polygon zone creation
- ID: REQ_RTE_122
- Statement: ticad shall create a zone from a polygon outline on one or more layers with an assigned net, and fill it around other-net copper at the design rule clearance.
- Detail: KiCad zones; Altium Polygon Pour; Allegro dynamic shapes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone_filler.cpp; https://altium.com/documentation/node/312655/printable/print; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes
- Was: SRV_RTE_091

### Zone fill priority
- ID: REQ_RTE_123
- Statement: ticad shall let the user set the fill priority of overlapping zones and manage their order from a list.
- Detail: KiCad zone priority raise/lower/top/bottom and Zone Manager; Altium Polygon Pour Manager pour order; Allegro shape priority by void rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD
- Was: SRV_RTE_092

### Zone cut-outs
- ID: REQ_RTE_124
- Statement: ticad shall let the user cut out areas inside a zone, per layer.
- Detail: KiCad zoneCutout; Altium Polygon Pour Cutout; Allegro shape voids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_101

### Copper-excluding rule areas
- ID: REQ_RTE_125
- Statement: ticad shall let the user define a rule area that excludes copper fill, tracks, vias or pad objects on selected layers.
- Detail: KiCad rule areas; Altium keepouts; Allegro route keepouts.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_101

### Zone outline vertex editing
- ID: REQ_RTE_126
- Statement: ticad shall let the user edit the outline of a zone vertex by vertex.
- Detail: KiCad zone outline editing; Altium polygon vertex editing; Allegro Shape » Edit Boundary.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_102

### Zone merge
- ID: REQ_RTE_127
- Statement: ticad shall merge overlapping zones of the same net into one zone.
- Detail: KiCad zoneMerge; Altium Polygon Actions; Allegro Shape » Merge.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_102

### Zone duplication to other layers
- ID: REQ_RTE_128
- Statement: ticad shall duplicate a zone onto other layers.
- Detail: KiCad zoneDuplicate and similarZone; Altium Polygon Actions; Allegro shape copy.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_102

### Zone creation from graphics
- ID: REQ_RTE_129
- Statement: ticad shall create a zone from selected graphic shapes.
- Detail: KiCad convertToZone; Altium polygon from selected primitives; Allegro shape from boundary.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_102

### Named zones usable in design rules
- ID: REQ_RTE_130
- Statement: ticad shall let the user name a zone and reference the name in design rules.
- Detail: KiCad zone name used in DRC rules; Altium polygon names in rule queries; Allegro shape properties.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_zone_properties_base.cpp
- Was: SRV_RTE_105

### Zone display modes
- ID: REQ_RTE_131
- Statement: ticad shall offer filled, outline-only and hidden display modes for zones, with selectable outline hatch styles.
- Detail: KiCad zoneDisplayEnable/Disable/Outlines; Altium polygon display options; Allegro shape fill display.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_106

### Zone outline corner smoothing
- ID: REQ_RTE_132
- Statement: ticad shall chamfer or fillet the corners of a zone outline by a set amount.
- Detail: KiCad zone corner smoothing (chamfer/fillet, radius); Altium arc approximation; Allegro shape smoothing (unverified).
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/dialogs/panel_zone_properties_base.cpp
- Was: SRV_RTE_098

### Split planes
- ID: REQ_RTE_133
- Statement: ticad shall split a plane layer into regions of different nets separated by a defined split gap.
- Detail: Altium split planes on plane layers; Allegro Edit » Split Plane; KiCad uses multiple zones on one layer with priorities (no dedicated split-plane object).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/zone_filler.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes
- Was: SRV_RTE_103

### Negative plane layers
- ID: REQ_RTE_134
- Statement: ticad shall provide negative plane layers whose artwork is generated from anti-pads and thermals.
- Detail: Altium internal plane layers (negative); Allegro negative planes using padstack thermal and anti-pad geometry; KiCad has no negative planes.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/17286/help-with-thermal-reliefs/1244195
- Was: SRV_RTE_104

### Same-net copper connectivity
- ID: REQ_RTE_135
- Statement: ticad shall treat overlapping same-net zones, tracks and pad copper as connected for connectivity and for DRC.
- Detail: Universal behaviour (KiCad connectivity, Altium "Pour Over Same Net Polygons Only", Allegro dynamic shapes).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone_filler.cpp
- Was: SRV_RTE_110

### Zone fill over same-net tracks
- ID: REQ_RTE_136
- Statement: ticad shall fill a zone over the same-net tracks it covers.
- Detail: Altium "Pour Over Same Net Polygons Only" and pour-over options; KiCad and Allegro fill over same-net copper.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone_filler.cpp
- Was: SRV_RTE_110

## Copper zone fill and connection

### Thermal relief connection styles
- ID: REQ_RTE_137
- Statement: ticad shall connect a pad to a zone with a user-selected style of solid, thermal relief, none, or thermal relief for through-hole pad connections only.
- Detail: KiCad ZONE_CONNECTION (thermal, solid, none, PTH-only); Altium Polygon Connect Style rule; Allegro Thermal Relief Connects (orthogonal, diagonal, full contact, 8-way) per pin and via type.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zones.h; kicad:pcbnew/padstack.h; kicad:include/board_design_settings.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50860/thermal-relief-connects-settings
- Was: SRV_RTE_093

### Thermal spoke geometry
- ID: REQ_RTE_138
- Statement: ticad shall let the user set the spoke width, spoke count, spoke angle and gap of thermal relief connections.
- Detail: KiCad spoke width and angle per padstack, minimum resolved spokes; Altium Polygon Connect Style rule; Allegro Thermal Relief Connects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zones.h; kicad:pcbnew/padstack.h; kicad:include/board_design_settings.h
- Was: SRV_RTE_093

### Zone connection overrides
- ID: REQ_RTE_139
- Statement: ticad shall let the user override the zone connection style per pad, footprint, zone or design rule.
- Detail: KiCad overrides at pad, footprint, zone and custom rule level; Altium Polygon Connect Style rule scopes; Allegro per pin and via type.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zones.h; kicad:include/board_design_settings.h
- Was: SRV_RTE_093

### Island removal
- ID: REQ_RTE_140
- Statement: ticad shall remove isolated zone islands that are not connected to the zone net, in the user-selected mode of always, never or below an area threshold.
- Detail: KiCad ISLAND_REMOVAL_MODE ALWAYS/NEVER/AREA; Altium Remove Dead Copper; Allegro Shape » Delete Islands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone_settings.h; https://altium.com/documentation/node/312655/printable/print; kicad:pcbnew/drc/drc_item.h
- Was: SRV_RTE_095, SRV_RUL_081

### Minimum copper width in zones
- ID: REQ_RTE_141
- Statement: ticad shall remove zone regions narrower than a user-set minimum width.
- Detail: KiCad zone minimum width; Altium Remove Necks When Copper Width Less Than; Allegro minimum aperture gap in Void Controls.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/62814/shape-won-t-connect-to-pad
- Was: SRV_RTE_096

### Hatched zone fill
- ID: REQ_RTE_142
- Statement: ticad shall offer hatched fills with user-set line width, gap, orientation and offset.
- Detail: KiCad hatch fill with width, gap, orientation, smoothing and per-layer hatch offset; Altium Hatched polygons; Allegro crosshatch shapes. Solid fills are offered alongside.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/zone_settings.h; kicad:pcbnew/dialogs/panel_zone_properties_base.cpp
- Was: SRV_RTE_097

### Automatic zone refill
- ID: REQ_RTE_143
- Statement: ticad shall refill automatically only the zones affected by an edit, after the edit.
- Detail: KiCad zoneFillDirty and an auto-refill option with dirty-zone refill; Altium Repour after edit; Allegro dynamic shape fill modes (Smooth, Rough, Disabled).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/zone_filler.cpp; https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes
- Was: SRV_RTE_099, SRV_RTE_100

### Explicit zone fill commands
- ID: REQ_RTE_144
- Statement: ticad shall provide commands that fill all zones or fill the selected zones on demand.
- Detail: KiCad zoneFill and zoneFillAll; Altium Repour (Modified, Selected, Violating); Allegro dynamic shape fill modes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes
- Was: SRV_RTE_099

### Zone unfill
- ID: REQ_RTE_145
- Statement: ticad shall provide a command that unfills zones, also called shelving, on demand.
- Detail: KiCad zoneUnfill; Altium Shelve.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD
- Was: SRV_RTE_099

### Multithreaded zone fill
- ID: REQ_RTE_146
- Statement: ticad shall fill zones using more than one processor thread.
- Detail: KiCad multithreaded zone filler; Allegro "Rough" fast fill mode for editing. The survey gave no performance figure, so none is stated.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone_filler.cpp
- Was: SRV_RTE_100

### Copper thieving
- ID: REQ_RTE_147
- Statement: ticad shall generate non-functional copper thieving patterns of dots, squares or lines in empty areas, within boundaries and clearances, to balance copper for plating.
- Detail: Allegro Manufacture » Thieving (circle, rectangle, line); KiCad has none; Altium native support unverified (usually done with hatched polygons).
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-39-s-good-about-allegro-pcb-editor-thieving-16-6-has-several-new-enhancements
- Was: SRV_RTE_107

### Copper coverage report
- ID: REQ_RTE_148
- Statement: ticad shall report the copper coverage of each layer to support layer stack balance.
- Detail: Allegro thieving and density analysis; others via scripts. Unverified for most tools; the survey found no confirming source.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: unverified
- Was: SRV_RTE_108

### Zone degassing
- ID: REQ_RTE_149
- Statement: ticad shall add degassing voids to large solid copper areas.
- Detail: Allegro shape degassing (Manufacturing Option; not confirmed in public docs for this survey).
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: unverified
- Was: SRV_RTE_109

## Autorouting

### Built-in autorouter
- ID: REQ_RTE_150
- Statement: ticad shall provide a batch autorouter that routes all or selected unrouted connections under the design rules.
- Detail: Altium Situs autorouter; Allegro PCB Router (Routing Option) with batch strategies, DFM passes and test-point insertion; Allegro X AI routing; KiCad has sequential "Attempt Finish Selected (Autoroute)" only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; https://www.ema-eda.com/ema-resources/product-guide/x-ai/setup-required-design-inputs-routing/
- Was: SRV_RTE_111

### SPECCTRA DSN export
- ID: REQ_RTE_151
- Statement: ticad shall export the board as a SPECCTRA DSN design file so that an external autorouter can be used.
- Detail: KiCad specctra_export; Allegro PCB Router is SPECCTRA-based (native); Altium SPECCTRA support is partial or unverified in the survey. A duplicate survey entry (REQ_LIB_126) reported Altium partial.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/specctra_import_export/; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_112, SRV_LIB_126

### SPECCTRA SES import
- ID: REQ_RTE_152
- Statement: ticad shall import a SPECCTRA SES session produced by an external autorouter.
- Detail: KiCad specctra_import; Allegro PCB Router is SPECCTRA-based (native); Altium SPECCTRA support is partial or unverified in the survey. A duplicate survey entry (REQ_LIB_126) reported Altium partial.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/specctra_import_export/; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_112, SRV_LIB_126

### Autorouting scopes
- ID: REQ_RTE_153
- Statement: ticad shall autoroute by a user-selected scope of all, net, net class, connection, component, area or selection.
- Detail: Altium Situs Route » Auto Route (All, Net, Net Class, Connection, Area, Room, Component); Allegro Auto-route » Route selected; KiCad selection-based.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_113

### Autorouter pass configuration
- ID: REQ_RTE_154
- Statement: ticad shall let the user configure the autorouting passes (fanout, memory, main route, clean, spread, miter).
- Detail: Altium routing strategies; Allegro PCB Router routing strategy control and DFM passes.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_114

### High-speed-aware autorouting
- ID: REQ_RTE_155
- Statement: ticad shall autoroute differential pairs, length-matched groups and layer-set restrictions.
- Detail: Allegro PCB Router high-speed rules (diff pairs, net scheduling, timing, crosstalk, layer sets); Altium Situs honours diff pair rules.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RTE_116

### Autorouter progress display
- ID: REQ_RTE_156
- Statement: ticad shall show the progress of automated routing while it runs.
- Detail: KiCad time-limited routing (time_limit.cpp); Altium Messages panel; Allegro router progress.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/time_limit.cpp
- Was: SRV_RTE_117

### Autorouter abort
- ID: REQ_RTE_157
- Statement: ticad shall let the user abort automated routing while it runs.
- Detail: KiCad time-limited routing (time_limit.cpp); Altium and Allegro allow the router to be stopped.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/time_limit.cpp
- Was: SRV_RTE_117

### Autorouter single-step undo
- ID: REQ_RTE_158
- Statement: ticad shall undo the whole result of an automated routing run in one step.
- Detail: KiCad, Altium and Allegro treat an autorouter run as one undoable operation.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router/time_limit.cpp
- Was: SRV_RTE_117

## Net-aware display and navigation

### Net and net class colours
- ID: REQ_RTE_159
- Statement: ticad shall assign display colours to nets and net classes and apply them to tracks, pad copper, zones and ratsnest lines independently of the layer colour.
- Detail: KiCad net colour mode (netColorMode); Altium net colour override (F5); Allegro custom net and cline colouring.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_119

### Last highlighted net toggle
- ID: REQ_RTE_161
- Statement: ticad shall toggle the highlight back to the last highlighted net.
- Detail: KiCad toggleLastNetHighlight; Altium and Allegro highlight commands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_120

### Ratsnest visibility
- ID: REQ_RTE_162
- Statement: ticad shall show or hide ratsnest lines globally, per net and per net class.
- Detail: KiCad showRatsnest, hideNet/showNet; Altium connection show/hide per net/class; Allegro rats show/hide.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_121

### Dynamic shortest-length ratsnest
- ID: REQ_RTE_163
- Statement: ticad shall draw ratsnest lines that join the unconnected copper of each net by the shortest total length, and update them while the user moves items.
- Detail: KiCad ratsnest minimum spanning tree and dynamic ratsnest while moving; Altium connection lines; Allegro rats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_122

### Curved ratsnest display
- ID: REQ_RTE_164
- Statement: ticad shall offer an optional curved display of ratsnest lines.
- Detail: KiCad curved mode (ratsnestLineMode) and per-layer mode (ratsnestModeCycle); Altium connection lines; Allegro rats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_122

### Local ratsnest
- ID: REQ_RTE_165
- Statement: ticad shall show ratsnest lines only for a selected footprint or pad.
- Detail: KiCad localRatsnestTool; Altium show connections of component; Allegro rats per component.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RTE_123

### Layer focus display modes
- ID: REQ_RTE_166
- Statement: ticad shall offer single-layer, active-layer-highlight and dim-other-layers display modes to aid routing.
- Detail: KiCad layer alpha and high-contrast mode; Altium Single Layer Mode (Shift+S) and Dim/Mask; Allegro visibility controls.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_126

### Track and via outline display
- ID: REQ_RTE_167
- Statement: ticad shall offer outline display modes for tracks and vias to aid routing.
- Detail: KiCad trackDisplayMode and viaDisplayMode; Altium and Allegro display options.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_126

### Net names on tracks and pads
- ID: REQ_RTE_168
- Statement: ticad shall display net names on tracks and on pad copper, scaled with the zoom level.
- Detail: KiCad net names on tracks and pads; Altium net name display; Allegro net name labels.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_RTE_127

## High-speed routing helpers

### Impedance-based width calculation
- ID: REQ_RTE_169
- Statement: ticad shall compute the track width and the differential pair gap needed for a target impedance on each layer from the layer stack.
- Detail: KiCad 10 tuning profiles calculate width and diff-pair gap from target impedance, reference layers and dielectric data; Altium Impedance Profiles in the Layer Stack Manager; Allegro 24.1 impedance-based rules (secondhand report).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path
- Was: SRV_RTE_128

### Impedance-controlled routing
- ID: REQ_RTE_170
- Statement: ticad shall let the router use the impedance-based track width and differential pair gap of each layer.
- Detail: Altium Impedance Profiles drive Width and Differential Pair rules; KiCad tuning profiles feed the router; Allegro 24.1 impedance-based rules (secondhand report).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path
- Was: SRV_RTE_128

### Reference plane awareness
- ID: REQ_RTE_171
- Statement: ticad shall record the reference planes of each signal layer from the layer stack and use them in impedance, delay and return-path calculations.
- Detail: KiCad tuning profile top/bottom reference layers; Altium impedance profile reference layers; Allegro return-path reference nets and layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path
- Was: SRV_RTE_129

### Return-path continuity check
- ID: REQ_RTE_172
- Statement: ticad shall check that a route over a reference plane has a continuous return path and flag the plane gaps, splits or voids that the route crosses.
- Detail: Altium High Speed » Return Path rule (minimum gap to return path); Allegro return path DRC with reference nets and layers; KiCad has none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RTE_130

### Return via prompt at layer transitions
- ID: REQ_RTE_173
- Statement: ticad shall prompt the user to add a ground return via or stitching capacitor near a signal via when a route changes reference plane.
- Detail: Allegro via structures with return-path vias; no automatic equivalent found in Altium or KiCad.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/ema-resources/blog/allegro-x-high-speed-routing-best-practices-emd/; https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias
- Was: SRV_RTE_131

### Automatic return vias at layer transitions
- ID: REQ_RTE_174
- Statement: ticad shall add a ground return via or stitching capacitor automatically near a signal via when a route changes reference plane.
- Detail: Allegro via structures with return-path vias; no automatic equivalent found in Altium or KiCad.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/ema-resources/blog/allegro-x-high-speed-routing-best-practices-emd/; https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias
- Was: SRV_RTE_131

