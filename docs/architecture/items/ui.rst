User interface
==============

The GUI follows the user interface design guide (``docs/requirements/ui_design_guide.rst``,
rules UIG-001 to UIG-140), which lives with the requirements. It is split in two: ``ticad-edit``, a headless crate
holding the editor state and logic (commands, selection, tools, snapping, appearance), and
``ticad-ui``, which presents that state with egui on wgpu. The split is what gives agents
parity: anything the GUI can do is a command acting on state that exists without a window.

.. arch:: Application shell and frame loop
   :id: ARCH_UI_001
   :status: partial
   :crates: ticad-ui
   :satisfies: REQ_UI_001, REQ_UI_004, REQ_UI_253, REQ_UI_281, REQ_UI_282

   **Responsibility.** The window, the event loop and the frame: receive input, update
   editor state, draw, present, and measure how long that took.

   **Interfaces.** winit event loop; egui for chrome; the board canvas as a wgpu pass in the
   same frame; ``LatencyProbe`` recording, per input event, receipt time and present time.

   **Design.** Exists as ``ticad-ui::App`` (winit, egui 0.37, egui-wgpu), drawing the canvas
   with the shared renderer. To change, as the design guide lists: redraw on input and on
   change only, not continuously; choose the lowest-latency present mode the driver offers
   (mailbox, else immediate, else FIFO with one frame of latency); never call the engine
   from the frame; scale for high-DPI displays from the window's scale factor. The latency
   histogram is shown in a debug overlay and asserted in CI on the reference boards
   (UIG-106).

.. arch:: Workspace, docking and documents
   :id: ARCH_UI_002
   :status: new
   :crates: ticad-ui
   :satisfies: REQ_UI_189, REQ_UI_190, REQ_UI_191, REQ_UI_192, REQ_UI_193, REQ_UI_194, REQ_UI_280

   **Responsibility.** The main window's structure: menubar, toolbars, tool options bar,
   toolbox, dock areas, command line and status bar; panels that dock, float, tab and hide;
   several boards open as tabs, tiles or separate windows; several views of one board; and
   layouts that persist and reset.

   **Interfaces.** ``egui_tiles`` tree of panes; ``trait Panel { id, title, ui(&mut self,
   &EditorState) }``; ``Workspace`` presets serialised with preferences.

   **Design.** The current GUI has one fixed side panel and one bottom panel. The window
   anatomy is fixed by the design guide (UIG-007 onwards). Each open board has its own
   commit thread and editor state; a second view of a board is a second ``View`` and
   ``Appearance`` over the same snapshot. Floating panes are egui viewports, which are
   native windows and so can sit on another monitor.

.. arch:: Command registry
   :id: ARCH_UI_003
   :status: new
   :crates: ticad-edit
   :satisfies: REQ_UI_195, REQ_UI_196, REQ_UI_197, REQ_UI_198, REQ_UI_236, REQ_UI_263, REQ_UI_268, REQ_UI_277,
      REQ_UI_278

   **Responsibility.** The single list of everything a user can do. A command has a stable
   ID (``<group>.<action>``), title, description, keywords, menu location, icon, default
   bindings, typed parameters, and an enabled test that gives a reason when false.

   **Interfaces.** ``Registry::register(CommandSpec, handler)``; ``invoke(id, params) ->
   Reply``. Menus, toolbars, context menus, the command palette, tooltips, shortcuts, the
   command line, tl, MCP, the API and plugins all go through ``invoke``.

   **Design.** This is the mechanism behind command parity (UIG-063 to UIG-067, UIG-139).
   The tl long name of a command *is* its ID and its MCP tool name is the ID with ``.``
   replaced by ``_``; the tl parser and the MCP tool list are generated from the registry,
   so a command cannot exist in one front-end and not another. Existing tl short forms
   (``@``, ``>``, ``v``, ``ck``) and MCP tool names (``route_begin``, ``board_open``) are
   kept as aliases. A lint in CI checks every entry is complete and that no released ID has
   changed. Menus and toolbars are data over the registry, which is what makes them
   customisable.

.. arch:: Input mapping and shortcuts
   :id: ARCH_UI_004
   :status: new
   :crates: ticad-edit, ticad-ui
   :satisfies: REQ_UI_027, REQ_UI_029, REQ_UI_032, REQ_UI_033, REQ_UI_201, REQ_UI_202, REQ_UI_203, REQ_UI_204,
      REQ_UI_205, REQ_UI_206, REQ_UI_207, REQ_UI_208, REQ_UI_284

   **Responsibility.** Turn keys, buttons, wheel, touchpad gestures and mouse strokes into
   command invocations: bindings for any command to any key, single keys and multi-key
   sequences, conflict detection, search, import, export and a printable reference, shortcut
   presets reproducing other tools' defaults, and mouse and touchpad settings.

   **Interfaces.** ``Keymap`` (context, key sequence) -> command ID, stored as a text file;
   ``Keymap::resolve(event, context)`` returning a command, a pending sequence or nothing.

   **Design.** Today keys are read inside the canvas handler. A sequence in progress is
   shown in the status bar at once (the visible response the 5 ms rule requires). Presets are
   keymap files shipped with ticad (UIG-136); the user's keymap is a preset plus overrides.

.. arch:: Canvas view controller
   :id: ARCH_UI_005
   :status: partial
   :crates: ticad-edit, ticad-ui
   :satisfies: REQ_UI_010, REQ_UI_011, REQ_UI_022, REQ_UI_023, REQ_UI_024, REQ_UI_025, REQ_UI_026, REQ_UI_027,
      REQ_UI_028, REQ_UI_029, REQ_UI_030, REQ_UI_031, REQ_UI_034, REQ_UI_035, REQ_UI_036,
      REQ_UI_037, REQ_UI_038, REQ_UI_039, REQ_UI_042

   **Responsibility.** Where the canvas is looking, in 2D and in 3D: zoom about the cursor,
   fit commands, zoom to area, presets, view history, panning by drag, keys, wheel and
   touchpad, auto-pan during tools, the overview pane, saved viewports, jump to a location
   or object, the flipped view, scrollbars, and the camera that the 2D and 3D views share.

   **Interfaces.** ``Camera { target, distance, yaw, pitch, projection, flip }`` per canvas;
   ``Camera::top_down(centre, scale)`` is the 2D view and is what ``View`` becomes;
   ``Camera::ray(screen point)`` and ``to_board`` / ``to_screen`` used by every tool, so
   tools work unchanged in a flipped view and on the board plane in a tilted one;
   ``CameraAnimation { from, to, start, duration }``; view commands
   (``view.zoom_fit_board``, ``view.toggle_3d`` and others).

   **Design.** Pan and zoom exist in the GUI and ``View`` is already the renderer's type
   with exact pixel-to-millimetre transforms; in the top-down case the camera reduces to
   exactly that transform, so 2D work loses no precision. A view change is editor state
   only: it never touches the commit thread and is answered in the same frame. Animated
   changes (the 2D to 3D transition of :need:`ARCH_3D_001`, zoom to fit) are a
   ``CameraAnimation`` evaluated each frame on the UI thread; an input during one replaces
   it, starting from the pose reached. View history and saved viewports store cameras, so
   they return to a 3D pose as well as a 2D one.

.. arch:: Tool framework
   :id: ARCH_UI_006
   :status: partial
   :crates: ticad-edit
   :satisfies: REQ_UI_179, REQ_UI_209, REQ_UI_210, REQ_UI_211, REQ_BRD_120, REQ_RTE_044, REQ_RUL_172

   **Responsibility.** Commands that stay active on the canvas: one state machine per tool
   (select, move, route, draw, measure), with common behaviour for Escape, returning to the
   selection tool, repeat last command, stepping back within a tool, command-then-pick and
   select-then-command, per-tool options, editing modes, and the rule-enforcement mode.

   **Interfaces.** ``trait Tool { fn on_input(&mut self, &Input, &Snapshot) -> ToolStep; fn
   preview(&self) -> Overlay; fn options(&self) -> Schema }`` where a ``ToolStep`` may yield
   commands for the engine.

   **Design.** The GUI has select, move and route modes written inline. As tools they become
   headless: a tool consumes abstract input (a point, a key, a typed value) and emits
   commands, so the same tool is driven by the mouse, by typed coordinates, or by an agent
   stepping it. Tool previews use only bounded queries on the snapshot; the engine sees a
   command when a step is confirmed. The tool options bar is generated from ``options``.

.. arch:: Grids, snapping and coordinate input
   :id: ARCH_UI_007
   :status: new
   :crates: ticad-edit
   :satisfies: REQ_UI_040, REQ_UI_041, REQ_UI_043, REQ_UI_044, REQ_UI_045, REQ_UI_046, REQ_UI_047, REQ_UI_048,
      REQ_UI_049, REQ_UI_050, REQ_UI_051, REQ_UI_052, REQ_UI_053, REQ_UI_054, REQ_UI_055,
      REQ_UI_056, REQ_UI_057, REQ_UI_058, REQ_UI_059, REQ_UI_060, REQ_UI_061, REQ_UI_062,
      REQ_UI_063, REQ_UI_064, REQ_UI_065, REQ_UI_066, REQ_UI_069, REQ_UI_263, REQ_BRD_067,
      REQ_BRD_068, REQ_BRD_069, REQ_BRD_070, REQ_BRD_071, REQ_BRD_083, REQ_BRD_084, REQ_BRD_098,
      REQ_BRD_099, REQ_BRD_100, REQ_BRD_231

   **Responsibility.** Where the cursor lands: grid lists, per-object-type, local, polar and
   area-limited grids with priority, grid and relative origins, object hotspot snapping,
   alignment guides, user guide lines and snap points, temporary suspension, angle
   constraints, rotation step, keyboard cursor movement and clicks, and typed absolute,
   relative and polar coordinates.

   **Interfaces.** ``Snapper::snap(raw point, context, &Snapshot) -> SnapResult { point,
   kind, guides }``; every tool takes its points through it.

   **Design.** One function decides the snapped point from the active grids and the nearby
   hotspots found in the spatial index, in a fixed priority order, and reports what it
   snapped to so the overlay can show it. Typed coordinates bypass snapping and enter the
   tool as the same abstract point input, which is also how keyboard-only operation and
   agents supply positions. Grid choices are design settings; snapping preferences are user
   preferences.

.. arch:: Selection model
   :id: ARCH_UI_008
   :status: new
   :crates: ticad-edit
   :satisfies: REQ_UI_106, REQ_UI_107, REQ_UI_108, REQ_UI_109, REQ_UI_110, REQ_UI_111, REQ_UI_112, REQ_UI_113,
      REQ_UI_114, REQ_UI_115, REQ_UI_116, REQ_UI_117, REQ_UI_118, REQ_UI_119, REQ_UI_120,
      REQ_UI_121, REQ_UI_122, REQ_UI_123, REQ_UI_124, REQ_UI_125, REQ_UI_126, REQ_UI_170,
      REQ_BRD_119, REQ_BRD_129, REQ_BRD_130, REQ_BRD_131, REQ_RTE_092

   **Responsibility.** What is selected and how it got there: click with a most-likely
   heuristic and a disambiguation list, modifier keys, rectangle, lasso, line and outside
   selection, the selection filter, narrowing, expansion over connected copper, by net,
   footprint, group, sheet or class, select-all variants, memory slots, and drag behaviour
   settings.

   **Interfaces.** ``Selection`` (ordered set of ``ItemId``) in editor state;
   ``pick(point, &Filter, &Snapshot) -> Vec<Candidate>``; ``select.*`` commands; readable and
   writable by API clients.

   **Design.** The current GUI has no selection, only click-to-probe. The selection lives in
   ``ticad-edit``, not in widgets, so the canvas, the 3D view and every list panel show the
   same set, and an agent can read and set it. Picking queries the spatial index and ranks
   candidates by size and by the active layer.

.. arch:: Highlighting, inspection and measurement
   :id: ARCH_UI_009
   :status: partial
   :crates: ticad-edit, ticad-ui
   :satisfies: REQ_UI_105, REQ_UI_127, REQ_UI_128, REQ_UI_129, REQ_UI_130, REQ_UI_131, REQ_UI_132, REQ_UI_133,
      REQ_UI_134, REQ_UI_136, REQ_UI_137, REQ_UI_138, REQ_UI_139, REQ_UI_140, REQ_UI_141,
      REQ_UI_144, REQ_UI_145, REQ_BRD_229, REQ_RTE_161, REQ_RUL_184

   **Responsibility.** Looking without changing: net highlight and its toggles, filter
   display modes (mask, dim, highlight), hover highlighting, lists of objects under the
   cursor, cross-probing between panels and canvas in both directions, navigation to the next
   unrouted connection, the measure tools, and object information reports.

   **Interfaces.** ``Highlight`` in editor state (a set of nets or items and a mode), drawn
   by the overlay renderer; engine ``probe`` and ``net`` (tl ``?p``, ``?n``; MCP ``probe``,
   ``net``) for the text reports.

   **Design.** Net highlight and click-to-probe exist. Cross-probing needs no panel-to-panel
   wiring: panels and canvas all render the one selection and the one highlight. Measurement
   between objects uses the geometry kernel's exact gap.

.. arch:: Properties, lists and search panels
   :id: ARCH_UI_010
   :status: new
   :crates: ticad-ui, ticad-edit
   :satisfies: REQ_UI_079, REQ_UI_092, REQ_UI_093, REQ_UI_102, REQ_UI_103, REQ_UI_147, REQ_UI_148, REQ_UI_149,
      REQ_UI_152, REQ_UI_154, REQ_UI_155, REQ_UI_156, REQ_UI_162, REQ_UI_163, REQ_RUL_177,
      REQ_RUL_178, REQ_RUL_179

   **Responsibility.** Panels that show objects as forms and tables: the properties panel
   with mixed values and board-level settings, the object list with in-cell editing and
   spreadsheet copy and paste, the search pane, the layer panel, the net panel and net
   inspector with sorting, filtering, grouping and export, and the query builder.

   **Interfaces.** A generic ``PropertyForm`` and ``ItemTable`` driven by the property table
   of :need:`ARCH_EDIT_004`; edits are ``set_property`` commands.

   **Design.** Today the inspector is raw probe text. Tables are virtualised (only visible
   rows are laid out), so a list of 200,000 items costs the same per frame as a list of 20.
   Table contents are computed off the UI thread from the snapshot and swapped in.

.. arch:: Theme, text and accessibility
   :id: ARCH_UI_011
   :status: new
   :crates: ticad-ui
   :satisfies: REQ_UI_004, REQ_UI_005, REQ_UI_091, REQ_UI_260, REQ_UI_264, REQ_UI_266, REQ_UI_280

   **Responsibility.** How the chrome looks and reads: colour, spacing and type tokens
   following the Breeze-based values of the design guide, light and dark themes from the
   desktop preference, icons, scalable fonts and scale overrides, translatable strings,
   screen-reader labels, and conformance of every screen to the guide.

   **Interfaces.** ``Tokens`` (the only source of colours and sizes for widgets);
   ``tr!("...")`` for every user-visible string; AccessKit roles and labels on every widget,
   including the canvas.

   **Design.** Replaces the hard-coded dark visuals and scattered colour literals. Guide
   rules marked *lint* are checked mechanically in CI (registry completeness, token use,
   string rules); rules marked *test* and *measure* have automated tests; the rest are review
   items.

.. arch:: Preferences and profiles
   :id: ARCH_UI_012
   :status: new
   :crates: ticad-edit
   :satisfies: REQ_UI_214, REQ_UI_215, REQ_UI_216, REQ_UI_217, REQ_UI_218, REQ_UI_219, REQ_UI_221, REQ_UI_222

   **Responsibility.** User preferences, as distinct from design settings: one schema
   covering display, editing, mouse, grids, colours, shortcuts and plugins; search; per-page
   reset; export and import across machines and versions; named profiles switched at run
   time; and restoring the previous session's files and views.

   **Interfaces.** ``Prefs`` typed tree with a schema (name, type, default, description);
   stored as TOML in the user's configuration directory; ``prefs.*`` commands.

   **Design.** The dialog, its search and its reset are generated from the schema, so a
   setting cannot exist without being searchable and resettable. Files carry a schema
   version and are migrated on load.

.. arch:: Status bar, messages and progress
   :id: ARCH_UI_013
   :status: new
   :crates: ticad-ui
   :satisfies: REQ_UI_073, REQ_UI_074, REQ_UI_078, REQ_UI_212, REQ_UI_255, REQ_UI_256, REQ_UI_285, REQ_RUL_104

   **Responsibility.** Tell the user what is happening: status-bar readouts (position,
   delta, grid, zoom, layer, unrouted count), brief on-screen feedback for toggles,
   non-modal message bars, progress with cancel for long operations, and a permanent
   indicator when the software renderer is in use.

   **Interfaces.** Reads editor state for readouts and the job list of
   :need:`ARCH_CORE_004` for progress; ``notify(Message)`` for message bars.

   **Design.** Today mode, position and frame time are painted on the canvas and engine
   replies go to a text log. Progress appears in the same frame as the input that started
   the job, which is the visible response for long work (UIG-110).

.. arch:: Command line and console
   :id: ARCH_UI_014
   :status: partial
   :crates: ticad-ui, ticad-dsl
   :satisfies: REQ_UI_199, REQ_UI_200, REQ_UI_234, REQ_UI_279

   **Responsibility.** A command line in the main window that accepts tl commands and
   coordinates, and a console that echoes every command run, however it was invoked, as the
   tl line that would repeat it.

   **Interfaces.** Input goes to the tl executor (:need:`ARCH_API_002`); the registry emits
   an echo for each ``invoke``.

   **Design.** A tl console exists in the GUI's bottom panel, but GUI actions are not yet
   echoed. With every action a registry command, the echo is automatic, and the console log
   is a replayable script: macro recording is saving it.

.. arch:: Project manager, help and onboarding
   :id: ARCH_UI_015
   :status: new
   :crates: ticad-ui, ticad-project
   :satisfies: REQ_UI_238, REQ_UI_239, REQ_UI_267, REQ_UI_269, REQ_UI_270, REQ_UI_271, REQ_UI_272, REQ_UI_273,
      REQ_UI_274, REQ_UI_275, REQ_UI_276

   **Responsibility.** Around the editor: the project context and its files, recent
   projects, project templates and sample designs, documentation links, a first-run tour,
   notification of new releases and plugin updates, crash reports with consent, opt-in usage
   data, and the bug-report command.

   **Interfaces.** A project panel over :need:`ARCH_IO_002`; ``help.*`` commands that open
   the documentation page named in a command's or dialog's registry entry; the preferences
   ``updates.notify`` (on by default) and ``usage_data.send`` (off by default).

   **Design.** *Updates.* At startup, and at most once a day, a background job asks the
   ticad GitHub repository for its latest release and compares the version with the running
   one; a newer release is announced in a message bar with a link to the release page.
   Nothing is downloaded or installed. Plugin updates are checked the same way against the
   plugin's configured index. The check is on by default and one preference turns it off.

   *Crash reports.* A panic handler and a signal handler write the report (version, GPU and
   driver, the stack trace, the last commands from the console echo) to a file in the
   user's state directory; nothing is sent. At the next start ticad shows the whole report
   and asks. Only if the user agrees does it open the browser on a new issue in the ticad
   GitHub repository with the report filled in, for the user to review, edit and submit
   under their own account. The report contains no board data. The bug-report command opens
   the same pre-filled issue without a crash.

   *Usage data* is off until the user turns it on. Apart from these, and from features the
   user points at an address (Git remotes, co-editing, part providers, plugin indexes),
   ticad makes no network request.

.. arch:: Rule and constraint editors
   :id: ARCH_UI_016
   :status: new
   :crates: ticad-ui
   :satisfies: REQ_RUL_002, REQ_RUL_003, REQ_RUL_012, REQ_RUL_024, REQ_RUL_030, REQ_RUL_175

   **Responsibility.** Editing rules in the GUI: the spreadsheet constraint editor with
   measured values and margins, the typed rule list with a form per rule type, the
   class-to-class clearance matrix, the docked constraint panel for the selection, and rule
   documentation in place.

   **Interfaces.** Views over :need:`ARCH_RULE_001`; every edit is a ``rule.*`` command;
   diagnostics from :need:`ARCH_RULE_004` shown as the user types.

   **Design.** The editors hold no rule state of their own. The text file, the rule list
   and the spreadsheet are three views of one ``RuleSet`` and stay in step because each
   re-reads it on a change event.

.. arch:: Violation browser and design status
   :id: ARCH_UI_017
   :status: partial
   :crates: ticad-ui
   :satisfies: REQ_UI_135, REQ_RUL_102, REQ_RUL_154, REQ_RUL_155, REQ_RUL_157, REQ_RUL_164, REQ_RUL_165,
      REQ_RUL_183

   **Responsibility.** Working through check results: the violation browser grouped and
   filtered, zoom and highlight on selection, next and previous, the list of violations under
   the cursor, severity changes and jump to the rule from a violation, the prompt to refill
   before checking, and the design status summary.

   **Interfaces.** Reads the violation store of :need:`ARCH_DRC_008`; ``drc.*`` commands.

   **Design.** Today DRC results are text lines in the log. The browser is an ``ItemTable``
   over violations; selecting one sets the highlight and, if the user wishes, the view.

.. arch:: Review comments, markup and viewer mode
   :id: ARCH_UI_018
   :status: new
   :crates: ticad-edit, ticad-ui
   :satisfies: REQ_UI_249, REQ_UI_250, REQ_UI_251, REQ_UI_252, REQ_RUL_201, REQ_RUL_202, REQ_RUL_207,
      REQ_OUT_178

   **Responsibility.** Design review: threaded comments anchored to a location or object,
   shown on the canvas and in a panel, with resolve and assign states; a markup layer; a
   sign-off workflow with reviewers, a checklist and approval states tied to a revision; and
   a read-only viewer mode for boards and released outputs.

   **Interfaces.** ``Comment`` and ``Review`` records stored with the project
   (:need:`ARCH_IO_002`); ``review.*`` commands; a ``read_only`` flag on the session.

   **Design.** Viewer mode is the same program with a session that refuses commits other
   than review records; commands that would edit are disabled with that reason. Comments are
   text files in the project, so they merge under version control.

.. arch:: Board setup dialogs
   :id: ARCH_UI_019
   :status: new
   :crates: ticad-ui
   :satisfies: REQ_BRD_054, REQ_BRD_060

   **Responsibility.** One board setup dialog covering layer stack, layers, defaults, rules,
   net classes, mask and paste and predefined sizes, with a cross-section preview of the
   stack and its via spans.

   **Interfaces.** Pages over the set-up operations of :need:`ARCH_EDIT_001` and the rule
   editors of :need:`ARCH_UI_016`; applying the dialog is one commit.

   **Design.** The cross-section preview is drawn from ``LayerStack`` with the 2D renderer;
   the 3D form is a section of the 3D scene.
