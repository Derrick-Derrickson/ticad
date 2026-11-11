Routing and copper
==================

.. needtable::
   :filter: area == 'RTE'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Routing modes and geometry
--------------------------

.. req:: Interactive single-track routing
   :id: REQ_RTE_001
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall route a track from a pad, via, track end or ratsnest line to the cursor, with a live preview checked against the design rules.

   KiCad "Route Single Track" (pcbnew.InteractiveRouter.SingleTrack, PNS router); Altium Route » Interactive Routing; Allegro/OrCAD "Add Connect"; Presto route command.

   Surveyed as: SRV_RTE_001.

   Sources:

   - kicad:pcbnew/router/router_tool.cpp
   - kicad:pcbnew/router/pns_line_placer.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

.. req:: Obstacle-ignoring routing mode
   :id: REQ_RTE_002
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a routing mode that ignores obstacles, places the track as drawn and visibly marks every clearance violation it creates.

   KiCad "Highlight collisions" (RM_MarkObstacles) with an optional "allow DRC violations" setting; Altium "Ignore Obstacles"; Allegro add-connect with DRC markers left in place.

   Surveyed as: SRV_RTE_002.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Walkaround routing mode
   :id: REQ_RTE_003
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a routing mode in which the new track routes around existing obstacles without moving them and stops where no legal path exists.

   KiCad "Walk around" (RM_Walkaround, pns_walkaround.cpp); Altium "Walkaround"; Allegro "hug-only" style behaviour.

   Surveyed as: SRV_RTE_003.

   Sources:

   - kicad:pcbnew/router/pns_walkaround.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Push-and-shove routing mode
   :id: REQ_RTE_004
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a routing mode in which the new track pushes existing tracks of other nets aside while keeping every pushed item free of design rule violations.

   KiCad "Shove" (pns_shove.cpp); Altium "Push"; Allegro "shove-preferred" real-time shape-based shove; Presto "Shove" mode.

   Surveyed as: SRV_RTE_004.

   Sources:

   - kicad:pcbnew/router/pns_shove.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

.. req:: Via shoving option
   :id: REQ_RTE_005
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose whether the push-and-shove routing mode also moves vias.

   KiCad "shove vias" option (ShoveVias); Altium "Allow Via Pushing"; Presto "Shove" mode with optional via shove.

   Surveyed as: SRV_RTE_004.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

.. req:: Hug-and-push routing mode
   :id: REQ_RTE_006
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a routing mode that hugs existing copper at minimum clearance and pushes obstacles only where hugging cannot complete the route.

   Altium "Hug & Push"; Allegro "hug-preferred" and "hug-only"; Presto "Hug". KiCad's walkaround hugs obstacles (WalkaroundHugLengthThreshold) but has no separate hug-then-push mode.

   Surveyed as: SRV_RTE_005.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

.. req:: Stop-at-first-obstacle routing mode
   :id: REQ_RTE_007
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a routing mode that stops the route at the last legal point before the first obstacle.

   Altium "Stop at First Obstacle". Others approximate this with walkaround that ends at the furthest legal point.

   Surveyed as: SRV_RTE_006.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Routing mode cycling
   :id: REQ_RTE_008
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user switch the routing conflict mode with one shortcut while a route is in progress.

   KiCad CycleRouterMode; Altium Shift+R.

   Surveyed as: SRV_RTE_007.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: 45-degree corner style
   :id: REQ_RTE_009
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall constrain routed segments to multiples of 45 degrees by default.

   KiCad DIRECTION_45 with auto-posture; Altium Track 45; Allegro/Presto 45° line lock.

   Surveyed as: SRV_RTE_008.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Corner posture toggle
   :id: REQ_RTE_010
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user toggle the two-segment route preview between diagonal-first and straight-first posture.

   KiCad posture switching ("/" key); Altium Spacebar toggle.

   Surveyed as: SRV_RTE_008.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Mouse-trail posture inference
   :id: REQ_RTE_011
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall infer the intended corner posture from the cursor trail, so that the route preview follows the user's movement without manual posture toggling.

   KiCad mouse trail tracer and auto-posture; Altium look-ahead segment. Allegro equivalent unknown.

   Surveyed as: SRV_RTE_024.

   Sources:

   - kicad:pcbnew/router/pns_mouse_trail_tracer.cpp

.. req:: 90-degree corner style
   :id: REQ_RTE_012
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer an orthogonal-only corner style for routing.

   Altium Track 90; Allegro line lock 90; KiCad CORNER_MODE includes orthogonal 90° modes.

   Surveyed as: SRV_RTE_009.

   Sources:

   - kicad:libs/kimath/include/geometry/direction45.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Any-angle routing
   :id: REQ_RTE_013
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer an any-angle routing style.

   KiCad free-angle mode (FreeAngleMode, DragFreeAngle); Altium "Any Angle"; Allegro any-angle shape-based routing.

   Surveyed as: SRV_RTE_010.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Arc corner styles while routing
   :id: REQ_RTE_014
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer routing corner styles that insert a true arc at each 45-degree or 90-degree bend.

   KiCad rounded 45/90 corner modes (PNS_ARC); Altium "Line 45 With Arc" and "Line 90 With Arc"; Allegro/Presto arc line lock.

   Surveyed as: SRV_RTE_011.

   Sources:

   - kicad:pcbnew/router/pns_arc.cpp
   - kicad:libs/kimath/include/geometry/direction45.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Arc radius adjustment while routing
   :id: REQ_RTE_015
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user adjust the arc radius of arc corners while routing.

   Altium radius set with the , and . keys.

   Surveyed as: SRV_RTE_011.

   Sources:

   - kicad:pcbnew/router/pns_arc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Net class values in routing
   :id: REQ_RTE_016
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall take track width, clearance, via size and differential pair values for a routed net from its net class and from the design rules that apply to it.

   KiCad "Use net class values" and assignNetclass; Altium Width constraint and net classes in rule scopes; Allegro Constraint Manager physical and spacing constraint sets.

   Surveyed as: SRV_RTE_012, SRV_RTE_118.

   Sources:

   - kicad:pcbnew/router/pns_sizes_settings.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Track width override while routing
   :id: REQ_RTE_017
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user override the routed track width during routing from a predefined list or with a typed value.

   KiCad predefined sizes with trackWidthInc/Dec and autoTrackWidth; Altium key 3 to cycle and Shift+W for the Choose Width dialog; Allegro Options panel width.

   Surveyed as: SRV_RTE_012.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/router/pns_sizes_settings.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Via size selection while routing
   :id: REQ_RTE_018
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose the via size during routing from the sizes the design rules permit.

   KiCad viaSizeInc/Dec; Altium key 4 for size and Shift+V for the dialog, limited by Routing Via Style; Allegro via list from the physical constraint set.

   Surveyed as: SRV_RTE_013.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/router/pns_sizes_settings.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Via type selection while routing
   :id: REQ_RTE_019
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose the via type (through, blind, buried or micro) during routing from the types the design rules permit.

   KiCad hotkeys for blind/buried and micro vias; Altium key 6 or 8 for type; Allegro via list from the physical constraint set.

   Surveyed as: SRV_RTE_013.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/router/pns_sizes_settings.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Layer change with automatic via
   :id: REQ_RTE_020
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall insert a via that complies with the design rules at the route head when the user issues a layer-change command during routing, and continue the route on the target layer.

   KiCad layer hotkeys and changeTrackLayerNext/Prev; Altium keypad +/-, Ctrl+Shift+Wheel and auto via; Allegro double-click/via-to-layer.

   Surveyed as: SRV_RTE_014.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Layer pair presets
   :id: REQ_RTE_021
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Routing modes and geometry
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user define named layer pairs so that a via command toggles between the two layers of the active pair.

   KiCad layer pair presets (layerPairPresetCycle, SelectLayerPair); Allegro "Working layers" in Options; Altium layer sets plus drill-pair-based via types.

   Surveyed as: SRV_RTE_015.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

Route assistance
----------------

.. req:: Last segment undo while routing
   :id: REQ_RTE_022
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user remove the last committed segment of the active route without leaving the routing tool.

   KiCad UndoLastSegment (Backspace); Altium Backspace; Allegro "Oops".

   Surveyed as: SRV_RTE_016.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Route auto-completion
   :id: REQ_RTE_023
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a command that completes the active route to its target pad automatically when a legal path exists.

   KiCad AttemptFinish and the "suggest finish" option; Altium Ctrl+click auto-complete; Allegro scribble/auto-interactive completion.

   Surveyed as: SRV_RTE_017.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Route end snapping
   :id: REQ_RTE_024
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall snap the end of a route to the nearest unconnected pad or track of the same net.

   KiCad snap to pads and tracks; Altium object snapping; Allegro rat-to-nearest.

   Surveyed as: SRV_RTE_018.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Remaining ratsnest from route head
   :id: REQ_RTE_025
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the remaining ratsnest line from the head of the route while the user routes.

   KiCad dynamic ratsnest; Altium connection line from the head.

   Surveyed as: SRV_RTE_018.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Route start points
   :id: REQ_RTE_026
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user start a route from a ratsnest line, from the middle or end of an existing track, or from free space on an unassigned net.

   Altium starts from a pad, connection line, object or free space; KiCad starts from pad, track or via, with ContinueFromEnd; Allegro add-connect from cline or rat.

   Surveyed as: SRV_RTE_019.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Route selected connections
   :id: REQ_RTE_027
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall route every connection of a selected set of pad or ratsnest line objects in one command, one connection after another, applying the interactive router rules.

   KiCad "Route Selected" and "Attempt Finish Selected (Autoroute)" (Shift+F); Altium ActiveRoute; Allegro auto-interactive routing on selected nets.

   Surveyed as: SRV_RTE_020.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute

.. req:: Automatic loop removal
   :id: REQ_RTE_028
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove the redundant old copper when a new route duplicates an existing connection of the same net, unless the user has disabled loop removal for that net or for the whole board.

   KiCad "Remove redundant tracks" (RemoveLoops); Altium Automatic Loop Removal, per-net in the PCB panel, with options for loops containing vias and net antennas; Allegro "Replace etch".

   Surveyed as: SRV_RTE_021.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Pad entry optimisation
   :id: REQ_RTE_029
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optimise how tracks enter and leave a pad according to user-defined pad entry rules, covering centre-line entry, corner and side entry, and no acute entry angle.

   KiCad "Optimize pad connections" (SmartPads); Altium SMD Pad Entry and SMD To Corner rules plus the Pad Entry Stability slider; Allegro Gloss "Improve line entry into pads".

   Surveyed as: SRV_RTE_022.

   Sources:

   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Live route optimisation
   :id: REQ_RTE_030
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optimise the route being placed in real time by shortening it, removing unnecessary corners and smoothing it around obstacles, at a user-selected effort level.

   KiCad PNS optimizer with optimisation effort and "optimize entire dragged track"; Altium glossing Off/Weak/Strong (Ctrl+Shift+G) with separate routed and neighbour effort and hugging style 45/Mixed/Rounded.

   Surveyed as: SRV_RTE_023.

   Sources:

   - kicad:pcbnew/router/pns_optimizer.cpp
   - kicad:pcbnew/router/pns_routing_settings.h
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Sketch routing
   :id: REQ_RTE_031
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Route assistance
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user sketch a freehand path for one or more connections and place legal tracks that follow it.

   Allegro "Scribble" mode; Altium ActiveRoute "Route Guide"; Altium "Follow" mode (Shift+F) traces existing contours.

   Surveyed as: SRV_RTE_025.

   Sources:

   - https://video.pcb.cadence.com/watch/9DAN8z4cJ4j6ZrEh4bxgTo
   - https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Contour routing
   :id: REQ_RTE_032
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Route assistance
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a routing mode that follows a board edge, flex outline or existing route at a set offset.

   Allegro "Contour" route and "hug-contour" for flex; Altium Follow mode.

   Surveyed as: SRV_RTE_026.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Automatic neck-down through narrow gaps
   :id: REQ_RTE_033
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall reduce the track width automatically to the minimum the design rules permit where a route passes through a gap narrower than the preferred width.

   Altium Auto-shrinking (and area-based width via rooms); Allegro neck mode and neck constraints in Constraint Manager; KiCad applies rule-area width constraints but does not neck automatically during routing.

   Surveyed as: SRV_RTE_027.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Net-tie aware routing
   :id: REQ_RTE_034
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Route assistance
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall allow a route to enter a net-tie footprint from either of its nets without reporting a short.

   Altium routes from the net-tie pad or with Ignore Obstacles; KiCad net-tie pad groups are honoured by the router and DRC.

   Surveyed as: SRV_RTE_032.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - kicad:pcbnew/router/pns_kicad_iface.cpp

.. req:: Pin swap during routing
   :id: REQ_RTE_035
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Route assistance
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the router retarget a connection to an equivalent swappable pin to simplify routing.

   Altium Pin Swapping option; KiCad has swapPadNets and swapGateNets edit actions but not router-integrated swapping; Allegro pin/function swap.

   Surveyed as: SRV_RTE_033.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Subnet jumper insertion
   :id: REQ_RTE_036
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Route assistance
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the router insert a subnet jumper to complete a connection that cannot be routed directly.

   Altium Add Subnet Jumpers; KiCad has swapPadNets and swapGateNets edit actions but no jumper insertion; Allegro pin/function swap.

   Surveyed as: SRV_RTE_033.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - kicad:pcbnew/tools/pcb_actions.cpp

Rule-aware routing and feedback
-------------------------------

.. req:: Region-dependent routing rules
   :id: REQ_RTE_037
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply width and clearance rules that depend on a rule area as the route crosses it.

   KiCad custom rules with insideArea() and rule areas; Altium TouchesRoom/InRoom scoped rules; Allegro Constraint Manager region rules.

   Surveyed as: SRV_RTE_028.

   Sources:

   - kicad:pcbnew/router/pns_kicad_iface.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Layer restrictions per net class
   :id: REQ_RTE_038
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall restrict the routing of a net or net class to the copper layers permitted for it.

   KiCad custom rules with layer conditions; Altium Routing Layers rule; Allegro allowed layer sets in Constraint Manager.

   Surveyed as: SRV_RTE_132.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Via count enforcement while routing
   :id: REQ_RTE_039
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall stop the router from exceeding the maximum via count of a net or net class.

   KiCad VIA_COUNT_CONSTRAINT; Altium Max Via Count rule; Allegro max via count in Constraint Manager.

   Surveyed as: SRV_RTE_089.

   Sources:

   - kicad:pcbnew/drc/drc_rule.h
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Parallel-length spacing while routing
   :id: REQ_RTE_040
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall enforce parallel-length-dependent spacing between nets during routing.

   Altium Parallel Segment rule; Allegro parallelism constraints and crosstalk; KiCad custom rule spacing only (no parallel-length limit).

   Surveyed as: SRV_RTE_133.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Locked track and via protection
   :id: REQ_RTE_041
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user lock tracks and vias so that the autorouter, the shove routing mode and the cleanup command never modify them.

   KiCad locked items, which the router treats as fixed; Altium Lock Pre-routes; Allegro fixed property.

   Surveyed as: SRV_RTE_115.

   Sources:

   - kicad:pcbnew/router/pns_kicad_iface.cpp

.. req:: Clearance boundary display while routing
   :id: REQ_RTE_042
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display the clearance envelope of the routed track and of nearby obstacles while the user routes.

   KiCad shows clearance outlines for the track being routed; Altium Ctrl+W clearance boundaries; Allegro DRC display while routing.

   Surveyed as: SRV_RTE_029.

   Sources:

   - kicad:pcbnew/router/router_preview_item.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Routing status readout
   :id: REQ_RTE_043
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a heads-up readout during routing with the net, layer, width, via, routing mode and routed or target length.

   KiCad router status view item; Altium Length Gauge (Shift+G) and net info in the Properties panel; Allegro heads-up timing-slack display.

   Surveyed as: SRV_RTE_030.

   Sources:

   - kicad:pcbnew/router/router_status_view_item.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Router settings panel
   :id: REQ_RTE_044
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Rule-aware routing and feedback
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a single settings panel, available during routing, that exposes the router mode, via shoving, loop removal, pad optimisation, snapping and optimisation effort options.

   KiCad Interactive Router Settings (SettingsDialog); Altium Preferences » PCB Editor » Interactive Routing; Allegro design parameters Route/Slide tabs.

   Surveyed as: SRV_RTE_031.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/router/pns_routing_settings.h
   - https://altium.com/documentation/altium-designer/pcb-editor-interactive-routing-preferences

Differential pair, multi-trace and fanout routing
-------------------------------------------------

.. req:: Differential pair definition
   :id: REQ_RTE_045
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall recognise a differential pair from net-name suffixes or from an explicit user definition.

   KiCad naming convention (for example _P/_N or +/-); Altium differential pair objects; Allegro Constraint Manager differential pairs, with auto-assign in OrCAD X 25.1.

   Surveyed as: SRV_RTE_034.

   Sources:

   - kicad:pcbnew/router/pns_diff_pair.cpp
   - https://resources.pcb.cadence.com/orcad-x-251-release/auto-assign-differential-pairs-in-orcad-x-25-1

.. req:: Differential pair rule values
   :id: REQ_RTE_046
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply the width, gap and uncoupled-length values of a differential pair when routing it.

   KiCad net-class or custom rules for diff_pair_gap and diff_pair_uncoupled; Altium differential pair rules; Allegro Constraint Manager differential pair constraints.

   Surveyed as: SRV_RTE_034.

   Sources:

   - kicad:pcbnew/router/pns_diff_pair.cpp

.. req:: Coupled differential pair routing
   :id: REQ_RTE_047
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall route both nets of a differential pair together at the rule gap, including through vias as a coupled via pair, in the shove and walkaround routing modes.

   KiCad "Route Differential Pair" (pns_diff_pair_placer.cpp); Altium Interactive Differential Pair Routing; Allegro/Presto diff pair add-connect.

   Surveyed as: SRV_RTE_035.

   Sources:

   - kicad:pcbnew/router/pns_diff_pair_placer.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/how-to-page/how-to-route-boards-in-orcad-x-presto/

.. req:: Differential pair dimension override
   :id: REQ_RTE_048
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user change the width, gap and via gap of a differential pair during routing within the limits of the design rules.

   KiCad DiffPairDialog (dialog_pns_diff_pair_dimensions); Altium Tab properties; Allegro Constraint Manager primary/neck gap.

   Surveyed as: SRV_RTE_036.

   Sources:

   - kicad:pcbnew/dialogs/dialog_pns_diff_pair_dimensions.cpp

.. req:: Single-leg routing within a pair
   :id: REQ_RTE_049
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user route or edit one leg of a differential pair independently of the other leg, for breakout or skew fixes.

   Presto "Diff Pair Single Trace Mode (Alt)"; KiCad routes a single leg with the single-track router; Altium routes the net alone.

   Surveyed as: SRV_RTE_037.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/59528/adjust-timing-requirements-of-nets-with-delay-tune-in-orcad-x-presto

.. req:: Uncoupled length readout
   :id: REQ_RTE_050
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the uncoupled length of a differential pair while the user routes or edits one of its legs.

   Described for Presto single trace mode; the other tools report uncoupled length through their rule checks.

   Surveyed as: SRV_RTE_037.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/59528/adjust-timing-requirements-of-nets-with-delay-tune-in-orcad-x-presto

.. req:: Coupled drag of differential pairs
   :id: REQ_RTE_051
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep the two legs of a differential pair coupled when the user drags their segments or vias.

   KiCad drag of diff pair segments; Altium "Keep Coupled" drag option; Allegro slide keeps pairs together.

   Surveyed as: SRV_RTE_038.

   Sources:

   - kicad:pcbnew/router/pns_dragger.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Multi-trace bus routing
   :id: REQ_RTE_052
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall route two or more selected connections simultaneously as a bus at a user-defined track-to-track spacing.

   Altium Interactive Multi-Routing with bus spacing (B, Shift+B); Allegro "Multi-Line Routing" with hug-contour option; KiCad has no multi-trace router (only multi-track drag).

   Surveyed as: SRV_RTE_039.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Interactive fanout
   :id: REQ_RTE_053
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate a fanout, being a short stub plus a via, for a selected component, net or pad according to user-defined direction, via and pattern rules.

   Altium Route » Fanout (All, Power Plane Nets, Signal Nets, Net, Connection, Component, Selected Components, Pad, Room) with Fanout Control rules (inline, staggered, BGA options); Allegro "Create Fanout" and Allegro PCB Router fanout; KiCad has no fanout command.

   Surveyed as: SRV_RTE_041.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: BGA escape routing
   :id: REQ_RTE_054
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall generate escape routes from the pads of a dense BGA footprint to the footprint perimeter on user-chosen layers, respecting differential pairs and via rules.

   Altium Fanout options "Escape Routes", "Blind Vias", "Diff Pair escape first"; Allegro AiBT (Auto-interactive Breakout Technology), which plans breakout at both ends of a bundle.

   Surveyed as: SRV_RTE_042.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Bundle and flow planning
   :id: REQ_RTE_055
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Differential pair, multi-trace and fanout routing
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall provide planning of routing bundles, being abstract flows of nets through channels, that a route engine then converts into tracks.

   Allegro Global Route Environment and interconnect flow planning (Design Planning Option); Altium ActiveRoute route guides.

   Surveyed as: SRV_RTE_043.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.altium.com/documentation/altium-designer/pcb/routing/activeroute

Length and delay tuning
-----------------------

.. req:: Single-track length tuning
   :id: REQ_RTE_056
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall add meander patterns interactively to a routed single track until its length reaches a target length.

   KiCad "Tune length of a single track" (generator object PCB_TUNING_PATTERN); Altium Interactive Length Tuning; Allegro/Presto "Delay Tune".

   Surveyed as: SRV_RTE_046.

   Sources:

   - kicad:pcbnew/router/pns_meander_placer.cpp
   - kicad:pcbnew/generators/pcb_tuning_pattern.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto

.. req:: Differential pair length tuning
   :id: REQ_RTE_057
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall tune the length of a differential pair with coupled meanders on both legs.

   KiCad TuneDiffPair (pns_dp_meander_placer.cpp); Altium Interactive Diff Pair Length Tuning; Allegro delay tune on pairs.

   Surveyed as: SRV_RTE_047.

   Sources:

   - kicad:pcbnew/router/pns_dp_meander_placer.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Differential pair skew tuning
   :id: REQ_RTE_058
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall tune the intra-pair skew of a differential pair by adding compensation to the shorter leg, with both static (end-to-end) and dynamic (along-the-route) phase matching.

   KiCad TuneDiffPairSkew (pns_meander_skew_placer.cpp); Altium phase tuning with sawtooth patterns (static and dynamic, open beta); Allegro/Presto "Phase Tune" with bump pattern, lead length and bump compensation, plus AiPT.

   Surveyed as: SRV_RTE_048.

   Sources:

   - kicad:pcbnew/router/pns_meander_skew_placer.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto

.. req:: Meander pattern styles
   :id: REQ_RTE_059
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer accordion (serpentine), trombone and sawtooth tuning patterns.

   Altium Accordion, Trombone and Sawtooth; Presto Trombone, Sawtooth and Accordion ("eighteen" variants); KiCad offers accordion-style meanders only, with single-sided and centred options.

   Surveyed as: SRV_RTE_049.

   Sources:

   - kicad:pcbnew/router/pns_meander.h
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto

.. req:: Meander geometry parameters
   :id: REQ_RTE_060
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the amplitude limits, spacing, corner style (chamfer, arc or 90-degree), corner radius and single-sided or centred placement of a tuning pattern while placing it.

   KiCad min/max amplitude, spacing, chamfer/fillet corner, radius %, single-sided; Altium Max Amplitude, Space, Miter, Single Side, styles Mitered Lines/Arcs/Rounded; Presto gap, Arc/45/90 corners, centring. The parameters are adjustable with shortcuts while placing.

   Surveyed as: SRV_RTE_050.

   Sources:

   - kicad:pcbnew/dialogs/dialog_tuning_pattern_properties_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto

.. req:: Parametric tuning patterns
   :id: REQ_RTE_061
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall store each tuning pattern as a parametric object that the user can select, move, resize and re-parameterise.

   KiCad generator objects; Altium patterns with sleeves (move/resize/slide).

   Surveyed as: SRV_RTE_051.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Tuning pattern regeneration
   :id: REQ_RTE_062
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall regenerate a tuning pattern when its underlying route changes.

   KiCad regenerateAllTuning; Altium patterns follow edits to the underlying route.

   Surveyed as: SRV_RTE_051.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Tuning pattern explosion
   :id: REQ_RTE_063
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall convert a tuning pattern into plain tracks when the user requests it.

   Altium "Explode Length Tuning to Free Primitives"; KiCad generator objects can be removed from their generator.

   Surveyed as: SRV_RTE_051.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Tuning targets from rules
   :id: REQ_RTE_064
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall take the target and tolerance of a tuning pattern from the applicable length, delay or matched-group design rule, with a user override.

   KiCad length/skew/delay DRC constraints with "Override custom rules"; Altium target from rules, from net, or manual; Allegro Constraint Manager propagation and relative delay.

   Surveyed as: SRV_RTE_052.

   Sources:

   - kicad:pcbnew/generators/pcb_tuning_pattern.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Tuning stop within tolerance
   :id: REQ_RTE_065
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an option to stop adding meanders once the length is within the tolerance of the target.

   Altium "Clip to Target".

   Surveyed as: SRV_RTE_052.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Automatic group tuning
   :id: REQ_RTE_066
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall tune a selected set of routed nets to their matched-group target automatically, shoving neighbouring tracks where required.

   Allegro AiDT (Auto-interactive Delay Tuning) with controlled shove; Altium Auto Length Tuning (Ctrl+Alt+T) and Tools » Equalize Net Lengths; KiCad tunes one pattern at a time.

   Surveyed as: SRV_RTE_060.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Live length and delay gauge
   :id: REQ_RTE_067
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display the current routed length or delay against the minimum, maximum, target and tolerance values, colour-coded, while the user routes or places a tuning pattern.

   Altium Length Tuning Gauge (Shift+G) and colour-coded PCB panel; Allegro Timing Vision, which colours traces on the canvas by slack; KiCad router status overlay and net inspector.

   Surveyed as: SRV_RTE_046, SRV_RTE_059.

   Sources:

   - kicad:pcbnew/router/router_status_view_item.cpp
   - kicad:pcbnew/router/pns_meander_placer.cpp
   - kicad:pcbnew/generators/pcb_tuning_pattern.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://ema-eda.com/how-to-page/how-to-add-delay-tuning-in-orcad-x-presto
   - https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html

.. req:: Timing slack colouring on canvas
   :id: REQ_RTE_068
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Length and delay tuning
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall colour routes on the canvas by their timing slack or skew status against their design rules.

   Allegro Timing Vision; Altium colour-coded length in panels only.

   Surveyed as: SRV_RTE_134.

   Sources:

   - https://www.cadence.com/en_US/home/resources/white-papers/three-ways-that-allegro-timingvision-environment-speeds-up-timing-closure-of-high-speed-pcb-interfaces-wp.html

Length and delay rules
----------------------

.. req:: Matched-length groups
   :id: REQ_RTE_069
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay rules
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide matched groups of nets or differential pairs whose lengths or delays are held within a tolerance of the longest member or of a set target.

   Altium Matched Lengths rule (group, pair-to-pair, within pair); Allegro relative propagation delay match groups; KiCad skew constraint in custom rules (skew within a rule's scope, including SKEW_WITHIN_DIFF_PAIRS).

   Surveyed as: SRV_RTE_053.

   Sources:

   - kicad:pcbnew/drc/drc_rule.h
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Delay-based tuning
   :id: REQ_RTE_070
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay rules
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall tune to propagation delay as well as to length, using a per-layer propagation velocity derived from the layer stack.

   KiCad 10 time-domain tuning profiles (TIME_DOMAIN, "Target Delay"); Altium Delay units in rules and xSignals; Allegro propagation delay constraints and Timing Vision.

   Surveyed as: SRV_RTE_054.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://www.altium.com/documentation/altium-designer/managing-xsignals
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Via barrel length in length calculation
   :id: REQ_RTE_071
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay rules
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall include the via barrel (z-axis) length or delay in routed length and delay calculations.

   Altium Signal Length includes via lengths; Allegro "Z-axis delay" setting; KiCad length/delay calculation includes via height from the layer stack.

   Surveyed as: SRV_RTE_055.

   Sources:

   - kicad:pcbnew/length_delay_calculation/length_delay_calculation.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

.. req:: Pad package length and delay
   :id: REQ_RTE_072
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay rules
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall include a per-pad package length or delay in net length and delay totals.

   KiCad pad-to-die length and delay (SetPadToDieLength/Delay); Altium Pin Package Length and Propagation Delay on pads; Allegro pin delay.

   Surveyed as: SRV_RTE_056.

   Sources:

   - kicad:pcbnew/pad.h
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/xsignals/pin-package-delay

.. req:: Extended net length computation
   :id: REQ_RTE_073
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay rules
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall compute length and delay along a signal path that passes through series passive components.

   Altium xSignals (xSignals Wizard, PCB panel xSignals mode); Allegro Xnets via component signal models; KiCad 10 has no xNet concept.

   Surveyed as: SRV_RTE_057.

   Sources:

   - https://www.altium.com/documentation/altium-designer/managing-xsignals
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Extended net design rules
   :id: REQ_RTE_074
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay rules
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply length and delay design rules to a signal path that passes through series passive components.

   Altium xSignals carry length and matched-length rules; Allegro Xnets carry electrical constraints; KiCad 10 has no xNet concept.

   Surveyed as: SRV_RTE_057.

   Sources:

   - https://www.altium.com/documentation/altium-designer/managing-xsignals
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Pin-pair length rules
   :id: REQ_RTE_075
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay rules
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide length and delay design rules between a chosen pin pair of a multi-pin net.

   Allegro pin-pair propagation delay; Altium xSignal pin-to-pin; KiCad measures whole net only.

   Surveyed as: SRV_RTE_057, SRV_RTE_058.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/13860/how-to-specify-the-pin-pair-in-pro-delay-constraints
   - https://www.altium.com/documentation/altium-designer/managing-xsignals
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Pin-pair length tuning
   :id: REQ_RTE_076
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Length and delay rules
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall tune the length or delay between a chosen pin pair of a multi-pin net.

   Allegro pin-pair delay tuning; Altium xSignal pin-to-pin tuning; KiCad tunes whole nets only.

   Surveyed as: SRV_RTE_057, SRV_RTE_058.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/13860/how-to-specify-the-pin-pair-in-pro-delay-constraints
   - https://www.altium.com/documentation/altium-designer/managing-xsignals
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Length and skew rule check
   :id: REQ_RTE_077
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Length and delay rules
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check the length, delay, skew and differential pair uncoupled-length design rules and report each violation against its tuning target.

   KiCad LENGTH_CONSTRAINT, SKEW_CONSTRAINT, DIFF_PAIR_MAX_UNCOUPLED; Altium Matched Lengths and Length rules; Allegro Constraint Manager electrical DRC.

   Surveyed as: SRV_RTE_061.

   Sources:

   - kicad:pcbnew/drc/drc_rule.h
   - https://www.altium.com/documentation/altium-designer/pcb/high-speed-design/length-tuning

Track editing
-------------

.. req:: Track segment drag with shove
   :id: REQ_RTE_078
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall drag a track segment or corner while keeping attached segments at 45 or 90 degrees, shoving or walking around other copper according to the routing mode.

   KiCad interactive drag (pns_dragger.cpp, InlineDrag, smoothing dragged segments); Altium Interactive Sliding with conflict modes and Vertex Action Deform/Scale/Smooth; Allegro "Slide".

   Surveyed as: SRV_RTE_062.

   Sources:

   - kicad:pcbnew/router/pns_dragger.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Free-angle drag
   :id: REQ_RTE_079
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer a drag mode that moves a track corner freely without enforcing 45-degree geometry.

   KiCad DragFreeAngle; Altium Ctrl-drag (move instead of slide); Allegro "Vertex" move.

   Surveyed as: SRV_RTE_063.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Via drag with shove
   :id: REQ_RTE_080
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall drag a via while its attached tracks follow and other copper is shoved aside.

   KiCad via drag in the PNS dragger; Altium via dragging and Allow Via Pushing; Allegro slide of vias.

   Surveyed as: SRV_RTE_064.

   Sources:

   - kicad:pcbnew/router/pns_dragger.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Multi-track drag
   :id: REQ_RTE_081
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user drag two or more selected tracks together with shove.

   KiCad multi dragger (pns_multi_dragger.cpp); Altium drag of multiple selected tracks; Allegro slide of multiple clines.

   Surveyed as: SRV_RTE_040.

   Sources:

   - kicad:pcbnew/router/pns_multi_dragger.cpp

.. req:: Component drag with attached routing
   :id: REQ_RTE_082
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move a component while its connected tracks stay attached and the router re-legalises them.

   KiCad "Drag" of footprints (pns_component_dragger.cpp); Altium move with relevant routing (Shift+Tab) and Component Re-route; Allegro move with stretch etch.

   Surveyed as: SRV_RTE_044.

   Sources:

   - kicad:pcbnew/router/pns_component_dragger.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Break track
   :id: REQ_RTE_083
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall split a track segment at a chosen point into two connected segments.

   KiCad BreakTrack; Altium "Break Track" / drag from segment centre; Allegro "Cut" / Split Via Stacks.

   Surveyed as: SRV_RTE_065.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Collinear segment merge
   :id: REQ_RTE_084
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall merge collinear connected segments of the same width and net into one segment.

   KiCad "Merge co-linear tracks" in Cleanup Tracks & Vias; Altium Merge Parallel and Gloss; Allegro Gloss line smoothing.

   Surveyed as: SRV_RTE_066.

   Sources:

   - kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp

.. req:: Batch optimisation of existing routes
   :id: REQ_RTE_085
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall re-optimise selected existing routes by shortening them, smoothing them and removing redundant corners and vias, without changing connectivity.

   Altium Gloss Selected (Ctrl+Alt+G) and Retrace Selected; Allegro Route » Gloss (line smoothing, via eliminate, centre lines between pads); KiCad optimises only during route and drag.

   Surveyed as: SRV_RTE_067.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Corner fillet with arcs
   :id: REQ_RTE_086
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall convert selected track corners into tangent arcs of a user-set radius.

   KiCad "Fillet Tracks" (filletTracks) and convertToArc; Allegro Gloss "Convert corner to arc"; Altium arc hugging style and corner styles.

   Surveyed as: SRV_RTE_069.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Arc to segment conversion
   :id: REQ_RTE_087
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall convert selected track arcs back into straight segments.

   KiCad convertToTracks; Allegro Gloss and Altium corner styles offer the inverse operations.

   Surveyed as: SRV_RTE_069.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Bulk track and via property edit
   :id: REQ_RTE_088
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall change the width, via size, layer or net class values of tracks and vias in bulk, filtered by net, net class, layer or selection.

   KiCad Edit Track & Via Properties (editTracksAndVias); Altium PCB Inspector / Find Similar Objects; Allegro Change command with find filter.

   Surveyed as: SRV_RTE_072.

   Sources:

   - kicad:pcbnew/dialogs/dialog_global_edit_tracks_and_vias_base.cpp

.. req:: Unroute commands
   :id: REQ_RTE_090
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove the routing of a selected segment, connection, net, component, room or the whole board.

   KiCad unrouteSelected and unrouteSegment; Altium Route » Unroute (All, Net, Connection, Component, Room) and Ctrl+Delete; Allegro Route » Unroute.

   Surveyed as: SRV_RTE_074.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Select net copper
   :id: REQ_RTE_092
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select all copper on a chosen net.

   KiCad SelectNet; Altium Ctrl+H; Allegro find by net.

   Surveyed as: SRV_RTE_075.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Track centring between obstacles
   :id: REQ_RTE_093
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Track editing
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall centre a track between adjacent obstacles, such as between two pads, to balance clearance.

   Altium Trace Centering (open beta); Allegro Gloss "Centre lines between pads".

   Surveyed as: SRV_RTE_076.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Routing reuse across channels
   :id: REQ_RTE_094
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track editing
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall replicate the routing of one channel or block onto other identical channels.

   KiCad multichannel tool (repeat layout including routing); Altium Copy Room Formats and multi-channel; Allegro placement replication including routing.

   Surveyed as: SRV_RTE_045.

   Sources:

   - kicad:pcbnew/tools/multichannel_tool.cpp
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

Track cleanup and teardrops
---------------------------

.. req:: Track and via cleanup
   :id: REQ_RTE_095
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a cleanup command that removes redundant vias, dangling tracks, tracks lying inside a pad and tracks shorting different nets, filtered by net, net class, layer or selection.

   KiCad Cleanup Tracks & Vias dialog; Altium Clean Single Nets / Clean All Nets; Allegro Gloss via eliminate and dangling-line reports.

   Surveyed as: SRV_RTE_068.

   Sources:

   - kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Cleanup preview list
   :id: REQ_RTE_096
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list every item a cleanup command would remove before the user confirms it.

   KiCad Cleanup Tracks & Vias dialog preview list; Altium and Allegro report items as part of their cleanup commands.

   Surveyed as: SRV_RTE_068.

   Sources:

   - kicad:pcbnew/dialogs/dialog_cleanup_tracks_and_vias_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Single-layer via removal
   :id: REQ_RTE_097
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove vias that connect copper on only one layer.

   KiCad "Delete vias connected on only one layer"; Altium and Allegro cleanup commands remove unused vias.

   Surveyed as: SRV_RTE_090.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

.. req:: Teardrop generation
   :id: REQ_RTE_098
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall add teardrops at pad, via and track-width-change junctions with user-defined length, width, edge shape and size-ratio thresholds.

   KiCad teardrops (via/pad and track-to-track, curved edges, "Prefer zone connection", span two segments, global edit); Altium Tools » Teardrops with Force option; Allegro Route » Gloss » Fillet, dynamic fillets and "tapered trace"; Presto "Teardrops and Tapers".

   Surveyed as: SRV_RTE_070, SRV_RTE_071.

   Sources:

   - kicad:pcbnew/teardrop/teardrop.cpp
   - kicad:pcbnew/teardrop/teardrop_types.h
   - kicad:pcbnew/dialogs/panel_setup_teardrops_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

.. req:: Teardrop removal
   :id: REQ_RTE_099
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove teardrops from selected items or from the whole board on user command.

   KiCad global teardrop edit; Altium Tools » Teardrops remove option; Allegro fillet removal.

   Surveyed as: SRV_RTE_070.

   Sources:

   - kicad:pcbnew/teardrop/teardrop.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

.. req:: Teardrop automatic update
   :id: REQ_RTE_100
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Track cleanup and teardrops
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall update teardrops automatically when routing changes.

   KiCad updates teardrops when tracks change; Altium Teardrops update on re-run; Allegro dynamic fillets.

   Surveyed as: SRV_RTE_070.

   Sources:

   - kicad:pcbnew/teardrop/teardrop.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

Vias
----

.. req:: Through, blind, buried and micro vias
   :id: REQ_RTE_101
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide through, blind, buried and micro via types with start and end layers defined against the layer stack and the drill pairs.

   KiCad VIATYPE THROUGH/BLIND/BURIED/MICROVIA; Altium Via Types tab in the Layer Stack Manager; Allegro padstack-based via definitions.

   Surveyed as: SRV_RTE_077.

   Sources:

   - kicad:pcbnew/pcb_track_types.h
   - https://www.altium.com/documentation/altium-designer/configuring-stackup-controlled-depth-drilling-back-drilling

.. req:: Stacked and staggered microvias
   :id: REQ_RTE_102
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall allow microvias to be stacked or staggered across build-up layers.

   Allegro HDI/Miniaturization Option; Altium via types with microvia rules; KiCad microvias with DRC but limited stack rules.

   Surveyed as: SRV_RTE_078.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Microvia stack rule check
   :id: REQ_RTE_103
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall check the high-density interconnect rules for stacked and staggered microvias.

   Allegro HDI/Miniaturization Option; Altium microvia rules; KiCad DRC offers limited stack rules.

   Surveyed as: SRV_RTE_078.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Per-layer via pad size
   :id: REQ_RTE_104
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the pad size of a via vary per copper layer.

   KiCad padstack modes; Altium via per-layer sizes; Allegro padstack per layer.

   Surveyed as: SRV_RTE_079.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Unused inner-layer pad removal
   :id: REQ_RTE_105
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove the inner-layer pad and annular copper of a via or pad that is not connected on that layer, when the user enables the option.

   KiCad UNCONNECTED_LAYER_MODE (keep all / remove all / keep start-end) and "Remove unused pads"; Altium Tools » Remove Unused Pad Shapes; Allegro unused pad suppression.

   Surveyed as: SRV_RTE_079, SRV_RTE_090.

   Sources:

   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/removing-unused-pads-adding-teardrops

.. req:: Back-drill display
   :id: REQ_RTE_107
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall display the back-drilled depth and remaining stub of each back-drilled via on the board.

   Allegro Backdrill Analysis with dynamic update; Altium Layer Stack Manager back drill display.

   Surveyed as: SRV_RTE_080.

   Sources:

   - kicad:pcbnew/padstack.h
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/update-blog-url-first-what-s-good-about-allegro-pcb-editor-backdrill-capability-new-capabilities-in-17-2

.. req:: Via protection output
   :id: REQ_RTE_111
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall write the via protection of each via side to the fabrication outputs.

   KiCad and Altium write via protection to fabrication data; Allegro's level of support is unverified.

   Surveyed as: SRV_RTE_081.

   Sources:

   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/pcb_track.h

.. req:: Via-in-pad placement
   :id: REQ_RTE_112
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall allow a via to be placed inside an SMD pad where the design rules permit.

   All tools permit this through rules (Altium SMD rules, KiCad DRC allows same-net via in pad, Allegro via-at-SMD settings).

   Surveyed as: SRV_RTE_082.

   Sources:

   - kicad:pcbnew/router/pns_kicad_iface.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Via-in-pad fill flagging
   :id: REQ_RTE_113
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via placed inside a pad for fill or cap.

   Altium and KiCad record via protection per via; Allegro via-at-SMD settings.

   Surveyed as: SRV_RTE_082.

   Sources:

   - kicad:pcbnew/router/pns_kicad_iface.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Free vias taking zone net
   :id: REQ_RTE_114
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Vias
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall allow a free-standing via to be placed and take automatically the net of the zone it sits in.

   KiCad stand-alone vias bind to the zone net (findStitchedZoneNet); Altium free vias; Allegro free via with net assignment.

   Surveyed as: SRV_RTE_083.

   Sources:

   - kicad:pcbnew/tools/drawing_tool.cpp

.. req:: High-speed via structures
   :id: REQ_RTE_115
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: no
   :altium: no
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide reusable via structures, being a signal via or via pair plus return-path vias, tracks and anti-pad voids, that the router places as one unit on a layer change.

   Allegro via structures with return-path via patterns (In Line, Equidistant, Offset, Diamond, Rectangular) and grouped voiding; also usable as the via in physical constraints. No direct equivalent in KiCad or Altium.

   Surveyed as: SRV_RTE_087.

   Sources:

   - https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Via anti-pad override
   :id: REQ_RTE_116
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Vias
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a via carry an anti-pad on plane layers larger than the default clearance, including oblong anti-pads and anti-pads shared by a via pair.

   Allegro via structure grouped voiding and anti-pad padstack definitions; KiCad per-layer padstack clearance; Altium per-layer via plane clearance.

   Surveyed as: SRV_RTE_135.

   Sources:

   - https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58361/how-to-reduce-drc-for-high-speed-transition-via-anti-pad

Via stitching and arrays
------------------------

.. req:: Area via stitching
   :id: REQ_RTE_118
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Via stitching and arrays
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall fill a selected area or zone with a grid of stitching vias of a chosen net at a set pitch, honouring clearances.

   Altium Tools » Via Stitching/Shielding » Add Stitching to Net; Allegro Place » Via Arrays » Matrix (Allegro PCB Designer tier and above, not OrCAD licences per user reports); KiCad only via the array tool on a single via.

   Surveyed as: SRV_RTE_084.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

.. req:: Via fencing along routes
   :id: REQ_RTE_119
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Via stitching and arrays
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place rows of ground vias alongside a selected route or net at a set offset and pitch.

   Altium Add Shielding to Net; Allegro Via Arrays "Parallel" along clines; KiCad has no via fence tool.

   Surveyed as: SRV_RTE_085.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

.. req:: Via arrays
   :id: REQ_RTE_120
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Via stitching and arrays
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall place rectangular or circular arrays of vias in one operation.

   KiCad Create Array on vias; Allegro Via Arrays (Matrix, Boundary, Parallel); Altium via stitching to a region or array paste.

   Surveyed as: SRV_RTE_086.

   Sources:

   - kicad:pcbnew/tools/array_tool.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/24754/adding-a-free-via-matrix-array-in-pcb-editor

.. req:: Stitching via groups
   :id: REQ_RTE_121
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Via stitching and arrays
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall group stitching or shielding vias so that the user can select, edit and remove them together.

   Altium stitching unions (VSn); Allegro via groups. KiCad has groups but no stitching-specific grouping.

   Surveyed as: SRV_RTE_088.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/via-stitching-via-shielding

Copper zone creation and editing
--------------------------------

.. req:: Polygon zone creation
   :id: REQ_RTE_122
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall create a zone from a polygon outline on one or more layers with an assigned net, and fill it around other-net copper at the design rule clearance.

   KiCad zones; Altium Polygon Pour; Allegro dynamic shapes.

   Surveyed as: SRV_RTE_091.

   Sources:

   - kicad:pcbnew/zone_filler.cpp
   - https://altium.com/documentation/node/312655/printable/print
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

.. req:: Zone fill priority
   :id: REQ_RTE_123
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the fill priority of overlapping zones and manage their order from a list.

   KiCad zone priority raise/lower/top/bottom and Zone Manager; Altium Polygon Pour Manager pour order; Allegro shape priority by void rules.

   Surveyed as: SRV_RTE_092.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD

.. req:: Zone cut-outs
   :id: REQ_RTE_124
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user cut out areas inside a zone, per layer.

   KiCad zoneCutout; Altium Polygon Pour Cutout; Allegro shape voids.

   Surveyed as: SRV_RTE_101.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Copper-excluding rule areas
   :id: REQ_RTE_125
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define a rule area that excludes copper fill, tracks, vias or pad objects on selected layers.

   KiCad rule areas; Altium keepouts; Allegro route keepouts.

   Surveyed as: SRV_RTE_101.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Zone outline vertex editing
   :id: REQ_RTE_126
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user edit the outline of a zone vertex by vertex.

   KiCad zone outline editing; Altium polygon vertex editing; Allegro Shape » Edit Boundary.

   Surveyed as: SRV_RTE_102.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Zone merge
   :id: REQ_RTE_127
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall merge overlapping zones of the same net into one zone.

   KiCad zoneMerge; Altium Polygon Actions; Allegro Shape » Merge.

   Surveyed as: SRV_RTE_102.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Zone duplication to other layers
   :id: REQ_RTE_128
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall duplicate a zone onto other layers.

   KiCad zoneDuplicate and similarZone; Altium Polygon Actions; Allegro shape copy.

   Surveyed as: SRV_RTE_102.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Zone creation from graphics
   :id: REQ_RTE_129
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall create a zone from selected graphic shapes.

   KiCad convertToZone; Altium polygon from selected primitives; Allegro shape from boundary.

   Surveyed as: SRV_RTE_102.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Named zones usable in design rules
   :id: REQ_RTE_130
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user name a zone and reference the name in design rules.

   KiCad zone name used in DRC rules; Altium polygon names in rule queries; Allegro shape properties.

   Surveyed as: SRV_RTE_105.

   Sources:

   - kicad:pcbnew/dialogs/panel_zone_properties_base.cpp

.. req:: Zone display modes
   :id: REQ_RTE_131
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer filled, outline-only and hidden display modes for zones, with selectable outline hatch styles.

   KiCad zoneDisplayEnable/Disable/Outlines; Altium polygon display options; Allegro shape fill display.

   Surveyed as: SRV_RTE_106.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Zone outline corner smoothing
   :id: REQ_RTE_132
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall chamfer or fillet the corners of a zone outline by a set amount.

   KiCad zone corner smoothing (chamfer/fillet, radius); Altium arc approximation; Allegro shape smoothing (unverified).

   Surveyed as: SRV_RTE_098.

   Sources:

   - kicad:pcbnew/dialogs/panel_zone_properties_base.cpp

.. req:: Split planes
   :id: REQ_RTE_133
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall split a plane layer into regions of different nets separated by a defined split gap.

   Altium split planes on plane layers; Allegro Edit » Split Plane; KiCad uses multiple zones on one layer with priorities (no dedicated split-plane object).

   Surveyed as: SRV_RTE_103.

   Sources:

   - kicad:pcbnew/zone_filler.cpp
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

.. req:: Negative plane layers
   :id: REQ_RTE_134
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide negative plane layers whose artwork is generated from anti-pads and thermals.

   Altium internal plane layers (negative); Allegro negative planes using padstack thermal and anti-pad geometry; KiCad has no negative planes.

   Surveyed as: SRV_RTE_104.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/17286/help-with-thermal-reliefs/1244195

.. req:: Same-net copper connectivity
   :id: REQ_RTE_135
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall treat overlapping same-net zones, tracks and pad copper as connected for connectivity and for DRC.

   Universal behaviour (KiCad connectivity, Altium "Pour Over Same Net Polygons Only", Allegro dynamic shapes).

   Surveyed as: SRV_RTE_110.

   Sources:

   - kicad:pcbnew/zone_filler.cpp

.. req:: Zone fill over same-net tracks
   :id: REQ_RTE_136
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone creation and editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall fill a zone over the same-net tracks it covers.

   Altium "Pour Over Same Net Polygons Only" and pour-over options; KiCad and Allegro fill over same-net copper.

   Surveyed as: SRV_RTE_110.

   Sources:

   - kicad:pcbnew/zone_filler.cpp

Copper zone fill and connection
-------------------------------

.. req:: Thermal relief connection styles
   :id: REQ_RTE_137
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall connect a pad to a zone with a user-selected style of solid, thermal relief, none, or thermal relief for through-hole pad connections only.

   KiCad ZONE_CONNECTION (thermal, solid, none, PTH-only); Altium Polygon Connect Style rule; Allegro Thermal Relief Connects (orthogonal, diagonal, full contact, 8-way) per pin and via type.

   Surveyed as: SRV_RTE_093.

   Sources:

   - kicad:pcbnew/zones.h
   - kicad:pcbnew/padstack.h
   - kicad:include/board_design_settings.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50860/thermal-relief-connects-settings

.. req:: Thermal spoke geometry
   :id: REQ_RTE_138
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the spoke width, spoke count, spoke angle and gap of thermal relief connections.

   KiCad spoke width and angle per padstack, minimum resolved spokes; Altium Polygon Connect Style rule; Allegro Thermal Relief Connects.

   Surveyed as: SRV_RTE_093.

   Sources:

   - kicad:pcbnew/zones.h
   - kicad:pcbnew/padstack.h
   - kicad:include/board_design_settings.h

.. req:: Zone connection overrides
   :id: REQ_RTE_139
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user override the zone connection style per pad, footprint, zone or design rule.

   KiCad overrides at pad, footprint, zone and custom rule level; Altium Polygon Connect Style rule scopes; Allegro per pin and via type.

   Surveyed as: SRV_RTE_093.

   Sources:

   - kicad:pcbnew/zones.h
   - kicad:include/board_design_settings.h

.. req:: Island removal
   :id: REQ_RTE_140
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove isolated zone islands that are not connected to the zone net, in the user-selected mode of always, never or below an area threshold.

   KiCad ISLAND_REMOVAL_MODE ALWAYS/NEVER/AREA; Altium Remove Dead Copper; Allegro Shape » Delete Islands.

   Surveyed as: SRV_RTE_095, SRV_RUL_081.

   Sources:

   - kicad:pcbnew/zone_settings.h
   - https://altium.com/documentation/node/312655/printable/print
   - kicad:pcbnew/drc/drc_item.h

.. req:: Minimum copper width in zones
   :id: REQ_RTE_141
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove zone regions narrower than a user-set minimum width.

   KiCad zone minimum width; Altium Remove Necks When Copper Width Less Than; Allegro minimum aperture gap in Void Controls.

   Surveyed as: SRV_RTE_096.

   Sources:

   - kicad:pcbnew/zone.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/62814/shape-won-t-connect-to-pad

.. req:: Hatched zone fill
   :id: REQ_RTE_142
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer hatched fills with user-set line width, gap, orientation and offset.

   KiCad hatch fill with width, gap, orientation, smoothing and per-layer hatch offset; Altium Hatched polygons; Allegro crosshatch shapes. Solid fills are offered alongside.

   Surveyed as: SRV_RTE_097.

   Sources:

   - kicad:pcbnew/zone_settings.h
   - kicad:pcbnew/dialogs/panel_zone_properties_base.cpp

.. req:: Automatic zone refill
   :id: REQ_RTE_143
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall refill automatically only the zones affected by an edit, after the edit.

   KiCad zoneFillDirty and an auto-refill option with dirty-zone refill; Altium Repour after edit; Allegro dynamic shape fill modes (Smooth, Rough, Disabled).

   Surveyed as: SRV_RTE_099, SRV_RTE_100.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/zone_filler.cpp
   - https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

.. req:: Explicit zone fill commands
   :id: REQ_RTE_144
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide commands that fill all zones or fill the selected zones on demand.

   KiCad zoneFill and zoneFillAll; Altium Repour (Modified, Selected, Violating); Allegro dynamic shape fill modes.

   Surveyed as: SRV_RTE_099.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/creating-managing-copper-shapes

.. req:: Zone unfill
   :id: REQ_RTE_145
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a command that unfills zones, also called shelving, on demand.

   KiCad zoneUnfill; Altium Shelve.

   Surveyed as: SRV_RTE_099.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://techdocs.altium.com/display/ADRR1/PCB_Dlg-PolygonManagerForm((Polygon+Pour+Manager))_AD

.. req:: Multithreaded zone fill
   :id: REQ_RTE_146
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall fill zones using more than one processor thread.

   KiCad multithreaded zone filler; Allegro "Rough" fast fill mode for editing. The survey gave no performance figure, so none is stated.

   Surveyed as: SRV_RTE_100.

   Sources:

   - kicad:pcbnew/zone_filler.cpp

.. req:: Copper thieving
   :id: REQ_RTE_147
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate non-functional copper thieving patterns of dots, squares or lines in empty areas, within boundaries and clearances, to balance copper for plating.

   Allegro Manufacture » Thieving (circle, rectangle, line); KiCad has none; Altium native support unverified (usually done with hatched polygons).

   Surveyed as: SRV_RTE_107.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-39-s-good-about-allegro-pcb-editor-thieving-16-6-has-several-new-enhancements

.. req:: Copper coverage report
   :id: REQ_RTE_148
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report the copper coverage of each layer to support layer stack balance.

   Allegro thieving and density analysis; others via scripts. Unverified for most tools; the survey found no confirming source.

   Surveyed as: SRV_RTE_108.

   Sources:

   - unverified

.. req:: Zone degassing
   :id: REQ_RTE_149
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Copper zone fill and connection
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall add degassing voids to large solid copper areas.

   Allegro shape degassing (Manufacturing Option; not confirmed in public docs for this survey).

   Surveyed as: SRV_RTE_109.

   Sources:

   - unverified

Autorouting
-----------

.. req:: Built-in autorouter
   :id: REQ_RTE_150
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Autorouting
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a batch autorouter that routes all or selected unrouted connections under the design rules.

   Altium Situs autorouter; Allegro PCB Router (Routing Option) with batch strategies, DFM passes and test-point insertion; Allegro X AI routing; KiCad has sequential "Attempt Finish Selected (Autoroute)" only.

   Surveyed as: SRV_RTE_111.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - https://www.ema-eda.com/ema-resources/product-guide/x-ai/setup-required-design-inputs-routing/

.. req:: SPECCTRA DSN export
   :id: REQ_RTE_151
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Autorouting
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the board as a SPECCTRA DSN design file so that an external autorouter can be used.

   KiCad specctra_export; Allegro PCB Router is SPECCTRA-based (native); Altium SPECCTRA support is partial or unverified in the survey. A duplicate survey entry (REQ_LIB_126) reported Altium partial.

   Surveyed as: SRV_RTE_112, SRV_LIB_126.

   Sources:

   - kicad:pcbnew/specctra_import_export/
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: SPECCTRA SES import
   :id: REQ_RTE_152
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Autorouting
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import a SPECCTRA SES session produced by an external autorouter.

   KiCad specctra_import; Allegro PCB Router is SPECCTRA-based (native); Altium SPECCTRA support is partial or unverified in the survey. A duplicate survey entry (REQ_LIB_126) reported Altium partial.

   Surveyed as: SRV_RTE_112, SRV_LIB_126.

   Sources:

   - kicad:pcbnew/specctra_import_export/
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Autorouting scopes
   :id: REQ_RTE_153
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Autorouting
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall autoroute by a user-selected scope of all, net, net class, connection, component, area or selection.

   Altium Situs Route » Auto Route (All, Net, Net Class, Connection, Area, Room, Component); Allegro Auto-route » Route selected; KiCad selection-based.

   Surveyed as: SRV_RTE_113.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Autorouter pass configuration
   :id: REQ_RTE_154
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Autorouting
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user configure the autorouting passes (fanout, memory, main route, clean, spread, miter).

   Altium routing strategies; Allegro PCB Router routing strategy control and DFM passes.

   Surveyed as: SRV_RTE_114.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: High-speed-aware autorouting
   :id: REQ_RTE_155
   :status: proposed
   :priority: could
   :area: RTE
   :subarea: Autorouting
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall autoroute differential pairs, length-matched groups and layer-set restrictions.

   Allegro PCB Router high-speed rules (diff pairs, net scheduling, timing, crosstalk, layer sets); Altium Situs honours diff pair rules.

   Surveyed as: SRV_RTE_116.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Autorouter progress display
   :id: REQ_RTE_156
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Autorouting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the progress of automated routing while it runs.

   KiCad time-limited routing (time_limit.cpp); Altium Messages panel; Allegro router progress.

   Surveyed as: SRV_RTE_117.

   Sources:

   - kicad:pcbnew/router/time_limit.cpp

.. req:: Autorouter abort
   :id: REQ_RTE_157
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Autorouting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user abort automated routing while it runs.

   KiCad time-limited routing (time_limit.cpp); Altium and Allegro allow the router to be stopped.

   Surveyed as: SRV_RTE_117.

   Sources:

   - kicad:pcbnew/router/time_limit.cpp

.. req:: Autorouter single-step undo
   :id: REQ_RTE_158
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Autorouting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall undo the whole result of an automated routing run in one step.

   KiCad, Altium and Allegro treat an autorouter run as one undoable operation.

   Surveyed as: SRV_RTE_117.

   Sources:

   - kicad:pcbnew/router/time_limit.cpp

Net-aware display and navigation
--------------------------------

.. req:: Net and net class colours
   :id: REQ_RTE_159
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall assign display colours to nets and net classes and apply them to tracks, pad copper, zones and ratsnest lines independently of the layer colour.

   KiCad net colour mode (netColorMode); Altium net colour override (F5); Allegro custom net and cline colouring.

   Surveyed as: SRV_RTE_119.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Last highlighted net toggle
   :id: REQ_RTE_161
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall toggle the highlight back to the last highlighted net.

   KiCad toggleLastNetHighlight; Altium and Allegro highlight commands.

   Surveyed as: SRV_RTE_120.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Ratsnest visibility
   :id: REQ_RTE_162
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show or hide ratsnest lines globally, per net and per net class.

   KiCad showRatsnest, hideNet/showNet; Altium connection show/hide per net/class; Allegro rats show/hide.

   Surveyed as: SRV_RTE_121.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Dynamic shortest-length ratsnest
   :id: REQ_RTE_163
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw ratsnest lines that join the unconnected copper of each net by the shortest total length, and update them while the user moves items.

   KiCad ratsnest minimum spanning tree and dynamic ratsnest while moving; Altium connection lines; Allegro rats.

   Surveyed as: SRV_RTE_122.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Curved ratsnest display
   :id: REQ_RTE_164
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer an optional curved display of ratsnest lines.

   KiCad curved mode (ratsnestLineMode) and per-layer mode (ratsnestModeCycle); Altium connection lines; Allegro rats.

   Surveyed as: SRV_RTE_122.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Local ratsnest
   :id: REQ_RTE_165
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show ratsnest lines only for a selected footprint or pad.

   KiCad localRatsnestTool; Altium show connections of component; Allegro rats per component.

   Surveyed as: SRV_RTE_123.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Layer focus display modes
   :id: REQ_RTE_166
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer single-layer, active-layer-highlight and dim-other-layers display modes to aid routing.

   KiCad layer alpha and high-contrast mode; Altium Single Layer Mode (Shift+S) and Dim/Mask; Allegro visibility controls.

   Surveyed as: SRV_RTE_126.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Track and via outline display
   :id: REQ_RTE_167
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer outline display modes for tracks and vias to aid routing.

   KiCad trackDisplayMode and viaDisplayMode; Altium and Allegro display options.

   Surveyed as: SRV_RTE_126.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Net names on tracks and pads
   :id: REQ_RTE_168
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: Net-aware display and navigation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display net names on tracks and on pad copper, scaled with the zoom level.

   KiCad net names on tracks and pads; Altium net name display; Allegro net name labels.

   Surveyed as: SRV_RTE_127.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

High-speed routing helpers
--------------------------

.. req:: Impedance-based width calculation
   :id: REQ_RTE_169
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall compute the track width and the differential pair gap needed for a target impedance on each layer from the layer stack.

   KiCad 10 tuning profiles calculate width and diff-pair gap from target impedance, reference layers and dielectric data; Altium Impedance Profiles in the Layer Stack Manager; Allegro 24.1 impedance-based rules (secondhand report).

   Surveyed as: SRV_RTE_128.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path

.. req:: Impedance-controlled routing
   :id: REQ_RTE_170
   :status: proposed
   :priority: must
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let the router use the impedance-based track width and differential pair gap of each layer.

   Altium Impedance Profiles drive Width and Differential Pair rules; KiCad tuning profiles feed the router; Allegro 24.1 impedance-based rules (secondhand report).

   Surveyed as: SRV_RTE_128.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path

.. req:: Reference plane awareness
   :id: REQ_RTE_171
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall record the reference planes of each signal layer from the layer stack and use them in impedance, delay and return-path calculations.

   KiCad tuning profile top/bottom reference layers; Altium impedance profile reference layers; Allegro return-path reference nets and layers.

   Surveyed as: SRV_RTE_129.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path

.. req:: Return-path continuity check
   :id: REQ_RTE_172
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check that a route over a reference plane has a continuous return path and flag the plane gaps, splits or voids that the route crosses.

   Altium High Speed » Return Path rule (minimum gap to return path); Allegro return path DRC with reference nets and layers; KiCad has none.

   Surveyed as: SRV_RTE_130.

   Sources:

   - https://altium.com/documentation/altium-designer/pcb-high-speed-rule-return-path
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Return via prompt at layer transitions
   :id: REQ_RTE_173
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: no
   :altium: no
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall prompt the user to add a ground return via or stitching capacitor near a signal via when a route changes reference plane.

   Allegro via structures with return-path vias; no automatic equivalent found in Altium or KiCad.

   Surveyed as: SRV_RTE_131.

   Sources:

   - https://www.ema-eda.com/ema-resources/blog/allegro-x-high-speed-routing-best-practices-emd/
   - https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias

.. req:: Automatic return vias at layer transitions
   :id: REQ_RTE_174
   :status: proposed
   :priority: should
   :area: RTE
   :subarea: High-speed routing helpers
   :kicad: no
   :altium: no
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall add a ground return via or stitching capacitor automatically near a signal via when a route changes reference plane.

   Allegro via structures with return-path vias; no automatic equivalent found in Altium or KiCad.

   Surveyed as: SRV_RTE_131.

   Sources:

   - https://www.ema-eda.com/ema-resources/blog/allegro-x-high-speed-routing-best-practices-emd/
   - https://ema-eda.com/how-to-page/how-to-adjust-voiding-for-differential-pair-return-path-vias

