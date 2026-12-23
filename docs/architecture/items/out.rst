Outputs, documentation and release
==================================

.. arch:: Output framework
   :id: ARCH_OUT_001
   :status: partial
   :crates: ticad-fab
   :satisfies: REQ_UI_012, REQ_OUT_010, REQ_OUT_015, REQ_OUT_025, REQ_OUT_041, REQ_OUT_081, REQ_OUT_184,
      REQ_OUT_185

   **Responsibility.** What all output generators share: a generator interface, settings
   and presets, which layers go into which file, the coordinate origin and top-view
   convention, variant filtering, refilling out-of-date zones first, and generators
   installed by the user.

   **Interfaces.** ``trait Generator { fn id(); fn settings() -> Schema; fn generate(&
   Snapshot, &Settings, &mut OutputSink) -> Result }``; presets and output definitions in
   ``ticad.toml``.

   **Design.** ``ticad.toml`` next to the board already defines BOM and placement outputs as
   templates (``[[output]]`` with columns, grouping, sorting and quoting), and
   ``write_fab_with`` runs them. That is the pattern for everything: a manufacturer's
   preferences are a configuration file the user holds, and ticad contains no preset for a
   named manufacturer. *Parallelism:* each file is a task, and a large layer is serialised tile by tile in
   parallel and concatenated in tile order, so the bytes do not depend on the thread count.
   Generators read a snapshot, so output never sees a half-applied edit,
   and write coordinates in the top-view convention whatever the canvas shows.

.. arch:: Gerber writer
   :id: ARCH_OUT_002
   :status: partial
   :crates: ticad-fab
   :satisfies: REQ_BRD_059, REQ_RTE_111, REQ_RUL_077, REQ_RUL_085, REQ_OUT_001, REQ_OUT_002, REQ_OUT_003,
      REQ_OUT_004, REQ_OUT_005, REQ_OUT_006, REQ_OUT_007, REQ_OUT_008, REQ_OUT_009, REQ_OUT_011,
      REQ_OUT_012, REQ_OUT_013, REQ_OUT_014, REQ_OUT_182

   **Responsibility.** Gerber files: one per layer with embedded apertures, X2 file,
   aperture and net attributes, X3 component files, the job file, units and precision, zone
   fills as regions, aperture macros on or off, file naming, mask and legend options, via
   tenting and protection. Every layer is plotted in positive polarity.

   **Interfaces.** ``gerber_layer(board, layer, name) -> String``; ``write_fab(board, dir,
   name)``; ``ticad fab``; MCP ``fab_export``.

   **Design.** Exists for copper, mask, paste, silkscreen and outline layers in X2 with the
   4.6 millimetre format, in which a coordinate's integer value is exactly the nanometre
   value. Output is compared with KiCad's by rasterising both (``gerber_read::rasterise``).
   Mask and paste openings come from the rule resolver's expansions. The remaining options
   are settings of this generator.

.. arch:: Drill and route data
   :id: ARCH_OUT_003
   :status: partial
   :crates: ticad-fab
   :satisfies: REQ_BRD_045, REQ_BRD_216, REQ_OUT_018, REQ_OUT_019, REQ_OUT_020, REQ_OUT_021, REQ_OUT_023,
      REQ_OUT_024, REQ_OUT_026, REQ_OUT_027, REQ_OUT_029, REQ_OUT_030, REQ_OUT_031, REQ_OUT_032

   **Responsibility.** Hole data: Excellon and Gerber X2 drill files, one per span, plated
   and non-plated apart or merged, slots drilled or routed, the outline as a route file,
   back-drill, counterbore and countersink data, tool tables with tolerances and finished
   sizes, drill maps and reports.

   **Interfaces.** ``excellon(board, plated) -> String``; a ``DrillTable`` computed once and
   used by the files, the map, the report and the drill table object on drawings.

   **Design.** Plated and non-plated Excellon files exist. The drill table is derived from
   padstacks and via spans (:need:`ARCH_MODEL_003`), so the same tool numbering and symbols
   appear in every output.

.. arch:: Intelligent manufacturing formats
   :id: ARCH_OUT_004
   :status: new
   :crates: ticad-fab
   :satisfies: REQ_BRD_047, REQ_RTE_111, REQ_OUT_033, REQ_OUT_034, REQ_OUT_035, REQ_OUT_036, REQ_OUT_037,
      REQ_OUT_038, REQ_OUT_039, REQ_OUT_040, REQ_OUT_182, REQ_OUT_191, REQ_OUT_192

   **Responsibility.** Single-package formats: ODB++, IPC-2581 revisions B and C with a BOM
   section, IPC-D-356 test netlist, GenCAD, and GDSII and region exports for
   electromagnetic simulation; with the layer stack, fabrication parameters, cavities and
   via protection carried in them, and export restricted to chosen layers and categories.

   **Interfaces.** Generators under :need:`ARCH_OUT_001`; a shared ``FabModel`` (layers with
   functions, features with net and component attributes, drill spans, stack) built once
   from a snapshot and serialised by each format.

   **Design.** ``FabModel`` is the common intermediate: Gerber, ODB++ and IPC-2581 differ in
   syntax far more than in content. A region export clips ``FabModel`` to a rectangle and
   keeps the nets and stack inside it.

.. arch:: Plot back-end
   :id: ARCH_OUT_005
   :status: new
   :crates: ticad-plot
   :satisfies: REQ_LIB_086, REQ_OUT_044, REQ_OUT_045, REQ_OUT_046, REQ_OUT_047, REQ_OUT_048, REQ_OUT_049,
      REQ_OUT_050, REQ_OUT_051, REQ_OUT_053, REQ_OUT_054, REQ_OUT_055, REQ_OUT_056,
      REQ_OUT_057, REQ_OUT_058, REQ_OUT_059, REQ_OUT_060, REQ_OUT_061, REQ_OUT_062, REQ_OUT_063,
      REQ_OUT_080, REQ_OUT_127, REQ_OUT_128

   **Responsibility.** Vector drawings of layers: PDF with searchable text, bookmarks,
   metadata and component pop-ups, SVG, DXF, PostScript and HPGL, printing; with scale,
   mirroring, corrections, drill marks, content filters, sketch mode, colour or monochrome,
   background, and not-fitted display.

   **Interfaces.** ``trait Plotter { line, arc, polygon, text, begin_layer, begin_page }``
   with one implementation per format; ``plot(snapshot, &Appearance, &PlotOptions, &mut dyn
   Plotter)``.

   **Design.** One traversal of the board drives every vector format, and it takes the same
   ``Appearance`` value as the screen renderer, so a plot's layer set and colours are chosen
   the way a view's are. Text is emitted as text where the format has it. Footprint images,
   drawings and panel drawings plot through the same interface.

.. arch:: Placement, BOM and assembly data
   :id: ARCH_OUT_006
   :status: partial
   :crates: ticad-fab
   :satisfies: REQ_LIB_103, REQ_OUT_066, REQ_OUT_067, REQ_OUT_068, REQ_OUT_069, REQ_OUT_070, REQ_OUT_071,
      REQ_OUT_072, REQ_OUT_073, REQ_OUT_074, REQ_OUT_075, REQ_OUT_076, REQ_OUT_091

   **Responsibility.** Component data for assembly: placement files with selectable columns,
   units, rotation convention, side handling and filters; bills of materials with
   user-defined columns, grouping, sorting and filtering in CSV, XLSX, HTML and PDF;
   component parameters and supplier data from user-configured sources; and an interactive
   HTML assembly guide.

   **Interfaces.** ``outputs::render_output(board, name, &OutputSpec)``; ``position_csv``;
   template placeholders such as ``{ref}``, ``{x}``, ``{rot}``, ``{field:NAME}``.

   **Design.** Exists: template-driven BOM and placement outputs with natural sorting,
   grouping and exclusion flags, deterministic for identical input, and a placement CSV that
   CI compares byte for byte with KiCad's. Other formats are further renderings of the same
   rows. Supplier data comes through the provider interface of :need:`ARCH_LIB_006`.

.. arch:: Drawing documents
   :id: ARCH_OUT_007
   :status: new
   :crates: ticad-doc
   :satisfies: REQ_OUT_028, REQ_OUT_092, REQ_OUT_093, REQ_OUT_094, REQ_OUT_095, REQ_OUT_096, REQ_OUT_097,
      REQ_OUT_098, REQ_OUT_099, REQ_OUT_100, REQ_OUT_107, REQ_OUT_112, REQ_OUT_113, REQ_OUT_115,
      REQ_OUT_116, REQ_OUT_117, REQ_OUT_118, REQ_OUT_119, REQ_OUT_120, REQ_OUT_121, REQ_OUT_122,
      REQ_OUT_123, REQ_OUT_124, REQ_OUT_125, REQ_OUT_127, REQ_OUT_128, REQ_OUT_129, REQ_OUT_183

   **Responsibility.** Fabrication and assembly drawings: a multi-sheet drawing editor,
   board, assembly, section, detail and realistic views linked to the board, tables (stack,
   drill, parts, impedance, user), notes and callouts, drawing sheets with fields and
   revision blocks, out-of-date detection and update keeping manual annotations, and PDF,
   DXF and print output.

   **Interfaces.** ``Drawing`` document: sheets holding ``ViewRef { region, layers,
   appearance, scale }``, annotation objects (those of :need:`ARCH_MODEL_006`) and tables
   with a source. Edited with the same commands, tools and canvas as a board.

   **Design.** A view on a drawing is a reference, not a copy: it is rendered from the board
   snapshot through the plot back-end. A drawing records the board revision it was last
   updated from, which is the out-of-date test. Manual annotations are anchored to board
   features, so they survive an update.

.. arch:: Panel documents
   :id: ARCH_OUT_008
   :status: new
   :crates: ticad-doc
   :satisfies: REQ_OUT_130, REQ_OUT_131, REQ_OUT_132, REQ_OUT_133, REQ_OUT_134, REQ_OUT_135, REQ_OUT_136,
      REQ_OUT_137, REQ_OUT_138, REQ_OUT_139, REQ_OUT_140, REQ_OUT_141, REQ_OUT_142, REQ_OUT_143

   **Responsibility.** Manufacturing panels: step-and-repeat instances of one or more boards
   linked to their sources, rails, tabs and mouse bites, V-scores, router paths, fiducials,
   tooling holes, labels, coupons, a panel check, panel outputs with per-instance references,
   and the panel drawing.

   **Interfaces.** ``Panel`` document: ``Instance { board, transform }`` plus panel-only
   items; ``Panel::flatten() -> Board`` for checking and output.

   **Design.** Flattening produces an ordinary board, so DRC and every output generator work
   on a panel unchanged; instances are re-read from their source boards when those change.

.. arch:: Output jobs and release
   :id: ARCH_OUT_009
   :status: new
   :crates: ticad-project, ticad-fab
   :satisfies: REQ_RUL_169, REQ_OUT_144, REQ_OUT_145, REQ_OUT_146, REQ_OUT_147, REQ_OUT_149, REQ_OUT_150,
      REQ_OUT_151, REQ_OUT_152, REQ_OUT_153, REQ_OUT_154, REQ_OUT_155, REQ_OUT_156, REQ_OUT_157,
      REQ_OUT_158, REQ_OUT_159, REQ_OUT_160, REQ_OUT_161, REQ_OUT_163, REQ_OUT_171, REQ_OUT_172,
      REQ_OUT_173, REQ_OUT_174, REQ_OUT_175, REQ_OUT_176, REQ_OUT_177

   **Responsibility.** Generating outputs as a repeatable process: output jobs as text files
   listing generators with variant and settings, path and name templates, validation steps
   (DRC, netlist consistency, outputs up to date), copy and external-command steps, archive,
   combined PDF and manifest with checksums, per-output status, stale-output detection,
   gating on violations, and numbered releases frozen from a clean working copy.

   **Interfaces.** ``Job`` file (TOML) in the project; ``run_job(job, &JobCtx) -> Vec<
   StepResult>``; ``ticad job FILE``; ``release(number)``.

   **Design.** A job is a list of steps run in order as one background job; a failed
   validation step stops it. Each generated file is recorded with the board revision and a
   checksum, which gives stale detection and the manifest. Outputs are deterministic, so a
   release can be reproduced from its revision and compared.

.. arch:: Fabrication data viewer and comparison
   :id: ARCH_OUT_010
   :status: partial
   :crates: ticad-fab, ticad-ui
   :satisfies: REQ_LIB_176, REQ_OUT_043, REQ_OUT_164, REQ_OUT_165, REQ_OUT_166, REQ_OUT_167, REQ_OUT_168,
      REQ_OUT_169, REQ_OUT_170, REQ_OUT_178, REQ_OUT_187

   **Responsibility.** Read manufacturing data back: display Gerber, Excellon and job files
   with per-layer visibility, display modes, measurement and attribute highlighting; preview
   an output before writing it; compare outputs with the board and one release with another;
   convert Gerber and drill data to board objects.

   **Interfaces.** ``gerber_read::parse -> FabLayer``; a viewer document shown on the
   standard canvas; ``compare(outputs, snapshot) -> Vec<Difference>``.

   **Design.** A Gerber reader and rasteriser exist, used to verify ticad's own output. The
   viewer loads parsed layers as a read-only board of graphics, so navigation, measurement
   and layer control are the canvas's own. Comparison with the board is the check that the
   files say what the design says. Rasterising a layer to a bitmap (``raster_stage``) is a
   ``Stage`` (:need:`ARCH_REND_006`): the CPU scan converter and the GPU compute kernel both
   sample pixel centres without anti-aliasing, the GPU leaves pixels on or near a shape edge
   undecided, and the CPU decides those with an integer predicate, so the bitmaps are equal
   pixel for pixel. A comparison rasterises both layers, groups differing pixels into candidate
   regions and confirms each with exact geometry at finer sample points. Writers of text formats
   stay on the CPU.

.. arch:: Test and stencil data
   :id: ARCH_OUT_011
   :status: new
   :crates: ticad-fab
   :satisfies: REQ_OUT_085, REQ_OUT_086, REQ_OUT_087, REQ_OUT_088, REQ_OUT_089, REQ_OUT_090

   **Responsibility.** Data for test and paste: the test point report, probe locations for
   in-circuit and flying-probe test, fixture drill files, paste layers for stencils with
   per-pad expansion applied, and step-stencil zones.

   **Interfaces.** Generators under :need:`ARCH_OUT_001` reading test-point designations and
   resolved paste shapes.

   **Design.** Probe checks are those of :need:`ARCH_DRC_009`; this item only writes the
   data.

.. arch:: Reports and statistics
   :id: ARCH_OUT_012
   :status: partial
   :crates: ticad-engine, ticad-fab
   :satisfies: REQ_BRD_050, REQ_BRD_138, REQ_BRD_139, REQ_RTE_148, REQ_RUL_181, REQ_RUL_182, REQ_RUL_185,
      REQ_RUL_186, REQ_OUT_083, REQ_OUT_179, REQ_OUT_180

   **Responsibility.** Facts about the board as text and tables: board statistics,
   placement statistics and utilisation, copper coverage per layer, component report, layer
   stack table and report, controlled-impedance report, and reports from queries and
   scripts.

   **Interfaces.** Engine ``info``, ``footprints``, ``unrouted`` (tl ``?i``, ``?f``, ``?u``;
   MCP ``board_info``, ``footprints``, ``unrouted``); ``report(kind, format) -> text``.

   **Design.** The text summaries agents read today are the first reports. Each report is a
   function from a snapshot to rows, rendered as text, CSV or a table object, so a report an
   agent reads and a table placed on a drawing have the same content.
