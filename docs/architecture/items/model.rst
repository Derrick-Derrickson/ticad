Data model and geometry
=======================

The bottom layer: what a board is, how lengths are represented, and the geometric queries
every other component uses. Nothing here depends on a GPU, a window or a file format.

.. arch:: Board data model
   :id: ARCH_MODEL_001
   :status: partial
   :crates: ticad-model
   :satisfies: REQ_UI_261, REQ_BRD_017, REQ_BRD_055, REQ_BRD_056, REQ_BRD_063

   **Responsibility.** The in-memory board: layers, nets, footprints, pads, tracks, vias,
   zones and graphics, each with a stable UUID. All lengths are integer nanometres (``Nm =
   i64``); angles are degrees. Text is UTF-8 throughout.

   **Interfaces.** ``Board`` and its item types; ``LayerId`` and ``LayerSet`` (a 128-bit set,
   so up to 32 copper layers plus technical and user layers); ``ItemRef`` to name any item.
   Every other crate reads these types; only :need:`ARCH_CORE_001` mutates a board.

   **Design.** Today ``Board`` holds plain vectors and items are found by scanning. The target
   keeps the same types but stores items in per-kind chunked arrays keyed by a dense ``ItemId`` with
   a UUID index, in chunks shared between board versions (see
   :need:`ARCH_CORE_008`). To add: user-named and user-function layers, front and back layer
   pairing as data instead of code, several board outlines as separate board bodies, and a
   fixed absolute origin distinct from the grid, auxiliary and drill origins.

.. arch:: Layer stack and fabrication attributes
   :id: ARCH_MODEL_002
   :status: new
   :crates: ticad-model
   :satisfies: REQ_BRD_018, REQ_BRD_020, REQ_BRD_023, REQ_BRD_024, REQ_BRD_026, REQ_BRD_029, REQ_BRD_030,
      REQ_BRD_031, REQ_BRD_032, REQ_BRD_033, REQ_BRD_038, REQ_BRD_040, REQ_BRD_046, REQ_BRD_048,
      REQ_OUT_181

   **Responsibility.** The physical layer stack: copper, dielectric, mask, silkscreen, paste
   and finish layers with thickness, material, permittivity, loss tangent, copper weight and
   roughness; the permitted via spans; impedance profiles as data; board regions that carry
   their own stack (rigid and flex), bend lines and flex layer types; cavities; and the
   board-level fabrication parameters (finish, colours, plated edge, bevel).

   **Interfaces.** ``LayerStack``, ``Material``, ``ViaSpan``, ``ImpedanceProfile``,
   ``BoardRegion``, ``FabParams`` on ``Board``; a materials library file read through
   :need:`ARCH_IO_002`. Read by the impedance models, the via logic, DRC, the 3D scene and
   every fabrication writer.

   **Design.** Today only the board thickness and the layer list are modelled; the stack
   section of the board file is carried through unparsed by the lossless tree. The stack
   becomes a first-class structure so that derived values (total thickness, propagation
   velocity per layer, reference planes) are functions of it and never stored twice.

.. arch:: Padstack and footprint model
   :id: ARCH_MODEL_003
   :status: partial
   :crates: ticad-model
   :satisfies: REQ_BRD_019, REQ_RUL_220, REQ_BRD_078, REQ_BRD_151, REQ_RTE_101, REQ_RTE_104, REQ_LIB_001, REQ_LIB_002,
      REQ_LIB_003, REQ_LIB_004, REQ_LIB_005, REQ_LIB_006, REQ_LIB_007, REQ_LIB_008, REQ_LIB_009,
      REQ_LIB_010, REQ_LIB_011, REQ_LIB_012, REQ_LIB_013, REQ_LIB_014, REQ_LIB_015, REQ_LIB_016,
      REQ_LIB_017, REQ_LIB_018, REQ_LIB_019, REQ_LIB_020, REQ_LIB_021, REQ_LIB_022, REQ_LIB_023,
      REQ_LIB_024, REQ_LIB_030, REQ_LIB_039, REQ_LIB_040, REQ_LIB_041, REQ_LIB_043, REQ_LIB_045,
      REQ_LIB_046, REQ_LIB_051, REQ_LIB_052, REQ_LIB_053, REQ_LIB_054, REQ_LIB_055, REQ_LIB_061,
      REQ_OUT_029

   **Responsibility.** Pads and footprints as data: pad shapes (including custom shapes built
   from primitives), per-layer padstacks with anti-pad, thermal and keep-out shapes, drills,
   slots, back-drill and post-machining, via protection, mask and paste settings, pad
   fabrication properties, pin function and package length; and footprints with their layers,
   courtyards, heights, fields, attributes, net-tie and jumper groups, zones, rule areas,
   private layers, component class and overrides.

   **Interfaces.** ``Padstack`` (shared by pads and vias), ``Pad``, ``Footprint``, ``Field``.
   The same types serve a placed footprint on a board and a footprint in a library
   (:need:`ARCH_LIB_002`).

   **Design.** Exists for the common cases: ``Pad`` has shape, size, drill, layers, net and a
   clearance override; ``Footprint`` has pads, graphics and net-tie groups; ``Via`` has a size,
   a drill and a span. The target replaces the single size by a ``Padstack`` with three modes
   (same on all layers, top/inner/bottom, per layer) that a via also references, so that
   annular ring, anti-pad and unused-layer handling have one definition.

   *Wire bonds.* A ``WireBond`` is a board object for chip-on-board and package designs: it
   joins a die pad to a substrate bond finger (both pads, named by reference and pad
   number), and carries a wire diameter, a material, a loop profile (loop height and the
   shape parameters of the wire's arc) and a net. It is placed, edited and deleted through
   ordinary commits. Connectivity treats it as a conductor between its two pads; the 2D
   renderer draws it as a line between the pads on a bond layer and the 3D scene sweeps its
   diameter along the loop profile; the wire-bond checks (:need:`ARCH_DRC_007`) read its
   length, angle, loop height and spacing to neighbouring wires.

.. arch:: Rule areas, rooms and height regions
   :id: ARCH_MODEL_004
   :status: partial
   :crates: ticad-model
   :satisfies: REQ_BRD_023, REQ_BRD_140, REQ_BRD_141, REQ_BRD_142, REQ_BRD_143, REQ_BRD_144, REQ_BRD_145,
      REQ_BRD_146, REQ_BRD_147, REQ_BRD_148, REQ_RTE_125, REQ_RUL_033

   **Responsibility.** Areas that restrict or scope: rule areas that forbid chosen object
   types on chosen layers, keep-in areas for placement and routing, height-restricted areas,
   rooms bound to a set of components, and the membership tests that rules, the router and
   placement use.

   **Interfaces.** ``RuleArea`` (outline, layers, what it forbids or requires, an optional
   name and bound component set). ``Board::areas_at(point, layer)`` and area membership of an
   item, answered through the spatial index.

   **Design.** Keep-outs exist today as zones flagged as rule areas (the zone filler and DRC
   honour them, and tl has ``keepout``). Rooms, keep-ins and height limits are new variants of
   the same object, so one membership cache serves the rule resolver
   (:need:`ARCH_RULE_002`) for every area-scoped rule.

.. arch:: Variants and component data
   :id: ARCH_MODEL_005
   :status: new
   :crates: ticad-model
   :satisfies: REQ_BRD_193, REQ_BRD_194, REQ_BRD_195, REQ_BRD_198, REQ_BRD_199, REQ_BRD_200, REQ_LIB_100,
      REQ_LIB_105, REQ_OUT_081

   **Responsibility.** Assembly variants (fitted state and field overrides per component),
   the active variant, alternate components at one location, the exclude-from-BOM and
   exclude-from-placement flags, and typed component parameters with alternate manufacturer
   parts.

   **Interfaces.** ``Variant`` table on ``Board``; ``Board::resolved(component, variant)``
   returns the fitted state and field values that outputs, the canvas and the 3D scene use.

   **Design.** A variant is a sparse overlay on the base components, never a copy of the
   board, so switching the active variant is a view change and not a commit of geometry.
   Fields imported from the netlist are already carried onto footprints (the ``[fields]``
   section of ``ticad.toml``); typed parameters extend those.

.. arch:: Text, dimensions, tables and other annotation objects
   :id: ARCH_MODEL_006
   :status: partial
   :crates: ticad-model
   :satisfies: REQ_BRD_052, REQ_BRD_053, REQ_BRD_080, REQ_BRD_223, REQ_BRD_226, REQ_BRD_230, REQ_BRD_231,
      REQ_BRD_232, REQ_LIB_047, REQ_LIB_048, REQ_LIB_049, REQ_LIB_050, REQ_LIB_101, REQ_OUT_028,
      REQ_OUT_101, REQ_OUT_102, REQ_OUT_103, REQ_OUT_104, REQ_OUT_105, REQ_OUT_106, REQ_OUT_108,
      REQ_OUT_109, REQ_OUT_110, REQ_OUT_111, REQ_OUT_114, REQ_OUT_126

   **Responsibility.** Everything that annotates rather than conducts: text and text boxes
   with fonts and styles, text variables, associative dimensions of every kind, leaders,
   centre marks, tables (user, layer stack, board characteristics, drill), barcodes, and
   named reference points.

   **Interfaces.** ``Text``, ``Dimension``, ``Table``, ``Barcode``, ``RefPoint`` items;
   ``resolve_text(board, item, footprint)`` for variable substitution (``footprint`` is the
   owning footprint for footprint text, else None; ``resolved_text`` and ``resolved_graphic``
   give the resolved copy that rendering, checks and outputs lay out); an *anchor* type that ties a
   dimension end to an item feature so it follows the geometry.

   **Design.** Stroke-font text exists (``ticad-model::text``) and is used by rendering and
   by the silkscreen checks. Outline fonts are tessellated once per string and cached.
   Generated tables are derived objects: they hold a source (stack, drills, board) and are
   refreshed by the change pipeline (:need:`ARCH_CORE_003`), not edited by hand.

.. arch:: Groups and generated objects
   :id: ARCH_MODEL_007
   :status: new
   :crates: ticad-model
   :satisfies: REQ_UI_171, REQ_UI_173, REQ_BRD_160, REQ_BRD_161, REQ_RTE_061, REQ_RTE_062, REQ_RTE_063,
      REQ_RTE_100, REQ_RTE_121

   **Responsibility.** Named, nestable groups; and *generated objects*, which own a set of
   plain items produced from parameters: tuning patterns, teardrops and stitching-via groups.

   **Interfaces.** ``Group`` (members by ``ItemId``); ``Generated { kind, params, members }``
   with ``regenerate`` and ``explode``. A generated object's members are ordinary tracks, vias
   and zones, so DRC, connectivity and outputs need no special cases.

   **Design.** Regeneration is a commit made by the owning engine component (tuning, teardrop
   or via code in :need:`ARCH_ROUTE_005`, :need:`ARCH_ROUTE_006`, :need:`ARCH_ROUTE_007`)
   when the change pipeline reports that the underlying route changed. Exploding drops the
   owner and keeps the members.

.. arch:: Geometry kernel
   :id: ARCH_GEOM_001
   :status: partial
   :crates: ticad-geom
   :satisfies: REQ_UI_141, REQ_BRD_011, REQ_RUL_040

   **Responsibility.** Exact shapes and the distances between them: segments, arcs, capsules,
   polygons with holes; gap, intersection and containment tests; polygon booleans, offsetting
   and filleting.

   **Interfaces.** ``Prim`` and ``gap(a, b)``; ``pt_seg``, ``seg_seg``, ``seg_arc``,
   ``arc_arc``, ``poly_poly``; polygon booleans and inflation (Clipper2, integer nanometres).

   **Design.** The distance kernels exist and are the ones DRC parity with KiCad is tested
   on. Polygon booleans are used today only inside ``ticad-zone``; they move here so outline
   editing, zone merge, courtyard checks and plotting share one implementation. Distances are
   computed in ``f64`` from integer inputs and compared with integer rule values.

.. arch:: Spatial index
   :id: ARCH_GEOM_002
   :status: partial
   :crates: ticad-geom
   :satisfies: REQ_UI_057, REQ_UI_107, REQ_UI_253, REQ_RUL_150, REQ_RUL_151

   **Responsibility.** Answer "what is near here, on this layer" quickly enough for picking,
   snapping, routing checks and DRC on boards of several hundred thousand items.

   **Interfaces.** ``CopperIndex::build``, ``rebuild`` and ``query(layer, rect)``; separate
   queries for zone fill edges, which dominate the item count.

   **Design.** ``CopperIndex`` is a per-layer uniform grid over copper items, with zone fills
   held apart so an ordinary edit rebuilds without touching them. The target generalises it to
   an ``ItemIndex`` over all layers and item kinds (silkscreen, courtyards, graphics) and
   replaces whole rebuilds by updates from the commit's dirty rectangles. Picking, hotspot
   snapping and incremental DRC all read the same index snapshot.

.. arch:: Units, numeric input and expressions
   :id: ARCH_UNIT_001
   :status: partial
   :crates: ticad-model
   :satisfies: REQ_UI_067, REQ_UI_068, REQ_UI_070, REQ_UI_071, REQ_UI_262, REQ_BRD_062

   **Responsibility.** One place that turns text into nanometres and back: unit systems,
   display precision, unit suffixes, arithmetic expressions, and parsing that ignores the
   system locale.

   **Interfaces.** ``parse_length(text, default_unit) -> Nm``, ``format_length(nm, unit,
   precision)``, ``eval(expr, current_value)`` for relative edits. Used by every numeric
   field, by tl and by the rule language, so the three accept the same input.

   **Design.** ``ticad-model::units`` has exact decimal millimetre parsing and formatting
   (no float round trip). Mils, inches, micrometres, degrees and expression evaluation are
   added there. The display unit is editor state; stored geometry never changes with it.
