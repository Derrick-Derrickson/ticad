User interface design guide
===========================

This guide says how every ticad window, panel, dialog, toolbar and canvas is laid out and how it
behaves. It is the document :need:`REQ_UI_280` refers to: a screen conforms when it meets every
rule below. It builds on the `KDE Human Interface Guidelines`_ (the *HIG*), which were chosen
because they handle dense professional applications well, and on KDE's Breeze visual style.
Where the HIG is silent (the board canvas, layer colours, the tool model, the command palette,
the command line) the guide follows what KDE's own professional applications do (Krita, Kate,
Kdenlive) and the conventions PCB designers already know.

The HIG text is licensed CC-BY-SA-4.0. This guide is written independently; it cites the HIG page
each rule follows rather than reproducing it. Colour values, spacing numbers and shortcut
assignments taken from KDE are facts and are credited where they are used.

.. contents:: Sections
   :local:
   :depth: 1

How to read this guide
----------------------

Each rule has an ID (``UIG-NNN``), one or two sentences of rule text, and a line giving:

*Serves*
   The requirements the rule helps meet.
*Basis*
   The HIG page or other source the rule follows. "ticad" means the rule is ticad's own, for a
   case the HIG does not cover.
*Check*
   How conformance is verified: **review** (a design review of a screen or screenshot against
   the rule), **test** (an automated UI or unit test), **lint** (a static check of the command
   registry, theme or strings), or **measure** (instrumented timing or colour measurement).

Like the requirements, every rule is mandatory. Rationale and examples are kept out of the rule
text, in the paragraphs that follow each group of rules. A rule is changed by editing this guide;
a rule that is removed leaves a gap in the numbering, and IDs are never reused.

Words used with a fixed meaning: *command* is anything a user can do (see `Commands and input`_);
*tool* is a command that stays active on the canvas until it ends (route, move, measure); *panel*
is a dockable part of the main window; *dialog* is a separate window that must be closed to
continue. Board terms follow the glossary in :doc:`guide`.

.. _KDE Human Interface Guidelines: https://develop.kde.org/hig/
.. _KDE app design: https://develop.kde.org/hig/kde_app_design/
.. _KDE Simple by default: https://develop.kde.org/hig/simple_by_default/
.. _KDE Powerful when needed: https://develop.kde.org/hig/powerful_when_needed/
.. _KDE Layout and navigation: https://develop.kde.org/hig/layout_and_nav/
.. _KDE Displaying content: https://develop.kde.org/hig/displaying_content/
.. _KDE Getting input: https://develop.kde.org/hig/getting_input/
.. _KDE Communicating status changes: https://develop.kde.org/hig/status_changes/
.. _KDE Text and labels: https://develop.kde.org/hig/text_and_labels/
.. _KDE Icons: https://develop.kde.org/hig/icons/
.. _KDE Monochrome icons: https://develop.kde.org/hig/icons/monochrome/
.. _KDE Action icons: https://develop.kde.org/hig/icons/monochrome/action/
.. _KDE Accessibility: https://develop.kde.org/hig/accessibility/
.. _Breeze colour schemes: https://invent.kde.org/plasma/breeze/-/tree/master/colors
.. _Breeze metrics: https://invent.kde.org/plasma/breeze/-/raw/master/kstyle/breezemetrics.h
.. _Kirigami units: https://invent.kde.org/frameworks/kirigami/-/raw/master/src/platform/units.cpp
.. _KDE font defaults: https://invent.kde.org/plasma/plasma-integration/-/raw/master/qt6/src/platformtheme/kfontsettingsdata.cpp
.. _KStandardShortcut: https://invent.kde.org/frameworks/kconfig/-/raw/master/src/gui/kstandardshortcut.cpp
.. _KCommandBar: https://invent.kde.org/frameworks/kconfigwidgets/-/raw/master/src/kcommandbar.cpp
.. _Kate command line: https://docs.kde.org/stable_kf6/en/kate/katepart/advanced-editing-tools-commandline.html
.. _Krita workspaces: https://docs.krita.org/en/reference_manual/resource_management/resource_workspace.html
.. _Breeze icons: https://invent.kde.org/frameworks/breeze-icons
.. _WCAG 2.2: https://www.w3.org/TR/WCAG22/
.. _Machado 2009: https://doi.org/10.1109/TVCG.2009.113
.. _CIEDE2000: https://doi.org/10.1002/col.1049
.. _KiCad default theme: https://gitlab.com/kicad/code/kicad/-/raw/master/common/settings/builtin_color_themes.h
.. _egui_tiles: https://crates.io/crates/egui_tiles
.. _egui_dock: https://crates.io/crates/egui_dock

Principles
----------

The HIG's central idea is *simple by default, powerful when needed*: the common path is obvious
and uncluttered, and depth is there for the user who looks for it (`KDE app design`_). ticad
keeps the idea but sets the default for a different user. Its users are professional board
designers and agents who spend hours in one board; the common path for them already includes
dozens of commands, hotkeys and panels. "Simple" in ticad therefore means *consistent and
predictable*, not *sparse*.

UIG-001
   Every screen shall serve the board-design workflow first (open or build a board, place,
   route, check, produce outputs); a control that serves none of these steps shall not be in
   the default layout.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Simple by default`_. *Check* review.

UIG-002
   Every command shall be reachable without a pointer, without memorising a hotkey, and without
   leaving the main window: through the menubar, the command palette and the command line.

   *Serves* :need:`REQ_UI_198`, :need:`REQ_UI_263`, :need:`REQ_UI_279`. *Basis* `KDE Powerful
   when needed`_. *Check* lint (every registered command appears in a menu and the palette).

UIG-003
   Hotkeys, context menus, hover inspection and gestures shall be accelerators only: whatever
   they give shall also be available from a visible control or the palette.

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Powerful when needed`_. *Check* review.

UIG-004
   A design change made by a command shall be undoable; a command shall ask for confirmation
   only when its effect cannot be undone (closing a board with unsaved changes, overwriting a
   file outside the board).

   *Serves* :need:`REQ_UI_174`. *Basis* `KDE Simple by default`_ (safety). *Check* review.

UIG-005
   ticad shall remember window geometry, the panel layout, the open boards and each board's view
   between sessions, subject to the user's preferences.

   *Serves* :need:`REQ_UI_190`, :need:`REQ_UI_221`, :need:`REQ_UI_222`. *Basis* `KDE Simple by
   default`_ (history). *Check* test.

UIG-006
   Human users and agents shall drive the same commands with the same parameters; no capability
   shall exist only in the GUI or only for agents.

   *Serves* :need:`REQ_UI_277`, :need:`REQ_UI_278`, :need:`REQ_UI_229`. *Basis* ticad. *Check*
   lint.

Where the HIG's advice for simple applications does not apply
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

The HIG is written for the whole range of KDE software and says plainly that its rules may be
broken for a clearly better result. For a dense ECAD tool, these are the places where ticad sets
the balance differently. Each is a deliberate departure, recorded here so reviewers do not flag
it.

.. list-table::
   :header-rows: 1
   :widths: 30, 35, 35

   * - Topic
     - HIG default
     - ticad, and why
   * - Menus
     - A short hamburger menu suits small apps; a menubar above roughly 15 items.
     - A full menubar always (UIG-008). ticad has hundreds of
       commands; this is the HIG's own threshold applied, not a departure.
   * - Unmodified hotkeys
     - Shortcuts combine a modifier with a letter or digit.
     - Bare letters (X, V, R, F) act on the canvas, as in every ECAD tool; they fire only while
       the canvas has focus. Users switching from other PCB tools expect them.
   * - Function keys
     - Avoid shortcuts that are a bare function key.
     - KDE's own standard bindings (F1, F2, F3, F5) are kept; every other function-key default
       also has a modifier-plus-letter binding.
   * - Toolbar buttons
     - Most buttons carry text.
     - Toolbar and toolbox buttons are icon-only by default, with tooltips that give the name
       and hotkey. Density matters more once the user knows the tool; a "text beside icons"
       option is offered.
   * - Hover information
     - Important information is not shown only on hover.
     - Hover inspection on the canvas is a primary way of reading the board. The same facts are
       always also in the status bar and the properties panel, so the HIG's concern (touch,
       discoverability) is met.
   * - Acronyms
     - Avoid them except in highly technical software.
     - ticad is such software: DRC, BOM, SMD, BGA, IPC and similar are used, always in capitals.
   * - Number format
     - Follow the locale.
     - Numbers are written and parsed the same way in every locale, with a decimal point and no
       grouping, so a value can be pasted into a field or a tl command unchanged
       (:need:`REQ_UI_262`).
   * - Menu icons
     - Every menu item has an icon.
     - Only commands that have an icon show one; ticad has too many commands to give each a
       distinct icon, and repeated or vague icons are worse than none.
   * - Colours
     - Use the platform scheme unchanged.
     - Breeze colours are used, but a few text and focus colours are darkened in the light
       theme where Breeze falls short of WCAG 2.2 contrast; the canvas uses the industry-standard
       layer colours, with colour-blind presets (`Visual style`_, `The canvas`_).
   * - Toolkit
     - Use Qt, Kirigami and the platform style; avoid custom styling.
     - ticad draws its UI with egui on wgpu, so Breeze is reproduced through theme tokens rather
       than inherited from the platform style.

Main window anatomy
-------------------

Default layout
~~~~~~~~~~~~~~

The default arrangement, at the default window size of 1500 × 950 logical pixels::

   +-------------------------------------------------------------------------------------+
   | Menubar  File  Edit  View  Place  Route  Inspect  Tools  Settings  Help              |
   +-------------------------------------------------------------------------------------+
   | Main toolbar   [file][undo] | [layer v][grid v][units v] | [zoom] | [DRC] | [search] |
   +-------------------------------------------------------------------------------------+
   | Tool options bar   (contents of the active tool: width, via, mode, posture, ...)     |
   +----+---------------------------------------------------------+----------------------+
   | T  | [board-a.kicad_pcb] [board-b.kicad_pcb]   (only if >1)  | Properties           |
   | o  +---------------------------------------------------------+  (selection, or      |
   | o  | inline message bar (only when there is a message)       |   board when empty)  |
   | l  +---------------------------------------------------------+                      |
   | b  |                                                         +----------------------+
   | o  |                                                         | Layers | Objects |   |
   | x  |                 Board canvas                            | Nets   | Filter      |
   |    |                                                         |  (tab group)         |
   |    |                                                         |                      |
   +----+---------------------------------------------------------+----------------------+
   | Console | Violations | Agent | History        (bottom tab group, resizable)        |
   +-------------------------------------------------------------------------------------+
   | tl> command line                                                                    |
   +-------------------------------------------------------------------------------------+
   | x 12.3400 y 45.6700 mm | dx dy d | grid 0.1 mm | zoom 400% | F.Cu | ROUTE | G _ |    |
   +-------------------------------------------------------------------------------------+

Regions, top to bottom: menubar; main toolbar; tool options bar; then the central row of the
toolbox (leading edge), the board tabs, message bar and canvas (centre) and the trailing panel
column; the bottom panel group; the command line; the status bar.

UIG-007
   The main window shall have, in this order from top to bottom: menubar, main toolbar, tool
   options bar, central row (toolbox, canvas area, trailing dock area), bottom dock area,
   command line, status bar.

   *Serves* :need:`REQ_UI_279`, :need:`REQ_UI_073`. *Basis* `KDE Layout and navigation`_
   (desktop placement of menubar, toolbar, sidebar, contextual tool views, status bar).
   *Check* review.

UIG-008
   The menubar shall have exactly these top-level menus, in this order: File, Edit, View, Place,
   Route, Inspect, Tools, Settings, Help. Every command shall appear in exactly one of them; a
   command that does not apply in the current state shall be shown disabled, not hidden.

   *Serves* :need:`REQ_UI_197`, :need:`REQ_UI_263`. *Basis* `KDE Layout and navigation`_
   (menus). *Check* lint, review.

UIG-009
   Settings shall hold Configure Keyboard Shortcuts…, Configure Toolbars…, Configure ticad… and
   the menubar, toolbar and status bar visibility toggles; Help shall hold the documentation,
   What's This, Report Bug… and About ticad.

   *Serves* :need:`REQ_UI_214`, :need:`REQ_UI_276`. *Basis* KDE application convention
   (`KStandardShortcut`_ action set). *Check* review.

UIG-010
   When the user hides the menubar, the main toolbar shall show a menu button at its trailing
   end that opens the full menu tree, and the status bar shall say how to show the menubar again
   until the user does so once.

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Layout and navigation`_ (menus). *Check* test.

UIG-011
   The toolbox shall be a vertical toolbar on the leading edge of the canvas holding one button
   per canvas tool, grouped by stage (select and inspect; place; route; draw; measure); exactly
   one button is checked, the active tool.

   *Serves* :need:`REQ_UI_210`. *Basis* Krita toolbox; `KDE Layout and navigation`_ (tools).
   *Check* review.

UIG-012
   The tool options bar shall show the parameters of the active tool (for routing: width, via
   size, layer pair, conflict mode, corner posture) and nothing else; it shall be empty but
   present when the active tool has no parameters, so the canvas does not jump.

   *Serves* :need:`REQ_UI_263`, :need:`REQ_RTE_044` (single routing settings panel). *Basis*
   Krita tool options; `KDE Layout and navigation`_ (secondary toolbar beneath the main one).
   *Check* review.

UIG-013
   The canvas shall occupy at least 60 % of the window area in the default layout at the default
   window size, and no panel shall overlap it except transient overlays (palette, tooltips,
   pop-ups, the on-canvas indicator of :need:`REQ_UI_078`).

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Displaying content`_ (maximise the content area).
   *Check* measure.

UIG-014
   The command line shall be a single-line monospace field, always visible below the bottom dock
   area unless the user hides it from the View menu; its output goes to the Console panel.

   *Serves* :need:`REQ_UI_279`, :need:`REQ_UI_199`, :need:`REQ_UI_200`. *Basis* `Kate command
   line`_. *Check* review.

UIG-015
   The status bar shall show, left to right: cursor position, relative position (dx, dy,
   distance), active grid, zoom, active layer, unit system, active tool, pending key sequence,
   then transient messages and background progress; each field shall be a fixed width so values
   do not shift as they change.

   *Serves* :need:`REQ_UI_073`, :need:`REQ_UI_255`. *Basis* `KDE Layout and navigation`_ (status
   bar below content). *Check* review.

UIG-016
   When more than one board is open, the canvas area shall show a tab per board above the
   canvas, re-orderable and with a visible close button; with one board the tab bar shall be
   hidden.

   *Serves* :need:`REQ_UI_192`, :need:`REQ_UI_193`. *Basis* `KDE Displaying content`_ (mutable
   tabs). *Check* review.

UIG-017
   With no board open, the canvas shall show a placeholder with one sentence of explanation,
   Open Board…, Import Netlist… and New Board… buttons, and the recent boards list.

   *Serves* :need:`REQ_UI_239`, :need:`REQ_UI_270`. *Basis* `KDE Simple by default`_ (welcoming,
   placeholder messages). *Check* review.

UIG-018
   The window title shall be the board file name, followed by " [modified]" when it has unsaved
   changes, then " — ticad"; it shall contain no path and no version, except that two open boards
   with the same name are told apart by their parent folder.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (window titles). *Check* test.

Panels and the agent pane
~~~~~~~~~~~~~~~~~~~~~~~~~

Default panels and where they sit:

.. list-table::
   :header-rows: 1
   :widths: 18, 22, 60

   * - Panel
     - Default place
     - Contents
   * - Properties
     - Trailing, top
     - Properties of the selection; board settings and statistics when nothing is selected.
   * - Layers
     - Trailing, bottom tab 1
     - Layer list with visibility, colour, active-layer marker; object classes; presets.
   * - Objects
     - Trailing, bottom tab 2
     - Table of selected or filtered objects (:need:`REQ_UI_154`).
   * - Nets
     - Trailing, bottom tab 3
     - Net statistics table (:need:`REQ_UI_102`).
   * - Selection filter
     - Trailing, bottom tab 4
     - Object types that can be picked (:need:`REQ_UI_114`).
   * - Console
     - Bottom tab 1
     - Echo of every command as tl, command output, messages.
   * - Violations
     - Bottom tab 2
     - DRC results, grouped by rule, with severity.
   * - Agent
     - Bottom tab 3
     - Agent goal, run controls, transcript, branch state.
   * - History
     - Bottom tab 4
     - Undo history and checkpoints.
   * - Search, Overview, Comments, Rules, Project
     - Hidden
     - Opened from View ▸ Panels or the palette.

UIG-019
   Every panel shall be dockable on any window edge, tabbable with other panels, floatable in its
   own top-level window (which may sit on another monitor) and closable; its state shall be
   stored with the workspace.

   *Serves* :need:`REQ_UI_189`, :need:`REQ_UI_190`, :need:`REQ_UI_193`. *Basis* `KDE Layout and
   navigation`_ (dock widgets in QtWidgets apps); Krita dockers. *Check* test.

UIG-020
   A tab group in a default layout or workspace preset shall hold at most five panels.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Displaying content`_ (tabs scale poorly beyond four
   or five). *Check* review.

UIG-021
   Every panel shall have a title-case noun title, a toggle in View ▸ Panels, a palette command
   that shows and focuses it, and a stable panel ID used in saved layouts.

   *Serves* :need:`REQ_UI_189`, :need:`REQ_UI_263`. *Basis* ticad. *Check* lint.

UIG-022
   The Agent panel shall hold the goal field, Run, Pause, Step and Stop buttons, the transcript,
   and the token and turn counts; the agent's commands shall also be echoed to the Console,
   prefixed ``agent>``.

   *Serves* :need:`REQ_UI_200`, :need:`REQ_UI_277`. *Basis* ticad. *Check* review.

UIG-023
   While an agent branch is shown instead of the board, an inline message bar above the canvas
   shall say so and offer Accept Branch and Discard Branch; the board itself shall not change
   until the user accepts.

   *Serves* :need:`REQ_UI_212`. *Basis* `KDE Communicating status changes`_ (inline messages).
   *Check* review.

UIG-024
   When the GUI is serving tl, following another session, or watching its file, the status bar
   shall show a permanent indicator naming the mode and the port or file.

   *Serves* :need:`REQ_UI_213`, :need:`REQ_UI_247`. *Basis* ticad. *Check* review.

Workspace presets
~~~~~~~~~~~~~~~~~

A workspace is a saved panel arrangement, as in `Krita workspaces`_. ticad ships five, chosen
from View ▸ Workspaces, the main toolbar or the palette:

Layout (default)
   As drawn above.
Placement
   Objects panel and an unplaced-components list in the trailing column; Nets hidden; toolbox
   shows placement tools first.
Routing
   Nets panel in front in the trailing column; tool options bar shows router settings;
   Violations in front at the bottom.
Review
   Violations panel enlarged to the trailing column; Comments and Overview shown; editing
   toolbars hidden.
Agent
   Agent panel moved to the trailing column at full height; Console beside it; Properties
   collapsed.

UIG-025
   ticad shall ship the five workspace presets above, let the user save the current arrangement
   as a named workspace, switch workspace in one command, and reset the current one to its
   shipped state.

   *Serves* :need:`REQ_UI_191`, :need:`REQ_UI_219`. *Basis* `Krita workspaces`_. *Check* test.

UIG-026
   Switching workspace shall not change the board, the selection, the active tool or the view.

   *Serves* :need:`REQ_UI_190`. *Basis* ticad. *Check* test.

Visual style
------------

The UI chrome reproduces Breeze. Colour values are from the `Breeze colour schemes`_ (files
``BreezeLight.colors`` and ``BreezeDark.colors``); sizes are from `Kirigami units`_ and `Breeze
metrics`_. Values marked *ticad* replace a Breeze value that fails a contrast rule in
`Accessibility`_.

Colour tokens
~~~~~~~~~~~~~

.. list-table:: UI chrome tokens
   :header-rows: 1
   :widths: 20, 12, 12, 56

   * - Token
     - Dark
     - Light
     - Use and source
   * - ``bg.window``
     - #202326
     - #EFF0F1
     - Panels, toolbars, menus, dialogs. Breeze Window BackgroundNormal.
   * - ``bg.window.alt``
     - #292C30
     - #E3E5E7
     - Toolbar and panel headers, separators of groups. Breeze Window BackgroundAlternate.
   * - ``bg.view``
     - #141618
     - #FFFFFF
     - Tables, lists, text fields, the console. Breeze View BackgroundNormal.
   * - ``bg.view.alt``
     - #1D1F22
     - #F7F7F7
     - Alternate table rows. Breeze View BackgroundAlternate.
   * - ``bg.button``
     - #292C30
     - #FCFCFC
     - Push buttons, combo boxes. Breeze Button BackgroundNormal.
   * - ``bg.tooltip``
     - #292C30
     - #F7F7F7
     - Tooltips, hover cards. Breeze Tooltip BackgroundNormal.
   * - ``fg.text``
     - #FCFCFC
     - #232629
     - All normal text and monochrome icons. Breeze ForegroundNormal.
   * - ``fg.inactive``
     - #A1A9B1
     - #5C6670
     - Secondary text, disabled labels, units. Dark: Breeze ForegroundInactive. Light: *ticad*
       (Breeze #707D8A is 3.7:1 on ``bg.window``).
   * - ``fg.link``
     - #1D99F3
     - #1D6AA0
     - Links to documentation. Dark: Breeze ForegroundLink. Light: *ticad* (Breeze #2980B9 is
       3.8:1).
   * - ``accent``
     - #3DAEE9
     - #3DAEE9
     - Hover and check marks, progress fill, the selected-row bar. Breeze DecorationHover.
   * - ``focus``
     - #3DAEE9
     - #1D6AA0
     - Keyboard focus ring. Dark: Breeze DecorationFocus. Light: *ticad* (Breeze #3DAEE9 is
       2.2:1 on ``bg.window``).
   * - ``sel.bg``
     - #1E5774
     - #A3D4FA
     - Selected rows and selected text. Breeze Selection BackgroundAlternate, used instead of
       BackgroundNormal #3DAEE9, under which text reaches only 2.4:1.
   * - ``sel.fg``
     - #FCFCFC
     - #232629
     - Text on ``sel.bg`` (7.7:1 dark, 9.7:1 light).
   * - ``fg.negative``
     - #F06674
     - #B03745
     - Error text and icons. *ticad*: Breeze #DA4453 is below 4.5:1 on ``bg.window`` in both
       themes; light value is Breeze's Selection ForegroundNegative.
   * - ``fg.neutral``
     - #F67400
     - #A34C00
     - Warning text and icons. Dark: Breeze ForegroundNeutral. Light: *ticad*.
   * - ``fg.positive``
     - #27AE60
     - #176839
     - Success and pass marks. Dark: Breeze ForegroundPositive. Light: Breeze Selection
       ForegroundPositive.
   * - ``border.control``
     - #737A81
     - #7F868D
     - Outline of text fields, check boxes and other input controls. *ticad* (3:1 against
       every background token).
   * - ``border.subtle``
     - #3A3E42
     - #D1D4D7
     - Panel splitters, separators, table grid lines. *ticad*.
   * - ``agent``
     - #9B59B6
     - #7B3F99
     - Everything that shows agent activity. Dark: Breeze ForegroundVisited. Light: *ticad*.

Status backgrounds (inline message bars, the background of a failed field) are the matching
``fg.*`` colour at 20 % opacity over ``bg.window``, with text in ``fg.text``.

UIG-027
   Every colour in the UI chrome shall come from a named token of the theme; widget code shall
   not contain colour literals.

   *Serves* :need:`REQ_UI_089`, :need:`REQ_UI_094`. *Basis* `KDE Simple by default`_
   (consistency: use theme colours). *Check* lint (no ``Color32`` literal outside the theme
   module).

UIG-028
   ticad shall ship the dark and light themes with the token values above, follow the desktop's
   light or dark preference by default, and let the user choose either theme.

   *Serves* :need:`REQ_UI_088`, :need:`REQ_UI_091`. *Basis* `Breeze colour schemes`_. *Check*
   test.

UIG-029
   Accent and status colours shall carry meaning only: ``accent`` for hover, check and progress,
   ``fg.negative`` for errors and destructive actions, ``fg.neutral`` for warnings and changed
   defaults, ``fg.positive`` for success, ``agent`` for agent activity.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Communicating status changes`_ (colour).
   *Check* review.

Spacing and size
~~~~~~~~~~~~~~~~

All sizes are logical pixels (they scale with the UI scale factor). The units are Kirigami's.

.. list-table::
   :header-rows: 1
   :widths: 22, 10, 68

   * - Unit
     - Value
     - Use
   * - ``space.s``
     - 4
     - Between controls in one group; between a label and its control; icon to text.
   * - ``space.m``
     - 6
     - Between toolbar items; inner margin of panels and tool options bar.
   * - ``space.l``
     - 8
     - Between groups; window and dialog edge to content; between form sections.
   * - ``radius``
     - 5
     - Corner radius of buttons, fields, pop-ups, message bars.
   * - ``grid``
     - 18
     - Base for fixed sizes: minimum panel width 12 × grid (216), dialog width 30 × grid.
   * - ``row``
     - 24
     - Height of table, list and tree rows, form rows and menu items.
   * - ``control``
     - 26
     - Height of buttons, fields, combo boxes and toolbar buttons.

UIG-030
   Controls in one logical group shall be ``space.s`` apart and groups ``space.l`` apart; no
   other gap sizes shall be used between controls.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Layout and navigation`_ (spacing and sizes).
   *Check* review.

UIG-031
   Content shall be inset ``space.l`` from window and dialog edges and ``space.m`` from panel
   edges, except frameless views (tables, lists, the canvas), which run to the edge.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Layout and navigation`_. *Check* review.

UIG-032
   Every interactive target shall be at least 24 × 24 logical pixels, including icon-only
   toolbar buttons and table row actions.

   *Serves* :need:`REQ_UI_263`. *Basis* `WCAG 2.2`_ success criterion 2.5.8 (target size,
   minimum). *Check* measure.

Typography
~~~~~~~~~~

ticad uses the desktop's general and fixed-width fonts. KDE Plasma's defaults are Noto Sans 10 pt
and Hack 10 pt, with 8 pt as the smallest readable size (`KDE font defaults`_); ticad bundles
both families as a fallback.

.. list-table::
   :header-rows: 1
   :widths: 22, 22, 56

   * - Style
     - Font and size
     - Use
   * - ``text.body``
     - Sans, 10 pt
     - All labels, menus, buttons, fields, tables.
   * - ``text.small``
     - Sans, 8 pt
     - Table secondary lines, units after a value, status bar secondary fields.
   * - ``text.mono``
     - Mono, 10 pt
     - Command line, console, coordinates, tl and identifiers.
   * - ``text.heading``
     - Sans, 10 pt bold
     - Panel section headers, form section titles.
   * - ``text.title``
     - Sans, 13 pt
     - Dialog page titles and placeholders only.

UIG-033
   Only the five text styles above shall be used, and no UI text shall be smaller than 8 pt at a
   UI scale of 100 %.

   *Serves* :need:`REQ_UI_266`. *Basis* `KDE font defaults`_; `KDE Text and labels`_ (use the
   system's font settings). *Check* lint, review.

UIG-034
   Coordinates, lengths and other numbers that change while the user watches (status bar,
   tables, the move readout) shall use tabular digits so their width does not change.

   *Serves* :need:`REQ_UI_073`. *Basis* ticad. *Check* review.

Icons
~~~~~

ticad uses the `Breeze icons`_ theme. Its icons are licensed LGPL-3.0-or-later (with the KDE e.V.
proxy clause), per the upstream copyright file; that is compatible with ticad's
GPL-3.0-or-later. ticad bundles the subset it uses as SVG, with the licence text and an
attribution in Help ▸ About ticad, and does not depend on an installed icon theme. ECAD-specific
icons that Breeze lacks (route track, differential pair, via, zone, rule area, length tuning,
flip board) are drawn by ticad in the Breeze monochrome style.

UIG-035
   Menu items and the palette shall use 16 px icons; toolbar, toolbox and panel-header buttons
   22 px; list rows without a subtitle 22 px and with a subtitle 32 px; all icons in these places
   shall be monochrome, and 32 px or larger icons may be full-colour.

   *Serves* :need:`REQ_UI_004`. *Basis* `KDE Layout and navigation`_ (icon sizes); `KDE
   Monochrome icons`_. *Check* review.

UIG-036
   Monochrome icons shall be recoloured from the theme at run time (``fg.text``, or a status
   token for status icons) and rasterised at the display's scale factor, never scaled from a
   bitmap.

   *Serves* :need:`REQ_UI_004`, :need:`REQ_UI_091`. *Basis* `KDE Icons`_ (implementation).
   *Check* test.

UIG-037
   New icons shall follow the Breeze monochrome rules: a 16 or 22 px pixel-aligned grid, the
   top and bottom 2 px (16 px) or 3 px (22 px) left empty, red only for destructive actions,
   and no icon reused for two different commands visible at once.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Monochrome icons`_; `KDE Action icons`_. *Check*
   review.

UIG-038
   Every icon-only button shall have a tooltip giving the command title and its hotkey, and an
   accessible name equal to the title.

   *Serves* :need:`REQ_UI_268`, :need:`REQ_UI_264`. *Basis* `KDE Icons`_ (icon-only buttons);
   `KDE Text and labels`_. *Check* lint.

Focus and selection indication
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

UIG-039
   The control with keyboard focus shall show a 2 px ``focus`` ring outside its border; the ring
   shall be shown whenever focus moved by keyboard and may be hidden after a pointer click.

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Accessibility`_ (keyboard); `WCAG 2.2`_ 2.4.7 and
   2.4.13. *Check* review.

UIG-040
   A selected row shall have a ``sel.bg`` fill and a 3 px ``accent`` bar on its leading edge;
   in a view without focus the bar shall remain and the fill shall become ``bg.window.alt``, so
   selection in an inactive view looks different from focus.

   *Serves* :need:`REQ_UI_138`. *Basis* `KDE Accessibility`_ (focus distinct from selection);
   `KDE Displaying content`_ (mark the selected item). *Check* review.

UIG-041
   The canvas shall show a 2 px ``focus`` frame inside its edge while it has keyboard focus, so
   the user knows bare-letter hotkeys will reach it.

   *Serves* :need:`REQ_UI_206`. *Basis* ticad. *Check* review.

The canvas
----------

The canvas is the board view: the GPU-rendered board, its overlays (cursor, grid, ratsnest,
selection, markers) and the active tool's feedback.

Layer colours
~~~~~~~~~~~~~

ticad ships three canvas colour presets and the user can change any colour in any of them.

*Standard* (the default)
   The layer colours of KiCad's default theme (`KiCad default theme`_): red top copper, blue
   bottom copper, a pale yellow top silkscreen on a dark navy background. These are what most
   ECAD users already know, and a board looks the same in ticad as in the tool it came from.
   The canvas stays dark in both the light and the dark UI theme, as in other ECAD tools.
*Colour-blind dark* and *Colour-blind light*
   Palettes in which every layer stays distinct under protanopia, deuteranopia and tritanopia.
   The Standard palette does not: several of its inner copper layers are close in hue, In8.Cu
   is the same colour as F.Silkscreen, and B.Fab is dim against the background.

.. list-table:: Standard palette
   :header-rows: 1
   :widths: 25, 20, 55

   * - Layer
     - Colour
     - Note
   * - (background)
     - #001023
     - ``canvas.bg``.
   * - F.Cu
     - #C83434
     - Top copper: red.
   * - B.Cu
     - #4D7FC4
     - Bottom copper: blue.
   * - In1.Cu
     - #7FC87F
     -
   * - In2.Cu
     - #CE7D2C
     -
   * - In3.Cu
     - #4FCBCB
     -
   * - In4.Cu
     - #DB628B
     -
   * - In5.Cu
     - #A7A5C6
     -
   * - In6.Cu
     - #28CCD9
     -
   * - In7.Cu
     - #E8B2A7
     -
   * - In8.Cu
     - #F2EDA1
     -
   * - In9.Cu
     - #8DCB81
     -
   * - In10.Cu
     - #ED7C33
     -
   * - In11.Cu
     - #5BC3EB
     -
   * - In12.Cu
     - #F76F8E
     -
   * - In13.Cu and up
     - 
     - Repeat In5.Cu to In12.Cu in order.
   * - Edge.Cuts
     - #D0D2CD
     -
   * - F.Silkscreen
     - #F2EDA1
     - Top silkscreen: pale yellow.
   * - B.Silkscreen
     - #E8B2A7
     -
   * - F.Mask
     - #D864FF
     - 40 % opacity.
   * - B.Mask
     - #02FFEE
     - 40 % opacity.
   * - F.Courtyard
     - #FF26E2
     -
   * - B.Courtyard
     - #26E9FF
     -
   * - F.Fab
     - #AFAFAF
     -
   * - B.Fab
     - #585D84
     -
   * - F.Paste
     - #B4A09A
     - 90 % opacity.
   * - B.Paste
     - #00C2C2
     - 90 % opacity.
   * - Plated holes
     - #C2C200
     -
   * - Non-plated holes
     - #1AC4D2
     -

The colour-blind presets were found by a max-min search over sRGB and checked as follows: each
colour is simulated for protanopia, deuteranopia and tritanopia (`Machado 2009`_, severity 1.0)
and the colour difference between every pair is computed with `CIEDE2000`_ (ΔE00), for normal
vision and each simulation. Copper layers are listed in order of distinctness: a two-layer board
uses the first two, a four-layer board the first four, so the layers that most boards have are
the most distinct. The values may be tuned for appearance as long as the check still passes.

.. list-table:: Colour-blind preset
   :header-rows: 1
   :widths: 25, 15, 15, 45

   * - Layer
     - Dark canvas
     - Light canvas
     - Note
   * - (background)
     - #141618
     - #FCFCFC
     - Breeze View background in the dark theme.
   * - F.Cu
     - #E8603C
     - #C8401A
     - Top copper: warm.
   * - B.Cu
     - #4C8DE8
     - #1F5FBF
     - Bottom copper: blue.
   * - In1.Cu
     - #885577
     - #552233
     -
   * - In2.Cu
     - #AACCFF
     - #BB7799
     -
   * - In3.Cu
     - #EE9999
     - #8888EE
     -
   * - In4.Cu
     - #5555CC
     - #112288
     -
   * - In5.Cu
     - #BB3333
     - #880000
     -
   * - In6.Cu
     - #AA7799
     - #009966
     -
   * - In7.Cu
     - #CCFFAA
     - #885577
     -
   * - In8.Cu
     - #00AA66
     - #DD7700
     -
   * - In9.Cu
     - #008866
     - #993344
     -
   * - In10.Cu
     - #00DDBB
     - #0000DD
     -
   * - Edge.Cuts
     - #E6D200
     - #553355
     -
   * - F.Silkscreen
     - #E8E8E8
     - #7777BB
     -
   * - B.Silkscreen
     - #BBCC77
     - #FF4477
     -
   * - F.Mask
     - #BB99CC
     - #115533
     -
   * - B.Mask
     - #CCAA11
     - #AA1199
     -
   * - F.Courtyard
     - #BB0099
     - #777744
     -
   * - B.Courtyard
     - #DD2211
     - #AA2200
     -
   * - F.Fab
     - #88AAFF
     - #3366FF
     -
   * - B.Fab
     - #99FFCC
     - #AA5599
     -
   * - F.Paste
     - #AA5555
     - #2233FF
     -
   * - B.Paste
     - #4466FF
     - #337766
     -

Measured results: copper pairs, minimum ΔE00 10.5 (dark) and 10.8 (light); all 23 layers, minimum
7.8 (dark) and 7.7 (light); every colour at least 3:1 against the canvas background. For
comparison, ticad's current copper palette reaches a minimum of 2.7.

UIG-042
   The default canvas colour preset shall be Standard, with the layer colours in the Standard
   palette table above.

   *Serves* :need:`REQ_UI_283`. *Basis* `KiCad default theme`_. *Check* test (the shipped
   preset compared with the table).

UIG-043
   In each colour-blind preset, every pair of copper layer colours shall differ by at least
   ΔE00 10 and every pair of layer colours by at least ΔE00 7, for normal vision and for each of
   protanopia, deuteranopia and tritanopia simulated at full severity, and every layer colour
   shall have a contrast of at least 3:1 against the canvas background.

   *Serves* :need:`REQ_UI_265`. *Basis* ticad (`Machado 2009`_, `CIEDE2000`_); `WCAG 2.2`_
   1.4.11 (non-text contrast). *Check* measure (an automated palette check run in CI).

UIG-044
   Boards with more than ten inner copper layers shall reuse the inner-layer colours in order;
   the active layer is then told apart by drawing order and layer emphasis, not by colour.

   *Serves* :need:`REQ_UI_013`, :need:`REQ_UI_008`. *Basis* ticad. *Check* review.

UIG-135
   The user shall be able to change the colour and opacity of every layer and overlay, save the
   result as a named colour preset, and switch presets with a command (``view.color_preset``)
   without restarting; a changed built-in preset is saved as a copy, never over the original.

   *Serves* :need:`REQ_UI_283`, :need:`REQ_UI_265`. *Basis* `KDE Powerful when needed`_
   (customisation without loss of defaults). *Check* test.

Overlay tokens
~~~~~~~~~~~~~~

With 23 layer colours on screen, no further colour can be distinct from all of them under every
form of colour blindness. Canvas overlays are therefore told apart by **form** (stroke style,
width, glyph) first and colour second.

.. list-table::
   :header-rows: 1
   :widths: 22, 12, 12, 54

   * - Token
     - Dark
     - Light
     - Form
   * - ``canvas.grid``
     - #4A5055
     - #B8BCC0
     - Dots (default), lines or crosses; 1 px.
   * - ``canvas.cursor``
     - #FCFCFC
     - #232629
     - Crosshair, 1 px; small, full-window or 45° (:need:`REQ_UI_076`).
   * - ``canvas.selection``
     - #FCFCFC
     - #000000
     - 2 px halo around the item outline plus a lightened fill.
   * - ``canvas.hover``
     - #3DAEE9
     - #1D6AA0
     - 1 px outline of the item or net under the cursor.
   * - ``canvas.ratsnest``
     - #A1A9B1
     - #5C6670
     - 1 px straight or curved line, no width.
   * - ``canvas.error``
     - ``fg.negative``
     - ``fg.negative``
     - Diamond marker with "!", or crossed hatching on the offending area.
   * - ``canvas.warning``
     - ``fg.neutral``
     - ``fg.neutral``
     - Triangle marker.
   * - ``canvas.info``
     - ``accent``
     - ``focus``
     - Circle marker.
   * - ``canvas.agent``
     - ``agent``
     - ``agent``
     - Dashed 2 px rectangle (agent's view) with a label.

UIG-045
   Every canvas overlay shall differ from layer graphics and from every other overlay by shape,
   stroke pattern or glyph, not by colour alone.

   *Serves* :need:`REQ_UI_265`, :need:`REQ_RUL_153` (markers distinguishable by severity).
   *Basis* `KDE Communicating status changes`_ (do not rely on colour alone). *Check* review
   (screenshots viewed through each colour-blindness simulation).

UIG-046
   Overlay glyphs (DRC markers, the route head, snap indicators) shall keep a constant on-screen
   size of 12 to 16 logical pixels at every zoom level.

   *Serves* :need:`REQ_RUL_153`. *Basis* ticad. *Check* test.

Highlight, dim and selection
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

UIG-047
   Net highlight shall draw the highlighted nets at full intensity and every other object at a
   user-set intensity (default 30 %), without changing any colour's hue.

   *Serves* :need:`REQ_UI_127`, :need:`REQ_UI_131`. *Basis* ticad. *Check* test.

UIG-048
   Selected objects shall show the ``canvas.selection`` halo; the halo shall stay visible when
   the object is dimmed by highlight, filter or layer emphasis.

   *Serves* :need:`REQ_UI_107`, :need:`REQ_UI_130`. *Basis* ticad. *Check* review.

UIG-049
   Hover pre-highlight shall outline the object (or, by user choice, the net) that a click would
   pick, before the click.

   *Serves* :need:`REQ_UI_133`, :need:`REQ_UI_107`. *Basis* ticad. *Check* review.

UIG-050
   The active layer shall be drawn above all others; layer emphasis shall cycle normal, dim
   (other layers at the dim intensity) and hide.

   *Serves* :need:`REQ_UI_013`, :need:`REQ_UI_008`, :need:`REQ_UI_009`. *Basis* ticad. *Check*
   test.

Cursor, crosshair and grid
~~~~~~~~~~~~~~~~~~~~~~~~~~

UIG-051
   Over the canvas, ticad shall draw its own cursor at the snapped position, and a small snap
   glyph naming the snap target (grid, pad centre, track end, midpoint, intersection) whenever
   the snapped position differs from the pointer.

   *Serves* :need:`REQ_UI_057`, :need:`REQ_BRD_100`. *Basis* ticad. *Check* review.

UIG-052
   The grid shall be drawn only when its on-screen spacing is at least the user-set minimum
   (default 8 px); below it the grid is hidden and the status bar's grid field is marked as
   hidden.

   *Serves* :need:`REQ_UI_051`, :need:`REQ_UI_052`. *Basis* ticad. *Check* test.

Hover inspection
~~~~~~~~~~~~~~~~

UIG-053
   Pointing at an object shall show, within 5 ms, its type, reference or net, layer and key
   dimension in the status bar; after 500 ms without movement, and when the user has enabled it,
   a hover card near the cursor shall show the same plus the rule values that apply.

   *Serves* :need:`REQ_UI_075`, :need:`REQ_UI_281`. *Basis* ticad (departure from `KDE
   Displaying content`_ on hover-only information, see `Principles`_). *Check* test.

UIG-054
   A hover card shall never take focus, never cover the cursor, and close on the first pointer
   movement that leaves the object.

   *Serves* :need:`REQ_UI_075`. *Basis* ticad. *Check* review.

The tool model
~~~~~~~~~~~~~~

UIG-055
   Exactly one tool shall be active at a time; the active tool shall be shown checked in the
   toolbox, named in the status bar, and reflected in the pointer shape.

   *Serves* :need:`REQ_UI_210`. *Basis* Krita and Kdenlive tool model. *Check* test.

UIG-056
   Escape shall cancel the current operation of the active tool (an unfinished route, a drag)
   and, pressed again with nothing in progress, return to the Select tool; Select shall be active
   whenever no other tool is.

   *Serves* :need:`REQ_UI_209`, :need:`REQ_UI_210`. *Basis* ticad (ECAD convention). *Check*
   test.

UIG-057
   A tool started with objects selected shall act on them; a tool started with nothing selected
   shall ask for its objects by picking.

   *Serves* :need:`REQ_UI_123`, :need:`REQ_UI_124`. *Basis* ticad. *Check* test.

UIG-058
   Each tool shall show, in the status bar's message field while it is active, its next expected
   input and its main keys in one line (for routing: "Click to add a corner · V via · / posture
   · End finish · Esc cancel").

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Simple by default`_ (guide the user). *Check*
   review.

On-canvas feedback
~~~~~~~~~~~~~~~~~~

UIG-059
   When the engine rejects a tool step, the canvas shall outline the blocking item with
   ``canvas.error`` hatching, mark the furthest legal point, and show a one-line reason next to
   the cursor giving the rule, the required and the actual value; nothing shall open a dialog.

   *Serves* :need:`REQ_RUL_172` (block, highlight or ignore rule violations), :need:`REQ_RTE_001`.
   *Basis* `KDE Communicating status changes`_ (errors say what to do; prefer inline). *Check*
   review.

UIG-060
   While an object is dragged, the canvas shall show its new outline and courtyard, its
   offset as a readout next to it, and the courtyard in ``canvas.error`` hatching when it would
   overlap another.

   *Serves* :need:`REQ_BRD_202`, :need:`REQ_UI_098`. *Basis* ticad. *Check* review.

UIG-061
   Each DRC violation shall appear as a marker at its location, with a glyph by severity, and
   selecting the marker or its row in the Violations panel shall select, highlight and frame the
   objects involved.

   *Serves* :need:`REQ_RUL_153`, :need:`REQ_RUL_155`, :need:`REQ_UI_136`. *Basis* ticad. *Check*
   test.

UIG-062
   A display-mode change by hotkey shall show a brief indicator of the new state centred near
   the bottom of the canvas for 1 s, which shall not take focus or block input.

   *Serves* :need:`REQ_UI_078`. *Basis* ticad. *Check* review.

Commands and input
------------------

Command identity
~~~~~~~~~~~~~~~~

Every command is one entry in a command registry. Menus, toolbars, the toolbox, the palette,
hotkeys, context menus, the command line, tl, MCP and the scripting API all invoke commands
through it, by ID.

A command ID is ``<group>.<action>``, lowercase, words joined by ``_``: ``file.save``,
``edit.undo``, ``view.zoom_fit_board``, ``route.track``, ``route.via``, ``layer.next``,
``select.connected``, ``zone.fill_all``. Groups follow the menus where possible. The MCP tool
name is the ID with ``.`` replaced by ``_`` (``route.via`` becomes ``route_via``), which matches
ticad's existing MCP tools (``route_begin``, ``board_open``). In tl, the ID is the long name of
the command (``route.via B.Cu``) and the existing short forms (``v``, ``@``, ``ck``) stay as
aliases, so agent scripts keep their token cost and people can write the name they found in the
palette.

UIG-063
   Every command shall have a registry entry with: a stable ID, a title, a one-sentence
   description, search keywords, its menu location, an optional icon, default key bindings, its
   parameters (name, type, unit, default), its tl form and its MCP tool name.

   *Serves* :need:`REQ_UI_236`, :need:`REQ_UI_198`, :need:`REQ_UI_277`, :need:`REQ_UI_278`.
   *Basis* ticad; `KCommandBar`_ (actions searchable by name). *Check* lint.

UIG-064
   A command ID shall never be renamed or reused once released; a renamed command keeps its old
   ID as an alias.

   *Serves* :need:`REQ_UI_236`. *Basis* ticad. *Check* lint (IDs compared with the previous
   release).

UIG-065
   A command shall have the same parameters, defaults and effect whichever way it is invoked,
   and shall produce one undo step per invocation.

   *Serves* :need:`REQ_UI_277`, :need:`REQ_UI_278`, :need:`REQ_UI_176`. *Basis* ticad.
   *Check* test (each command run through GUI, tl and MCP gives the same board).

UIG-066
   Every command that runs, whatever invoked it, shall be echoed to the Console as the tl line
   that would repeat it.

   *Serves* :need:`REQ_UI_200`, :need:`REQ_UI_234`. *Basis* ticad (Allegro command window).
   *Check* test.

UIG-139
   tl shall accept every command ID as a command name; a command with a short form shall accept
   both, and the Console echo (UIG-066) shall use the long name unless the user chooses short
   forms in Configure ticad….

   *Serves* :need:`REQ_UI_278`. *Basis* ticad. *Check* test (every registry ID parsed by tl).

UIG-067
   A disabled command shall report why (for example "No board is open") in its tooltip and in the
   palette.

   *Serves* :need:`REQ_UI_268`. *Basis* `KDE Communicating status changes`_ (actionable
   messages). *Check* review.

Default shortcut scheme
~~~~~~~~~~~~~~~~~~~~~~~

Two layers. **KDE standard shortcuts** (`KStandardShortcut`_) for every generic action, so ticad
behaves like every other KDE application. **ECAD shortcuts** for board work, taken from KiCad's
board editor where they do not collide with a KDE standard, because ticad started from KiCad and
most of its users know those keys. Where the two collide, the KDE standard wins and the ECAD
binding moves (KiCad's F1/F2 zoom becomes Ctrl++ / Ctrl+-).

.. list-table:: KDE standard shortcuts used by ticad
   :header-rows: 1
   :widths: 30, 30, 40

   * - Command
     - Keys
     - Note
   * - New Board / Open Board… / Save / Save As…
     - Ctrl+N / Ctrl+O / Ctrl+S / Ctrl+Shift+S
     -
   * - Close Board / Quit
     - Ctrl+W / Ctrl+Q
     -
   * - Undo / Redo
     - Ctrl+Z / Ctrl+Shift+Z
     -
   * - Cut / Copy / Paste
     - Ctrl+X / Ctrl+C / Ctrl+V
     -
   * - Select All / Deselect
     - Ctrl+A / Ctrl+Shift+A
     -
   * - Find / Find Next / Find Previous / Replace
     - Ctrl+F / F3 / Shift+F3 / Ctrl+R
     - :need:`REQ_UI_164`, :need:`REQ_UI_165`
   * - Zoom In / Zoom Out / Actual Size
     - Ctrl++ (Ctrl+=) / Ctrl+- / Ctrl+0
     - Actual Size shows the board at physical size on a calibrated display.
   * - Back / Forward (view history)
     - Alt+Left / Alt+Right
     - :need:`REQ_UI_026`
   * - Full Screen / Show Menubar
     - Ctrl+Shift+F / Ctrl+M
     -
   * - Configure Keyboard Shortcuts… / Configure ticad…
     - Ctrl+Alt+, / Ctrl+Shift+,
     -
   * - Help / What's This / Rename
     - F1 / Shift+F1 / F2
     - Help opens the page for the focused dialog, panel or tool (:need:`REQ_UI_267`).
   * - Reload (revert to saved)
     - F5
     - Undoable, so it does not ask.
   * - Print… / Delete
     - Ctrl+P / Delete
     -
   * - Next Board Tab / Previous Board Tab
     - Ctrl+PgDown, Ctrl+] / Ctrl+PgUp, Ctrl+[
     -
   * - Command Palette
     - Ctrl+Alt+I, also Ctrl+Shift+P
     - KDE's command bar binding, and the binding users of code editors expect.

.. list-table:: ECAD shortcuts (canvas focus)
   :header-rows: 1
   :widths: 30, 25, 45

   * - Command
     - Keys
     - Note
   * - Route Track / Route Differential Pair
     - X / 6
     - :need:`REQ_RTE_001`
   * - Tune Length / Tune Pair Length / Tune Skew
     - 7 / 8 / 9
     -
   * - Place Via (while routing; switches to the other layer of the pair)
     - V
     - Shift+V picks the via type and target layer.
   * - Remove Last Segment / Finish Route
     - Backspace / End
     - :need:`REQ_UI_179`
   * - Switch Corner Posture
     - /
     -
   * - Cycle Conflict Mode (highlight, walk around, shove)
     - Shift+X
     - :need:`REQ_RTE_008`
   * - Next / Previous Track Width
     - W / Shift+W
     -
   * - Top Copper / Bottom Copper
     - PgUp / PgDown
     -
   * - Next / Previous Copper Layer
     - + / -
     - :need:`REQ_UI_082`
   * - Layer by Number
     - Alt+L then 1–9, F or B
     - Key sequence; :need:`REQ_UI_081`.
   * - Move / Drag (keep tracks connected)
     - M / G
     -
   * - Rotate 90° Counter-Clockwise / Clockwise
     - R / Shift+R
     -
   * - Flip to Other Side
     - F
     -
   * - Duplicate
     - Ctrl+D
     -
   * - Edit Properties
     - E
     - Focuses the Properties panel on the selection.
   * - Select Connected (widen on repeat)
     - U
     - :need:`REQ_UI_116`
   * - Highlight Net / Toggle Last Highlight / Clear Highlight
     - \` / Ctrl+\` / Alt+\`
     - :need:`REQ_UI_127` to :need:`REQ_UI_129`
   * - Cycle Layer Emphasis
     - H
     - :need:`REQ_UI_009`
   * - Fill All Zones / Unfill All Zones
     - B / Ctrl+B
     -
   * - Next / Previous Grid; Grid 1 / Grid 2
     - N / Shift+N; Alt+1 / Alt+2
     - :need:`REQ_UI_044`, :need:`REQ_UI_045`
   * - Toggle Units
     - Ctrl+U
     - :need:`REQ_UI_071`
   * - Set Relative Origin
     - Space
     - :need:`REQ_UI_054`
   * - Zoom to Board / Zoom to Selection
     - Home / Shift+Home
     - :need:`REQ_UI_023`
   * - Repeat Last Command
     - .
     - :need:`REQ_UI_211`
   * - Click / Double-Click at Cursor
     - Enter / Shift+Enter
     - :need:`REQ_UI_041`
   * - Move Cursor by One Grid Step / Ten Steps
     - Arrows / Shift+Arrows
     - :need:`REQ_UI_040`
   * - Focus Command Line
     - F7, also Ctrl+L
     - F7 as in Kate; Ctrl+L as KDE applications focus their location field.
   * - Context Menu
     - Menu key, Shift+F10
     - :need:`REQ_UI_195`

Shortcut rules
~~~~~~~~~~~~~~

UIG-068
   Default bindings shall not use the Meta (Super) key; the shortcut editor shall accept Meta but
   warn that the desktop may take it.

   *Serves* :need:`REQ_UI_201`, :need:`REQ_UI_203`. *Basis* `KDE Powerful when needed`_ (Meta
   belongs to the desktop). *Check* lint.

UIG-069
   Any command may be bound to any key, key combination or sequence of up to four key presses,
   with more than one binding per command; unmodified keys are allowed.

   *Serves* :need:`REQ_UI_201`, :need:`REQ_UI_206`, :need:`REQ_UI_207`. *Basis* ticad (Qt's key
   sequences also allow four steps). *Check* test.

UIG-070
   A binding shall not be both a complete binding and the start of a longer sequence; the editor
   shall refuse such a binding and name the conflict, as it does for duplicates.

   *Serves* :need:`REQ_UI_203`. *Basis* ticad. *Check* test.

UIG-071
   After the first key of a sequence the status bar shall show the keys pressed so far and the
   possible next keys with their commands; the sequence shall wait without a time-out and
   Escape shall cancel it.

   *Serves* :need:`REQ_UI_207`, :need:`REQ_UI_281`. *Basis* ticad. *Check* test.

UIG-072
   Unmodified-key bindings shall act only while the canvas or a non-text control has focus; while
   a text field has focus, keys shall type, and Escape shall return focus to the canvas.

   *Serves* :need:`REQ_UI_206`, :need:`REQ_UI_263`. *Basis* ticad. *Check* test.

Shortcut presets
~~~~~~~~~~~~~~~~

The scheme above is the *ticad* preset. ticad also ships a preset for each of KiCad, Altium
Designer, OrCAD X and Allegro X that reproduces that tool's default board-editor shortcuts,
so a user can keep the keys they already know. A preset is a starting point: the user's own
changes are stored as differences from it.

UIG-136
   ticad shall ship the shortcut presets ticad, KiCad, Altium Designer, OrCAD X and Allegro X;
   each tool preset shall bind every ticad command that has an equivalent default shortcut in
   that tool's board editor to that shortcut, and shall leave the rest at the ticad preset's
   binding unless it collides.

   *Serves* :need:`REQ_UI_284`, :need:`REQ_UI_201`. *Basis* ticad. *Check* test (each preset
   compared with a table of the tool's documented defaults).

UIG-137
   Switching preset shall keep the user's own bindings, shall list any that now collide with the
   preset, and shall let the user reset a single command or all commands to the preset.

   *Serves* :need:`REQ_UI_284`, :need:`REQ_UI_203`. *Basis* `KDE Powerful when needed`_
   (customisation without loss of defaults). *Check* test.

UIG-138
   Where a tool preset binds a key that the KDE standard shortcuts also use, the tool's binding
   shall win within that preset, and Configure Keyboard Shortcuts… shall show the KDE binding it
   displaced.

   *Serves* :need:`REQ_UI_284`. *Basis* ticad (users choosing a tool preset expect that tool's
   keys). *Check* review.

UIG-073
   Bindings shall match the character the key produces in the active keyboard layout; every
   default that needs a key missing from a layout shall have a second default binding that the
   US, German and French layouts all have.

   *Serves* :need:`REQ_UI_201`. *Basis* ticad. *Check* test.

UIG-074
   Every bare function-key default other than the KDE standard ones shall also have a binding of
   a modifier with a letter or digit.

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Layout and navigation`_ (laptop keyboards). *Check*
   lint.

UIG-075
   Bindings shall be stored per profile in a text file that can be exported, imported and
   printed as a table sorted by menu.

   *Serves* :need:`REQ_UI_204`, :need:`REQ_UI_205`, :need:`REQ_UI_219`. *Basis* ticad. *Check*
   test.

Command palette
~~~~~~~~~~~~~~~

UIG-076
   The palette shall open as an overlay centred at the top of the canvas area, 36 grid units
   wide, with the text field focused, and close on Escape, on running a command, or on a click
   outside it.

   *Serves* :need:`REQ_UI_198`. *Basis* `KCommandBar`_. *Check* review.

UIG-077
   The palette shall fuzzy-match the typed text against every command's title, description,
   keywords, menu path and ID, highlight the matched characters, and rank by match score with
   recently used commands first on ties and on an empty query.

   *Serves* :need:`REQ_UI_198`. *Basis* `KCommandBar`_ (fuzzy matching, recent actions). *Check*
   test.

UIG-078
   Each palette row shall show the icon, the title, the menu path, the key bindings and the tl
   form; a disabled command shall be listed after the enabled ones, greyed, with its reason.

   *Serves* :need:`REQ_UI_198`, :need:`REQ_UI_278`. *Basis* `KCommandBar`_ (shortcut column).
   *Check* review.

UIG-079
   Running a command that takes parameters from the palette shall step through its parameters
   in the palette, one field each with its default filled in, Tab and Shift+Tab to move and
   Enter to run, so no command needs the pointer.

   *Serves* :need:`REQ_UI_263`. *Basis* ticad. *Check* test.

UIG-080
   Typing ``@`` first in the palette shall switch it to go-to mode, matching components, nets,
   pads and markers by name and framing the chosen one.

   *Serves* :need:`REQ_UI_039`. *Basis* ticad. *Check* test.

UIG-081
   The palette shall show its first results within 5 ms of each keystroke on the full command
   set.

   *Serves* :need:`REQ_UI_281`. *Basis* ticad. *Check* measure.

Command line
~~~~~~~~~~~~

UIG-082
   The command line shall run each tl line on Enter, keep a history browsed with Up and Down,
   complete command names, layer names, net names and references on Tab, and show errors inline
   below the field as well as in the Console.

   *Serves* :need:`REQ_UI_279`, :need:`REQ_UI_199`, :need:`REQ_UI_200`. *Basis* `Kate command
   line`_ (history). *Check* test.

UIG-083
   While a tool is active, coordinates typed in the command line (absolute, ``+dx,+dy`` relative
   or polar) shall be taken as the tool's next pick point.

   *Serves* :need:`REQ_UI_066`, :need:`REQ_UI_199`. *Basis* ticad (Allegro command window). *Check*
   test.

Mouse and touchpad
~~~~~~~~~~~~~~~~~~

UIG-084
   On the canvas: left click picks; left drag in Select draws a selection rectangle (enclosing
   left-to-right, touching right-to-left); middle drag pans; right click opens the context menu;
   right drag pans when the user has enabled it.

   *Serves* :need:`REQ_UI_027`, :need:`REQ_UI_110`, :need:`REQ_UI_195`. *Basis* ticad (ECAD
   convention). *Check* test.

UIG-085
   A mouse wheel shall zoom about the cursor, Shift+wheel shall pan vertically and Ctrl+wheel
   horizontally; a touchpad's two-finger scroll shall pan pixel by pixel and its pinch shall
   zoom about the fingers.

   *Serves* :need:`REQ_UI_022`, :need:`REQ_UI_029`, :need:`REQ_UI_030`, :need:`REQ_UI_031`.
   *Basis* `KDE Layout and navigation`_ (pixel scrolling for touchpads). *Check* test.

UIG-086
   ticad shall use no gesture of three or more fingers.

   *Serves* :need:`REQ_UI_031`. *Basis* `KDE Powerful when needed`_ (such gestures belong to the
   desktop). *Check* review.

UIG-087
   Shift+click shall add to the selection, Ctrl+click toggle and Ctrl+Shift+click remove, until
   the user assigns other modifiers.

   *Serves* :need:`REQ_UI_109`. *Basis* ticad. *Check* test.

UIG-088
   No canvas action shall need Alt with a drag, because desktops use that combination to move
   windows.

   *Serves* :need:`REQ_UI_263`. *Basis* ticad. *Check* review.

Panels, dialogs and tables
--------------------------

Panel or dialog
~~~~~~~~~~~~~~~

UIG-089
   Content the user consults or edits while working on the canvas (properties, layers, nets,
   violations, search, history, console, agent) shall be a panel, not a dialog.

   *Serves* :need:`REQ_UI_189`, :need:`REQ_RUL_012` (rules panel beside the canvas). *Basis*
   `KDE Getting input`_ (avoid interrupting the user). *Check* review.

UIG-090
   A dialog shall be used only for: choosing files (through the desktop's file chooser), a
   decision that must be made before ticad can continue, and the rarely used settings
   collections (Preferences, Board Setup, import mapping).

   *Serves* :need:`REQ_UI_214`, :need:`REQ_BRD_060`. *Basis* `KDE Getting input`_ (interrupting
   the user). *Check* review.

UIG-091
   No dialog shall open another dialog, and at most one dialog shall be open at a time.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Getting input`_. *Check* test.

UIG-092
   A dialog's title shall begin with a verb and repeat the label of the command that opened it
   without the ellipsis; its confirming button shall name the action ("Save", "Discard Changes"),
   never "OK" or "Yes".

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (window titles, imperative
   labels). *Check* review.

UIG-093
   Settings in panels, Preferences and Board Setup shall apply as soon as they are changed; a
   dialog shall have Apply only where a change is expensive to compute (a zone refill), and every
   settings page shall have Reset to Defaults.

   *Serves* :need:`REQ_UI_216`. *Basis* `KDE Powerful when needed`_ (apply settings
   immediately). *Check* review.

UIG-094
   Preferences and Board Setup shall list their pages in a searchable sidebar, not in tabs.

   *Serves* :need:`REQ_UI_215`. *Basis* `KDE Displaying content`_ (tabs scale poorly; prefer a
   sidebar). *Check* review.

Properties inspector
~~~~~~~~~~~~~~~~~~~~

UIG-095
   The Properties panel shall be a two-column form: labels in sentence case ending in a colon,
   right-aligned in the left column, and controls left-aligned in the right column, with
   collapsible sections whose headers are in ``text.heading``.

   *Serves* :need:`REQ_UI_147`. *Basis* `KDE Powerful when needed`_ (form layouts for settings);
   `KDE Text and labels`_ (form label case). *Check* review.

UIG-096
   Sections shall be ordered from most to least used for the object type, starting with
   identity (reference, net, layer) and geometry (position, size, width); the first two
   sections shall be expanded by default.

   *Serves* :need:`REQ_UI_147`. *Basis* `KDE Simple by default`_ (most important first).
   *Check* review.

UIG-097
   For a mixed selection, the panel shall show the properties the objects share, a field whose
   values differ shall show "(mixed)" as its placeholder, and an edit shall apply to every
   selected object as one undo step.

   *Serves* :need:`REQ_UI_148`, :need:`REQ_UI_176`. *Basis* ticad. *Check* test.

UIG-098
   Numeric fields shall accept expressions and unit suffixes, apply on Enter or when focus
   leaves, revert on Escape, and show an invalid value with a ``fg.negative`` border and a
   one-line reason below the field without changing the board.

   *Serves* :need:`REQ_UI_067`, :need:`REQ_UI_068`, :need:`REQ_UI_157`. *Basis* `KDE Getting
   input`_ (validate text input inline). *Check* test.

UIG-099
   With nothing selected, the panel shall show board settings and statistics; a read-only value
   shall be selectable text, not a disabled field.

   *Serves* :need:`REQ_UI_149`. *Basis* ticad. *Check* review.

Tables, lists and trees
~~~~~~~~~~~~~~~~~~~~~~~

UIG-100
   Items with three or more fields that users compare shall be shown in a table with one field
   per column; items with one or two fields in a list; a tree only where the data is itself a
   hierarchy (the layer stack, project files, violations grouped by rule, design blocks).

   *Serves* :need:`REQ_UI_102`, :need:`REQ_UI_154`. *Basis* `KDE Displaying content`_ (tables
   and trees). *Check* review.

UIG-101
   Tables shall sort by any column on a header click, filter rows from a field above the table
   as the user types, alternate row backgrounds, right-align numbers with the unit in the
   header, and keep the column layout per table between sessions.

   *Serves* :need:`REQ_UI_103`, :need:`REQ_UI_163`. *Basis* `KDE Displaying content`_. *Check*
   test.

UIG-102
   Tables shall be fully usable from the keyboard: arrows move, Enter or F2 edits a cell, Space
   toggles a check cell, Ctrl+C copies rows as tab-separated text.

   *Serves* :need:`REQ_UI_155`, :need:`REQ_UI_156`, :need:`REQ_UI_263`. *Basis* ticad. *Check*
   test.

UIG-103
   An empty table, list or panel shall show a one-line placeholder saying why it is empty and,
   where one exists, the command that fills it ("No violations. Run DRC to check the board.").

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Simple by default`_ (placeholder messages).
   *Check* review.

Progressive disclosure
~~~~~~~~~~~~~~~~~~~~~~

UIG-104
   No page, tab, section or button shall be named "Advanced"; less-used options shall sit in a
   collapsed section, named for what it holds, on the same page as the common ones.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Powerful when needed`_ ("advanced" settings).
   *Check* lint (string check), review.

UIG-105
   A setting shall not be an on/off switch for a whole feature where the real choice is between
   behaviours; it shall name the behaviours.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Powerful when needed`_ (settings). *Check* review.

Feedback and status
-------------------

The 5 ms rule
~~~~~~~~~~~~~

:need:`REQ_UI_281` asks for a visible response to every input within 5 ms. The point is that
ticad feels immediate: every press, click and move shows at once, and ticad never sits
unresponsive and then catches up in a burst while the user is already in the middle of the next
click. A short average with occasional stalls fails the rule; so does a response that is
technically on time but applies queued inputs late. The guide fixes what counts:

*Input*
   A key press or release, a pointer button press or release, pointer motion over a ticad
   window, a wheel or touchpad scroll or gesture.
*Visible response*
   The first frame that differs because of the input in a way the user can tie to it: a pressed,
   hovered or focused control; the cursor or crosshair at its new position; a rubber band; hover
   pre-highlight; the new tool in the toolbox; a pending-sequence indicator; a busy or progress
   indicator for work that will take longer. A frame that only starts the work does not count.
*Latency*
   From the moment ticad's event loop receives the input event to the moment the frame showing
   the response is handed to the display (the swap-chain present call). Display scan-out and
   compositor delay are outside ticad and outside the 5 ms.

UIG-106
   ticad shall present a frame showing a visible response, as defined above, within 5 ms of
   every input, on every board, including while a long operation runs.

   *Serves* :need:`REQ_UI_281`. *Basis* ticad. *Check* measure (per-event latency recorded in
   CI on the reference boards and on a Vulkan 1.2 software and hardware driver; the maximum, not
   a percentile, must be within 5 ms).

UIG-107
   The UI thread shall not run any engine operation that can take longer than 1 ms on the
   largest reference board; such operations shall run on worker threads and report back.

   *Serves* :need:`REQ_UI_281`, :need:`REQ_UI_255`. *Basis* ticad. *Check* measure.

UIG-108
   When re-rendering the board would exceed the budget (pan or zoom on a large board), ticad
   shall first present the previous canvas image shifted and scaled to the new view, with
   overlays drawn exactly, and present the full render when it is ready.

   *Serves* :need:`REQ_UI_281`, :need:`REQ_UI_253`. *Basis* ticad. *Check* measure.

UIG-109
   ticad shall redraw on input and on change only, not continuously, and shall choose the
   lowest-latency present mode the driver offers (mailbox, else immediate, else FIFO with a
   frame latency of 1).

   *Serves* :need:`REQ_UI_281`, :need:`REQ_UI_282`. *Basis* ticad. *Check* test.

UIG-140
   ticad shall apply each input to the state it was aimed at: a click lands on what was under the
   pointer when the button was pressed, inputs are applied in order and none is dropped, and no
   input waits behind another's work to be shown.

   *Serves* :need:`REQ_UI_281`. *Basis* ticad. *Check* test (scripted input bursts during a long
   operation; each input's response frame and target recorded).

Long operations
~~~~~~~~~~~~~~~

UIG-110
   An operation that can take longer than 200 ms (zone fill, DRC, board load, connectivity
   update, auto-routing, an agent run) shall show progress in the status bar, determinate where
   the amount of work is known, with a Cancel button, and shall leave the canvas pannable and
   zoomable while it runs.

   *Serves* :need:`REQ_UI_255`, :need:`REQ_UI_256`, :need:`REQ_RTE_156`. *Basis* `KDE Simple by
   default`_ (progress for long tasks). *Check* test.

UIG-111
   An operation that blocks further editing until it ends (board load) shall show its progress
   on the canvas area itself, not in a dialog.

   *Serves* :need:`REQ_UI_255`. *Basis* `KDE Getting input`_. *Check* review.

UIG-112
   When a long operation the user started finishes while the ticad window is not focused, ticad
   shall send one desktop notification; while the window is focused, it shall not.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Communicating status changes`_ (system
   notifications). *Check* test.

Messages
~~~~~~~~

From least to most intrusive; use the first that fits:

1. **No message.** The result is visible on the board or in the control that changed.
2. **Status bar message.** One sentence, shown for 5 s, then kept in the Console. For routine
   results ("Filled 12 zones").
3. **Passive notification (toast).** Bottom of the canvas, 8 s, with at most one action
   button, for results the user may want to reverse ("Deleted 40 tracks · Undo").
4. **Inline message bar.** Above the canvas or at the top of a panel, stays until resolved or
   dismissed, for conditions that need attention but not now: outdated zone fills, the board
   file changed on disk, an agent branch being previewed.
5. **Dialog.** Only for a decision that must be made before ticad can continue (see
   `Panels, dialogs and tables`_).

UIG-113
   Every message shall use the least intrusive of the five levels above that fits its purpose.

   *Serves* :need:`REQ_UI_212`. *Basis* `KDE Communicating status changes`_. *Check* review.

UIG-114
   An error message shall say what failed, why, and what the user can do, in plain words, with
   a button for the fix where one exists; it shall name the source of the failure (the file and
   line, the rule, the remote session) and shall never be a raw error code alone.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Communicating status changes`_ (errors). *Check*
   review.

UIG-115
   No operation shall fail silently: a command that does nothing shall say why in the status bar.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Communicating status changes`_. *Check* test.

UIG-116
   Messages shall not report plain success where the change is already visible, and shall
   never advertise features.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Communicating status changes`_. *Check* review.

UIG-117
   No animation in the UI shall last longer than 200 ms, none shall delay input, all shall be
   switched off when the desktop asks for reduced motion, and nothing shall blink except the text
   cursor.

   *Serves* :need:`REQ_UI_281`. *Basis* `Kirigami units`_ (durations 50 to 400 ms); `KDE
   Accessibility`_ (animations). *Check* review.

Text and labels
---------------

UIG-118
   Title case shall be used for menu items, buttons, tool names, panel and window titles, tab
   labels, column headers and section headers; sentence case for tooltips, status messages,
   placeholders, form labels, check box and radio button labels, and any full sentence.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (capitalisation). *Check* lint
   (registry titles), review.

UIG-119
   Button and menu item labels shall start with a verb in the imperative ("Run DRC", "Fill All
   Zones", "Accept Branch"), except checkable items that name the thing they show (View ▸ Panels
   ▸ Layers).

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (mood and tone). *Check* review.

UIG-120
   A label shall end in "…" (U+2026) exactly when its command needs more input before it acts
   (Save As…, Import Netlist…); a button that opens a menu shall show a down arrow instead.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (ellipses). *Check* lint.

UIG-121
   An interactive label shall be at most four words and 30 characters in English, and every
   layout shall survive strings 50 % longer without clipping.

   *Serves* :need:`REQ_UI_260`. *Basis* `KDE Text and labels`_ (length, translation). *Check*
   test (pseudo-localisation).

UIG-122
   UI text shall use the glossary terms of :doc:`guide` (board, footprint, component, pad,
   track, via, zone, rule area, net, net class, ratsnest, layer stack, design rule, DRC,
   netlist, output) and not their listed synonyms.

   *Serves* :need:`REQ_UI_280`. *Basis* ticad. *Check* lint (string check for the synonyms).

UIG-123
   Acronyms shall be written in capitals, and only these may appear without explanation: DRC,
   BOM, SMD, THT, BGA, IPC, ODB++, MCP, 3D; others shall be spelt out once with the acronym in
   brackets.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Text and labels`_ (acronyms). *Check* review.

UIG-124
   A value shall be shown with a space before its unit ("0.25 mm", "8 mil", "35 µm"), except
   degrees ("90°"); dimensions shall use "×" ("50 × 30 mm").

   *Serves* :need:`REQ_UI_070`. *Basis* `KDE Text and labels`_ (symbols, units). *Check* review.

UIG-125
   Numbers shall be written with "." as the decimal mark, no digit grouping and an ASCII minus
   sign in every locale, so that a displayed value can be pasted into any field or tl.

   *Serves* :need:`REQ_UI_262`. *Basis* ticad (departure from `KDE Text and labels`_, see
   `Principles`_). *Check* test.

UIG-126
   Readouts shall use fixed precision per unit (mm 4 decimals, mil 2, inch 5, degrees 1); fields
   shall show the shortest form that round-trips exactly.

   *Serves* :need:`REQ_UI_073`, :need:`REQ_UI_070`. *Basis* ticad. *Check* test.

UIG-127
   Every user-visible string shall be translatable, carry context for translators, and use
   plural forms where it contains a count.

   *Serves* :need:`REQ_UI_260`. *Basis* `KDE Text and labels`_ (translation). *Check* lint.

Accessibility
-------------

Contrast numbers are from `WCAG 2.2`_. The theme tokens in `Visual style`_ were chosen to meet
them; the rules below keep them met when the themes are edited.

UIG-128
   Text shall have a contrast of at least 4.5:1 against its background, and 3:1 for text of 14 pt
   bold or 18 pt and larger.

   *Serves* :need:`REQ_UI_280`. *Basis* `WCAG 2.2`_ 1.4.3 (contrast, minimum). *Check* measure
   (token pairs checked in CI for both themes).

UIG-129
   Control boundaries, focus rings, state indicators and icons needed to understand the UI
   shall have a contrast of at least 3:1 against adjacent colours.

   *Serves* :need:`REQ_UI_280`. *Basis* `WCAG 2.2`_ 1.4.11 (non-text contrast) and 2.4.13 (focus
   appearance). *Check* measure.

UIG-130
   Every control shall be reachable with Tab and Shift+Tab in a reading-order sequence; F6 and
   Shift+F6 shall move focus between the canvas, the panels, the command line and the toolbars;
   the focused control shall never be hidden behind another part of the UI.

   *Serves* :need:`REQ_UI_263`. *Basis* `KDE Accessibility`_ (keyboard); `WCAG 2.2`_ 2.1.1,
   2.4.3 and 2.4.11. *Check* test.

UIG-131
   Every control shall expose a role, a name unique in its window and its state to the platform
   accessibility interface (AT-SPI on Linux).

   *Serves* :need:`REQ_UI_264`. *Basis* `KDE Accessibility`_ (screen readers). *Check* test.

UIG-132
   The UI shall stay usable, without clipped or overlapping text, from 100 % to 200 % UI scale
   and with the desktop font at 14 pt.

   *Serves* :need:`REQ_UI_266`, :need:`REQ_UI_005`. *Basis* `KDE Accessibility`_ (text size);
   `WCAG 2.2`_ 1.4.4. *Check* test (screenshots at 100, 150 and 200 %).

UIG-133
   No information shall be carried by colour alone, in the UI chrome or on the canvas.

   *Serves* :need:`REQ_UI_265`. *Basis* `KDE Communicating status changes`_; `WCAG 2.2`_ 1.4.1.
   *Check* review.

UIG-134
   No information shall be carried by sound alone.

   *Serves* :need:`REQ_UI_280`. *Basis* `KDE Accessibility`_. *Check* review.

Implementation in egui
----------------------

This section is guidance for the ``ticad-ui`` crate, not rules; it says how the rules above map
onto egui 0.37 with winit and wgpu, and what is missing today.

Theme module
~~~~~~~~~~~~

A ``theme`` module owns all colours, sizes and fonts:

* ``struct Tokens`` with one field per token in `Visual style`_ and `The canvas`_
  (``bg_window``, ``fg_text``, ``sel_bg``, ``canvas_grid``, ...) and ``const DARK: Tokens`` /
  ``const LIGHT: Tokens``; ``struct LayerPalette`` for the layer colours, shared with
  ``ticad-render`` so the GUI and the agent's ``view`` images use the same palette.
* ``fn style(t: &Tokens, scale: f32) -> egui::Style`` that fills ``Visuals`` (``panel_fill`` =
  ``bg.window``, ``extreme_bg_color`` = ``bg.view``, ``faint_bg_color`` = ``bg.view.alt``,
  ``selection.bg_fill`` = ``sel.bg``, ``widgets.{inactive,hovered,active}`` from ``bg.button``,
  ``border.control`` and ``accent``, ``corner_radius`` 5) and ``Spacing``
  (``item_spacing`` (4, 4), ``button_padding`` (6, 3), ``interact_size.y`` 26, ``indent`` 18),
  and maps the five text styles onto ``TextStyle`` entries.
* At start-up, ``ctx.set_style_of(Theme::Dark, ..)`` and ``ctx.set_style_of(Theme::Light, ..)``,
  then ``ctx.set_theme(ThemePreference::System)``; the desktop's preference comes through
  winit's theme events (backed by the XDG desktop portal's ``color-scheme`` setting).
* Fonts: load the desktop's sans and monospace fonts through fontconfig, falling back to bundled
  Noto Sans (OFL-1.1) and Hack (MIT); register them with ``ctx.set_fonts``. Enable tabular
  figures for readouts.
* Icons: rasterise the bundled Breeze SVGs with ``resvg`` into textures at 16 and 22 px times
  the scale factor, recoloured from tokens, cached per (icon, size, colour).
* A CI check reads ``DARK``, ``LIGHT`` and the layer palettes and verifies UIG contrast and
  colour-blindness rules.

Docking
~~~~~~~

Use `egui_tiles`_ (MIT or Apache-2.0, from the Rerun viewer). Its 0.18 release targets egui 0.37,
the version ticad uses; it provides tabs, horizontal, vertical and grid containers, drag-and-drop
re-arrangement, and serde serialisation of the whole tree, which gives saved layouts and workspace
presets directly. The alternative, `egui_dock`_ 0.21, still targets egui 0.36 and floats panels
only as windows inside the main window, which does not meet "own top-level window, on another
monitor". Floating panels are built on egui viewports: a detached panel moves into its own
``egui_tiles::Tree`` shown in a deferred viewport (a separate winit window). Because ticad drives
winit itself rather than through eframe, ``ticad-ui`` must handle egui's viewport output (create,
resize and close windows, route input per viewport). The canvas is a pane in the main tree that
cannot be closed or floated in the first version.

Command registry
~~~~~~~~~~~~~~~~

The registry belongs below the UI, so the GUI, ``ticad-dsl`` (tl) and ``ticad-mcp`` share one
definition; a small ``ticad-cmd`` crate (or a module of ``ticad-engine``) holds:

.. code-block:: rust

   pub struct CommandSpec {
       pub id: &'static str,              // "route.via"; MCP name derived: "route_via"
       pub title: &'static str,           // "Place Via" (translation key)
       pub description: &'static str,
       pub keywords: &'static [&'static str],
       pub menu: &'static str,            // "Route/Place Via"
       pub icon: Option<&'static str>,    // Breeze or ticad icon name
       pub keys: &'static [&'static str], // default bindings: "V", "Alt+L 3"
       pub params: &'static [ParamSpec],  // name, type, unit, default, completion source
       pub tl: &'static str,              // "route.via LAYER" (aliases: "v")
       pub scope: Scope,                  // Engine (board edit) or View (GUI-only state)
   }

   pub trait Command {
       fn spec(&self) -> &'static CommandSpec;
       fn enabled(&self, cx: &Context) -> Result<(), Reason>;
       fn run(&self, cx: &mut Context, args: Args) -> Result<Outcome, EngineError>;
   }

``Outcome`` carries the text reply, the undo-step label and the tl echo. Key handling is a single
dispatcher: egui-winit key events go to a ``Keymap`` (trie of key sequences, rebuilt from the
user's bindings file) before egui widgets see them when the canvas has focus; the dispatcher calls
``registry.run(id, args)``. Menus, the toolbox, the palette and context menus are generated from
the specs, so a command cannot exist in one place and not another. A CI test walks the registry
and fails if a command lacks a title, description, menu, tl form or MCP tool, or if two default
bindings conflict. The same walk produces the printable shortcut list and the palette index.

Rendering for latency
~~~~~~~~~~~~~~~~~~~~~

* Replace continuous redraw with redraw on event or change (``request_redraw`` from input,
  engine replies and timers only).
* Render the board into its texture only when the board, the view or the layer state changes;
  draw cursor, rubber band, hover, selection halos and markers in a separate overlay pass each
  frame; while a board render is pending, draw the previous texture transformed (UIG-108).
* Prefer ``PresentMode::Mailbox``, then ``Immediate``, then ``Fifo`` with
  ``desired_maximum_frame_latency: 1``.
* Record, per input event, the receipt time and the present time; expose the histogram in a
  debug overlay and in CI.

Accessibility support
~~~~~~~~~~~~~~~~~~~~~

Enable egui-winit's ``accesskit`` feature and call ``ctx.enable_accesskit()``; it publishes the
widget tree over AT-SPI. Custom widgets (canvas, layer list, palette) must set their role and
label through egui's ``WidgetInfo``. The canvas exposes the selection and the object under the
cursor as text.

Current gaps in ``ticad-ui``
~~~~~~~~~~~~~~~~~~~~~~~~~~~~

Checked against ``crates/ticad-ui/src/lib.rs`` as of this guide:

#. **Theme.** ``egui::Visuals::dark()`` is hard-coded; there is no light theme, no desktop
   preference, no tokens. Colour literals are scattered (``Color32::LIGHT_GRAY``, the yellow
   ratsnest, the cyan route head, the orange agent colour, the clear colour). Text sizes 11, 12,
   13 and 16 px are ad hoc. Fonts are egui's bundled defaults.
#. **Layer palette.** ``ticad-render``'s copper palette matches neither the Standard preset nor
   a colour-blind preset (minimum ΔE00 2.7, gold and lime under protanopia), and colours cannot
   be changed.
#. **Window structure.** No menubar, main toolbar, tool options bar, toolbox or status bar. Mode,
   cursor position and frame time are painted on the canvas. One fixed left panel mixes layers,
   net highlight, heatmap, tools, undo/redo/save, DRC, inspector, checkpoints and history; the
   bottom panel mixes the tl console with the agent controls. Nothing docks, floats or persists.
#. **Commands.** No registry, palette, rebinding, sequences or context menu. Keys are read with
   ``key_pressed`` inside the canvas handler. R starts routing outside the Move tool and rotates
   inside it (the scheme here uses X to route and R to rotate); Enter commits a route (here End
   finishes and Enter clicks); M is the only other tool key. GUI actions are not echoed as tl.
#. **Mouse.** Left drag pans in Select (here it draws a selection rectangle); there is no
   selection model beyond the probe-and-highlight click, no hover pre-highlight, no touchpad
   distinction between scrolling and zooming.
#. **Feedback.** Engine replies, including route rejections, go to the log as text only; DRC
   results are text lines, not markers; the agent branch preview is a large orange caption, not a
   message bar with Accept and Discard.
#. **Latency.** The window redraws continuously with ``AutoVsync``; DRC, placement score and
   other engine calls run on the UI thread; there is no latency measurement.
#. **Inspector.** Raw probe text in a monospace label; not a form, not editable.
#. **Text.** Lower-case button labels ("highlight", "restore", "diff", "default", "copper",
   "all"); a "ticad" heading inside the panel; the window title does not name the board.
#. **Icons and accessibility.** No icons; AccessKit not enabled; no focus ring on the canvas.

Open questions
--------------

* The colour-blind presets come from an automated search and meet the checks, but have not been
  reviewed for appearance; a designer may want to tune them within the checks.
* The tool shortcut presets (UIG-136) need each tool's default bindings tabulated from its
  documentation before they can be built.

Resolved by the owner: the 5 ms bound is up to the present call and its purpose is
responsiveness (UIG-106, UIG-140); default layer colours follow the industry standard with
colour-blind presets (UIG-042, UIG-043, UIG-135); command IDs are tl long names (UIG-139); and
ticad ships shortcut presets for the other tools (UIG-136).
