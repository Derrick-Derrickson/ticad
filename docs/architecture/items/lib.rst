Libraries and 3D
================

.. arch:: Library tables, resolver and browser
   :id: ARCH_LIB_001
   :status: partial
   :crates: ticad-lib
   :satisfies: REQ_BRD_085, REQ_LIB_069, REQ_LIB_070, REQ_LIB_071, REQ_LIB_072, REQ_LIB_073, REQ_LIB_074,
      REQ_LIB_075, REQ_LIB_076, REQ_LIB_077, REQ_LIB_078, REQ_LIB_088, REQ_LIB_089, REQ_LIB_090

   **Responsibility.** Find and manage library content: global and project library tables,
   library-qualified identifiers, search and filtering, favourites and recent items, create,
   rename, copy, move and delete of libraries and footprints, a library from a board's
   footprints, reload when files change, and the same operations headless.

   **Interfaces.** ``LibTable`` (KiCad's ``fp-lib-table`` files, global and project, with
   path-variable substitution); ``trait Library { list, load, save, delete }`` with a native
   ``.pretty`` directory implementation and read-only foreign ones
   (:need:`ARCH_LIB_007`); ``search(text | regex, filters)``.

   **Design.** ``ticad-engine::FootprintLibs`` already resolves a ``Lib:Name`` identifier to
   a ``.kicad_mod`` file through search directories for netlist import; it becomes this
   crate, gains the tables, and keeps a metadata index (name, description, keywords, pad
   count) so that search does not parse every footprint; the index is built by a background job,
   one task per footprint file, and refreshed only for files that changed. The browser is a panel over the
   index with previews rendered by the board renderer.

.. arch:: Footprint editor
   :id: ARCH_LIB_002
   :status: new
   :crates: ticad-lib, ticad-edit, ticad-ui
   :satisfies: REQ_BRD_184, REQ_LIB_003, REQ_LIB_004, REQ_LIB_025, REQ_LIB_026, REQ_LIB_027, REQ_LIB_028,
      REQ_LIB_029, REQ_LIB_042, REQ_LIB_044, REQ_LIB_058, REQ_LIB_060, REQ_LIB_079, REQ_LIB_080,
      REQ_LIB_081, REQ_LIB_086

   **Responsibility.** Edit a footprint, from a library or in place on a board: pads and
   custom pads from graphics, pad arrays and renumbering, a pad table, default and copied pad
   properties, graphics with the board editor's snapping, courtyard generation, anchor
   relocation, graphics clean-up, and saving to the library, to the board only, or both.

   **Interfaces.** A footprint opens as a document of its own kind in the same main window.
   It is a ``Board`` holding one footprint at the origin, edited through the same session,
   commands, tools, canvas and renderer.

   **Design.** Because a footprint document is a board, undo, selection, snapping, the
   properties panel, tl and MCP work in it without separate code; the editor adds only the
   pad-specific commands and a restricted layer set. Saving writes ``.kicad_mod`` through the
   lossless writer.

.. arch:: Padstack library and editor
   :id: ARCH_LIB_003
   :status: new
   :crates: ticad-lib
   :satisfies: REQ_LIB_031, REQ_LIB_032, REQ_LIB_033, REQ_LIB_034, REQ_LIB_035, REQ_LIB_036, REQ_LIB_037,
      REQ_LIB_038

   **Responsibility.** Named padstacks for pads and vias, shared by footprints and boards:
   the editor with preview, project and global padstack libraries, search when adding a pin,
   dependent dimensions recomputed from the base size, and update of placed padstacks from
   the library with a report.

   **Interfaces.** ``PadstackLib`` (a library kind under :need:`ARCH_LIB_001`);
   ``update_padstacks(board, keep_overrides) -> (commit, report)``.

   **Design.** A padstack on a pad or via records the library name it came from, as a
   footprint does. Dependent dimensions are expressions over the base size evaluated by
   :need:`ARCH_UNIT_001`.

.. arch:: Footprint generators
   :id: ARCH_LIB_004
   :status: new
   :crates: ticad-lib
   :satisfies: REQ_LIB_062, REQ_LIB_063, REQ_LIB_064, REQ_LIB_065, REQ_LIB_066, REQ_LIB_067, REQ_LIB_068

   **Responsibility.** Produce footprints from parameters: IPC-7351 calculation from package
   dimensions at three density levels, generators for the common package families, batch
   generation from a table, touch-sensor patterns, user-written generators, a footprint
   derived from a STEP model, and a 3D body generated with the footprint.

   **Interfaces.** ``trait Generator { fn params() -> Schema; fn generate(&Params) ->
   Footprint }``; generators written in Python register through the plugin interface
   (:need:`ARCH_API_005`) and get a parameter form and live preview from the schema.

   **Design.** Built-in generators are Rust implementations of the trait. The 3D body comes
   from the B-rep kernel (:need:`ARCH_3D_002`), which also extracts pad candidates from a
   model's bottom faces.

.. arch:: Library-to-board synchronisation
   :id: ARCH_LIB_005
   :status: new
   :crates: ticad-lib, ticad-engine
   :satisfies: REQ_UI_161, REQ_BRD_178, REQ_BRD_179, REQ_BRD_180, REQ_BRD_181, REQ_BRD_183, REQ_RUL_187,
      REQ_LIB_107, REQ_LIB_108, REQ_LIB_110, REQ_LIB_111

   **Responsibility.** Keep placed footprints in step with their library sources: compare
   and list differences, update by scope with choices of what to keep, change or swap a
   footprint while keeping reference, nets and placement, and report associations.

   **Interfaces.** ``compare(placed, library) -> Vec<Difference>``; ``update(scope, &Keep) ->
   commit``; ``swap(scope, new_id) -> commit``.

   **Design.** Comparison normalises both footprints to the origin and unrotated, then
   compares item by item within a tolerance. The same comparison is the library-mismatch DRC
   check and the pre-update preview. Pads are matched by number so nets survive.

.. arch:: Managed libraries and part data providers
   :id: ARCH_LIB_006
   :status: new
   :crates: ticad-lib
   :satisfies: REQ_LIB_091, REQ_LIB_092, REQ_LIB_093, REQ_LIB_094, REQ_LIB_095, REQ_LIB_096, REQ_LIB_097,
      REQ_LIB_098, REQ_LIB_099, REQ_LIB_102, REQ_LIB_104

   **Responsibility.** Libraries with a server behind them: versioned items with check-out
   and check-in, immutable revisions, lifecycle states and their enforcement, where-used,
   permissions and edit locks; component records from a database or HTTP service; and a part
   search panel fed by providers the user configures.

   **Interfaces.** ``trait ManagedLibrary: Library { revisions, checkout, checkin, lifecycle,
   where_used }``; ``trait PartProvider { search(query) -> Vec<PartRecord> }``. Both are
   documented protocols (a Git repository, an SQL database, a REST schema) configured by the
   user.

   **Design.** ticad ships the client side and reference connectors only. A provider is a
   configured endpoint that speaks the documented schema; there is no connector for a named
   supplier and nothing is read by scraping web pages. The simplest managed library is a Git
   repository of library files, which gives revisions and history with no server software.

.. arch:: Foreign library formats and migration
   :id: ARCH_LIB_007
   :status: new
   :crates: ticad-interop, ticad-lib
   :satisfies: REQ_LIB_082, REQ_LIB_083, REQ_LIB_084, REQ_LIB_085, REQ_LIB_106

   **Responsibility.** Other tools' libraries: read them in place from the library table,
   import them into native libraries with a log of what was lost, upgrade old native
   libraries in a batch, and import a downloaded library package in one action.

   **Interfaces.** Read-only ``Library`` implementations per format; ``migrate(source,
   target) -> LossLog``.

   **Design.** Shares its parsers with the board importers (:need:`ARCH_IO_003`). A library
   package is a local archive the user already has; ticad unpacks and files its contents.

.. arch:: Footprint and library checks
   :id: ARCH_LIB_008
   :status: new
   :crates: ticad-lib, ticad-drc
   :satisfies: REQ_RUL_111, REQ_LIB_056, REQ_LIB_057, REQ_LIB_087

   **Responsibility.** Check footprints: the footprint checker in the editor, the footprint
   definition check in board DRC, library-wide checks against user rules, and a library
   report.

   **Interfaces.** ``check_footprint(&Footprint, &LibRules) -> Vec<Violation>``; headless
   ``ticad lib check``.

   **Design.** A footprint document is a board, so these are ordinary checks registered with
   the DRC engine (:need:`ARCH_DRC_001`) and run on it; library rules are a rule file.

.. arch:: 3D scene and viewer
   :id: ARCH_3D_001
   :status: new
   :crates: ticad-3d, ticad-ui
   :satisfies: REQ_UI_020, REQ_UI_299, REQ_BRD_054, REQ_BRD_025, REQ_BRD_045, REQ_BRD_197, REQ_LIB_120, REQ_LIB_121, REQ_LIB_122,
      REQ_LIB_123, REQ_LIB_124, REQ_LIB_125, REQ_LIB_126, REQ_LIB_127, REQ_LIB_128, REQ_LIB_129,
      REQ_LIB_130, REQ_LIB_131, REQ_OUT_064

   **Responsibility.** Show the board in three dimensions as a continuation of the 2D view,
   not a separate viewer: board body, copper, mask, silkscreen, paste, component models and
   wire bonds; orbit, pan, zoom, projections and preset views; materials from the layer
   stack; visibility presets; cross-sections, including the layer stack cross-section cut
   from the board's own 3D model; measurement; folded rigid-flex; not-fitted components;
   image export; and a seamless, animated switch between 2D and 3D that keeps the viewed
   region, selection, highlighting and cross-section plane.

   **Interfaces.** ``Scene3d::build(snapshot)`` and ``update(change_set)``; the shared
   ``Camera`` of :need:`ARCH_UI_005`; ``view.to_3d``, ``view.to_2d`` and ``view.toggle_3d``
   commands; ``SectionPlane`` in editor state; ``render_image(size, camera) -> Image`` for
   exports and for agents.

   **Design.** *One camera, one canvas.* 2D and 3D are not two widgets with two cameras.
   There is one ``Camera`` (a target point on the board, a distance, yaw, pitch and a
   projection), and the 2D view is its limiting case: looking straight down with an
   orthographic projection. The 3D view is drawn in the same canvas pane by the same wgpu
   device, so tools, overlays, picking and presence work in both; picking in 3D is a ray
   against the scene instead of a point against the plane.

   *One snapshot, kept warm.* The scene is built from the same snapshot as the 2D render
   buffers and from the same tessellation, extruded by the layer stack, so the two views
   cannot disagree. It is a stage of the derived-data pipeline (:need:`ARCH_CORE_003`):
   built once after load by background-class jobs (one task per layer and per model file)
   and then patched from each commit's change set, so it is already current when the user
   asks for it. Its GPU buffers stay resident within a memory budget. Component models are
   meshes cached per model file. If the scene is not ready (just after load, or evicted
   under the budget), the transition starts at once with the board body and layer textures
   and the remaining meshes appear as they arrive; the switch never waits.

   *The transition.* Switching to 3D replaces the composited 2D image by the 3D scene seen
   through the same top-down orthographic camera, which gives the same picture, and then
   interpolates the camera to the 3D pose: pitch and yaw along the shortest arc, and the
   projection from orthographic to perspective by narrowing and widening the field of view
   while moving the camera so that the target keeps its size on screen. Layer colours fade
   to materials over the same interval. The target point is the centre of the 2D view, so
   the region the user was looking at stays in the middle at the same scale. Switching back
   runs the same path in reverse and ends on the exact 2D view. The animation lasts at most
   400 ms with eased timing, is drawn at the display's frame rate, and is interruptible:
   any input during it takes effect at once from the camera's current interpolated pose (an
   orbit drag continues from there; a second toggle reverses from there).

   *Shared state.* Selection, highlight, appearance and the cross-section plane are editor
   state (:need:`ARCH_UI_008`, :need:`ARCH_UI_009`), not view state, so they are the same
   before, during and after the transition without being copied. The section plane is one
   object: in 2D it is drawn as a section line; in 3D the scene is clipped against it and
   the cut faces are capped and coloured by material. The layer stack cross-section is that
   same cut of the real board model at a chosen place, so it shows the actual copper, vias
   with their true spans, and back-drills, beside the schematic 2D stack diagram drawn from
   ``LayerStack``.

   Presentation rendering is a physically based shading pass in the rasteriser, with
   hardware ray queries where the driver offers them.

.. arch:: 3D model kernel and export
   :id: ARCH_3D_002
   :status: new
   :crates: ticad-3d
   :satisfies: REQ_BRD_016, REQ_BRD_151, REQ_BRD_192, REQ_BRD_205, REQ_BRD_206, REQ_LIB_067, REQ_LIB_068,
      REQ_LIB_113, REQ_LIB_114, REQ_LIB_115, REQ_LIB_116, REQ_LIB_117, REQ_LIB_118, REQ_LIB_119,
      REQ_LIB_135, REQ_LIB_137, REQ_LIB_138, REQ_LIB_139, REQ_LIB_140, REQ_OUT_049, REQ_OUT_190

   **Responsibility.** Solid models: load STEP, IGES, VRML and X3D component and enclosure
   models through path variables (with bulk remapping of paths), embed them, place and align
   them on footprints, primitive
   bodies where no model exists, component height from a model, solid intersection for
   collision checks, and export of the board assembly as STEP, mesh and B-rep formats and 3D
   PDF.

   **Interfaces.** ``load_model(path) -> Solid``; ``mesh(&Solid, tolerance)``;
   ``intersect(a, b) -> Option<Overlap>``; ``export(snapshot, format, &Options)``.

   **Design.** Boundary representation needs a geometry kernel; OpenCASCADE is used through
   a binding and is confined to this crate behind a Cargo feature, so headless builds that
   need no solids do not link it. Mesh formats are written natively. The export is an output
   generator (:need:`ARCH_OUT_001`).
