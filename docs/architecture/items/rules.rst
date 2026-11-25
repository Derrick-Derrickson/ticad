Rules and verification
======================

One rule model that the interactive tools, the router and DRC all read, and the checks built
on it.

.. arch:: Rule model and store
   :id: ARCH_RULE_001
   :status: partial
   :crates: ticad-rules
   :satisfies: REQ_BRD_156, REQ_BRD_158, REQ_RTE_045, REQ_RTE_069, REQ_RTE_074, REQ_RTE_075, REQ_RUL_001,
      REQ_RUL_008, REQ_RUL_009, REQ_RUL_010, REQ_RUL_027, REQ_RUL_028, REQ_RUL_029, REQ_RUL_030,
      REQ_RUL_031, REQ_RUL_032, REQ_RUL_034, REQ_RUL_035, REQ_RUL_036, REQ_RUL_037, REQ_RUL_038,
      REQ_RUL_039, REQ_RUL_078, REQ_RUL_123, REQ_RUL_141, REQ_RUL_142, REQ_RUL_143

   **Responsibility.** Hold every design rule in one place: net classes and their
   parameters, class-to-class and object-pair clearance tables, typed rules with minimum,
   preferred and maximum values per layer, named rule sets, differential pairs, net groups,
   pin pairs, component classes, and stored-only values that other engines read (routing
   priority, corner style, signal-integrity limits).

   **Interfaces.** ``RuleSet`` on the board; ``Rule { name, kind, scope_a, scope_b, values:
   MinOptMax per layer, severity, enabled, priority }``; ``NetClass``; ``DiffPair``;
   ``NetGroup``.

   **Design.** Exists inside ``ticad-drc::rules``: ``Rule``, ``MinOptMax``, layer selectors,
   and net classes read from the project file. It moves to its own crate so that routing,
   placement and zone fill depend on rules without depending on the checks. Multiple class
   membership and pattern assignment follow KiCad's project format, so existing projects
   load unchanged. A differential pair has a class of its own: ``A.DiffPairClass`` is the net
   class of the pair's positive net, so both nets of a pair give the same class even when their
   own classes differ. Pair width and gap resolve for the pair as one object: the positive net
   is side A, the negative net side B, and the argument order does not matter; nets that are not
   the two nets of one pair have no pair value.

.. arch:: Rule scope language and resolver
   :id: ARCH_RULE_002
   :status: partial
   :crates: ticad-rules
   :satisfies: REQ_UI_142, REQ_UI_143, REQ_BRD_144, REQ_RTE_016, REQ_RTE_037, REQ_RTE_130, REQ_RUL_005,
      REQ_RUL_006, REQ_RUL_007, REQ_RUL_011, REQ_RUL_033, REQ_RUL_077, REQ_RUL_085, REQ_RUL_173,
      REQ_RUL_174

   **Responsibility.** Decide which rule applies: evaluate scope expressions over object
   properties, apply a fixed precedence (per-object override, then custom rules in priority
   order, then net class, then board default), and explain the answer.

   **Interfaces.** ``Expr::parse``; ``Resolver::clearance(a, b, layer)``,
   ``item_limits(kind, item, layer)``; ``Resolver::explain(...) -> Trace`` listing the rules
   considered, rejected and chosen.

   **Design.** Exists: the expression parser and evaluator for KiCad's custom-rule language
   (``A.NetClass == 'x'``, ``A.insideArea('name')`` and so on), ``Resolver`` with per-pair
   clearance and hole clearance, an area-membership cache, and a compact per-item encoding of
   the rules so the GPU broad phase can use the right minimum. Parity with KiCad's resolved
   clearance is tested through the bridge. Via type (``Via_Type``, ``isBlindVia()``,
   ``isBuriedVia()``, ``isBlindBuriedVia()``) comes from the copper span with KiCad's layer tests:
   Through, Blind (one end outer), Buried (neither end outer). Divergence: KiCad's Micro is an
   explicit board-file token (``(via micro ...)``) that the model does not keep, so a micro via
   reads as Blind, ``Via_Type == 'Micro'`` never matches and ``isMicroVia()`` is false. A
   follow-up task keeps the file's via type in the model. A rule whose condition does not parse
   is dropped and reported on stderr with its name and the reason. To add: the trace, region and
   named-zone scopes for all rule kinds, and resolved mask and paste expansions for the output
   writers.

.. arch:: Rule files, templates and capability profiles
   :id: ARCH_RULE_003
   :status: partial
   :crates: ticad-rules, ticad-project
   :satisfies: REQ_RUL_004, REQ_RUL_021, REQ_RUL_022, REQ_RUL_023, REQ_RUL_025, REQ_OUT_186

   **Responsibility.** Rules as text: the rule language file, export and import of a rule
   set or a subset, rule templates for new boards, and capability profiles (a fabricator's
   or an IPC class's limits) loaded as rules.

   **Interfaces.** ``parse_rules(text)``, ``write_rules(&RuleSet)``; ``Profile`` files (TOML:
   named limits for track, space, drill, annular ring, mask web, aspect ratio) with
   ``Profile::to_rules``.

   **Design.** The reader for ``.kicad_dru`` exists; the writer is new and must round-trip
   everything the graphical editors can express. A profile is user data in a file. ticad
   ships none for a particular manufacturer; the user or the manufacturer supplies them.

.. arch:: Rule validation
   :id: ARCH_RULE_004
   :status: new
   :crates: ticad-rules
   :satisfies: REQ_RUL_017, REQ_RUL_018, REQ_RUL_019, REQ_RUL_020

   **Responsibility.** Catch rule mistakes before DRC runs: syntax, unknown properties and
   unit errors while editing; rules whose scope matches nothing; rules that contradict each
   other; and a preview of what a scope matches.

   **Interfaces.** ``validate(text) -> Vec<Diagnostic>`` with source spans;
   ``matches(scope, board) -> Vec<ItemId>``; ``conflicts(&RuleSet) -> Vec<(RuleId, RuleId)>``.

   **Design.** Matching uses the evaluator's existing ``could_match`` pre-filter to skip
   items by type before evaluating in full. Conflicts are found pairwise among rules of one
   kind whose scopes can both match an item and whose value ranges do not intersect.

.. arch:: DRC engine
   :id: ARCH_DRC_001
   :status: partial
   :crates: ticad-drc, ticad-gpu
   :satisfies: REQ_RUL_013, REQ_RUL_014, REQ_RUL_015, REQ_RUL_149, REQ_RUL_150, REQ_RUL_151, REQ_RUL_152,
      REQ_RUL_172

   **Responsibility.** Run checks: a registry of check types, each enabled separately for
   online and batch use and given a severity; batch runs with progress and cancellation;
   incremental runs on the areas a commit touched; user assertion rules; and the bounded
   single-item query that tools use to block or mark an edit as it is made.

   **Interfaces.** ``trait Check { fn id(); fn run(&Ctx, scope: Region) -> Vec<Violation> }``;
   ``run(board, index, options)``; ``check_item(prim, layers) -> Option<Blocker>`` (used by
   route mode today).

   **Design.** Batch DRC exists with a CPU path (rayon over the spatial index) and a GPU
   broad phase for copper clearance (``ticad-gpu::CapsuleBroadphase``: candidate pairs found
   in a compute shader, confirmed exactly on the CPU). The engine's incremental mode
   re-checks only dirty rectangles and keeps cached violations elsewhere. Today the checks
   are functions called in sequence; the registry makes them uniform so each new check gets
   enables, severity, incremental scope and reporting without extra code. Results are
   compared item by item with KiCad's in CI. *Parallelism:* the unit of work is one check
   over one fixed-size tile of one layer (or one net, for per-net checks); a pair of items in
   different tiles belongs to the tile of the lower-numbered item; violations are merged in
   task order and sorted by a stable key, so the list is the same at any thread count
   (:need:`ARCH_CORE_009`). An online run superseded by a newer commit keeps the tiles whose
   inputs did not change.

.. arch:: Clearance, spacing and keep-out checks
   :id: ARCH_DRC_002
   :status: partial
   :crates: ticad-drc
   :satisfies: REQ_BRD_021, REQ_RUL_016, REQ_RUL_040, REQ_RUL_041, REQ_RUL_042, REQ_RUL_043, REQ_RUL_044,
      REQ_RUL_045, REQ_RUL_047, REQ_RUL_048, REQ_RUL_049, REQ_RUL_050

   **Responsibility.** Distance checks between pairs of objects: copper clearance, crossing
   tracks, same-net spacing, physical clearance on any layer, hole to copper, hole to hole,
   board edge, overlapping zones, inter-layer clearance, creepage, and objects inside rule
   areas that forbid them.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`; each takes the resolved
   value from :need:`ARCH_RULE_002` and measures with :need:`ARCH_GEOM_001`.

   **Design.** Exists and parity-tested: copper clearance, shorts, edge clearance, hole
   clearance, hole to hole. Creepage is a shortest path over the board surface around slots
   and cut-outs (a visibility graph on the outline polygons), not a straight-line distance.

.. arch:: Physical and geometry checks
   :id: ARCH_DRC_003
   :status: partial
   :crates: ticad-drc
   :satisfies: REQ_BRD_027, REQ_RTE_103, REQ_RUL_056, REQ_RUL_057, REQ_RUL_058, REQ_RUL_059, REQ_RUL_060,
      REQ_RUL_061, REQ_RUL_062, REQ_RUL_063, REQ_RUL_064, REQ_RUL_065, REQ_RUL_066, REQ_RUL_068,
      REQ_RUL_069, REQ_RUL_070, REQ_RUL_071, REQ_RUL_072, REQ_RUL_073, REQ_RUL_074, REQ_RUL_075,
      REQ_RUL_076

   **Responsibility.** Checks on single objects and their immediate connections: track
   width, neck-down, connection width, slivers and acid traps, angles, segment length, annular
   ring, drill sizes and aspect ratio, via styles and spans, microvia stacks, padstack
   validity, permitted layers, pad entry and fanout style, outline validity, and rigid-flex
   bend-area rules.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`.

   **Design.** Exists: track width, via diameter, annular ring and minimum hole
   (``ticad-drc::sizes``). The rest are new, most of them local tests over one item and its
   neighbours from the connectivity graph. Sliver and connection-width checks work on the
   merged copper polygons of a net, using deflate-then-inflate as the zone filler does for
   minimum width.

.. arch:: Mask, paste and silkscreen checks
   :id: ARCH_DRC_004
   :status: partial
   :crates: ticad-drc
   :satisfies: REQ_RUL_079, REQ_RUL_080, REQ_RUL_081, REQ_RUL_082, REQ_RUL_083, REQ_RUL_084, REQ_RUL_086,
      REQ_RUL_087, REQ_RUL_088, REQ_RUL_089

   **Responsibility.** Checks on the non-copper fabrication layers: mask web and mask
   bridges (with a per-footprint allowance), missing mask and paste openings, paste on
   through-hole pads, silkscreen over exposed copper, silkscreen spacing, text height and
   thickness, and text mirroring.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`; they read the same resolved
   mask and paste shapes that the output writers plot, so a check and a plot cannot disagree.

   **Design.** Exists: silkscreen to board edge and silkscreen over copper
   (``ticad-drc::silk``), parity-tested against KiCad. Mask and paste checks need the
   expansion resolver first (:need:`ARCH_RULE_002`).

.. arch:: Placement and assembly checks
   :id: ARCH_DRC_005
   :status: new
   :crates: ticad-drc, ticad-3d
   :satisfies: REQ_BRD_142, REQ_BRD_157, REQ_BRD_200, REQ_BRD_202, REQ_BRD_203, REQ_BRD_204, REQ_BRD_205,
      REQ_BRD_206, REQ_BRD_207, REQ_BRD_208, REQ_BRD_209, REQ_RUL_051, REQ_RUL_052, REQ_RUL_053,
      REQ_RUL_054, REQ_RUL_055, REQ_RUL_090, REQ_RUL_091, REQ_RUL_092, REQ_RUL_093, REQ_RUL_094

   **Responsibility.** Checks between components and against areas: courtyard overlap and
   validity, holes in courtyards, the assembly spacing matrix, component height, side and
   orientation restrictions, room membership, components outside the board or over a cut-out
   or in a keep-out, fiducial presence and clearance, and collisions between 3D bodies.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`. A ``courtyard_hits(moved
   footprint)`` query, bounded like the routing check, gives the live collision highlight
   during a move. 3D collisions call the solid-intersection query of :need:`ARCH_3D_002`.

   **Design.** Courtyards go into the generalised spatial index as their own item kind.
   Components that are alternates in different variants at one location are excluded from
   each other's checks.

.. arch:: Connectivity, pour and parity checks
   :id: ARCH_DRC_006
   :status: partial
   :crates: ticad-drc, ticad-conn
   :satisfies: REQ_BRD_212, REQ_RTE_034, REQ_RUL_098, REQ_RUL_099, REQ_RUL_103, REQ_RUL_105, REQ_RUL_106,
      REQ_RUL_107, REQ_RUL_108, REQ_RUL_109, REQ_RUL_110, REQ_RUL_112, REQ_RUL_113, REQ_RUL_114,
      REQ_RUL_116, REQ_RUL_117

   **Responsibility.** Checks on what is joined to what: unrouted connections, shorts with
   net-tie exemption, dangling tracks and vias, unconnected pads, starved thermals, isolated
   islands, pads of different nets overlapping in a footprint, board against netlist, placed
   footprints against their library source, and unresolved text variables.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`, reading the connectivity
   graph of :need:`ARCH_CONN_001`.

   **Design.** Exists: unconnected items, shorting items (net ties honoured) and starved
   thermals, parity-tested. Netlist parity keeps the last imported netlist with the project
   and compares on each run; library parity uses the comparison of :need:`ARCH_LIB_005`.

.. arch:: High-speed and electrical checks
   :id: ARCH_DRC_007
   :status: new
   :crates: ticad-drc, ticad-signal
   :satisfies: REQ_RTE_077, REQ_RTE_172, REQ_RUL_118, REQ_RUL_119, REQ_RUL_120, REQ_RUL_124, REQ_RUL_125,
      REQ_RUL_126, REQ_RUL_127, REQ_RUL_128, REQ_RUL_129, REQ_RUL_130, REQ_RUL_131, REQ_RUL_132,
      REQ_RUL_133, REQ_RUL_135, REQ_RUL_136, REQ_RUL_137, REQ_RUL_138, REQ_RUL_139, REQ_RUL_140,
      REQ_RUL_144, REQ_RUL_197

   **Responsibility.** Checks on signals rather than shapes: length, delay, matching and
   skew; differential pair gap, uncoupled length and static and dynamic skew; via counts;
   stubs and topology; back-drill; impedance deviation; parallel run length and crosstalk
   estimate; exposed length; return path; stitching spacing; current capacity; and wire bond constraints (length, angle to the die
   edge, loop height, wire-to-wire spacing, bond finger size) on the wire-bond objects of
   :need:`ARCH_MODEL_003`.

   **Interfaces.** Checks registered with :need:`ARCH_DRC_001`. Measured values come from
   :need:`ARCH_SIG_001` (lengths, coupling) and :need:`ARCH_SIG_002` (impedance); a violation
   states the measured value, the limit and the margin.

   **Design.** These are checks per net or per group, so their incremental scope is "nets
   touched by the commit", not a rectangle. Return-path checking projects each track onto its
   reference layer and intersects with the gaps in that layer's merged copper.

.. arch:: Violations, waivers and reports
   :id: ARCH_DRC_008
   :status: partial
   :crates: ticad-drc, ticad-engine
   :satisfies: REQ_RUL_153, REQ_RUL_156, REQ_RUL_158, REQ_RUL_159, REQ_RUL_160, REQ_RUL_161, REQ_RUL_162,
      REQ_RUL_163, REQ_RUL_166, REQ_RUL_167, REQ_RUL_168, REQ_RUL_170, REQ_RUL_171, REQ_RUL_208,
      REQ_OUT_188, REQ_OUT_189

   **Responsibility.** What happens to a check's result: a violation record with rule, value,
   measured value, items, layer and position; a stable identity so it survives re-runs;
   waivers with comment, author and time that persist and are invalidated when the geometry
   changes; markers; reports in text, HTML and JSON; exit status for headless runs; import and
   export of findings from external manufacturability tools; comparison between revisions.

   **Interfaces.** ``Violation``; ``ViolationKey`` (check, item UUIDs, layer); ``Waiver``;
   ``report(format)``; the headless ``ticad drc`` command.

   **Design.** ``Violation`` and the engine's stable violation keys (used to tell new violations from
   those already present when the board was opened) exist, as does ``ticad drc`` printing a text report.
   Waivers are stored in the board file as KiCad stores exclusions, plus a geometry hash of
   the items involved; a waiver whose hash no longer matches is shown as invalidated, not
   silently dropped. Markers are derived data and are replaced, not accumulated, on each run.

.. arch:: Manufacturability and testability checks
   :id: ARCH_DRC_009
   :status: new
   :crates: ticad-drc
   :satisfies: REQ_BRD_219, REQ_RUL_095, REQ_RUL_096, REQ_RUL_145, REQ_RUL_146, REQ_RUL_147, REQ_RUL_198,
      REQ_OUT_088, REQ_OUT_187

   **Responsibility.** Check suites judged against a capability profile rather than the
   design's own rules: the manufacturability suite (in design and at sign-off), escape
   feasibility and pad dispersal of dense packages, test point rules, test coverage per net
   and overall, and probe spacing.

   **Interfaces.** ``run_suite(board, &Profile) -> Vec<Violation>``; the same checks as an
   output-job validation step over generated data (:need:`ARCH_OUT_010`).

   **Design.** A suite is a selection of registered checks with limits taken from a profile
   (:need:`ARCH_RULE_003`), so nothing is implemented twice. Coverage reports are queries
   over the test-point designations of :need:`ARCH_EDIT_003`.
