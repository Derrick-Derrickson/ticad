Rendering
=========

One renderer draws the board for the window and for agents, so what an agent sees is what a
person sees.

.. arch:: GPU device layer and software fallback
   :id: ARCH_REND_001
   :status: partial
   :crates: ticad-gpu, ticad-render
   :satisfies: REQ_UI_001, REQ_UI_002, REQ_UI_282, REQ_UI_285, REQ_RUL_151

   **Responsibility.** Find and own the graphics device: adapter choice, a software adapter
   when no hardware one is usable, devices shared between rendering and compute, the queues
   through which threads submit GPU work, and the compute kernels other engines use.

   **Interfaces.** ``Gpu::new(prefer)``, ``Gpu::from_device``; ``compute_device()``;
   ``CapsuleBroadphase`` (pair finding for DRC); ``Gpu::kind() -> Hardware | Software`` read
   by the shell and the status bar.

   **Design.** wgpu, restricted to what Vulkan 1.2 guarantees (no optional features are
   required). The software fallback is a software Vulkan driver (Mesa lavapipe): the same
   pipeline on CPU threads, which is also how CI runs the GPU tests. When the chosen adapter
   is a software one, ticad says so in a message bar at startup and keeps an indicator in
   the status bar for as long as it runs (:need:`ARCH_UI_013`); headless commands print it
   once. The response-time and frame-rate requirements apply on a hardware GPU only; on the
   fallback the software rasteriser's threads count against the user's thread limit
   (:need:`ARCH_CORE_004`). An adapter may be chosen by name; with several GPUs, rendering
   and compute use different ones (:need:`ARCH_REND_006`). The render pass is submitted by the UI thread;
   compute passes are submitted by workers through a per-device queue and read back
   asynchronously, so no thread blocks on the GPU (:need:`ARCH_CORE_005`).

.. arch:: Board scene and 2D renderer
   :id: ARCH_REND_002
   :status: partial
   :crates: ticad-render
   :satisfies: REQ_UI_001, REQ_UI_003, REQ_UI_004, REQ_UI_253

   **Responsibility.** Draw the board: turn items into GPU primitives per layer, keep them
   up to date after each commit, and render any view of them at any size, antialiased, on
   screen or off.

   **Interfaces.** ``Scene::build(board)``; ``Gpu::upload(scene) -> GpuScene``;
   ``Gpu::draw(scene, view, target)`` and ``render(scene, view) -> Image``.

   **Design.** Exists: tracks, pads, vias and strokes are instanced capsules, polygons are
   triangles, grouped by layer; one pipeline renders to a window surface or an offscreen
   target. To add for large boards: buffers updated from the change set instead of rebuilt;
   each layer rendered to a cached texture at the current zoom and composited, so pan and
   zoom re-composite without redrawing geometry; and, while a new render is pending, the
   previous image shown shifted and scaled (UIG-108). *Parallelism:* tessellation and instance buffers are built per layer and tile on
   workers and uploaded by the UI thread in bounded pieces per frame, so a large rebuild
   never costs a frame. The pipeline takes a camera matrix, of which the 2D view is the top-down
   orthographic case (:need:`ARCH_UI_005`); the cached layer textures are used whenever the
   camera is top-down, and the 3D scene, built from the same tessellation, takes over as
   soon as it tilts (:need:`ARCH_3D_001`). Coverage antialiasing is computed in
   the fragment shader from the primitive's distance function, with a quality setting.

.. arch:: Appearance state
   :id: ARCH_REND_003
   :status: partial
   :crates: ticad-edit, ticad-render
   :satisfies: REQ_UI_006, REQ_UI_007, REQ_UI_008, REQ_UI_009, REQ_UI_013, REQ_UI_014, REQ_UI_079, REQ_UI_080,
      REQ_UI_081, REQ_UI_082, REQ_UI_083, REQ_UI_084, REQ_UI_085, REQ_UI_086, REQ_UI_087,
      REQ_UI_088, REQ_UI_089, REQ_UI_090, REQ_UI_094, REQ_UI_100, REQ_UI_101, REQ_UI_265,
      REQ_UI_283, REQ_RTE_131, REQ_RTE_159, REQ_RTE_166, REQ_RTE_167

   **Responsibility.** Everything that decides how the board looks but is not the board:
   visible layers and object classes, the active layer and layer order, opacity, filled or
   outline display, emphasis modes, zone display, net and net class colours, layer colour
   themes (the Standard default, colour-blind presets and user themes), visibility presets,
   and their import and export.

   **Interfaces.** ``Appearance`` value per view; ``Theme`` files; ``Preset`` files; commands
   such as ``layer.next`` and ``view.preset``; readable and writable through the API.

   **Design.** Today ``ViewRequest`` carries a layer filter and a highlight net, and the
   copper palette is fixed in ``ticad-render``. ``Appearance`` replaces both and is passed to
   the renderer as uniforms and a small colour table, so changing a colour or a visibility is
   a re-composite, not a rebuild. Themes follow the design guide's layer-colour rules
   (UIG-042, UIG-043, UIG-135). Net colours are design settings and are saved with the
   project.

.. arch:: Overlay renderer
   :id: ARCH_REND_004
   :status: partial
   :crates: ticad-render, ticad-ui
   :satisfies: REQ_UI_015, REQ_UI_016, REQ_UI_017, REQ_UI_018, REQ_UI_019, REQ_UI_021, REQ_UI_075, REQ_UI_076,
      REQ_UI_077, REQ_UI_095, REQ_UI_096, REQ_UI_098, REQ_UI_099, REQ_UI_146, REQ_BRD_109,
      REQ_BRD_196, REQ_RTE_042, REQ_RTE_043, REQ_RTE_068, REQ_RTE_107, REQ_RTE_162, REQ_RTE_164,
      REQ_RTE_165, REQ_RTE_168, REQ_RUL_153

   **Responsibility.** Draw what lies over the board and changes every frame: cursor and
   crosshair, grid, rulers, rubber bands and tool previews, selection and highlight,
   ratsnest, net-name, pad-number and via-span labels, lock and not-fitted indication,
   clearance outlines, DRC markers, back-drill indication, heads-up readouts, analysis and
   slack colouring, and the drawing-sheet border.

   **Interfaces.** ``Overlay`` display list (lines, polygons, text, markers in board
   coordinates) built per frame from editor state and the snapshot; drawn in its own pass
   over the composited board.

   **Design.** Offscreen views already have a labelled millimetre grid, markers and labels
   (``ticad-render::overlay``), and the GUI paints ratsnest, route head and heat map with
   egui. These converge on one display list so a person and an agent see the same overlays.
   The overlay pass is cheap by construction (bounded primitive counts, labels only above a
   pixel-size threshold), which is what lets it run every frame inside the latency budget
   while a board render is still pending.

.. arch:: Offscreen view service
   :id: ARCH_REND_005
   :status: exists
   :crates: ticad-render, ticad-engine
   :satisfies: REQ_UI_035, REQ_UI_237

   **Responsibility.** Render a view on request, without a window: a region, a size given
   in pixels or in a token budget, an appearance and overlays, returned as an image with the
   exact transform between pixels and millimetres.

   **Interfaces.** ``ViewRequest::resolve(board, token_model) -> View``; engine ``view``; tl
   ``?v``; MCP ``view``. ``TokenModel`` converts a token budget to pixel dimensions.

   **Design.** Exists and is what agents look through. It serves the GUI as well: the
   overview pane, library previews and output previews are offscreen views. View state set
   through the API (visible layers, extents, highlight) is an ``Appearance`` and a ``View``,
   the same values the canvas uses.

.. arch:: GPU compute and multiple GPUs
   :id: ARCH_REND_006
   :status: partial
   :crates: ticad-gpu, ticad-core, ticad-drc, ticad-zone, ticad-conn, ticad-route, ticad-fab
   :satisfies: REQ_UI_296, REQ_UI_297, REQ_UI_298

   **Responsibility.** Run the data-parallel stages of the heavy engines on the GPU where that
   is faster, spread that work over every GPU present, keep the rendering GPU free for
   frames, and guarantee that the results do not depend on where a stage ran.

   **Interfaces.** A ``Stage`` trait with ``run_cpu`` and ``run_gpu`` for each offloadable
   stage; ``GpuPool { render: Device, compute: Vec<Device> }`` built at startup; a per-stage
   dispatch table ``{stage, board size class} -> Cpu | Gpu`` filled by calibration;
   preferences ``gpu.render_adapter``, ``gpu.compute_adapters``, ``gpu.compute`` (auto, on,
   off); ``ticad bench gpu BOARD`` compares each stage both ways.

   **Design.** Exists in part: ``CapsuleBroadphase`` finds DRC candidate pairs on the GPU.
   Offloaded stages are those that are wide and branch-light: broad-phase pair finding for
   DRC, connectivity and routing (sort-and-sweep or LBVH over item bounds); rasterising zone
   fills, copper and outputs (Gerber-to-image comparison, plot rasterisation); distance fields
   and route-cost grids for routing search and placement scoring; thermal-relief and
   island candidate tests. Exact polygon booleans, the final clearance confirmation and the
   writers of text formats stay on the CPU. Each GPU stage produces *candidates*; the CPU
   confirms every one with exact integer geometry (:need:`ARCH_GEOM_001`), and GPU floating
   point only ever widens the candidate set by a safety margin, never decides a result. So
   the output is identical with the GPU on, off, on a different GPU or on lavapipe, which
   the identity check of :need:`ARCH_CORE_010` verifies on every push.

   *Choosing CPU or GPU.* A stage goes to the GPU when calibration says it is faster for the
   board's size class: below a few thousand items the upload and read-back cost more than
   the CPU pool saves. Calibration runs once per adapter and is cached; it is re-run when
   drivers change. The scheduler (:need:`ARCH_CORE_004`) treats a GPU as a worker: while a
   compute pass runs, CPU workers carry on with the CPU stages of the same job.

   *Several GPUs.* At startup every adapter is opened. The one driving the display renders;
   the others take compute. Compute work is split by the same data tiles as on the CPU
   (:need:`ARCH_CORE_009`), so it divides over any number of GPUs and the results are
   merged in tile order. With a single GPU, compute passes are submitted in slices of at
   most 1 ms of GPU time and the frame's render pass has priority, so a heavy check never
   holds a frame back (:need:`REQ_UI_281`). The user can choose the render GPU and the
   compute GPUs, or switch GPU compute off.
