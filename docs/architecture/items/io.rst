Persistence and data exchange
=============================

Files ticad reads and writes other than manufacturing outputs (those are in :doc:`out`).

.. arch:: Native board file
   :id: ARCH_IO_001
   :status: exists
   :crates: ticad-sexpr, ticad-model, ticad-core
   :satisfies: REQ_UI_242, REQ_UI_243, REQ_UI_259, REQ_LIB_112, REQ_LIB_113

   **Responsibility.** Read and write the board as a text file, losing nothing ticad does
   not understand, and writing the same bytes for the same board on every platform.

   **Interfaces.** ``ticad_sexpr::parse`` and ``prettify``; ``ticad_model::read::load``;
   ``ticad_core::save::update_tree``; ``Session::save``.

   **Design.** The native format is KiCad's ``.kicad_pcb``. The reader keeps the parsed tree
   with every atom's source text; saving rewrites only the nodes of items that changed and
   formats the result exactly as KiCad does, so an unchanged board saves byte-identical and
   a ticad edit shows as a minimal diff. Footprints, padstacks and (optionally) 3D model data
   are embedded in the board file, so a board opens without its libraries. Data KiCad's
   format has no place for (variants, waivers beyond KiCad's exclusions, review comments,
   generated-object parameters) is written as properties KiCad preserves, or in the project
   file (:need:`ARCH_IO_002`) when it is not part of the board proper. CI round-trips the
   corpus through ticad and compares.

.. arch:: Project and design settings store
   :id: ARCH_IO_002
   :status: partial
   :crates: ticad-project
   :satisfies: REQ_UI_101, REQ_UI_220, REQ_UI_223, REQ_BRD_082, REQ_OUT_175, REQ_OUT_177

   **Responsibility.** Everything stored with a design but outside the board geometry: the
   project file, design rules file, net classes, net colours, layer presets, grid choices,
   output configuration, the project revision, text and path variables; and templates and
   archives of a whole project.

   **Interfaces.** ``Project::open(dir)`` giving typed access to ``<name>.kicad_pro``,
   ``<name>.kicad_dru`` and ``ticad.toml``; ``resolve_path("${VAR}/...")``; ``new_from
   _template``; ``archive``.

   **Design.** Reading is partly there: ``ticad-model::read::apply_project`` takes net
   classes, board minimums and ignored checks from the KiCad project file, ``ticad-drc`` reads the custom
   rules file, and ``ticad-fab`` reads ``ticad.toml``. These are gathered into one crate that
   also writes them. Design settings travel with the design; user preferences
   (:need:`ARCH_UI_012`) never do. All files are text and written deterministically.

.. arch:: Board import translators
   :id: ARCH_IO_003
   :status: new
   :crates: ticad-interop
   :satisfies: REQ_LIB_169, REQ_LIB_170, REQ_LIB_171, REQ_LIB_172, REQ_LIB_176, REQ_LIB_177, REQ_LIB_182,
      REQ_OUT_043

   **Responsibility.** Turn another tool's board file, or manufacturing data, into a ticad
   board, and say what could not be translated.

   **Interfaces.** ``trait Importer { fn probe(&[u8]) -> bool; fn import(path, &ImportOptions)
   -> (Board, ImportReport) }``, one implementation per format (Altium, Allegro, PADS, Eagle,
   EasyEDA files on disk, IPC-2581 for the layer stack, Gerber and drill data for
   reconstruction). ``ImportOptions`` carries the layer mapping. The command line exposes the
   same options as the dialog.

   **Design.** Each importer builds a ``Board`` through the public model and rule types, so
   an imported board is indistinguishable from a native one. The report lists every dropped
   or approximated item with its source location. Importers read files only; nothing is
   fetched from a network.

.. arch:: Graphics and image import
   :id: ARCH_IO_004
   :status: new
   :crates: ticad-interop
   :satisfies: REQ_BRD_012, REQ_BRD_022, REQ_BRD_233, REQ_LIB_179, REQ_LIB_180, REQ_LIB_181

   **Responsibility.** Bring drawings and pictures in as board or footprint graphics: DXF
   and SVG with unit, scale, origin and layer mapping; raster images traced to polygons;
   reference bitmaps shown under the board for tracing and kept out of outputs.

   **Interfaces.** ``import_graphics(path, &GraphicsOptions) -> Vec<Graphic>`` returned as a
   commit the user places; ``trace_image(image, threshold, size) -> Vec<Polygon>``;
   ``ReferenceImage`` board item on a non-fabricated layer.

   **Design.** DXF and SVG are parsed natively; both are open formats and no other drawing
   format is read. Curves stay arcs and Béziers where the
   model has them and are flattened only where it does not.

.. arch:: Netlist, engineering change and schematic link
   :id: ARCH_IO_005
   :status: partial
   :crates: ticad-engine, ticad-interop
   :satisfies: REQ_BRD_136, REQ_BRD_182, REQ_BRD_190, REQ_BRD_201, REQ_RTE_035, REQ_RUL_025, REQ_RUL_026,
      REQ_RUL_112, REQ_RUL_205, REQ_RUL_206, REQ_LIB_154, REQ_LIB_155, REQ_LIB_156, REQ_LIB_157,
      REQ_LIB_158, REQ_LIB_159, REQ_LIB_160, REQ_LIB_161, REQ_LIB_162, REQ_LIB_166, REQ_LIB_167,
      REQ_LIB_168

   **Responsibility.** The boundary with schematic capture: read netlists, compute and
   present the change list against the board, apply the accepted changes, record them, and
   send board-side changes (references, footprints, pin and gate swaps) back as a change
   list. ticad has no schematic editor: cross-selection with an external schematic
   tool goes through a documented connector, switched on or off by the user.

   **Interfaces.** ``read_netlist(path) -> Netlist`` (KiCad netlist today; generic ASCII and
   Telesis readers to add); ``plan_update(board, netlist, options) -> Eco``; ``Eco::apply ->
   commit``; ``back_annotation(board) -> ChangeList``; a connector on the
   inter-process API (:need:`ARCH_API_004`) carrying selection and highlight messages for
   components, pins and nets in both directions.

   **Design.** ``netlist`` import exists in ``ticad-engine::structure`` and adds, updates and
   re-nets footprints from footprint libraries. It currently applies at once; the target
   splits it into plan, review and apply, with per-change exclusion. Footprints are matched
   by the persistent symbol path, falling back to the reference. Swap groups come from the
   netlist; a swap is a commit that re-nets pads and copper and adds a back-annotation entry,
   and automatic swap optimisation is a search over such commits that shortens the ratsnest.
   The connector maps the schematic tool's component, pin and net names onto the selection
   (:need:`ARCH_UI_008`) and reports ticad's selection back; any schematic tool that speaks
   the documented messages can use it.

.. arch:: Recovery journal, file watching and local history
   :id: ARCH_IO_006
   :status: partial
   :crates: ticad-project, ticad-ui
   :satisfies: REQ_UI_180, REQ_UI_181, REQ_UI_182, REQ_UI_183, REQ_UI_184, REQ_UI_185, REQ_UI_186, REQ_UI_213

   **Responsibility.** Never lose work and never silently overwrite it: a recovery journal
   that records every change, and the edit in progress, on disk within a second; recovery
   from it after a crash, a kill or a power loss; a timestamped local history of saved
   versions; revert to saved; and detection of files changed on disk by another program.

   **Interfaces.** ``Journal::open(board path)``, ``append(Record)``, ``replay() ->
   (commits, tool state)``, ``compact(saved revision)``; records are ``Base { board file
   hash, revision }``, ``Commit { operations, author, time }`` and ``ToolState { tool,
   steps }``. ``History::record(board_text, kind)``, ``list``, ``restore``. A watcher that
   emits ``FileChanged`` for the board, rules and library files.

   **Design.** *Journal.* An append-only file beside the board (never the board file
   itself). Each record is length-prefixed and checksummed. Commits are written in the
   serialised form already used to replicate them between peers (:need:`ARCH_NET_001`), so
   there is one encoding of an operation. The commit thread hands each commit to the
   *journal writer*, a service thread, over a channel and carries on; the writer appends and
   calls ``fdatasync``, taking together whatever arrived while the previous sync was in
   flight. A change is therefore durable typically within tens of milliseconds and always
   within the one-second bound; if the disk falls behind, the status bar says so. Neither
   the UI thread nor the commit thread ever waits for the disk.

   *Edits in progress.* A tool with uncommitted steps (a partly routed track, a polygon
   half drawn, a drag) publishes its state as abstract steps, the same form in which tools
   are driven (:need:`ARCH_UI_006`). The latest state is written as a ``ToolState`` record
   when it changes, at most twice a second; a later record or a commit supersedes it.

   *Recovery.* On opening a board, a journal whose base matches the board file means the
   last session did not end with a save. ticad loads the board, replays the commits in order
   (they are deterministic, and derived data is recomputed, not stored), re-enters the tool
   with its recorded steps, and says in a message bar how many changes were recovered, with
   the choice to discard them. A torn final record fails its checksum and is dropped. If the
   board file has changed since the journal's base, the journal's result is offered as a
   separate recovered version instead of being applied. Replayed commits are back on the
   undo stack.

   *Compaction.* Saving writes the board to a temporary file, syncs it, renames it over the
   board and syncs the directory, then starts a new journal with the new base and deletes
   the old one. The journal never grows beyond one unsaved session. At a user-set interval,
   and if the user wishes, the journalled state is also added to the local history.

   *History and watching.* Local history is a directory of compressed board texts with an
   index; because saves are deterministic, identical versions are stored once. Watching
   exists: the GUI's ``Live::watch`` reloads the board and rules when they change on disk
   and there are no local edits.

.. arch:: Git integration
   :id: ARCH_IO_007
   :status: new
   :crates: ticad-project, ticad-ui
   :satisfies: REQ_UI_240, REQ_UI_241, REQ_UI_292, REQ_UI_291

   **Responsibility.** Git from inside ticad, on the project as a whole: init, clone, status,
   stage, commit, push, pull, fetch, branch, switch, merge, rebase, tag, stash and revert;
   per-file status in the project tree; and the commit history as a branch graph from which
   any two commits can be compared.

   **Interfaces.** ``trait Vcs`` with one method per operation, implemented on libgit2 (the
   ``git2`` crate); ``git.*`` commands in the registry, so every operation is also a tl
   command and an MCP tool; a History panel drawing the commit graph; ``git.diff A B`` opens
   the board comparison (:need:`ARCH_IO_009`) between two commits.

   **Design.** libgit2 is chosen because it implements the whole list today, including
   merge, rebase and stash, in-process and without a ``git`` executable; it sits behind the
   trait so that a pure-Rust implementation can replace it. Repositories are ordinary Git
   repositories, usable with any other Git client. Operations that use the network or walk
   large histories are jobs. Three properties of the rest of the architecture make Git
   useful on boards rather than merely available: files are text and written
   deterministically, so an unchanged board is an empty diff (:need:`ARCH_IO_001`); objects
   have stable UUIDs, so a change is attributable to an object; and a board loads from a
   blob, without a checkout, so any commit can be opened, compared or rendered. For a merge,
   rebase, stash-pop or revert that touches a board file, ticad does not let Git merge the
   text: it runs the board merge (:need:`ARCH_IO_010`) and stages the result. Credentials
   come from the user's Git configuration and credential helpers.

.. arch:: Board comparison
   :id: ARCH_IO_009
   :status: partial
   :crates: ticad-engine, ticad-project
   :satisfies: REQ_RUL_203, REQ_RUL_208, REQ_OUT_169, REQ_UI_292

   **Responsibility.** Compare two boards, or two versions of one, object by object: added,
   removed and changed objects, nets, components and design rules, as a list and on the
   canvas, with navigation between differences.

   **Interfaces.** ``compare(a: &Board, b: &Board) -> BoardDiff``; each entry has an object,
   the properties that differ, and a location. Sources for either side: the open board, a
   checkpoint, a file, a Git commit, a history entry, a peer's board. Engine ``diff`` (tl
   ``diff``, MCP ``diff``).

   **Design.** The engine's ``diff`` already compares the board with a checkpoint by item.
   The general form matches objects by UUID, then unmatched objects by kind and geometry (so
   a track deleted and redrawn identically is not reported), and compares matched objects
   property by property through the property table (:need:`ARCH_EDIT_004`). Derived data
   (zone fills, markers) is excluded and reported only as "refill needed". The diff is drawn
   by rendering both boards with the shared renderer and tinting the differing objects.
   The same routine compares violation lists between revisions and the outputs of two
   releases.

.. arch:: Three-way board merge
   :id: ARCH_IO_010
   :status: new
   :crates: ticad-project, ticad-core
   :satisfies: REQ_UI_291, REQ_UI_290

   **Responsibility.** Merge two versions of a board against their common ancestor object
   by object, apply everything that does not conflict, and put each conflict on the canvas
   for the user to resolve.

   **Interfaces.** ``merge(base, ours, theirs) -> Merged { board, conflicts }``; a
   ``Conflict`` names an object and holds both versions; ``merge.take_ours``,
   ``merge.take_theirs``, ``merge.take_both`` and ``merge.edit`` commands, per conflict or
   for all; ``ticad merge-driver BASE OURS THEIRS`` so that command-line Git uses the same
   merge (registered in ``.gitattributes`` for board, footprint and rule files).

   **Design.** Each side is diffed against the base (:need:`ARCH_IO_009`), giving two sets of
   per-object, per-property changes. A change made on one side only is applied. The same
   change on both sides is applied once. Different changes to the same property of the same
   object, or a change on one side to an object deleted on the other, is a conflict. Nets
   and net classes merge by name; rules merge as objects of the rule set; settings merge key
   by key. Zone fills and other derived data are never merged: they are regenerated.
   The merged board opens with ours applied for each conflict and the conflicts listed in a
   panel; on the canvas both versions of a conflicting object are drawn, tinted, and the
   user picks one, keeps both, or edits. The merge cannot be committed while conflicts
   remain. Because object-level merging can combine two edits that are each legal into
   something that is not (two tracks through one gap), DRC and connectivity run on the
   result and their findings are shown with the conflicts. The output is written by the
   deterministic writer, so a merge that changes nothing writes nothing. The same routine
   reconciles a co-editing peer that was offline too long (:need:`ARCH_NET_005`).

.. arch:: Export to other design tools
   :id: ARCH_IO_008
   :status: new
   :crates: ticad-interop
   :satisfies: REQ_RTE_151, REQ_RTE_152, REQ_LIB_174, REQ_LIB_175, REQ_LIB_190, REQ_LIB_191

   **Responsibility.** Write the board for tools that are not manufacturers: SPECCTRA DSN for
   external autorouters and SES back in, GenCAD, P-CAD ASCII, HyperLynx and Altium ASCII PcbDoc
   (keeping the Altium identities an imported board carries).

   **Interfaces.** ``trait Exporter { fn export(&Board, &Options) -> Files }`` shared with
   the output generators (:need:`ARCH_OUT_001`), so each is also an output-job step and a
   command-line export. ``import_ses(board, path) -> commit``.

   **Design.** A SES import is one commit, so an external router's result is undone in one
   step like any other routing run.

.. arch:: Mechanical CAD exchange
   :id: ARCH_MCAD_001
   :status: new
   :crates: ticad-interop, ticad-3d
   :satisfies: REQ_BRD_014, REQ_BRD_015, REQ_BRD_016, REQ_LIB_141, REQ_LIB_142, REQ_LIB_143, REQ_LIB_144,
      REQ_LIB_145, REQ_LIB_146, REQ_LIB_147, REQ_LIB_151, REQ_LIB_152, REQ_OUT_190

   **Responsibility.** Exchange the board outline, cut-outs, holes, rule areas and component
   positions with mechanical CAD: IDF import and export, IDX baseline and incremental
   proposals with item-by-item review and a transaction history, and ownership flags that
   stop electrical edits moving mechanically fixed objects.

   **Interfaces.** ``idf::read``, ``idf::write``; ``idx::Baseline``, ``idx::Proposal`` with
   ``accept(item)`` and ``reject(item)``; a ``mechanical_owner`` flag on items that the
   commit layer treats as a lock.

   **Design.** Only documented, vendor-neutral formats: an incoming IDX proposal is turned
   into an ``Eco``-style change list (the same review mechanism as :need:`ARCH_IO_005`), and
   accepted items become one commit. Deriving an outline from a face of a STEP body uses the
   B-rep kernel of :need:`ARCH_3D_002`.
