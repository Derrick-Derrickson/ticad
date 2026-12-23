Board-building and editing operations
=====================================

The operations that build and change a board other than routing. Each is an engine method
that returns a commit, and each is a command (:need:`ARCH_UI_003`).

.. arch:: Board setup operations
   :id: ARCH_EDIT_001
   :status: partial
   :crates: ticad-engine
   :satisfies: REQ_BRD_029, REQ_BRD_030, REQ_BRD_034, REQ_BRD_035, REQ_BRD_036, REQ_BRD_037, REQ_BRD_049,
      REQ_BRD_057, REQ_BRD_058, REQ_BRD_061, REQ_BRD_066, REQ_BRD_072, REQ_BRD_073, REQ_BRD_074,
      REQ_BRD_075, REQ_BRD_076, REQ_BRD_077, REQ_BRD_081

   **Responsibility.** Edit the board's set-up: copper layer count and types, layer stack
   edits with thickness calculation, target-thickness adjustment and symmetry, moving and
   swapping layer content, sheet size, origins, predefined track and via sizes, text,
   graphics and dimension defaults, board-level mask, paste and tenting settings, stack
   templates, and importing chosen settings from another board.

   **Interfaces.** Engine ``new_board`` (the ``ticad new`` command: a board with a copper count,
   plane layers and an outline), ``set_netclass`` (tl ``netclass``, MCP ``netclass_set``); to add ``stack_set``, ``layer_move``, ``layer_swap``,
   ``settings_import``.

   **Design.** ``new_board`` and ``board_template`` exist. Set-up edits change design
   settings, so they are commits like any other and can be undone; each invalidates exactly
   the derived data that depends on it (a stack change invalidates impedance and delay
   caches, not connectivity).

.. arch:: Board outline and graphics operations
   :id: ARCH_EDIT_002
   :status: partial
   :crates: ticad-engine, ticad-geom
   :satisfies: REQ_BRD_001, REQ_BRD_002, REQ_BRD_003, REQ_BRD_004, REQ_BRD_005, REQ_BRD_006, REQ_BRD_007,
      REQ_BRD_008, REQ_BRD_009, REQ_BRD_010, REQ_BRD_011, REQ_BRD_017, REQ_BRD_152, REQ_BRD_153,
      REQ_BRD_154

   **Responsibility.** Draw and edit the board outline and other graphics: primitives on the
   outline layer, closed-contour detection and validation, cut-outs and slots, vertex and
   edge editing, fillets, chamfers and dog-bones, boolean operations, several outlines, and
   conversion between graphics, zones and rule areas.

   **Interfaces.** Engine ``set_outline(Outline)`` (tl ``outline``, MCP ``board_outline``:
   rectangle with corner radius, or polygon); to add the drawing commands, ``outline_validate``
   and ``shape_boolean``.

   **Design.** Setting a rectangular, rounded or polygonal outline exists, and DRC already
   chains outline segments into a polygon (``board_outline_poly``). Chaining moves to
   ``ticad-geom`` and reports where a contour is open or self-intersecting. Shape booleans
   are the geometry kernel's.

.. arch:: Mechanical items and test points
   :id: ARCH_EDIT_003
   :status: new
   :crates: ticad-engine
   :satisfies: REQ_BRD_213, REQ_BRD_214, REQ_BRD_215, REQ_BRD_216, REQ_BRD_217, REQ_BRD_218, REQ_BRD_220

   **Responsibility.** Place the board-only parts of a design: mounting holes, fiducials,
   tooling holes and test points (as pad or via), flag pads as test points, and generate
   test points per net under probe constraints.

   **Interfaces.** ``place_mechanical(kind, params, position)``; ``testpoint_set(pad)``;
   ``testpoints_auto(&ProbeRules) -> Vec<Op>``.

   **Design.** These are board-only footprints built from parameters (a hole, a ring, a mask
   opening, a rule area), flagged so that a netlist update leaves them alone. Test-point
   designation is a pad fabrication property (:need:`ARCH_MODEL_003`), which is what the
   reports and checks read.

.. arch:: Generic object operations
   :id: ARCH_EDIT_004
   :status: partial
   :crates: ticad-engine, ticad-core
   :satisfies: REQ_UI_157, REQ_UI_158, REQ_UI_159, REQ_UI_160, REQ_UI_164, REQ_UI_165, REQ_UI_166, REQ_UI_167,
      REQ_UI_168, REQ_UI_169, REQ_BRD_110, REQ_BRD_111, REQ_BRD_112, REQ_BRD_113, REQ_BRD_121,
      REQ_BRD_122, REQ_BRD_176, REQ_RTE_088

   **Responsibility.** Operations that apply to any object: set a property on one object or
   many (with relative expressions and find-and-replace patterns), scoped global edits, text
   find and replace, copy, paste and duplicate within and between boards with reference and
   net handling, lock and unlock, and converting a component to free primitives and back.

   **Interfaces.** ``set_property(selection, name, value_or_expr) -> commit``;
   ``clipboard::copy(selection) -> text`` and ``paste(text, options)``; ``lock(selection,
   bool)``.

   **Design.** A property table per item kind (name, type, unit, getter, setter as an
   ``Op``) is the single description that the properties panel, the object list, the query
   language, the API and bulk edit all use. The clipboard format is board-file text of the
   copied items, so paste between boards and between instances needs no private format. A
   locked item rejects any operation that would move or delete it, wherever the operation
   came from.

.. arch:: Placement operations
   :id: ARCH_PLACE_001
   :status: partial
   :crates: ticad-engine
   :satisfies: REQ_BRD_028, REQ_BRD_046, REQ_BRD_085, REQ_BRD_086, REQ_BRD_087, REQ_BRD_088, REQ_BRD_089,
      REQ_BRD_090, REQ_BRD_091, REQ_BRD_092, REQ_BRD_093, REQ_BRD_094, REQ_BRD_095, REQ_BRD_096,
      REQ_BRD_097, REQ_BRD_101, REQ_BRD_102, REQ_BRD_103, REQ_BRD_107, REQ_BRD_114, REQ_BRD_115,
      REQ_BRD_116, REQ_BRD_117, REQ_BRD_141, REQ_BRD_162, REQ_BRD_163, REQ_BRD_164, REQ_BRD_165,
      REQ_BRD_166, REQ_BRD_202

   **Responsibility.** Position components: place from a library or from the unplaced list,
   move (by drag, by numbers, one after another), rotate, flip with layer pairing, swap,
   align, distribute, snap to grid, push and avoid modes, arrays, moving a room with its
   contents, placement into cavities and across rigid and flex regions, the optimal-position
   vector, and component
   text (silkscreen and assembly layers) position, visibility and reset.

   **Interfaces.** Engine ``place`` (tl ``mv``, ``rot``; MCP ``place``), ``set_ref`` and
   ``refs_auto`` for reference text (tl ``ref``, ``refs``); to add ``align``, ``distribute``,
   ``array``, ``flip``, ``swap``.

   **Design.** Move and rotate exist as ``Op::PlaceFootprint``; reference text can be moved,
   hidden and placed automatically clear of pads and other text (``ticad-engine::silk``).
   Push and avoid modes resolve courtyard overlaps with the bounded query of
   :need:`ARCH_DRC_005`. Moving with attached tracks is the router's drag
   (:need:`ARCH_ROUTE_002`).

.. arch:: Placement automation
   :id: ARCH_PLACE_002
   :status: partial
   :crates: ticad-engine
   :satisfies: REQ_BRD_123, REQ_BRD_124, REQ_BRD_125, REQ_BRD_126, REQ_BRD_132, REQ_BRD_133, REQ_BRD_134,
      REQ_BRD_135, REQ_BRD_137, REQ_BRD_143, REQ_BRD_210, REQ_LIB_150

   **Responsibility.** Place many components at once: the initial spread after netlist
   import, arranging within a rectangle, a room or outside the board, placement from and to
   a file, automatic placement by connectivity under room, area and side constraints,
   geographic re-annotation, room generation, the list of unplaced components, and density
   and congestion maps.

   **Interfaces.** Engine ``place_table(csv)`` (tl ``place``, MCP ``place_table``),
   ``placement_score`` (tl ``?s``, MCP ``placement_score``); to add ``arrange``,
   ``autoplace``, ``reannotate``, ``density_map``.

   **Design.** Placement from a table and a ratsnest-based placement score exist, and the GUI
   draws a placement density heat map. Automatic placement is a job that minimises the same
   score under the placement checks, on a branch the user accepts or discards.
   Many candidate placements are scored as one batch, a ``Stage`` (:need:`ARCH_REND_006`): per
   candidate the per-net bounding lengths and the courtyard box overlap pairs are computed on the
   GPU in integers (the same integers as the CPU path), the CPU decides each pair with the
   courtyard outlines, ranks by overlaps, then length, then candidate index, and re-scores the
   chosen candidates exactly.

.. arch:: Layout reuse and design blocks
   :id: ARCH_PLACE_003
   :status: new
   :crates: ticad-engine, ticad-lib
   :satisfies: REQ_BRD_167, REQ_BRD_168, REQ_BRD_169, REQ_BRD_170, REQ_BRD_171, REQ_BRD_172, REQ_BRD_173,
      REQ_BRD_174, REQ_BRD_175, REQ_BRD_176, REQ_BRD_177, REQ_RTE_094, REQ_LIB_183, REQ_LIB_184,
      REQ_LIB_185, REQ_LIB_186, REQ_LIB_187, REQ_LIB_188, REQ_LIB_189

   **Responsibility.** Reuse layout: replicate the placement and routing of one channel onto
   matching channels, copy a placement pattern to a matching set, append or paste layout
   from another board, and design blocks stored in libraries, placed, applied to matching
   circuits, linked to their source and updated in both directions.

   **Interfaces.** ``match_circuits(source, targets) -> Mapping`` (by hierarchy path, then by
   footprint and connectivity, then by hand); ``replicate(source, mapping) -> commit``;
   ``DesignBlock`` library items (:need:`ARCH_LIB_001`).

   **Design.** A design block is a small board file plus a description. Placing one is a
   paste with net remapping through the mapping; an instance is a group that records its
   source and revision, which is what update and push-back use. Layers are mapped by name,
   then by function, and unmapped content is reported.

.. arch:: Query language and object sets
   :id: ARCH_QUERY_001
   :status: new
   :crates: ticad-edit
   :satisfies: REQ_UI_150, REQ_UI_151, REQ_UI_152, REQ_UI_153, REQ_RUL_185

   **Responsibility.** Select and filter objects by expression: type, layer, net, class and
   property comparisons with boolean logic; find-similar; saved queries and history; and
   query results as report rows.

   **Interfaces.** ``Query::parse(text)``; ``Query::run(snapshot) -> Vec<ItemId>``; the
   result feeds the selection, a filter display mode, the object list or a CSV export.

   **Design.** The expression language is the rule scope language
   (:need:`ARCH_RULE_002`) with the same property names, taken from the property table of
   :need:`ARCH_EDIT_004`. A user learns one language and the query builder, the rule editor
   and scripts all produce it.
