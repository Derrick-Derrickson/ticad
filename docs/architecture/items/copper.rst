Connectivity, zones, routing and signal analysis
================================================

The engines that create and reason about copper.

.. arch:: Connectivity and ratsnest
   :id: ARCH_CONN_001
   :status: partial
   :crates: ticad-conn
   :satisfies: REQ_UI_098, REQ_UI_116, REQ_BRD_106, REQ_RTE_114, REQ_RTE_135, REQ_RTE_163, REQ_RUL_103

   **Responsibility.** Know which copper is joined: clusters of touching same-net items
   (tracks, pads, vias, zone fills), the shortest set of missing connections per net (the
   ratsnest), the unrouted list, and a live ratsnest for items being moved.

   **Interfaces.** ``Connectivity::compute(board, index)``; ``ratsnest(board) ->
   Vec<RatsnestEdge>``; ``Connectivity::update(change_set)``; ``DynamicRatsnest::new(board,
   index)`` once per move, then ``lines(board, moved footprints, offset)`` per event.

   **Design.** Exists: union-find over index neighbours, then a minimum spanning tree over
   the clusters of each net, parallel per net. It is recomputed in full; the target updates
   only the nets a commit touched. *Parallelism:* nets are independent, so the unit of work
   is a net (large nets such as ground are split by layer and joined at vias in a fixed
   order); a full rebuild is every net at once. The dynamic ratsnest during a move is the bounded case:
   nearest same-net anchor for each moved pad, computed from the snapshot. The anchor grid of
   the snapshot is built once when the move starts; each event reads only the cells the pad's
   net occupies, within a fixed reach. The reach is ``DYNAMIC_REACH`` (16 mm): a pad with no
   same-net anchor that near gets no line during the move (the ratsnest after the commit is exact
   and has no such limit). Only footprints
   can move (tracks, vias and zones are fixed), and a moved footprint's own pads are never
   anchors.
   A free via inside a zone takes the zone's net at commit time.

.. arch:: Zone fill engine
   :id: ARCH_ZONE_001
   :status: exists
   :crates: ticad-zone
   :satisfies: REQ_RTE_122, REQ_RTE_123, REQ_RTE_136, REQ_RTE_137, REQ_RTE_138, REQ_RTE_139, REQ_RTE_140,
      REQ_RTE_141, REQ_RTE_142, REQ_RTE_143, REQ_RTE_144, REQ_RTE_145, REQ_RTE_146, REQ_RUL_097,
      REQ_RUL_101, REQ_RUL_102, REQ_OUT_015

   **Responsibility.** Turn zone outlines into filled copper: clip to the board, knock out
   other-net copper at the resolved clearance, holes, rule areas and higher-priority zones,
   add thermal reliefs per pad, remove islands and narrow necks, hatch if asked; and know
   when a fill is out of date.

   **Interfaces.** ``fill_all(board) -> (fills, FillStats)``; applied as an
   ``Op::SetZoneFills`` commit; tl ``fill``, MCP ``zones_fill``.

   **Design.** Integer-nanometre polygon booleans (Clipper2), zones filled in parallel with
   rayon, output fractured into single outlines as the board file stores them; compared with
   KiCad's fills in tests. *Parallelism:* the unit of work is one zone on one layer; zones
   are filled in waves by priority, each wave in parallel, because a zone must avoid the
   fills of higher-priority zones; a very large zone is cut into strips whose results are
   unioned in a fixed order. To add: filling only the zones whose area intersects a commit's
   dirty rectangles (automatic refill), a per-zone "filled at revision" stamp for
   out-of-date detection, unfill, hatch patterns, and per-pad connection styles taken from the
   rule resolver.

.. arch:: Zone and plane editing
   :id: ARCH_ZONE_002
   :status: partial
   :crates: ticad-engine, ticad-zone
   :satisfies: REQ_BRD_079, REQ_RTE_122, REQ_RTE_123, REQ_RTE_124, REQ_RTE_125, REQ_RTE_126, REQ_RTE_127,
      REQ_RTE_128, REQ_RTE_129, REQ_RTE_130, REQ_RTE_132, REQ_RTE_133, REQ_RTE_147,
      REQ_RTE_149

   **Responsibility.** Create and change zones: polygon outlines on one or more layers,
   cut-outs, vertex editing, corner smoothing, merge, duplication to other layers, creation
   from graphics, names, defaults for new zones; split planes;
   copper thieving and degassing patterns.

   **Interfaces.** Engine ``add_zone``, ``set_zone``, ``zones_text``; tl ``zone``,
   ``keepout``, ``zoneset``, ``?z``; MCP ``zone_add``, ``zone_set``.

   **Design.** Creation and property editing exist (``ZoneSettings``). Copper is always
   positive geometry: ticad has no negative plane layers. A split plane is a set of zones generated from split
   lines. Thieving and degassing are generated objects (:need:`ARCH_MODEL_007`).

.. arch:: Route session
   :id: ARCH_ROUTE_001
   :status: partial
   :crates: ticad-route, ticad-engine
   :satisfies: REQ_RTE_001, REQ_RTE_002, REQ_RTE_007, REQ_RTE_008, REQ_RTE_009, REQ_RTE_010, REQ_RTE_011,
      REQ_RTE_012, REQ_RTE_013, REQ_RTE_014, REQ_RTE_015, REQ_RTE_016, REQ_RTE_017, REQ_RTE_018,
      REQ_RTE_019, REQ_RTE_020, REQ_RTE_021, REQ_RTE_022, REQ_RTE_024, REQ_RTE_025, REQ_RTE_026,
      REQ_RTE_028, REQ_RTE_033, REQ_RTE_034, REQ_RTE_037, REQ_RTE_038, REQ_RTE_039, REQ_RTE_040,
      REQ_RTE_043, REQ_RTE_170

   **Responsibility.** The interactive router's state for one route in progress: start
   point, head, pending segments and vias, width, layer, via style, corner style and posture,
   conflict mode; each proposed step checked against the rules before it is accepted.

   **Interfaces.** ``Route::begin(start)``, ``to(point) -> Outcome``, ``via(layer)``,
   ``undo(n)``, ``commit_ops()``; an ``Outcome::Reject`` names the blocking item, required and
   actual clearance and the furthest legal point. tl ``@``, ``>``, ``v``, ``u``, ``.``, ``x``;
   MCP ``route_begin``, ``route_to``, ``route_via``, ``route_undo``, ``route_commit``,
   ``route_abort``.

   **Design.** Exists, and is the same code whether a person or an agent drives it: the
   canvas tool turns the cursor position into ``to`` calls on a preview copy and commits on
   click. Widths, clearances and via sizes come from the rule resolver. To add: corner styles
   beyond 45 degrees (orthogonal, any angle, arcs), posture inference from the cursor trail,
   neck-down, loop removal, mark-and-continue (ignore obstacles) and stop-at-obstacle modes,
   layer-pair presets, and limits checked while routing (permitted layers, via count,
   parallel length, impedance-derived width).

.. arch:: Shove, walkaround and optimiser kernel
   :id: ARCH_ROUTE_002
   :status: partial
   :crates: ticad-route
   :satisfies: REQ_BRD_104, REQ_BRD_105, REQ_RTE_003, REQ_RTE_004, REQ_RTE_005, REQ_RTE_006, REQ_RTE_029,
      REQ_RTE_030, REQ_RTE_032, REQ_RTE_041, REQ_RTE_078, REQ_RTE_079, REQ_RTE_080, REQ_RTE_081,
      REQ_RTE_082, REQ_RTE_085

   **Responsibility.** Move existing copper legally: push other nets' tracks and vias aside,
   walk or hug around obstacles, drag segments, corners, vias and components with their
   tracks attached, and shorten and smooth routes without changing connectivity.

   **Interfaces.** ``shove::push(board, pending, segment) -> Result<Pushed>``; to add
   ``drag(items, delta, mode)`` and ``optimise(lines, effort)``. Each returns a list of
   operations; the caller previews or commits them.

   **Design.** Push-and-shove exists, modelled on KiCad's interactive router: a *line* (a
   chain of same-net tracks between fixed points) is reshaped around the hull of the pushing
   segment and anything it then hits is pushed in turn; vias are moved; locked items and pads
   stop the push. Every result is verified by a region DRC with the exact rules. Dragging and
   component moves with attached routing reuse the same line model with the dragged item as
   the pusher. Locked tracks and vias are never moved.

.. arch:: Path search and automated routing
   :id: ARCH_ROUTE_003
   :status: partial
   :crates: ticad-route
   :satisfies: REQ_RTE_023, REQ_RTE_027, REQ_RTE_031, REQ_RTE_035, REQ_RTE_036, REQ_RTE_041, REQ_RTE_153,
      REQ_RTE_154, REQ_RTE_155, REQ_RTE_156, REQ_RTE_157, REQ_RTE_158

   **Responsibility.** Find routes without a hand on the pen: complete the active route to
   its target, route a selected set of connections, follow a sketched path, and autoroute a
   scope (net, class, component, area, all) in configurable passes with rip-up, progress,
   abort and one-step undo.

   **Interfaces.** ``auto::plan`` and ``autoroute`` (one connection); ``finish::finish(board,
   options) -> Finished`` (all remaining connections); tl ``>>``, ``?alt``, ``pick``, ``fin``;
   MCP ``route_auto``, ``route_variants``, ``route_pick``, ``route_finish``.

   **Design.** Exists: an octilinear A* over a rasterised clearance map, multi-layer with
   vias, whose path is replayed through the exact route-session checker so nothing is
   committed that strict checking would reject; a finishing router that tries each missing
   connection and, where blocked, rips up and re-routes, keeping an attempt only if the
   unrouted count falls; and parallel variants to choose from. Auto-routing is a tool the
   user or the agent calls, not a separate mode of the program. Runs are jobs
   (:need:`ARCH_CORE_004`) on a branch (:need:`ARCH_CORE_002`). *Parallelism:* variants of
   one connection are searched at once, each on its own branch of the snapshot; connections
   whose search windows do not overlap are searched at once and committed in a fixed order,
   a later one being re-searched if an earlier commit entered its window; the clearance map
   is rasterised by layer and tile, on the GPU when the dispatch table says so (cells within a margin
   of an obstacle are left undecided and resolved on the CPU, and the search heuristic is an integer
   field), cell for cell the map the CPU computes. The result does not depend on the thread count.

.. arch:: Differential pair and bus routing
   :id: ARCH_ROUTE_004
   :status: new
   :crates: ticad-route
   :satisfies: REQ_RTE_046, REQ_RTE_047, REQ_RTE_048, REQ_RTE_049, REQ_RTE_050, REQ_RTE_051, REQ_RTE_052

   **Responsibility.** Route several tracks as one: a differential pair at its rule gap with
   coupled vias, single-leg edits with an uncoupled-length readout, coupled dragging, and
   buses of two or more connections at a set spacing.

   **Interfaces.** ``PairRoute`` and ``BusRoute`` wrapping two or more ``Route`` sessions
   with the same ``to``/``via``/``commit`` verbs, so the commands and their tl and MCP forms
   stay those of single-track routing with a different start.

   **Design.** The pair is routed as a centre line with an offset on each side; each
   proposed step is expanded to the member segments and each is checked by the existing
   checker. Shove treats the members as one line set.

.. arch:: Length and delay tuning
   :id: ARCH_ROUTE_005
   :status: new
   :crates: ticad-route, ticad-signal
   :satisfies: REQ_RTE_056, REQ_RTE_057, REQ_RTE_058, REQ_RTE_059, REQ_RTE_060, REQ_RTE_061, REQ_RTE_062,
      REQ_RTE_063, REQ_RTE_064, REQ_RTE_065, REQ_RTE_066, REQ_RTE_067, REQ_RTE_076

   **Responsibility.** Add and maintain meanders: single track, differential pair and skew
   tuning; accordion, trombone and sawtooth patterns with their geometry parameters; targets
   and tolerances from the rules; automatic tuning of a matched group; a live gauge.

   **Interfaces.** ``tune(line, target, &PatternParams) -> Generated`` producing a tuning
   pattern object (:need:`ARCH_MODEL_007`); ``retune(pattern)`` on change; lengths and delays
   from :need:`ARCH_SIG_001`.

   **Design.** A pattern is fitted into the free space found with the clearance map used by
   path search, growing amplitude until the measured length is within tolerance. The plain
   tracks it owns are checked like any others.

.. arch:: Track editing, cleanup and teardrops
   :id: ARCH_ROUTE_006
   :status: partial
   :crates: ticad-route, ticad-engine
   :satisfies: REQ_RTE_041, REQ_RTE_083, REQ_RTE_086, REQ_RTE_087, REQ_RTE_090, REQ_RTE_093, REQ_RTE_095,
      REQ_RTE_096, REQ_RTE_098, REQ_RTE_099, REQ_RTE_100

   **Responsibility.** Commands on existing routing: break a track, fillet corners and
   convert arcs back, centre a track between obstacles, unroute by segment, connection, net,
   component, room or board, clean up redundant and dangling copper with a preview, and
   generate, update and remove teardrops.

   **Interfaces.** Engine ``rip_net``, ``delete_at`` (tl ``rip``, ``del``; MCP ``rip_net``,
   ``delete_at``); to add ``cleanup(scope) -> Vec<Op>`` (the preview is the operation list),
   ``teardrops(scope, params)``.

   **Design.** Unroute by net and delete at a point exist. Cleanup rules are queries over
   the connectivity graph (a via joined on one layer, a track end joined to nothing, a
   segment inside a pad). Teardrops are generated objects refreshed by the change pipeline.
   Locked items are skipped.

.. arch:: Vias and via structures
   :id: ARCH_ROUTE_007
   :status: partial
   :crates: ticad-route, ticad-model
   :satisfies: REQ_BRD_041, REQ_RTE_019, REQ_RTE_101, REQ_RTE_102, REQ_RTE_105, REQ_RTE_112, REQ_RTE_113,
      REQ_RTE_114, REQ_RTE_115, REQ_RTE_116, REQ_RTE_118, REQ_RTE_119, REQ_RTE_120, REQ_RTE_121,
      REQ_RTE_174, REQ_RUL_067, REQ_LIB_030

   **Responsibility.** Via behaviour: types and spans against the layer stack, the via style
   the rules allow for a net or region, stacked and staggered microvias, via-in-pad, unused
   layer pads, anti-pad overrides, reusable via structures with return vias, automatic return
   vias, and stitching, fencing and arrays as groups.

   **Interfaces.** ``via_for(net, from_layer, to_layer, position) -> Padstack`` used by the
   route session and the autorouter; ``stitch(area, net, pitch)``, ``fence(route, offset,
   pitch)`` returning generated groups.

   **Design.** Via spans are modelled (``Via::layers``) and unused-layer handling is read from
   the file, but route mode places through vias only. Blind, buried and micro vias chosen
   against the permitted spans, via structures and stitching are new. Stitching fills candidate grid points and keeps those
   the routing checker accepts.

.. arch:: Fanout, escape and route planning
   :id: ARCH_ROUTE_008
   :status: new
   :crates: ticad-route
   :satisfies: REQ_RTE_053, REQ_RTE_054, REQ_RTE_055

   **Responsibility.** Routing that is planned before it is drawn: fanout stubs and vias for
   a component, net or pad; escape routes from a dense array to its perimeter; and bundles
   that reserve a channel for a group of nets.

   **Interfaces.** ``fanout(scope, &FanoutParams) -> Vec<Op>``; ``escape(component, layers)``;
   ``Bundle`` objects that the path search takes as a corridor constraint.

   **Design.** Fanout and escape are pattern generators whose every stub is committed through
   the route-session checker. A bundle is a polyline with a width; path search
   (:need:`ARCH_ROUTE_003`) confines its members to it.

.. arch:: Net length and delay model
   :id: ARCH_SIG_001
   :status: new
   :crates: ticad-signal
   :satisfies: REQ_UI_102, REQ_RTE_067, REQ_RTE_068, REQ_RTE_070, REQ_RTE_071, REQ_RTE_072, REQ_RTE_073,
      REQ_RUL_037, REQ_RUL_118, REQ_RUL_119, REQ_RUL_120

   **Responsibility.** Measure signals: routed length per net and per layer, via barrel
   length, pad package length, delay from per-layer propagation velocity, pin-pair paths,
   extended nets through series parts, differential pair coupling and skew along the route.

   **Interfaces.** ``NetMetrics::of(snapshot, net)``; ``path(pin_a, pin_b)``;
   ``pair_profile(pair) -> coupled and uncoupled runs``; updated per commit for the nets
   touched.

   **Design.** A graph walk over the connectivity clusters, weighted by segment length and by
   the stack for vias. It is the single source of every length shown or checked: the net
   panel, the tuning gauge, the tuning engine and the high-speed checks all read it, so they
   cannot disagree.

.. arch:: Impedance and transmission-line models
   :id: ARCH_SIG_002
   :status: new
   :crates: ticad-signal
   :satisfies: REQ_BRD_038, REQ_BRD_039, REQ_RTE_170, REQ_RTE_171, REQ_RUL_134, REQ_RUL_135, REQ_RUL_188

   **Responsibility.** Relate geometry to impedance in both directions for microstrip,
   stripline, coplanar and embedded structures, single-ended and differential, from the layer
   stack; and record the reference planes of each signal layer.

   **Interfaces.** ``impedance(structure, width, gap, &LayerStack) -> ohms``;
   ``solve_width(target, ...)``; ``reference_planes(layer)``.

   **Design.** Closed-form models, evaluated in microseconds, which is what lets the router
   and the rules call them freely. A structure they do not describe well enough is a case
   for an external field solver (:need:`ARCH_SIG_005`). Results are cached per (profile, layer).
   The router and the rules read widths and gaps from here rather than each holding a copy.

.. arch:: Screening analyses
   :id: ARCH_SIG_003
   :status: new
   :crates: ticad-signal
   :satisfies: REQ_RUL_137, REQ_RUL_189, REQ_RUL_190, REQ_RUL_192, REQ_RUL_194, REQ_RUL_199, REQ_RUL_200

   **Responsibility.** The analyses ticad computes itself, all geometric screening rather
   than simulation: impedance discontinuity per segment, coupling and the crosstalk estimate,
   return-path quality, decoupling placement, and route quality grading. Simulation proper
   is exported (:need:`ARCH_SIG_005`).

   **Interfaces.** ``trait Analysis { fn run(&Snapshot, &Params, &JobCtx) -> AnalysisResult
   }`` where a result is a table plus optional per-item overlay data that the overlay
   renderer (:need:`ARCH_REND_004`) draws.

   **Design.** Each analysis is a job on a snapshot, parallel per net. They reuse the length
   model (:need:`ARCH_SIG_001`), the closed-form impedance models (:need:`ARCH_SIG_002`) and
   the merged copper of reference layers; none contains a field or circuit solver.

.. arch:: Simulation export and launch
   :id: ARCH_SIG_005
   :status: new
   :crates: ticad-signal, ticad-fab
   :satisfies: REQ_RUL_141, REQ_RUL_191, REQ_RUL_193, REQ_RUL_195, REQ_RUL_196, REQ_RUL_219, REQ_LIB_175,
      REQ_OUT_191, REQ_OUT_192

   **Responsibility.** Make simulation in an external tool one step: package what a solver
   needs (chosen nets with extracted interconnect, layer stack, IBIS model assignments and
   ports for signal integrity; power nets with copper, sources and sinks for DC drop; planes,
   decoupling components and ports for plane impedance; copper distribution, component power
   and track currents for thermal), write it in the format the tool reads, and start the
   tool on it. ticad contains no solver.

   **Interfaces.** ``SimSetup`` stored with the design (ports, sources, sinks, model
   assignments, component power, net currents); ``[[simulator]]`` entries in ``ticad.toml``
   (name, kind, export format and options, command line with placeholders, optional result
   file to load); the command ``sim.run NAME`` exports and launches; ``sim.export NAME``
   only exports.

   **Design.** The export is a selection over the shared fabrication model
   (:need:`ARCH_OUT_004`): a region or net set with its stack, written as IPC-2581, ODB++,
   GDSII, HyperLynx or a touchstone-ready port list as the tool requires. A simulator is
   user configuration, exactly as an output template is; none is built in or named. The
   launch is a background job, so the tool runs beside ticad. Where the tool writes results
   in an open format (a CSV of limits exceeded, a field raster), they are loaded as markers
   or an overlay; the signal-integrity limits stored as rules are what such results are
   judged against.

.. arch:: Calculators
   :id: ARCH_SIG_004
   :status: new
   :crates: ticad-signal
   :satisfies: REQ_RUL_197, REQ_RUL_209, REQ_RUL_210, REQ_RUL_211, REQ_RUL_212, REQ_RUL_213, REQ_RUL_214,
      REQ_RUL_216, REQ_RUL_217, REQ_RUL_218

   **Responsibility.** Stand-alone engineering calculators (track current, via properties,
   transmission lines, electrical spacing, fusing current, delay and wavelength, and the
   auxiliary set) and applying a result to a net class or rule.

   **Interfaces.** Pure functions with typed inputs and outputs, each registered as a
   command so it is available in the GUI, in tl and over MCP alike; ``apply_to_rule(result,
   target)`` is a commit.

   **Design.** The transmission-line calculator is the models of :need:`ARCH_SIG_002` with
   free-standing inputs. The standards' tables (IPC-2221, IPC-2152, IEC 60664) are data
   files.
