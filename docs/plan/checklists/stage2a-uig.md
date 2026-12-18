# Stage 2A UI Design Guide Conformance Checklist

**Task:** T2.161  
**Automated harness:** `crates/ticad-ui/tests/conformance.rs` (`layouts_follow_ui_guide`)  
**Lint:** `scripts/uig_lint.py`  
**Screenshots:** Generate in both themes (`<screen>_dark.png`, `<screen>_light.png`) at 100 %, plus `<screen>_200.png` at 200 % (and `_150`, `_qps` once T2.584 is merged), via `TICAD_UIG_SHOTS_DIR=<dir> cargo test -p ticad-ui --test conformance`

This checklist is the reviewer's pass over `docs/requirements/ui_design_guide.rst` (`UIG-007` to `UIG-134`) for Stage 2A screens, alongside the automated checks in `conformance.rs`.

---

## 1. Screen Catalogue (Stage 2A)

| Screen ID | Kind | Title | Dark 100% | Light 100% | 150%/200% | `qps` | Reviewer Sign-off |
|---|---|---|---|---|---|---|---|
| `main_window` | MainWindow | Main Window | [ ] | [ ] | [ ] | [ ] | |
| `empty_window` | MainWindow | Empty Window | [ ] | [ ] | [ ] | [ ] | |
| `console` | Panel | Console | [ ] | [ ] | [ ] | [ ] | |
| `design_status` | Panel | Design Status | [ ] | [ ] | [ ] | [ ] | |
| `history` | Panel | History | [ ] | [ ] | [ ] | [ ] | |
| `versions` | Panel | Versions | [ ] | [ ] | [ ] | [ ] | |
| `layers` | Panel | Layers | [ ] | [ ] | [ ] | [ ] | |
| `nets` | Panel | Nets | [ ] | [ ] | [ ] | [ ] | |
| `object_list` | Panel | Object List | [ ] | [ ] | [ ] | [ ] | |
| `overview` | Panel | Overview | [ ] | [ ] | [ ] | [ ] | |
| `properties` | Panel | Properties | [ ] | [ ] | [ ] | [ ] | |
| `query_builder` | Panel | Query Builder | [ ] | [ ] | [ ] | [ ] | |
| `route_settings` | Panel | Route Settings | [ ] | [ ] | [ ] | [ ] | |
| `search` | Panel | Search | [ ] | [ ] | [ ] | [ ] | |
| `select_filter` | Panel | Selection Filter | [ ] | [ ] | [ ] | [ ] | |
| `netlist_changes` | Panel | Netlist Changes | [ ] | [ ] | [ ] | [ ] | |
| `violations` | Panel | Violations | [ ] | [ ] | [ ] | [ ] | |
| `preferences` | Dialog | Configure ticad | [ ] | [ ] | [ ] | [ ] | |
| `shortcuts` | Dialog | Configure Keyboard Shortcuts | [ ] | [ ] | [ ] | [ ] | |
| `toolbars` | Dialog | Configure Toolbars | [ ] | [ ] | [ ] | [ ] | |
| `board_setup` | Dialog | Board Setup | [ ] | [ ] | [ ] | [ ] | |
| `drc_prefill` | Dialog | Run DRC | [ ] | [ ] | [ ] | [ ] | |
| `close_confirmation` | Dialog | Save Changes Before Closing? | [ ] | [ ] | [ ] | [ ] | |
| `main_toolbar` | Toolbar | Main Toolbar | [ ] | [ ] | [ ] | [ ] | |
| `tool_options` | Toolbar | Tool Options | [ ] | [ ] | [ ] | [ ] | |
| `select` | Tool | Select | [ ] | [ ] | [ ] | [ ] | |
| `select.lasso` | Tool | Lasso Select | [ ] | [ ] | [ ] | [ ] | |
| `move` | Tool | Move | [ ] | [ ] | [ ] | [ ] | |
| `route` | Tool | Route | [ ] | [ ] | [ ] | [ ] | |
| `draw` | Tool | Draw | [ ] | [ ] | [ ] | [ ] | |
| `drag` | Tool | Drag | [ ] | [ ] | [ ] | [ ] | |
| `vertex` | Tool | Vertex Editor | [ ] | [ ] | [ ] | [ ] | |
| `measure` | Tool | Measure | [ ] | [ ] | [ ] | [ ] | |
| `recovery_bar` | MainWindow | Recovery Bar | [ ] | [ ] | [ ] | [ ] | |
| `file_change_bar` | MainWindow | File Change Bar | [ ] | [ ] | [ ] | [ ] | |
| `violation_marker` | MainWindow | Violation Marker | [ ] | [ ] | [ ] | [ ] | |

---

## 2. Rules Checklist (`UIG-007` to `UIG-134`)

### Window Anatomy and Chrome (`UIG-007` to `UIG-018`)
- [ ] **UIG-007** (review): The main window shall have, in this order from top to bottom: menubar, main toolbar, tool options bar, central row (toolbox, canvas area, trailing dock area), bottom dock area, command line, status bar.
- [ ] **UIG-008** (lint, review): The menubar shall have exactly these top-level menus, in this order: File, Edit, View, Place, Route, Inspect, Tools, Settings, Help. Every command shall appear in exactly one of them; a command that does not apply in the current state shall be shown disabled, not hidden.
- [ ] **UIG-009** (review): Settings shall hold Configure Keyboard Shortcuts…, Configure Toolbars…, Configure ticad… and the menubar, toolbar and status bar visibility toggles; Help shall hold the documentation, What's This, Report Bug… and About ticad.
- [ ] **UIG-010** (test): When the user hides the menubar, the main toolbar shall show a menu button at its trailing end that opens the full menu tree, and the status bar shall say how to show the menubar again until the user does so once.
- [ ] **UIG-011** (review): The toolbox shall be a vertical toolbar on the leading edge of the canvas holding one button per canvas tool, grouped by stage (select and inspect; place; route; draw; measure); exactly one button is checked, the active tool.
- [ ] **UIG-012** (review): The tool options bar shall show the parameters of the active tool (for routing: width, via size, layer pair, conflict mode, corner posture) and nothing else; it shall be empty but present when the active tool has no parameters, so the canvas does not jump.
- [ ] **UIG-013** (measure): The canvas shall occupy at least 60 % of the window area in the default layout at the default window size, and no panel shall overlap it except transient overlays (palette, tooltips, pop-ups, the on-canvas indicator of `REQ_UI_078`).
- [ ] **UIG-014** (review): The command line shall be a single-line monospace field, always visible below the bottom dock area unless the user hides it from the View menu; its output goes to the Console panel.
- [ ] **UIG-015** (review): The status bar shall show, left to right: cursor position, relative position (dx, dy, distance), active grid, zoom, active layer, unit system, active tool, pending key sequence, then transient messages and background progress; each field shall be a fixed width so values do not shift as they change.
- [ ] **UIG-016** (review): When more than one board is open, the canvas area shall show a tab per board above the canvas, re-orderable and with a visible close button; with one board the tab bar shall be hidden.
- [ ] **UIG-017** (review): With no board open, the canvas shall show a placeholder with one sentence of explanation, Open Board…, Import Netlist… and New Board… buttons, and the recent boards list.
- [ ] **UIG-018** (test): The window title shall be the board file name, followed by " [modified]" when it has unsaved changes, then " — ticad"; it shall contain no path and no version, except that two open boards with the same name are told apart by their parent folder.

### Panels and Workspace (`UIG-019` to `UIG-026`)
- [ ] **UIG-019** (test): Every panel shall be dockable on any window edge, tabbable with other panels, floatable in its own top-level window (which may sit on another monitor) and closable; its state shall be stored with the workspace.
- [ ] **UIG-020** (review): A tab group in a default layout or workspace preset shall hold at most five panels.
- [ ] **UIG-021** (lint, automated in `conformance.rs`): Every panel shall have a title-case noun title, a toggle in View ▸ Panels, a palette command that shows and focuses it, and a stable panel ID used in saved layouts.
- [ ] **UIG-022** (review): The Agent panel shall hold the goal field, Run, Pause, Step and Stop buttons, the transcript, and the token and turn counts; the agent's commands shall also be echoed to the Console, prefixed `agent>`. — *deferred to Stage 3/4 when Agent panel lands*.
- [ ] **UIG-023** (review): While an agent branch is shown instead of the board, an inline message bar above the canvas shall say so and offer Accept Branch and Discard Branch; the board itself shall not change until the user accepts. — *deferred to Stage 3/4*.
- [ ] **UIG-024** (review): When the GUI is serving tl, following another session, or watching its file, the status bar shall show a permanent indicator naming the mode and the port or file.
- [ ] **UIG-025** (test): ticad shall ship the five workspace presets above, let the user save the current arrangement as a named workspace, switch workspace in one command, and reset the current one to its shipped state.
- [ ] **UIG-026** (test): Switching workspace shall not change the board, the selection, the active tool or the view.

### Visual Style, Spacing, Typography, Icons, Focus (`UIG-027` to `UIG-041`)
- [ ] **UIG-027** (lint): Every colour in the UI chrome shall come from a named token of the theme; widget code shall not contain colour literals.
- [ ] **UIG-028** (test, automated in `conformance.rs`): ticad shall ship the dark and light themes with the token values above, follow the desktop's light or dark preference by default, and let the user choose either theme.
- [ ] **UIG-029** (review): Accent and status colours shall carry meaning only: `accent` for hover, check and progress, `fg.negative` for errors and destructive actions, `fg.neutral` for warnings and changed defaults, `fg.positive` for success, `agent` for agent activity.
- [ ] **UIG-030** (review): Controls in one logical group shall be `space.s` apart and groups `space.l` apart; no other gap sizes shall be used between controls.
- [ ] **UIG-031** (review): Content shall be inset `space.l` from window and dialog edges and `space.m` from panel edges, except frameless views (tables, lists, the canvas), which run to the edge.
- [ ] **UIG-032** (measure, review, automated in `conformance.rs`): Every interactive target shall be at least 24 × 24 logical pixels, including icon-only toolbar buttons and table row actions.
- [ ] **UIG-033** (lint, review, automated in `conformance.rs`): Only the five text styles above shall be used, and no UI text shall be smaller than 8 pt at a UI scale of 100 %.
- [ ] **UIG-034** (review): Coordinates, lengths and other numbers that change while the user watches (status bar, tables, the move readout) shall use tabular digits so their width does not change.
- [ ] **UIG-035** (review): Menu items and the palette shall use 16 px icons; toolbar, toolbox and panel-header buttons 22 px; list rows without a subtitle 22 px and with a subtitle 32 px; all icons in these places shall be monochrome, and 32 px or larger icons may be full-colour.
- [ ] **UIG-036** (test): Monochrome icons shall be recoloured from the theme at run time (`fg.text`, or a status token for status icons) and rasterised at the display's scale factor, never scaled from a bitmap.
- [ ] **UIG-037** (review): New icons shall follow the Breeze monochrome rules: a 16 or 22 px pixel-aligned grid, the top and bottom 2 px (16 px) or 3 px (22 px) left empty, red only for destructive actions, and no icon reused for two different commands visible at once.
- [ ] **UIG-038** (lint): Every icon-only button shall have a tooltip giving the command title and its hotkey, and an accessible name equal to the title.
- [ ] **UIG-039** (review): The control with keyboard focus shall show a 2 px `focus` ring outside its border; the ring shall be shown whenever focus moved by keyboard and may be hidden after a pointer click.
- [ ] **UIG-040** (review): A selected row shall have a `sel.bg` fill and a 3 px `accent` bar on its leading edge; in a view without focus the bar shall remain and the fill shall become `bg.window.alt`, so selection in an inactive view looks different from focus.
- [ ] **UIG-041** (review): The canvas shall show a 2 px `focus` frame inside its edge while it has keyboard focus, so the user knows bare-letter hotkeys will reach it.

### Canvas, Layer Colours, Highlight, Cursor, Hover (`UIG-042` to `UIG-054`)
- [ ] **UIG-042** (test): The default canvas colour preset shall be Standard, with the layer colours in the Standard palette table above.
- [ ] **UIG-043** (measure, automated in `conformance.rs`): In each colour-blind preset, every pair of copper layer colours shall differ by at least ΔE00 10 and every pair of layer colours by at least ΔE00 7, for normal vision and for each of protanopia, deuteranopia and tritanopia simulated at full severity, and every layer colour shall have a contrast of at least 3:1 against the canvas background.
- [ ] **UIG-044** (review): Boards with more than ten inner copper layers shall reuse the inner-layer colours in order; the active layer is then told apart by drawing order and layer emphasis, not by colour.
- [ ] **UIG-045** (review): Every canvas overlay shall differ from layer graphics and from every other overlay by shape, stroke pattern or glyph, not by colour alone.
- [ ] **UIG-046** (test): Overlay glyphs (DRC markers, the route head, snap indicators) shall keep a constant on-screen size of 12 to 16 logical pixels at every zoom level.
- [ ] **UIG-047** (test): Net highlight shall draw the highlighted nets at full intensity and every other object at a user-set intensity (default 30 %), without changing any colour's hue.
- [ ] **UIG-048** (review): Selected objects shall show the `canvas.selection` halo; the halo shall stay visible when the object is dimmed by highlight, filter or layer emphasis.
- [ ] **UIG-049** (review): Hover pre-highlight shall outline the object (or, by user choice, the net) that a click would pick, before the click.
- [ ] **UIG-050** (test): The active layer shall be drawn above all others; layer emphasis shall cycle normal, dim (other layers at the dim intensity) and hide.
- [ ] **UIG-051** (review): Over the canvas, ticad shall draw its own cursor at the snapped position, and a small snap glyph naming the snap target (grid, pad centre, track end, midpoint, intersection) whenever the snapped position differs from the pointer.
- [ ] **UIG-052** (test): The grid shall be drawn only when its on-screen spacing is at least the user-set minimum (default 8 px); below it the grid is hidden and the status bar's grid field is marked as hidden.
- [ ] **UIG-053** (test): Pointing at an object shall show, within 5 ms, its type, reference or net, layer and key dimension in the status bar; after 500 ms without movement, and when the user has enabled it, a hover card near the cursor shall show the same plus the rule values that apply.
- [ ] **UIG-054** (review): A hover card shall never take focus, never cover the cursor, and close on the first pointer movement that leaves the object.

### The Tool Model (`UIG-055` to `UIG-062`)
- [ ] **UIG-055** (test): Exactly one tool shall be active at a time; the active tool shall be shown checked in the toolbox, named in the status bar, and reflected in the pointer shape.
- [ ] **UIG-056** (test): Escape shall cancel the current operation of the active tool (an unfinished route, a drag) and, pressed again with nothing in progress, return to the Select tool; Select shall be active whenever no other tool is.
- [ ] **UIG-057** (test): A tool started with objects selected shall act on them; a tool started with nothing selected shall ask for its objects by picking.
- [ ] **UIG-058** (review): Each tool shall show, in the status bar's message field while it is active, its next expected input and its main keys in one line (for routing: "Click to add a corner · V via · / posture · End finish · Esc cancel").
- [ ] **UIG-059** (review): When the engine rejects a tool step, the canvas shall outline the blocking item with `canvas.error` hatching, mark the furthest legal point, and show a one-line reason next to the cursor giving the rule, the required and the actual value; nothing shall open a dialog.
- [ ] **UIG-060** (review): While an object is dragged, the canvas shall show its new outline and courtyard, its offset as a readout next to it, and the courtyard in `canvas.error` hatching when it would overlap another.
- [ ] **UIG-061** (test): Each DRC violation shall appear as a marker at its location, with a glyph by severity, and selecting the marker or its row in the Violations panel shall select, highlight and frame the objects involved.
- [ ] **UIG-062** (review): A display-mode change by hotkey shall show a brief indicator of the new state centred near the bottom of the canvas for 1 s, which shall not take focus or block input.

### Commands, Shortcuts, Palette, Command Line, Mouse/Touchpad (`UIG-063` to `UIG-088`)
- [ ] **UIG-063** (lint): Every command shall have a registry entry with: a stable ID, a title, a one-sentence description, search keywords, its menu location, an optional icon, default key bindings, its parameters (name, type, unit, default), its tl form and its MCP tool name.
- [ ] **UIG-064** (lint): A command ID shall never be renamed or reused once released; a renamed command keeps its old ID as an alias.
- [ ] **UIG-065** (test): A command shall have the same parameters, defaults and effect whichever way it is invoked, and shall produce one undo step per invocation.
- [ ] **UIG-066** (test): Every command that runs, whatever invoked it, shall be echoed to the Console as the tl line that would repeat it.
- [ ] **UIG-067** (review): A disabled command shall report why (for example "No board is open") in its tooltip and in the palette.
- [ ] **UIG-068** (lint): Default bindings shall not use the Meta (Super) key; the shortcut editor shall accept Meta but warn that the desktop may take it.
- [ ] **UIG-069** (test): Any command may be bound to any key, key combination or sequence of up to four key presses, with more than one binding per command; unmodified keys are allowed.
- [ ] **UIG-070** (test): A binding shall not be both a complete binding and the start of a longer sequence; the editor shall refuse such a binding and name the conflict, as it does for duplicates.
- [ ] **UIG-071** (test): After the first key of a sequence the status bar shall show the keys pressed so far and the possible next keys with their commands; the sequence shall wait without a time-out and Escape shall cancel it.
- [ ] **UIG-072** (test): Unmodified-key bindings shall act only while the canvas or a non-text control has focus; while a text field has focus, keys shall type, and Escape shall return focus to the canvas.
- [ ] **UIG-073** (test): Bindings shall match the character the key produces in the active keyboard layout; every default that needs a key missing from a layout shall have a second default binding that the US, German and French layouts all have.
- [ ] **UIG-074** (lint): Every bare function-key default other than the KDE standard ones shall also have a binding of a modifier with a letter or digit.
- [ ] **UIG-075** (test): Bindings shall be stored per profile in a text file that can be exported, imported and printed as a table sorted by menu.
- [ ] **UIG-076** (review): The palette shall open as an overlay centred at the top of the canvas area, 36 grid units wide, with the text field focused, and close on Escape, on running a command, or on a click outside it.
- [ ] **UIG-077** (test): The palette shall fuzzy-match the typed text against every command's title, description, keywords, menu path and ID, highlight the matched characters, and rank by match score with recently used commands first on ties and on an empty query.
- [ ] **UIG-078** (review): Each palette row shall show the icon, the title, the menu path, the key bindings and the tl form; a disabled command shall be listed after the enabled ones, greyed, with its reason.
- [ ] **UIG-079** (test): Running a command that takes parameters from the palette shall step through its parameters in the palette, one field each with its default filled in, Tab and Shift+Tab to move and Enter to run, so no command needs the pointer.
- [ ] **UIG-080** (test): Typing `@` first in the palette shall switch it to go-to mode, matching components, nets, pads and markers by name and framing the chosen one.
- [ ] **UIG-081** (measure): The palette shall show its first results within 5 ms of each keystroke on the full command set.
- [ ] **UIG-082** (test): The command line shall run each tl line on Enter, keep a history browsed with Up and Down, complete command names, layer names, net names and references on Tab, and show errors inline below the field as well as in the Console.
- [ ] **UIG-083** (test): While a tool is active, coordinates typed in the command line (absolute, `+dx,+dy` relative or polar) shall be taken as the tool's next pick point.
- [ ] **UIG-084** (test): On the canvas: left click picks; left drag in Select draws a selection rectangle (enclosing left-to-right, touching right-to-left); middle drag pans; right click opens the context menu; right drag pans when the user has enabled it.
- [ ] **UIG-085** (test): A mouse wheel shall zoom about the cursor, Shift+wheel shall pan vertically and Ctrl+wheel horizontally; a touchpad's two-finger scroll shall pan pixel by pixel and its pinch shall zoom about the fingers.
- [ ] **UIG-086** (review): ticad shall use no gesture of three or more fingers.
- [ ] **UIG-087** (test): Shift+click shall add to the selection, Ctrl+click toggle and Ctrl+Shift+click remove, until the user assigns other modifiers.
- [ ] **UIG-088** (review): No canvas action shall need Alt with a drag, because desktops use that combination to move windows.

### Panels, Dialogs, Properties, Tables, Progressive Disclosure (`UIG-089` to `UIG-105`)
- [ ] **UIG-089** (review): Content the user consults or edits while working on the canvas (properties, layers, nets, violations, search, history, console, agent) shall be a panel, not a dialog.
- [ ] **UIG-090** (review): A dialog shall be used only for: choosing files (through the desktop's file chooser), a decision that must be made before ticad can continue, and the rarely used settings collections (Preferences, Board Setup, import mapping).
- [ ] **UIG-091** (test): No dialog shall open another dialog, and at most one dialog shall be open at a time.
- [ ] **UIG-092** (review): A dialog's title shall begin with a verb and repeat the label of the command that opened it without the ellipsis; its confirming button shall name the action ("Save", "Discard Changes"), never "OK" or "Yes".
- [ ] **UIG-093** (review): Settings in panels, Preferences and Board Setup shall apply as soon as they are changed; a dialog shall have Apply only where a change is expensive to compute (a zone refill), and every settings page shall have Reset to Defaults.
- [ ] **UIG-094** (review): Preferences and Board Setup shall list their pages in a searchable sidebar, not in tabs.
- [ ] **UIG-095** (review): The Properties panel shall be a two-column form: labels in sentence case ending in a colon, right-aligned in the left column, and controls left-aligned in the right column, with collapsible sections whose headers are in `text.heading`.
- [ ] **UIG-096** (review): Sections shall be ordered from most to least used for the object type, starting with identity (reference, net, layer) and geometry (position, size, width); the first two sections shall be expanded by default.
- [ ] **UIG-097** (test): For a mixed selection, the panel shall show the properties the objects share, a field whose values differ shall show "(mixed)" as its placeholder, and an edit shall apply to every selected object as one undo step.
- [ ] **UIG-098** (test): Numeric fields shall accept expressions and unit suffixes, apply on Enter or when focus leaves, revert on Escape, and show an invalid value with a `fg.negative` border and a one-line reason below the field without changing the board.
- [ ] **UIG-099** (review): With nothing selected, the panel shall show board settings and statistics; a read-only value shall be selectable text, not a disabled field.
- [ ] **UIG-100** (review): Items with three or more fields that users compare shall be shown in a table with one field per column; items with one or two fields in a list; a tree only where the data is itself a hierarchy (the layer stack, project files, violations grouped by rule, design blocks).
- [ ] **UIG-101** (test): Tables shall sort by any column on a header click, filter rows from a field above the table as the user types, alternate row backgrounds, right-align numbers with the unit in the header, and keep the column layout per table between sessions.
- [ ] **UIG-102** (test): Tables shall be fully usable from the keyboard: arrows move, Enter or F2 edits a cell, Space toggles a check cell, Ctrl+C copies rows as tab-separated text.
- [ ] **UIG-103** (review): An empty table, list or panel shall show a one-line placeholder saying why it is empty and, where one exists, the command that fills it ("No violations. Run DRC to check the board.").
- [ ] **UIG-104** (lint, review, automated in `conformance.rs`): No page, tab, section or button shall be named "Advanced"; less-used options shall sit in a collapsed section, named for what it holds, on the same page as the common ones.
- [ ] **UIG-105** (review): A setting shall not be an on/off switch for a whole feature where the real choice is between behaviours; it shall name the behaviours.

### Feedback, Status, Latency, Progress, Messages, Animation (`UIG-106` to `UIG-117`)
- [ ] **UIG-106** (measure): ticad shall present a frame showing a visible response, as defined above, within 5 ms of every input, on every board, including while a long operation runs.
- [ ] **UIG-107** (measure): The UI thread shall not run any engine operation that can take longer than 1 ms on the largest reference board; such operations shall run on worker threads and report back.
- [ ] **UIG-108** (measure): When re-rendering the board would exceed the budget (pan or zoom on a large board), ticad shall first present the previous canvas image shifted and scaled to the new view, with overlays drawn exactly, and present the full render when it is ready.
- [ ] **UIG-109** (test): ticad shall redraw on input and on change only, not continuously, and shall choose the lowest-latency present mode the driver offers (mailbox, else immediate, else FIFO with a frame latency of 1).
- [ ] **UIG-110** (test): An operation that can take longer than 200 ms (zone fill, DRC, board load, connectivity update, auto-routing, an agent run) shall show progress in the status bar, determinate where the amount of work is known, with a Cancel button, and shall leave the canvas pannable and zoomable while it runs.
- [ ] **UIG-111** (review): An operation that blocks further editing until it ends (board load) shall show its progress on the canvas area itself, not in a dialog.
- [ ] **UIG-112** (test): When a long operation the user started finishes while the ticad window is not focused, ticad shall send one desktop notification; while the window is focused, it shall not.
- [ ] **UIG-113** (review): Every message shall use the least intrusive of the five levels above that fits its purpose.
- [ ] **UIG-114** (review): An error message shall say what failed, why, and what the user can do, in plain words, with a button for the fix where one exists; it shall name the source of the failure (the file and line, the rule, the remote session) and shall never be a raw error code alone.
- [ ] **UIG-115** (test): No operation shall fail silently: a command that does nothing shall say why in the status bar.
- [ ] **UIG-116** (review): Messages shall not report plain success where the change is already visible, and shall never advertise features.
- [ ] **UIG-117** (review): No animation in the UI shall last longer than 200 ms, none shall delay input, all shall be switched off when the desktop asks for reduced motion, and nothing shall blink except the text cursor.

### Text, Labels, Units, Numbers, Translation (`UIG-118` to `UIG-127`)
- [ ] **UIG-118** (lint, review, partial in `conformance.rs`): Title case shall be used for menu items, buttons, tool names, panel and window titles, tab labels, column headers and section headers; sentence case for tooltips, status messages, placeholders, form labels, check box and radio button labels, and any full sentence.
- [ ] **UIG-119** (review): Button and menu item labels shall start with a verb in the imperative ("Run DRC", "Fill All Zones", "Accept Branch"), except checkable items that name the thing they show (View ▸ Panels ▸ Layers).
- [ ] **UIG-120** (lint, automated in `conformance.rs`): A label shall end in "…" (U+2026) exactly when its command needs more input before it acts (Save As…, Import Netlist…); a button that opens a menu shall show a down arrow instead.
- [ ] **UIG-121** (test, review, partial in `conformance.rs`): An interactive label shall be at most four words and 30 characters in English, and every layout shall survive strings 50 % longer without clipping.
- [ ] **UIG-122** (lint): UI text shall use the glossary terms of :doc:`guide` (board, footprint, component, pad, track, via, zone, rule area, net, net class, ratsnest, layer stack, design rule, DRC, netlist, output) and not their listed synonyms.
- [ ] **UIG-123** (review): Acronyms shall be written in capitals, and only these may appear without explanation: DRC, BOM, SMD, THT, BGA, IPC, ODB++, MCP, 3D; others shall be spelt out once with the acronym in brackets.
- [ ] **UIG-124** (review): A value shall be shown with a space before its unit ("0.25 mm", "8 mil", "35 µm"), except degrees ("90°"); dimensions shall use "×" ("50 × 30 mm").
- [ ] **UIG-125** (test): Numbers shall be written with "." as the decimal mark, no digit grouping and an ASCII minus sign in every locale, so that a displayed value can be pasted into any field or tl.
- [ ] **UIG-126** (test): Readouts shall use fixed precision per unit (mm 4 decimals, mil 2, inch 5, degrees 1); fields shall show the shortest form that round-trips exactly.
- [ ] **UIG-127** (lint): Every user-visible string shall be translatable, carry context for translators, and use plural forms where it contains a count.

### Accessibility (`UIG-128` to `UIG-134`)
- [ ] **UIG-128** (measure, automated in `conformance.rs`): Text shall have a contrast of at least 4.5:1 against its background, and 3:1 for text of 14 pt bold or 18 pt and larger.
- [ ] **UIG-129** (measure, automated in `conformance.rs`): Control boundaries, focus rings, state indicators and icons needed to understand the UI shall have a contrast of at least 3:1 against adjacent colours.
- [ ] **UIG-130** (test, review, partial in `conformance.rs`): Every control shall be reachable with Tab and Shift+Tab in a reading-order sequence; F6 and Shift+F6 shall move focus between the canvas, the panels, the command line and the toolbars; the focused control shall never be hidden behind another part of the UI.
- [ ] **UIG-131** (test, automated in `conformance.rs`): Every control shall expose a role, a name unique in its window and its state to the platform accessibility interface (AT-SPI on Linux).
- [ ] **UIG-132** (test, review, partial in `conformance.rs`): The UI shall stay usable, without clipped or overlapping text, from 100 % to 200 % UI scale and with the desktop font at 14 pt.
- [ ] **UIG-133** (review): No information shall be carried by colour alone, in the UI chrome or on the canvas.
- [ ] **UIG-134** (review): No information shall be carried by sound alone.

---

## 3. Reviewer Sign-off

- **Reviewer:** ________________________
- **Date:** ________________________
- **Verdict:** `[ ] Approved` / `[ ] Findings logged`
