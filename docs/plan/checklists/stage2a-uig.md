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
| `history` | Panel | History | [ ] | [ ] | [ ] | [ ] | |
| `versions` | Panel | Versions | [ ] | [ ] | [ ] | [ ] | |
| `layers` | Panel | Layers | [ ] | [ ] | [ ] | [ ] | |
| `nets` | Panel | Nets | [ ] | [ ] | [ ] | [ ] | |
| `object_list` | Panel | Objects | [ ] | [ ] | [ ] | [ ] | |
| `overview` | Panel | Overview | [ ] | [ ] | [ ] | [ ] | |
| `properties` | Panel | Properties | [ ] | [ ] | [ ] | [ ] | |
| `query_builder` | Panel | Query Builder | [ ] | [ ] | [ ] | [ ] | |
| `route_settings` | Panel | Route Settings | [ ] | [ ] | [ ] | [ ] | |
| `search` | Panel | Search | [ ] | [ ] | [ ] | [ ] | |
| `select_filter` | Panel | Selection Filter | [ ] | [ ] | [ ] | [ ] | |
| `netlist_changes` | Panel | Netlist Changes | [ ] | [ ] | [ ] | [ ] | |
| `preferences` | Dialog | Configure ticad | [ ] | [ ] | [ ] | [ ] | |
| `shortcuts` | Dialog | Configure Keyboard Shortcuts | [ ] | [ ] | [ ] | [ ] | |
| `toolbars` | Dialog | Configure Toolbars | [ ] | [ ] | [ ] | [ ] | |
| `board_setup` | Dialog | Board Setup | [ ] | [ ] | [ ] | [ ] | |
| `drc_prefill` | Dialog | Run DRC | [ ] | [ ] | [ ] | [ ] | |
| `close_confirmation` | Dialog | Unsaved Changes | [ ] | [ ] | [ ] | [ ] | |
| `main_toolbar` | Toolbar | Main Toolbar | [ ] | [ ] | [ ] | [ ] | |
| `tool_options` | Toolbar | Tool Options | [ ] | [ ] | [ ] | [ ] | |
| `select` | Tool | Select | [ ] | [ ] | [ ] | [ ] | |

---

## 2. Rules Checklist (`UIG-007` to `UIG-134`)

### Window Anatomy and Chrome (`UIG-007` to `UIG-018`)
- [ ] **UIG-007** (review): Main window order top-to-bottom: menubar, main toolbar, tool options bar, central row (toolbox, canvas, trailing dock), bottom dock, command line, status bar.
- [ ] **UIG-008** (lint, review): Menubar has exact top-level menus in order (`File, Edit, View, Place, Route, Inspect, Tools, Settings, Help`); disabled commands shown disabled, not hidden.
- [ ] **UIG-009** (review): `Settings` holds Configure Keyboard Shortcuts…, Configure Toolbars…, Configure ticad…, and chrome toggles; `Help` holds documentation, What's This, Report Bug…, About ticad.
- [ ] **UIG-010** (test): Hiding menubar shows trailing menu button on main toolbar and status bar hint until restored.
- [ ] **UIG-011** (review): Toolbox is vertical on leading edge, grouped by stage, exactly one active tool checked.
- [ ] **UIG-012** (review): Tool options bar shows only active tool parameters and stays present (fixed height) when empty.
- [ ] **UIG-013** (measure): Canvas occupies >= 60% of window area in default layout at default window size; no non-transient panel overlap.
- [ ] **UIG-014** (review): Command line is a single-line monospace field below bottom dock area; output goes to Console.
- [ ] **UIG-015** (review): Status bar fields left-to-right (cursor pos, dx/dy/dist, grid, zoom, active layer, units, active tool, pending keys, transient messages/progress) with fixed field widths.
- [ ] **UIG-016** (review): Multiple open boards appear as document tabs above the canvas (max 2 open board tabs without scrolling; unsaved dot indicator).
- [ ] **UIG-017** (review): Empty-window placeholder shows "Open Board…" / "New Board…" and recent boards list cleanly.
- [ ] **UIG-018** (test): Multiple views of the same board share snapshots and stay synchronised.

### Panels and Workspace (`UIG-019` to `UIG-026`)
- [ ] **UIG-019** (test): Every panel can dock, float, tab, and hide without losing state.
- [ ] **UIG-020** (review): At most 5 panels per tab group (`MAX_PANELS_PER_TAB_GROUP`).
- [ ] **UIG-021** (lint, automated in `conformance.rs`): Every panel has a title-case noun title, a `View > Panels` toggle, and a palette command.
- [ ] **UIG-022** (review): Agent panel layout (goal field, Run/Pause/Step/Stop, transcript, diff summary) — *deferred to Stage 3/4 when Agent panel lands*.
- [ ] **UIG-023** (review): Agent-proposed vs committed state distinction — *deferred to Stage 3/4*.
- [ ] **UIG-024** (review): Shipped workspace presets (Default, Routing, Review) match workflow needs.
- [ ] **UIG-025** (test): Workspace preset switching and `workspace.reset` restore default layout.
- [ ] **UIG-026** (test): Layout and open-board session restore across restarts.

### Visual Style, Spacing, Typography, Icons, Focus (`UIG-027` to `UIG-041`)
- [ ] **UIG-027** (lint): No `Color32` / hex colour literals outside `tokens.rs` / theme files (`uig_lint.py`).
- [ ] **UIG-028** (test, automated in `conformance.rs`): Spacing tokens (`space_s = 4`, `space_m = 6`, `space_l = 8`) applied consistently.
- [ ] **UIG-029** (review): Visual hierarchy uses spacing and subtle dividers rather than nested heavy frames.
- [ ] **UIG-030** (review): Dialogs and panels use consistent `window_margin` / `item_spacing` insets.
- [ ] **UIG-031** (review): Both Dark and Light themes read cleanly with Breeze-derived palette.
- [ ] **UIG-032** (measure, review, automated in `conformance.rs`): Every interactive target is at least `24 × 24` logical pixels (exemption: egui's built-in `14 × 14` `Window` title-bar `"Close window"` icon on dialogs using `.open(&mut ..)`, which all provide `>= 24 × 24` `Close`/`Cancel` action buttons).
- [ ] **UIG-033** (lint, review, automated in `conformance.rs`): No UI text smaller than 8 pt (`text_small >= 8 pt`), consistent type scale (`text_small`, `text_body`, `text_mono`, `text_heading`, `text_title`).
- [ ] **UIG-034** (review): Line-art monochrome icons match KDE Breeze weight and stroke clarity.
- [ ] **UIG-035** (review): Icon-only toolbar/toolbox buttons have clear tooltips with command name and shortcut.
- [ ] **UIG-036** (test): Crisp icon rasterisation at 100%, 150%, 200% scale.
- [ ] **UIG-037** (review): Icons and labels align vertically on baselines/centres.
- [ ] **UIG-038** (lint): Focus rings use `Tokens::focus` and are visible on keyboard navigation.
- [ ] **UIG-039** (review): Selection highlight uses `Tokens::sel_bg` / `Tokens::sel_fg`.
- [ ] **UIG-040** (review): Disabled controls look clearly inactive (`fg_inactive`) and explain why in tooltip.
- [ ] **UIG-041** (review): Hover feedback is immediate and non-jarring.

### Canvas, Layer Colours, Highlight, Cursor, Hover (`UIG-042` to `UIG-054`)
- [ ] **UIG-042** (test): Shipped layer colour preset matches guide table.
- [ ] **UIG-043** (measure, automated in `conformance.rs`): Palette contrast checks pass in CI.
- [ ] **UIG-044** (review): Board background contrast keeps thin tracks and silkscreen legible.
- [ ] **UIG-045** (review): Colour-blindness presets/simulations keep copper layers and ratsnest distinguishable.
- [ ] **UIG-046** (test): Layer visibility and opacity controls update canvas immediately.
- [ ] **UIG-047** (test): Net/object highlight dims non-matching objects cleanly.
- [ ] **UIG-048** (review): Selection halo stays visible over copper and pads.
- [ ] **UIG-049** (review): Hover pre-highlight clearly indicates what a click would select.
- [ ] **UIG-050** (test): Active layer draws above others; layer emphasis cycles normal/dim/hide.
- [ ] **UIG-051** (review): Cursor and full-window crosshair stay legible over both dark and light copper.
- [ ] **UIG-052** (test): Grid and snap glyphs track pad centres and grid points accurately.
- [ ] **UIG-053** (test): Hover inspection shows object details without blocking clicks.
- [ ] **UIG-054** (review): Rulers and measurement overlays are crisp and unobtrusive.

### The Tool Model (`UIG-055` to `UIG-062`)
- [ ] **UIG-055** (test): Tool activation/deactivation stack works cleanly.
- [ ] **UIG-056** (test): `Escape` cancels active operation, then returns to Select tool.
- [ ] **UIG-057** (test): Tool previews render without committing to the board until finished.
- [ ] **UIG-058** (review): Status bar message field shows the active tool's next expected action.
- [ ] **UIG-059** (review): Tool options bar updates immediately on tool switch.
- [ ] **UIG-060** (review): Coordinates typed during a tool step commit accurately.
- [ ] **UIG-061** (test): Tool-back / step-back undoes the last vertex/step without cancelling the tool.
- [ ] **UIG-062** (review): Cursor shape reflects active tool mode.

### Commands, Shortcuts, Palette, Command Line, Mouse/Touchpad (`UIG-063` to `UIG-088`)
- [ ] **UIG-063** (lint): Every registry command has complete metadata (ID, title, description, keywords, menu).
- [ ] **UIG-064** (lint): Released command IDs in `docs/commands/released_ids.txt` are stable.
- [ ] **UIG-065** (test): Command parity across GUI, `tl`, and MCP.
- [ ] **UIG-066** (test): Read-only vs design-change undo declarations match behaviour.
- [ ] **UIG-067** (review): Unavailable commands are disabled with a plain-English reason, never hidden.
- [ ] **UIG-068** (lint): Default shortcut scheme has no unflagged conflicts.
- [ ] **UIG-069** (test): Multi-key shortcut sequences resolve cleanly.
- [ ] **UIG-070** (test): Shortcut customisation, conflict detection, and reset work.
- [ ] **UIG-071** (test): Pending key sequence is shown in status bar immediately.
- [ ] **UIG-072** (test): Printable shortcut reference matches active keymap.
- [ ] **UIG-073** (test): Status bar readouts update at fixed precision.
- [ ] **UIG-074** (lint): Status bar fields use `tr!` and fixed widths.
- [ ] **UIG-075** (test): Command palette opens by keyboard (`Ctrl+K` / `Space`), filters, and invokes.
- [ ] **UIG-076** (review): Command palette ranks recent/exact matches clearly and shows shortcuts.
- [ ] **UIG-077** (test): Palette go-to (`@`, `#`, etc.) navigates to components/nets/locations.
- [ ] **UIG-078** (review): On-canvas mode/toggle OSD is brief and non-blocking.
- [ ] **UIG-079** (test): Palette closes on `Escape` without side effects.
- [ ] **UIG-080** (test): Palette disables unavailable commands with their reason.
- [ ] **UIG-081** (measure): Palette shows first results within 5 ms on full registry.
- [ ] **UIG-082** (test): Command line accepts `tl` commands and echoes to Console.
- [ ] **UIG-083** (test): Command line history (`Up`/`Down`) and completion work.
- [ ] **UIG-084** (test): Pan/zoom mouse and wheel bindings match preferences.
- [ ] **UIG-085** (test): Touchpad pinch/pan gestures behave smoothly.
- [ ] **UIG-086** (review): Middle/right-drag pan never conflicts with context menu.
- [ ] **UIG-087** (test): `Shift+click` adds, `Ctrl+click` toggles, `Ctrl+Shift+click` removes from selection.
- [ ] **UIG-088** (review): No canvas action requires `Alt+drag`.

### Panels, Dialogs, Properties, Tables, Progressive Disclosure (`UIG-089` to `UIG-105`)
- [ ] **UIG-089** (review): Panel contents scroll cleanly when narrow without horizontal overflow.
- [ ] **UIG-090** (review): Modal vs non-modal dialogs follow KDE HIG (OK/Cancel/Apply placement).
- [ ] **UIG-091** (test): Dialogs remember/apply settings cleanly and cancel discards uncommitted edits.
- [ ] **UIG-092** (review): Dialog titles begin with a verb and match the invoking command without `…`.
- [ ] **UIG-093** (review): Form labels are right- or top-aligned consistently with colon-free labels.
- [ ] **UIG-094** (review): Related settings are grouped under clear section headings, not nested boxes.
- [ ] **UIG-095** (review): Properties inspector shows mixed-selection `"<varies>"` cleanly.
- [ ] **UIG-096** (review): Properties inspector groups fields logically by category.
- [ ] **UIG-097** (test): Editing a property in the inspector commits an undoable command.
- [ ] **UIG-098** (test): Read-only properties are clearly non-editable.
- [ ] **UIG-099** (review): Tables use alternating row fills (`bg_view` / `bg_view_alt`) and sortable headers.
- [ ] **UIG-100** (review): Numeric table columns are right-aligned with monospace or tabular figures.
- [ ] **UIG-101** (test): Virtualised tables handle 200k rows without UI-thread stalls.
- [ ] **UIG-102** (test): Table filtering, sorting, and selection sync with canvas.
- [ ] **UIG-103** (review): Empty-state messages in panels/tables explain why nothing is shown and what to do.
- [ ] **UIG-104** (lint, review, automated in `conformance.rs`): No section or button labelled `"Advanced"`.
- [ ] **UIG-105** (review): Secondary options use collapsible sections with descriptive names.

### Feedback, Status, Latency, Progress, Messages, Animation (`UIG-106` to `UIG-117`)
- [ ] **UIG-106** (measure): Per-event input-to-present latency <= 5 ms on reference boards.
- [ ] **UIG-107** (measure): No UI-thread work exceeds 1 ms; no engine call on UI thread.
- [ ] **UIG-108** (measure): Interactive pan/zoom stays >= 30 fps on large reference board.
- [ ] **UIG-109** (test): Application redraws only on input or state change (0 frames when idle).
- [ ] **UIG-110** (test): Progress bar with Cancel appears in the same frame for long jobs.
- [ ] **UIG-111** (review): Progress messages state phase and percentage/count clearly.
- [ ] **UIG-112** (test): Background job completion notifies user when window is unfocused.
- [ ] **UIG-113** (review): Non-modal message bars appear without stealing focus or covering canvas controls.
- [ ] **UIG-114** (review): Error messages state what failed, why, and what the user can do.
- [ ] **UIG-115** (test): Message bars auto-dismiss or dismiss cleanly with Close button.
- [ ] **UIG-116** (review): Messages do not report plain success where the change is already visible.
- [ ] **UIG-117** (review): No animation exceeds 200 ms, delays input, or runs when reduced-motion is set.

### Text, Labels, Units, Numbers, Translation (`UIG-118` to `UIG-127`)
- [ ] **UIG-118** (lint, review, partial in `conformance.rs`): Title case for menus, buttons, tools, panels, dialogs, tabs, headers; sentence case for tooltips, status, placeholders, checkboxes (`conformance.rs` checks panel titles, tabs, menu items, and dialog action buttons start with uppercase in English; full title-case/sentence-case rules require reviewer pass).
- [ ] **UIG-119** (review): Buttons and menu items start with imperative verbs (except checkable view toggles).
- [ ] **UIG-120** (lint, automated in `conformance.rs`): Ellipsis `…` (U+2026) used when command needs more input; never `...`; never on menu buttons.
- [ ] **UIG-121** (test, review, partial in `conformance.rs`): Interactive labels <= 4 words and <= 30 chars in English; layouts survive `qps` pseudo-locale without clipping (`conformance.rs` checks registry menu segments, tabs, menu items, and dialog action buttons in English; table/row buttons and `qps` text clipping require reviewer pass).
- [ ] **UIG-122** (lint): Glossary terms used consistently (board, footprint, component, pad, track, via, zone, rule area, net, net class, ratsnest, layer stack, design rule, DRC, netlist, output).
- [ ] **UIG-123** (review): Acronyms capitalised; only approved acronyms appear without expansion.
- [ ] **UIG-124** (review): Space before units (`0.25 mm`, `8 mil`), no space before `°` (`90°`), `×` for dimensions.
- [ ] **UIG-125** (test): Numbers use `.` decimal mark, no digit grouping, ASCII `-`.
- [ ] **UIG-126** (test): Readouts use fixed precision per unit (`mm` 4, `mil` 2, `inch` 5, `deg` 1).
- [ ] **UIG-127** (lint): Every user-visible string goes through `tr!` with translator context and plural forms.

### Accessibility (`UIG-128` to `UIG-134`)
- [ ] **UIG-128** (measure, automated in `conformance.rs`): Text contrast >= 4.5:1 (3:1 for large/bold) in both themes.
- [ ] **UIG-129** (measure, automated in `conformance.rs`): Control boundaries, focus rings, and state indicators >= 3.0:1 contrast.
- [ ] **UIG-130** (test, review, partial in `conformance.rs`): Every control reachable with `Tab`/`Shift+Tab` in reading order; `F6`/`Shift+F6` cycles regions (`conformance.rs` verifies `F6`/`Shift+F6` region cycling and `Tab`/`Shift+Tab` reversal on `main_window`, plus `Tab`/`Shift+Tab` traversal on every panel, dialog, and toolbar; full reading-order and scrolled-dialog reachability are verified in `a11y.rs` and reviewer pass).
- [ ] **UIG-131** (test, automated in `conformance.rs`): Every interactive control exposes a non-empty accessible name, role, and state via AccessKit.
- [ ] **UIG-132** (test, review, partial in `conformance.rs`): Usable without clipping or overlap at 100%, 150%, and 200% UI scale (`conformance.rs` checks `Window` bounds and dialog action buttons at 100%, 150%, and 200% scale; scrolled panel contents and visual overlap require reviewer pass).
- [ ] **UIG-133** (review): No information carried by colour alone in chrome or canvas.
- [ ] **UIG-134** (review): No information carried by sound alone.

---

## 3. Reviewer Sign-off

- **Reviewer:** ________________________
- **Date:** ________________________
- **Verdict:** `[ ] Approved` / `[ ] Findings logged`
