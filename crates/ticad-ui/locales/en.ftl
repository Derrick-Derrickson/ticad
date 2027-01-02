## ticad UI English catalogue (T2.016, UIG-125, UIG-127)

# Main window title
app-title = ticad

# Tab title for the main board canvas
pane-board = Board

# Log message when serving the board over TCP
live-serving = serving this board on 127.0.0.1:{ $port }

# Log message when following a remote ticad serve instance
live-following = following ticad serve :{ $port }

# Suffix showing how many additional reply lines were omitted
live-extra-lines = { $count ->
    [one]   (+1 line)
   *[other]   (+{ $count } lines)
}

# Warning when remote ticad serve does not respond
live-serve-unanswered = ticad serve on port { $port } is not answering ({ $error }); retrying

# Error when attached client fails to load board update
live-attach-load-failed = [attached :{ $port }] could not load the update: { $error }

# Status when attached client receives board update
live-attach-updated = { $count ->
    [one] [attached :{ $port }] board updated (1 unrouted net)
   *[other] [attached :{ $port }] board updated ({ $count } unrouted nets)
}

# Message bar warning when reloading the externally modified board file fails
live-reload-failed = Reload of { $file } failed: { $error }

# Message bar prompt when the open board file changes on disk (clean)
live-file-changed = { $file } changed on disk.

# Message bar warning when the open board file changes on disk with unsaved local edits
live-file-changed-unsaved = { $file } changed on disk. Reloading will discard your unsaved edits.

# Action button on external file change message bar to reload from disk
live-action-reload = Reload

# Action button on external file change message bar to keep local in-memory edits
live-action-keep = Keep My Version

# Message bar warning when saving after keeping local edits over an external disk change
live-save-overwrite-warning = { $file } was changed on disk since you opened it. Overwrite the file on disk with your version?

# Action button to confirm overwriting the externally modified file
live-action-overwrite = Overwrite

# Action button to cancel overwriting the externally modified file
live-action-cancel = Cancel

# Message bar warning when copper zone fills are out of date (REQ_UI_212)
notif-zones-stale = { $count ->
    [one] 1 copper zone fill is out of date.
   *[other] { $count } copper zone fills are out of date.
}

# Action button on stale zone fills message bar to refill out-of-date zones
notif-action-refill = Refill

# Status bar title of the auto-routing job
status-job-autoroute = Auto-routing

# Message bar above the canvas while auto-routing runs
notif-autoroute-running = Auto-routing: { $done } of { $total } connections, { $unrouted } unrouted. The canvas shows the routes; the board is unchanged.

# Message bar above the canvas when a cancelled auto-routing run waits for a decision
notif-autoroute-stopped = Auto-routing stopped with { $unrouted } unrouted. The canvas shows the routes; the board is unchanged.

# Action button that stops auto-routing and adds its tracks to the board
notif-action-route-stop-keep = Stop and keep

# Action button that stops auto-routing and drops its tracks
notif-action-route-stop-discard = Stop and discard

# Action button that adds the auto-routed tracks to the board
notif-action-route-keep = Keep routes

# Action button that drops the auto-routed tracks
notif-action-route-discard = Discard routes

# Permanent status bar indicator when watching the open board file (UIG-024)
status-live-watching = Watching { $file }

## Registry command titles and descriptions

cmd-ui-theme-title = Set UI theme
cmd-ui-theme-desc = Set the application chrome theme to system, light or dark.

cmd-ui-language-title = Set UI language
cmd-ui-language-desc = Switch the application UI language without restarting.

## Item table widget

table-filter-hint = Filter…
table-filter-clear = Clear filter
table-filter-clear-glyph = ×
table-filter-empty = No rows match "{ $query }".
table-empty-default = No items to display.

## Status bar and message bar (T2.006)

# Cursor coordinates in the status bar
status-cursor = X: { $x }  Y: { $y }

# Cursor coordinates placeholder in the status bar when cursor is outside the canvas
status-cursor-empty = X: --  Y: --

# Relative cursor delta and distance in the status bar
status-delta = dX: { $dx }  dY: { $dy }  D: { $dist }

# Relative cursor polar radius and angle in the status bar
status-delta-polar = R: { $r }  A: { $angle }

# Active snap grid spacing in the status bar
status-grid = Grid: { $grid }

# Status bar label when snap grid is hidden (toggled off or below minimum spacing)
status-grid-hidden = Grid: { $grid } (hidden)

# Status bar label when snap grid is disabled
status-grid-off = Grid: Off

# Default active tool or mode label in the status bar when no tool is active
status-mode-select = Select

# Number of unrouted nets shown in the status bar
status-unrouted = Unrouted: { $count }

# Status bar indicator when running with a software GPU renderer
status-software-renderer = Software renderer

# Button in the status bar to cancel a running background job
status-job-cancel = Cancel

# Status bar message when a long operation is cancelled
status-job-cancelled = Cancelled: { $title }

# Indeterminate progress label shown on the canvas during board load
progress-loading = Loading…

# Label shown after Cancel is clicked while a job is stopping
progress-cancelling = Cancelling…

# Active recovery journal size in bytes in the status bar
status-journal-b = Journal: { $size } B

# Active recovery journal size in kilobytes in the status bar
status-journal-kb = Journal: { $size } KB

# Active recovery journal size in megabytes in the status bar
status-journal-mb = Journal: { $size } MB

# Severity badge for an informational message bar
msg-badge-info = Info

# Severity badge for a warning message bar
msg-badge-warning = Warning

# Severity badge for an error message bar
msg-badge-error = Error

# Button to dismiss a non-modal message bar
msg-dismiss = Dismiss

## Shell regions and accessibility (T2.036)

region-menubar = Menu bar
region-toolbar = Main toolbar
region-tool-options = Tool options
region-toolbox = Toolbox
region-dock-area = Workspace
region-bottom-dock = Bottom panels
region-command-line = Command line
region-status-bar = Status bar
canvas-name = Board canvas
tool-select = Select
tool-move = Move
tool-route = Route
tool-draw = Draw
tool-drag = Drag
tool-vertex = Vertex Editor
tool-lasso = Lasso Select
tool-measure = Measure
tool-wire-bond = Wire Bond
tool-sketch-route = Sketch Route
canvas-state = { $count ->
    [one] Tool: { $tool }, 1 item selected
   *[other] Tool: { $tool }, { $count } items selected
}
## Command palette (T2.033)

palette-search-hint = Type a command name, keyword, or description…
palette-no-matches = No matching commands
palette-step-progress = Step { $current } / { $total }
palette-param-required = required
palette-param-optional = optional
palette-param-header = { $name } ({ $ty }, { $req })
palette-param-header-unit = { $name } ({ $ty }, { $unit }, { $req })
palette-step-help = Tab / Shift+Tab: step parameters · Enter: run · Esc: cancel
palette-disabled-reason = Disabled: { $reason }
palette-goto-no-matches = No matching targets
palette-goto-searching = Searching…
palette-goto-kind-coord = Coord
palette-goto-kind-ref = Ref
palette-goto-kind-net = Net
palette-goto-kind-pad = Pad
palette-goto-kind-marker = Marker

## Menus, toolbars, and context menus (T2.032)

menu-file = File
menu-edit = Edit
menu-view = View
menu-place = Place
menu-route = Route
menu-route-accessible = Route menu
menu-inspect = Inspect
menu-tools = Tools
menu-settings = Settings
menu-help = Help
menu-button-label = Menu
menu-button-name = Menu
menu-show-menubar = Show Menubar
context-menu-empty = No actions available
tooltip-disabled-reason = Disabled: { $reason }
status-show-menubar-hint = Menubar hidden (Ctrl+M or Menu > Settings > Show Menubar to restore)

## Latency debug overlay

latency-headline = { $count ->
    [one] Latency: max { $max_ms } ms (1 event)
   *[other] Latency: max { $max_ms } ms ({ $count } events)
}
latency-histogram-axis = 1us .. 5ms .. 33ms (log2)

## Panel dock/float/tab actions

menu-panels = Panels
menu-workspaces = Workspaces
workspace-reset-item = Reset Workspace
panel-action-float = Float
panel-action-hide = Hide
panel-action-dock-leading = Dock Leading
panel-action-dock-trailing = Dock Trailing
panel-action-dock-top = Dock Top
panel-action-dock-bottom = Dock Bottom
panel-action-dock-center = Dock Center
panel-action-tab-with = Tab With
panel-actions-label = { $panel } actions

## Online DRC mode in status bar

status-drc-block = DRC: Block
status-drc-highlight = DRC: Highlight
status-drc-ignore = DRC: Ignore

## Crash recovery message bar

recovery-restored-msg = { $count ->
    [one] Restored 1 uncommitted change from recovery journal (up to { $time }).
   *[other] Restored { $count } uncommitted changes from recovery journal (up to { $time }).
}
recovery-restored-msg-notime = { $count ->
    [one] Restored 1 uncommitted change from recovery journal.
   *[other] Restored { $count } uncommitted changes from recovery journal.
}
recovery-action-compare = Compare With Saved Board
recovery-action-discard = Discard Recovered Changes
recovery-failed-msg = Recovery journal at { $path } could not be applied ({ $reason }) and was kept untouched.
recovery-compare-msg = Changes vs saved board: { $diff }
recovery-compare-failed = Could not compare with saved board: { $reason }
recovery-discard-failed = Could not discard recovered changes: { $reason }
recovery-resumed-tool-msg = Resumed in-progress { $tool } from recovery journal (Esc to cancel).
recovery-dropped-tool-msg = Dropped stale { $tool } state from recovery journal ({ $reason }); board restored.
recovery-tool-route = route
recovery-tool-draw = draw
recovery-tool-move = move
recovery-tool-drag = drag

## Netlist changes review panel (T2.552)

eco-panel-title = Netlist Changes
eco-no-plan = No netlist changes. Use File > Plan Netlist Update to review updates.
eco-empty-plan = No changes found. The board matches the netlist.
eco-col-include = Include
eco-col-kind = Kind
eco-col-reference = Reference
eco-col-what = What Changes
eco-col-from = From
eco-col-to = To
eco-opt-match-ref = Match by reference
eco-opt-replace-fp = Replace footprints
eco-opt-remove-extra = Delete extra footprints
eco-opt-override-locks = Override locks
eco-opt-update-fields = Update fields
eco-opt-remove-extra-fields = Remove extra fields
eco-opt-transfer-groups = Transfer groups
eco-opt-apply-design-blocks = Apply design block layouts
eco-btn-apply = Apply Changes
eco-btn-discard = Discard
eco-kind-add-footprint = Add Footprint
eco-kind-remove-footprint = Remove Footprint
eco-kind-replace-footprint = Replace Footprint
eco-kind-rename-reference = Rename Reference
eco-kind-change-value = Change Value
eco-kind-change-field = Change Field
eco-kind-remove-field = Remove Field
eco-kind-transfer-group = Transfer Group
eco-kind-apply-design-block = Apply Design Block
eco-kind-link-symbol-path = Link Symbol Path
eco-kind-change-net = Change Net
eco-kind-change-pin-info = Change Pin Info
eco-kind-change-net-class = Change Net Class
eco-kind-import-net-class = Import Net Class
eco-kind-import-diff-pair = Import Diff Pair
eco-kind-import-rule-directive = Import Rule Directive
eco-kind-import-length-group = Import Length Group
eco-what-footprint = Footprint
eco-what-reference = Reference
eco-what-value = Value
eco-what-group = Group
eco-what-layout = Layout
eco-what-symbol-path = Symbol path
eco-what-pad = Pad { $pad }
eco-what-net-class = Net class
eco-what-diff-pair = Diff pair
eco-what-rule-directive = Rule directive
eco-what-length-group = Length group
eco-state-present = Present
eco-state-defined = Defined
eco-state-updated = Updated
eco-state-removed = Removed
eco-state-default = Default

## Undo History panel (T2.162)

panel-history-title = History
history-empty-no-board = No board open. Open a board to view its undo history.
history-empty-no-entries = No undo history yet. Edit the board to record steps.
history-current-marker = — Current position —
history-entry-applied = { $title } — user { $user }
history-entry-current = { $title } — user { $user } (current)
history-entry-undone = { $title } — user { $user } (undone)
history-checkpoint-row = Checkpoint: { $name }
history-btn-restore = Restore
history-btn-restore-named = Restore { $name }

## Versions panel (T2.554)

panel-versions-title = Versions
versions-col-time = Time
versions-col-kind = Kind
versions-col-size = Size
versions-col-summary = Changes
versions-kind-save = Save
versions-kind-autosave = Autosave
versions-summary-initial = Initial version
versions-summary-none = No changes
versions-summary-unavailable = Summary unavailable
versions-empty-no-board = No board open. Open or save a board to record local history.
versions-empty-no-history = No local history versions yet. Save the board to record a version.
versions-btn-restore = Restore Version
versions-btn-diff = Show Differences
versions-btn-hide-diff = Hide Differences
versions-btn-refresh = Refresh
versions-diff-heading = Differences for { $time }
versions-diff-none = No item differences from the previous version.
versions-diff-initial = Initial version — no previous version to compare.
versions-diff-added = Added
versions-diff-modified = Modified
versions-diff-removed = Removed
versions-diff-item-footprint = Footprint { $name }
versions-diff-item-track = Track ({ $net })
versions-diff-item-via = Via ({ $net })
versions-diff-item-zone = Zone ({ $net })
versions-diff-item-graphic = Graphic ({ $kind })
versions-diff-item-text = Text ({ $text })

## Overview panel (T2.081)

panel-overview-title = Overview
overview-no-board = No board open.
overview-empty-board = Board is empty. Draw an outline or add footprints to preview.

## Layers panel (T2.084)

panel-layers-title = Layers
panel-layers-empty = No board open. Open a board to view its layers.
layers-col-active = Act
layers-col-visible = Vis
layers-col-color = Col
layers-col-name = Layer
layers-col-type = Type
layers-col-side = Side
layers-section-objects = Object Classes
layers-side-front-short = F
layers-side-back-short = B
layers-side-inner-short = In
layers-side-shared-short = —
layers-side-front = Front
layers-side-back = Back
layers-side-inner = Inner
layers-side-shared = Shared
layers-type-signal = Signal
layers-type-power = Power
layers-type-mixed = Mixed
layers-type-jumper = Jumper
layers-type-copper = Copper
layers-type-mask = Solder Mask
layers-type-silk = Silkscreen
layers-type-paste = Solder Paste
layers-type-adhes = Adhesive
layers-type-courtyard = Courtyard
layers-type-fab = Fabrication
layers-type-edge = Board Outline
layers-type-margin = Margin
layers-type-user = User
layers-a11y-active = Set active layer { $layer }
layers-a11y-visible = Toggle visibility for { $layer }
layers-a11y-color = Colour swatch for { $layer }
layers-a11y-color-hex = Theme colour hex for { $layer }
layers-a11y-class = Toggle object class { $class }
layers-class-track = Tracks
layers-class-via = Vias
layers-class-pad-front = Pads (Front)
layers-class-pad-back = Pads (Back)
layers-class-pad-thru = Pads (Thru)
layers-class-zone = Zones
layers-class-graphic = Graphics
layers-class-text = Text
layers-class-reference = References
layers-class-value = Values
layers-class-footprint-front = Footprints (Front)
layers-class-footprint-back = Footprints (Back)
layers-class-ratsnest = Ratsnest
layers-class-drc-marker = DRC Markers
layers-class-image = Images
layers-class-wire-bond = Wire Bonds
readout-pos = X: { $x }  Y: { $y }
readout-delta = ΔX: { $dx }  ΔY: { $dy }  D: { $dist }
readout-layer-grid = Layer: { $layer }  Grid: { $grid }
readout-layer-grid-off = Layer: { $layer }  Grid: Off
readout-obj-track = Track { $layer } { $width }
readout-obj-track-net = Track { $layer } { $width } [{ $net }]
readout-obj-pad = Pad { $label }
readout-obj-pad-net = Pad { $label } [{ $net }]
readout-obj-via = Via { $span }
readout-obj-via-net = Via { $span } [{ $net }]
readout-obj-footprint = Footprint { $reference } ({ $value })
readout-obj-zone-net = Zone { $layer } [{ $net }]
readout-obj-generic = { $kind } { $layer }
readout-obj-locked = { $summary } (locked)

route-hud-net = Net: { $net }
route-hud-layer = Layer: { $layer }
route-hud-width = Width: { $width }
route-hud-via = Via: { $via }
route-hud-via-auto = Auto
route-hud-mode = Mode: { $mode }
route-hud-length = Length: { $routed }
route-hud-length-target = Length: { $routed } / { $target }

snap-target-grid = Grid
snap-target-hotspot = Hotspot
snap-target-align = Align
snap-target-guide = Guide

## Back-drill overlay
backdrill-label-top = Top BD: { $depth } (stub { $stub })
backdrill-label-bottom = Bottom BD: { $depth } (stub { $stub })

## Selection Filter panel (T2.105)
panel-select-filter-title = Selection Filter
panel-select-filter-empty = No board open. Open a board to filter selection.
select-filter-section-types = Object Types
select-filter-type-footprints = Footprints
select-filter-type-tracks = Tracks
select-filter-type-vias = Vias
select-filter-type-pads = Pads
select-filter-type-zones = Zones
select-filter-type-rule-areas = Rule Areas
select-filter-type-text = Text
select-filter-type-graphics = Graphics
select-filter-type-dimensions = Dimensions
select-filter-type-points = Points
select-filter-type-locked = Locked items
select-filter-type-other = Other
select-filter-section-scope = Scope
select-filter-side-label = Side
select-filter-side-all = All
select-filter-side-front = Front
select-filter-side-back = Back
select-filter-layer-label = Layer
select-filter-layer-all = All layers
select-filter-locked-label = Locked
select-filter-locked-all = All
select-filter-locked-unlocked = Unlocked
select-filter-locked-locked = Locked only
select-filter-reset = Reset Filter
status-select-filter = Filter: { $summary }
status-select-filter-none = none
status-select-filter-types-count = { $count }/{ $total } types
status-select-filter-side = side { $side }
status-select-filter-layer = layer { $layer }
status-select-filter-no-locked = unlocked only

## Query Builder panel (T2.109)
panel-query-builder-title = Query Builder
panel-query-builder-empty = No board open. Open a board to build queries.
query-builder-group-all = All
query-builder-group-any = Any
query-builder-match-label = Match
query-builder-add-condition = Add Row
query-builder-add-group = Add Group
query-builder-remove-row = Remove
query-builder-property-label = Property
query-builder-operator-label = Operator
query-builder-value-label = Value
query-builder-value-required = Value is required.
query-builder-empty-expr = Enter a query expression.
query-builder-advanced-text-note = Expression uses syntax not shown in rows; edit text directly.
query-builder-expression-label = Query expression
query-builder-action-select = Select
query-builder-action-filter = Filter
query-builder-action-clear-filter = Clear Filter
query-builder-action-save = Save
query-builder-save-unavailable = Saving queries is not available yet (query.save not registered).
query-builder-save-name-label = Name
query-builder-history-heading = History
query-builder-history-empty = No queries run yet.
query-builder-bool-true = true
query-builder-bool-false = false


## Hover pre-highlight & hover card (T2.110)

hover-status-short = { $kind } · { $layer } · { $dim }
hover-status-full = { $kind }: { $refnet } · { $layer } · { $dim }
hover-card-layer = Layer: { $layer }
hover-card-dim = Size: { $dim }
hover-rule-clearance = Clearance: { $clearance }
hover-rule-netclass = Net class: { $netclass }
hover-rule-locked = Locked
hover-kind-track = Track
hover-kind-via = Via
hover-kind-pad = Pad
hover-kind-footprint = Footprint
hover-kind-zone = Copper zone
hover-kind-area = Rule area
hover-kind-text = Text
hover-kind-graphic = Graphic
hover-kind-dimension = Dimension
hover-kind-barcode = Barcode
hover-kind-object = Object
hover-kind-wire-bond = Wire bond


## Properties panel (T2.111)
panel-properties-title = Properties
panel-properties-empty = No board open. Open a board to inspect and edit properties.
properties-computing = Computing properties...
properties-no-shared = Selected objects share no properties.
properties-selection-count = { $count } objects selected
properties-multi-edit-disabled = Multi-object editing is unavailable (edit.set not registered).
properties-section-board-settings = Board Settings
properties-section-board-stats = Board Statistics
properties-board-units = Units:
properties-board-active-grid = Active grid:
properties-board-grid-spacing = Grid spacing:
properties-board-size = Board size:
properties-board-layers = Layers:
properties-board-none = None
properties-stat-footprints = Footprints:
properties-stat-tracks = Tracks:
properties-stat-vias = Vias:
properties-stat-pads = Pads:
properties-stat-zones = Zones:
properties-stat-nets = Nets:
properties-stat-graphics = Graphics:
properties-stat-texts = Text items:
properties-stat-dimensions = Dimensions:

panel-object-list-title = Object List
panel-object-list-empty = No board open. Open a board to list and edit objects.
object-list-loading = Loading objects…
object-list-empty-rows = No objects on board.
object-list-copy = Copy
object-list-paste = Paste
object-list-scope-selected = Selected ({ $count })
object-list-scope-all = All objects ({ $count })
object-list-col-kind = Kind
object-list-col-summary = Name
object-list-col-layer = Layer
object-list-col-net = Net
object-list-col-locked = Locked
object-list-col-uuid = UUID
object-list-paste-empty = Nothing to paste.
object-list-paste-no-target = Select at least one cell or row before pasting.
object-list-paste-readonly = Cannot paste into read-only cell ({ $cell }).
object-list-paste-invalid = Invalid value '{ $value }' for cell ({ $cell }).
object-list-paste-out-of-range = Paste target out of bounds at cell ({ $cell }).
object-list-cell-name = row { $row } ({ $label }), { $column }
object-list-cell-column-fallback = row { $row } ({ $label }), column { $column }
object-list-paste-commit-title = Paste cells

## Preferences dialog (T2.125)
menu-configure-ticad = Configure ticad…
dialog-preferences-title = Configure ticad
prefs-search-label = Search preferences
prefs-search-hint = Search settings…
prefs-search-no-matches = No matching settings.
nets-class-unconstrained = Unconstrained

prefs-page-display = Display
prefs-page-editing = Editing
prefs-page-mouse = Mouse
prefs-page-grids = Grids
prefs-page-colours = Colours
prefs-page-shortcuts = Shortcuts
prefs-page-plugins = Plugins
prefs-page-routing = Routing
prefs-page-router = Router

prefs-page-empty = No settings registered on this page.
prefs-unavailable = Preferences store is unavailable.
btn-prefs-reset-page = Reset Page to Defaults
btn-prefs-close = Close

## Search panel (T2.113)
panel-search-title = Search
panel-search-empty = Open a board to search objects.
search-loading = Loading search results…
search-tab-footprints = Footprints
search-tab-nets = Nets
search-tab-text = Text
search-tab-zones = Zones
search-tab-groups = Groups
search-tab-drills = Drills
search-tab-ratsnest = Ratsnest
search-col-reference = Reference
search-col-value = Value
search-col-footprint = Footprint
search-col-layer = Layer
search-col-x = X
search-col-y = Y
search-col-rotation = Rotation
search-col-pads = Pads
search-col-name = Name
search-col-netclass = Net Class
search-col-vias = Vias
search-col-tracks = Tracks
search-col-unrouted = Unrouted
search-col-text = Text
search-col-owner = Owner
search-col-height = Height
search-col-net = Net
search-col-layers = Layers
search-col-priority = Priority
search-col-keepout = Rule Area
search-col-filled = Filled
search-col-members = Members
search-col-uuid = UUID
search-col-source = Source
search-col-kind = Kind
search-col-diameter = Diameter
search-col-plated = Plated
search-col-length = Length
search-col-from-x = From X
search-col-from-y = From Y
search-col-to-x = To X
search-col-to-y = To Y
search-text-owner-board = Board
search-drill-via = Via
search-empty-footprints = No footprints on board.
search-empty-nets = No nets on board.
search-empty-text = No text items on board.
search-empty-zones = No zones on board.
search-empty-groups = No groups on board.
search-empty-drills = No drilled holes on board.
search-empty-ratsnest = No unrouted connections on board.

doc-untitled = Untitled
doc-modified-tag = [modified]
doc-tab-bar-a11y = Open boards
doc-close-tab = Close { $file }
doc-close-confirm-title = Save Changes Before Closing?
doc-close-confirm-body = Save changes to { $file } before closing?
doc-close-save = Save & Close
doc-close-discard = Discard Changes
doc-close-cancel = Cancel
doc-save-before-close-failed = Could not save before closing: { $error }
doc-save-failed-unsaved = Board still has unsaved changes.
placeholder-title = No board open
placeholder-subtitle = Open an existing KiCad board, import a netlist, or create a new board to start.
placeholder-open-board = Open Board…
placeholder-import-netlist = Import Netlist…
placeholder-new-board = New Board…
placeholder-recent-heading = Recent Boards
placeholder-no-recent = No recent boards.
doc-close-glyph = ×

## Console panel (T2.122)
panel-console-title = Console
console-hide-view-only = Hide view-only
console-copy = Copy
console-copied-status = Console log copied to clipboard.
console-save = Save
console-clear = Clear
console-save-path-label = Save path
console-save-confirm = Write file
console-saved-status = Console log saved to { $path }.
console-save-cancel = Cancel
console-unavailable = Command echo log unavailable.
console-empty = No commands executed yet.

## Board Setup dialog (T2.126)
dialog-board-setup-title = Configure Board Setup
board-setup-commit-disconnected = Board Setup commit channel disconnected.
board-setup-search-hint = Search pages or settings…
board-setup-search-label = Search board setup
board-setup-search-no-matches = No matching pages.
board-setup-readonly-reason = { $count ->
    [one] Read-only: required setup command not registered ({ $cmds }).
   *[other] Read-only: required setup commands not registered ({ $cmds }).
}
board-setup-no-board = Open a board to configure board setup.
btn-board-setup-reset-page = Reset to Defaults
btn-board-setup-save = Save
btn-board-setup-apply = Apply
btn-board-setup-cancel = Cancel
board-setup-page-layer-stack = Layer Stack
board-setup-stack-preview = Layer Stack Cross-Section
board-setup-field-board-thickness = Board thickness
board-setup-field-copper-finish = Copper finish
board-setup-field-via-plating = Via plating
board-setup-field-stack-symmetric = Symmetric layer stack
board-setup-field-plated-edge = Plated board edge
board-setup-field-castellation = Castellations
board-setup-field-press-fit = Press-fit holes
board-setup-field-edge-connector = Edge connector
board-setup-field-edge-bevel = Edge bevel angle
board-setup-sec-stackup = Physical Layer Stack
board-setup-sec-board-finish = Board Finish
board-setup-page-layers = Layers
board-setup-field-board-extents = Board extents
board-setup-field-layer-count = Layer count
board-setup-sec-board-extents = Board Extents
board-setup-sec-enabled-layers = Enabled Layers
board-setup-page-text-graphics = Text & Graphics
board-setup-field-line-width = Line width
board-setup-field-text-size = Text size
board-setup-field-text-thickness = Text thickness
board-setup-field-italic = Italic
board-setup-field-keep-upright = Keep upright
board-setup-field-fab-line-width = Fab line width
board-setup-field-courtyard-width = Courtyard line width
board-setup-field-outline-width = Outline line width
board-setup-sec-copper-defaults = Copper Layers
board-setup-sec-silk-defaults = Silkscreen Layers
board-setup-sec-other-defaults = Other Layers
board-setup-page-design-rules = Design Rules
board-setup-field-clearance = Clearance
board-setup-field-track-width = Track width
board-setup-field-via-size = Via size
board-setup-field-via-drill = Via drill
board-setup-field-min-track-width = Minimum track width
board-setup-field-min-clearance = Minimum clearance
board-setup-field-min-via-diam = Minimum via diameter
board-setup-field-min-through-hole = Minimum through hole
board-setup-field-min-hole-clear = Hole clearance
board-setup-field-min-edge-clear = Copper to edge
board-setup-field-min-hole-hole = Hole to hole
board-setup-field-min-annular = Minimum annular ring
board-setup-field-min-silk-clear = Silkscreen clearance
board-setup-field-min-spokes = Min thermal spokes
board-setup-field-zone-clearance = Zone clearance
board-setup-field-zone-min-width = Zone minimum width
board-setup-field-zone-pad-conn = Pad connection
board-setup-field-zone-thermal-gap = Thermal gap
board-setup-field-zone-bridge = Thermal bridge width
board-setup-field-zones-auto-refill = Auto-refill zones
board-setup-field-teardrops-auto-update = Auto-update teardrops
board-setup-sec-routing-defaults = Routing Defaults
board-setup-sec-constraints = Constraints
board-setup-sec-zone-defaults = Zone Defaults
board-setup-page-net-classes = Net Classes
board-setup-page-mask-paste = Mask & Paste
board-setup-field-pad-to-mask = Solder mask expansion
board-setup-field-min-mask-web = Min solder mask bridge
board-setup-field-mask-copper = Mask to copper clearance
board-setup-field-tent-front = Tent front vias
board-setup-field-tent-back = Tent back vias
board-setup-field-pad-to-paste = Solder paste clearance
board-setup-field-paste-ratio = Solder paste ratio
board-setup-sec-solder-mask = Solder Mask
board-setup-sec-solder-paste = Solder Paste
board-setup-page-predefined-sizes = Predefined Sizes
board-setup-sec-track-widths = Track Widths
board-setup-sec-via-sizes = Via Sizes
board-setup-page-formatting = Formatting
board-setup-field-sheet-size = Drawing sheet size
board-setup-field-dim-unit = Dimension unit
board-setup-field-dim-precision = Dimension precision
board-setup-field-dim-prefix = Dimension prefix
board-setup-field-dim-suffix = Dimension suffix
board-setup-field-dim-arrow = Arrow style
board-setup-field-dim-arrow-size = Arrow size
board-setup-field-dim-text-size = Text size
board-setup-field-dim-text-offset = Text offset
board-setup-field-dim-text-orient = Text orientation
board-setup-field-dim-ext-offset = Extension offset
board-setup-sec-drawing-sheet = Drawing Sheet
board-setup-sec-dimensions = Dimensions

## Board Setup Layer Stack and Layers pages (T2.148)
board-setup-col-layer = Layer
board-setup-col-type = Type
board-setup-col-material = Material
board-setup-col-thickness = Thickness
board-setup-col-epsilon-r = εr
board-setup-col-loss-tangent = Loss tan
board-setup-col-user-name = User Name
board-setup-col-function = Function
board-setup-stack-empty = No stack layers defined.
board-setup-layers-empty = No board layers enabled.
board-setup-field-copper-count = Copper layers
board-setup-err-negative-thickness = Thickness cannot be negative.
board-setup-err-positive-number = Value must be greater than zero.
board-setup-err-nonnegative-number = Value cannot be negative.
board-setup-err-layer-type = Copper layer type must be signal, plane, mixed, or jumper.
board-setup-stack-type-copper = Copper
board-setup-stack-type-dielectric = Dielectric
board-setup-stack-type-core = Core
board-setup-stack-type-prepreg = Prepreg
board-setup-stack-type-mask = Solder Mask
board-setup-stack-type-silk = Silkscreen
board-setup-stack-type-paste = Solder Paste
board-setup-stack-type-finish = Surface Finish
board-setup-stack-type-flex = Flex
board-setup-stack-via-through = Through
board-setup-stack-via-blind = Blind
board-setup-stack-via-buried = Buried
board-setup-stack-via-micro = Micro
board-setup-stack-via-col = { $kind }: { $from } – { $to }
board-setup-stack-total = Total: { $thickness }
board-setup-field-other-line-width = Other line width
board-setup-col-enabled = Enabled
board-setup-col-rule = Rule
board-setup-col-kind = Kind
board-setup-col-scope = Scope
board-setup-col-values = Values
board-setup-scope-all = All
board-setup-rules-empty = No custom design rules defined.
board-setup-sec-custom-rules = Custom Design Rules
board-setup-col-netclass = Net Class
board-setup-col-patterns = Patterns
board-setup-netclasses-empty = No net classes defined.
board-setup-field-dp-width = Diff pair width
board-setup-field-dp-gap = Diff pair gap
board-setup-field-dp-via-gap = Diff pair via gap
board-setup-sizes-tracks-empty = No predefined track widths.
board-setup-sizes-vias-empty = No predefined via sizes.
board-setup-sizes-dp-empty = No predefined differential pair sizes.
board-setup-err-via-drill-smaller = Via drill must be smaller than via diameter.
board-setup-sec-diffpair-sizes = Differential Pair Dimensions


## Preferences Colours page (T2.145)
prefs-colours-section-theme = Canvas Theme
prefs-colours-active-theme = Theme:
prefs-colours-theme-select-a11y = Active canvas theme
btn-prefs-colours-delete = Delete Theme
prefs-colours-builtin-note = Built-in themes are read-only; editing one creates a custom copy.
prefs-colours-new-name-hint = New theme name…
prefs-colours-new-name-a11y = New theme name
btn-prefs-colours-duplicate = Duplicate Theme
prefs-colours-file-path-hint = Theme TOML file path…
prefs-colours-file-path-a11y = Theme file path
btn-prefs-colours-import = Import Theme
btn-prefs-colours-export = Export Theme
prefs-colours-duplicate-failed = Could not create theme '{$name}'.
prefs-colours-section-system = System & Overlay Colours
prefs-colours-section-layers = Layer Colours
prefs-colours-swatch-a11y = Colour swatch for {$item}
prefs-colours-hex-a11y = Colour hex for {$item}
prefs-colours-opacity-a11y = Opacity for {$item}
prefs-colours-item-background = Background
prefs-colours-item-default-layer = Default Layer
prefs-colours-item-grid = Grid
prefs-colours-item-cursor = Cursor
prefs-colours-item-selection = Selection
prefs-colours-item-highlight = Highlight
prefs-colours-item-hover = Hover
prefs-colours-item-drc-error = DRC Error
prefs-colours-item-drc-warning = DRC Warning
prefs-colours-item-drc-info = DRC Info
prefs-colours-item-agent = Agent
prefs-colours-item-ratsnest = Ratsnest
prefs-colours-item-origin = Origin
prefs-colours-item-plated-holes = Plated Holes
prefs-colours-item-non-plated-holes = Non-Plated Holes
prefs-colours-item-wire-bonds = Wire Bonds
drc-prefill-title = Run DRC
drc-prefill-body = { $count ->
    [one] 1 copper zone has an out-of-date fill. Refill it before running DRC?
   *[other] { $count } copper zones have out-of-date fills. Refill them before running DRC?
}
drc-prefill-always = Always refill out-of-date zones before DRC
drc-prefill-refill-and-run = Refill and Run
drc-prefill-run-anyway = Run Anyway
drc-prefill-cancel = Cancel

## Routing Settings panel (T2.134)
panel-route-settings-title = Route Settings
route-settings-reset = Reset to Defaults
route-settings-section-behaviour = Routing Behaviour
route-settings-section-geometry = Corner & Sizing
route-settings-section-other = Additional Options
route-settings-opt-mode = Router mode:
route-settings-opt-pair = Differential pair
route-settings-opt-shove-vias = Via shoving:
route-settings-opt-loop-removal = Loop removal:
route-settings-opt-pad-optimisation = Pad optimisation:
route-settings-opt-snapping = Snapping:
route-settings-opt-optimiser = Optimisation effort:
route-settings-opt-corner = Corner style:
route-settings-opt-posture = Posture:
route-settings-opt-width = Track width:
route-settings-opt-via = Via size:
route-settings-opt-arc-radius = Arc radius:
route-settings-opt-neck-down = Neck-down:
route-settings-opt-return-via = Return vias:
route-settings-opt-return-via-distance = Return via distance:
route-settings-opt-return-via-capacitor = Stitching capacitor:
route-settings-disabled-reason = Not yet registered by the interactive router.

## Board view arrangement (T2.137)
view-all-detached = All board views are in separate windows.
view-reattach-all = Return Views to Main Window
view-tile-detach = Detach to Window

## Nets panel (T2.114)
panel-nets-title = Nets
panel-nets-no-board = Open a board to inspect nets.
nets-panel-loading = Computing net statistics…
nets-panel-no-nets = No nets on this board.
nets-panel-no-matches = No nets match the current filter.
nets-panel-count = {$count} nets
nets-panel-group-label = Group:
nets-col-name = Net Name
nets-col-class = Net Class
nets-col-pads = Pads
nets-col-vias = Vias
nets-col-routed-length = Routed Length
nets-col-unrouted = Unrouted
nets-col-user-group = User Group
nets-col-layer-length = {$layer} Length
nets-col-delay = Signal Delay
nets-col-die-length = Die Length
nets-layer-columns = Layer Columns
nets-group-none = None
nets-group-constraint = Constraint
nets-group-user = User Groups
nets-constraint-clearance = Clearance
nets-constraint-track-width = Track Width
nets-constraint-via-diameter = Via Diameter
nets-constraint-hole-size = Hole Size
nets-constraint-diff-width = Diff Pair Width
nets-constraint-diff-gap = Diff Pair Gap
nets-constraint-length = Length
nets-constraint-delay = Delay
nets-filter-all-classes = All Classes
nets-filter-all-groups = All Groups
nets-a11y-constraint-kind = Constraint Kind
nets-a11y-class-filter = Net Class Filter
nets-a11y-group-filter = User Group Filter
nets-user-groups-btn = Groups…
nets-group-name-hint = Group name
nets-group-patterns-hint = Patterns (e.g. USB_*, VCC*)
nets-group-add = Add
nets-group-remove = Remove

## Software renderer notice (T2.121)
sw-renderer-reason-no-device = no Vulkan 1.2 device found
sw-renderer-notice = Using software renderer ({ $reason }). Performance may be reduced.

## Shortcuts dialog (T2.123)
menu-configure-shortcuts = Configure Keyboard Shortcuts…
dialog-shortcuts-title = Configure Keyboard Shortcuts
shortcuts-col-command = Command
shortcuts-col-id = ID
shortcuts-col-shortcut = Shortcut
shortcuts-col-notes = Notes
shortcuts-empty-table = No commands registered.
shortcuts-context-label = Context:
shortcuts-context-canvas = Canvas
shortcuts-context-panel = Panel
shortcuts-context-text-field = Text field
shortcuts-select-prompt = Select a command from the table to view or edit its shortcuts.
shortcuts-current-bindings = Current bindings:
shortcuts-none-bound = (none)
shortcuts-capture-label = Capture shortcut
shortcuts-capture-idle = Capture shortcut
shortcuts-capture-listening = Listening… press up to 4 keys (Esc to stop)
shortcuts-capture-meta = Meta
shortcuts-btn-assign = Assign
shortcuts-btn-reassign = Reassign
shortcuts-btn-cancel = Cancel
shortcuts-btn-unbind = Unbind
shortcuts-btn-reset-cmd = Reset Command
shortcuts-btn-reset-all = Reset to Defaults
shortcuts-btn-close = Close
shortcuts-warn-meta = Meta (Super) may be intercepted by the desktop.
shortcuts-err-bare-textfield = Unmodified keys cannot be bound in Text field context.
shortcuts-warn-already-bound = Already bound to this command.
shortcuts-warn-conflict = Conflicts with "{ $title }" ({ $id }).
shortcuts-warn-prefix = Prefix conflict with "{ $title }" ({ $id }) on { $seq }.
shortcuts-displaced-kde = Displaces KDE: { $action } ({ $key })
shortcuts-preset-label = Preset: { $name }
shortcuts-preset-custom = Custom
shortcuts-preset-default = Default
shortcuts-preset-kicad = KiCad
## Session restore (T2.146)
session-missing-file = Could not reopen { $path }: file not found.

## Configure Toolbars dialog (T2.163)
menu-configure-toolbars = Configure Toolbars…
dialog-toolbars-title = Configure Toolbars
toolbars-target-label = Customise:
toolbars-target-toolbar = Toolbar
toolbars-target-menu = Menu
toolbars-available-commands = Available Commands
toolbars-search-hint = Search commands…
toolbars-no-matching-commands = No matching commands.
toolbars-current-toolbar = Toolbar Items
toolbars-current-menu = Menu Items: { $path }
toolbars-menu-up = Up
toolbars-target-empty = No items.
toolbars-entry-missing = { $id } (missing)
toolbars-separator = — Separator —
toolbars-btn-add = Add
toolbars-btn-remove = Remove
toolbars-btn-move-up = Move Up
toolbars-btn-move-down = Move Down
toolbars-btn-reset = Reset to Defaults
toolbars-btn-close = Close
toolbars-submenu-item = [{ $name }]
toolbars-command-entry = { $title } ({ $id })

## Command line
cmdline-prompt = >
cmdline-hint = Type a tl command or coordinate (X,Y, +dx,+dy, len<angle)…
cmdline-no-board = Open a board before entering coordinates.

## Mouse stroke gestures
gesture-matched = Gesture { $pattern }: { $command }
gesture-unknown = Unknown gesture: { $pattern }
gesture-cancelled = Stroke gesture cancelled

## Overlap chooser and under-cursor pop-ups
pick-menu-overlap-title = Clarify Selection
pick-menu-objects-title = Objects Under Cursor
pick-menu-violations-title = Violations Under Cursor
pick-menu-no-objects = No objects under cursor.
pick-menu-no-violations = No violations under cursor.
pick-menu-action-select = Select
pick-menu-action-zoom = Zoom
pick-menu-action-inspect = Inspect
pick-menu-hint-overlap = Up/Down preview · Enter select · Esc close
pick-menu-hint-under-cursor = Up/Down item · Left/Right action · Enter run · Esc close
pick-menu-item-locked = locked
pick-menu-sev-error = Error
pick-menu-sev-warning = Warning
pick-menu-sev-ignore = Ignore

## Violations panel
panel-violations-title = Violations
violations-filter-errors = Errors
violations-filter-warnings = Warnings
violations-filter-ignored = Ignored
violations-filter-waived = Waived
violations-group-label = Group:
violations-a11y-group = Group violations by
violations-group-none = None
violations-group-type-rule = Type and Rule
violations-group-type = Type
violations-group-rule = Rule
violations-group-severity = Severity
violations-sev-error = Error
violations-sev-warning = Warning
violations-sev-ignore = Ignore
violations-col-type = Type
violations-col-rule = Rule
violations-col-severity = Severity
violations-col-objects = Objects
violations-col-location = Location
violations-col-waived = Waived
violations-col-group = Group
violations-empty-no-board = Open a board and run DRC to view violations.
violations-empty-not-run = DRC has not been run. Run DRC to list violations.
violations-empty-none = No violations.
violations-empty-filtered = No violations match the selected severity filter.
violations-nav-prev = Previous Violation
violations-nav-next = Next Violation
violations-ctx-set-error = Set Severity: Error
violations-ctx-set-warning = Set Severity: Warning
violations-ctx-set-ignore = Set Severity: Ignore
violations-ctx-open-rule = Open Rule
drc-check-shorting-items = Shorting Items
drc-check-clearance = Clearance
drc-check-copper-clearance = Copper Clearance
drc-check-tracks-crossing = Tracks Crossing
drc-check-copper-edge-clearance = Copper Edge Clearance
drc-check-track-width = Track Width
drc-check-unconnected-items = Unconnected Items
drc-check-unconnected-pin = Unconnected Pin
drc-check-hole-clearance = Hole Clearance
drc-check-hole-to-hole = Hole to Hole
drc-check-annular-width = Annular Width
drc-check-silk-over-copper = Silk Over Copper
drc-check-silk-edge-clearance = Silk Edge Clearance
drc-check-silk-overlap = Silk Overlap
drc-check-solder-mask-bridge = Solder Mask Bridge
drc-check-starved-thermal = Starved Thermal
drc-check-overlapping-pads = Overlapping Pads
drc-check-track-dangling = Track Dangling
drc-check-via-dangling = Via Dangling
drc-check-copper-sliver = Copper Sliver
drc-check-isolated-copper = Isolated Copper
drc-check-zones-intersect = Zones Intersect
drc-check-invalid-outline = Invalid Outline
drc-check-schematic-parity = Schematic Parity
drc-check-drill-out-of-range = Drill Out of Range
drc-check-aspect-ratio = Aspect Ratio
drc-check-microvia-stack = Microvia Stack
drc-check-via-span = Via Span
drc-check-via-style = Via Style
drc-check-vias-under-smd = Vias Under SMD
drc-check-creepage = Creepage
drc-check-same-net-spacing = Same-Net Spacing
drc-check-inter-layer-clearance = Inter-Layer Clearance
drc-check-physical-clearance = Physical Clearance
drc-check-connection-width = Connection Width
drc-check-track-angle = Track Angle
drc-check-track-segment-length = Track Segment Length
drc-check-track-not-centered-on-via = Track Not Centered on Via
drc-check-smd-entry = SMD Entry
drc-check-smd-fanout = SMD Fanout
drc-check-assembly-spacing = Assembly Spacing
drc-check-component-outside-board = Component Outside Board
drc-check-component-over-cutout = Component Over Cut-out
drc-check-component-in-keepout = Component in Keep-out
drc-check-component-outside-keepin = Component Outside Placement Area
drc-check-component-outside-room = Component Outside Room
drc-check-text-height = Text Height
drc-check-text-thickness = Text Thickness
drc-check-text-on-edge-cuts = Text on Edge.Cuts
drc-check-unresolved-variable = Unresolved Variable
drc-check-footprint-net = Footprint Net
drc-check-footprint-type-mismatch = Footprint Type Mismatch
drc-check-footprint-definition = Footprint Definition
drc-check-lib-footprint-issues = Library Footprint Issues
drc-check-lib-footprint-mismatch = Library Footprint Mismatch
drc-check-item-on-disabled-layer = Item on Disabled Layer
drc-check-items-not-allowed = Items Not Allowed
drc-check-routing-layers = Routing Layers
drc-check-missing-mask-opening = Missing Mask Opening
drc-check-missing-paste-opening = Missing Paste Opening
drc-check-mask-web = Mask Web
drc-check-through-hole-paste = Through-Hole Paste
drc-check-padstack = Padstack
drc-check-sizes = Sizes
drc-check-assertion = Assertion

## Design Status panel
panel-design-status-title = Design Status
design-status-empty-no-board = Open a board to view design status.
design-status-section-connectivity = Connectivity
design-status-section-drc = Design Rule Check
design-status-section-zones = Copper Zones
design-status-unrouted = Unrouted connections: { $count }
design-status-unrouted-unknown = Unrouted connections: —
design-status-drc-errors = Errors: { $count }
design-status-drc-warnings = Warnings: { $count }
design-status-drc-ignored = Ignored: { $count }
design-status-waived = Waived items: { $count }
design-status-stale-zones = Out-of-date zones: { $count }
design-status-drc-not-run = DRC has not been run. Run DRC to check the board.
design-status-drc-stale = DRC not run since last change
design-status-run-drc = Run DRC
design-status-refill-zones = Refill Out-of-Date Zones

## Tool options bar labels and choices (UIG-012, UIG-118, UIG-127)
tool-opt-route-width = Track Width
tool-opt-route-pair = Differential Pair
tool-opt-route-single-leg = Single Leg
tool-opt-via-size = Via Size
tool-opt-layer-pair = Layer Pair
tool-opt-mode = Mode
tool-opt-corner = Corner Style
tool-opt-posture = Posture
tool-opt-shove-vias = Shove Vias
tool-opt-free-angle-modifier = Free-Angle Modifier
tool-opt-free-angle = Free Angle
tool-opt-drag-coupled = Keep Pair Coupled
tool-opt-arc = Arc
tool-opt-pick-radius = Pick Radius
tool-opt-pick-anchor = Pick Anchor
tool-opt-move-each = Move Each
tool-opt-shape = Shape
tool-opt-target = Target
tool-opt-layer = Layer
tool-opt-width = Width
tool-opt-net = Net
tool-opt-layers = Layers
tool-opt-settings = Settings
tool-opt-pair-width = Pair Width
tool-opt-pair-gap = Pair Gap
tool-opt-pair-via-gap = Pair Via Gap
overlay-uncoupled-max = Uncoupled { $lengths } · max { $max }
overlay-uncoupled = Uncoupled { $lengths } · no maximum
tool-opt-with-range = { $label } ({ $range })
tool-opt-range = { $min } to { $max }
tool-opt-range-min = at least { $min }
tool-opt-out-of-range = Outside the rule range: { $range }
tool-options-more = More
tool-choice-reject = Reject
tool-choice-stop = Stop
tool-choice-ignore = Ignore
tool-choice-walkaround = Walkaround
tool-choice-shove = Shove
tool-choice-hug = Hug
tool-choice-45 = 45°
tool-choice-90 = 90°
tool-choice-any = Any Angle
tool-choice-arc45 = Arc 45°
tool-choice-arc90 = Arc 90°
tool-choice-auto = Auto
tool-choice-diagonal-first = Diagonal First
tool-choice-straight-first = Straight First
tool-choice-free = Free
tool-choice-push = Push
tool-choice-avoid = Avoid
tool-choice-ctrl = Ctrl
tool-choice-shift = Shift
tool-choice-ctrl-shift = Ctrl+Shift
tool-choice-none = None
tool-choice-rule = Rule
tool-choice-line = Line
tool-choice-arc = Arc
tool-choice-circle = Circle
tool-choice-rect = Rectangle
tool-choice-polygon = Polygon
tool-choice-bezier = Bézier
tool-choice-graphic = Graphic
tool-choice-zone = Zone
tool-choice-rule-area = Rule Area
tool-choice-point = Point
tool-choice-object = Object
tool-choice-off = Off
tool-choice-low = Low
tool-choice-medium = Medium
tool-choice-high = High

# Tool status hint parts (T2.601)
tool-hint-click-to-add-a-corner = Click to add a corner
tool-hint-v-via = V via
tool-hint-posture = / posture
tool-hint-w-mode = W mode
tool-hint-u-undo = U undo
tool-hint-enter-finish = Enter finish
tool-hint-esc-cancel = Esc cancel
# Tool hint while moving: the components the moved one overlaps
tool-hint-collides-with = Collides with { $refs }
tool-hint-esc-exit = Esc exit
tool-hint-click-a-die-pad = Click a die pad
tool-hint-click-a-bond-finger-pad = Click a bond-finger pad
tool-hint-die-pad-has-no-net = Die pad has no net
tool-hint-pick-a-bond-finger-pad = Pick a bond-finger pad
tool-hint-pick-a-pad-other-than-the-die-pad = Pick a pad other than the die pad
tool-hint-these-pads-are-already-bonded = These pads are already bonded
tool-hint-wire-diameter-must-be-positive = Wire diameter must be positive
tool-hint-invalid-loop-profile = Invalid loop profile
tool-hint-bond-pad-no-net = Wire bond needs net { $need }, pad has no net
tool-hint-bond-wrong-net = Wire bond needs net { $need }, pad is on { $found }
tool-opt-bond-diameter = Diameter
tool-opt-bond-material = Material
tool-opt-bond-loop = Loop profile
tool-hint-drag-or-click-a-path = Drag or click a path
tool-hint-release-to-route = Release to route
tool-hint-click-the-next-point = Click the next point
tool-hint-sketch-at-least-two-points = Sketch at least two points
tool-hint-select-pads-or-start-on-a-pad = Select pads or start on a pad
tool-hint-tolerance-must-be-positive = Tolerance must be positive
tool-opt-sketch-tolerance = Tolerance
tool-opt-sketch-connections = Connections
tool-hint-click-a-pad-via-track-end-or-ratsnest-line-to-start-routing = Click a pad, via, track end, or ratsnest line to start routing
tool-hint-click-a-pad-of-a-pair-to-route-one-leg = Click a pad of a pair to route one leg
tool-hint-drag-to-position = Drag to position
tool-hint-ctrl-free-angle = ctrl free-angle
tool-hint-shift-free-angle = shift free-angle
tool-hint-shift-one-leg = shift one leg
tool-hint-alt-free-angle = alt free-angle
tool-hint-ctrl-shift-free-angle = ctrl+shift free-angle
tool-hint-click-and-drag-a-track-segment-corner-or-via = Click and drag a track segment, corner, or via
tool-hint-cancelled = Cancelled
tool-hint-move-selection = Move selection
tool-hint-move-to-target-and-click-to-place = Move to target and click to place
tool-hint-pick-anchor-point = Pick anchor point
tool-hint-move-click-or-drag-selection = Move: click or drag selection
tool-hint-a-pick-anchor = A pick anchor
tool-hint-click-to-place = click to place
tool-hint-click-start-point = Click start point
tool-hint-click-end-point = Click end point
tool-hint-backspace-undo = Backspace undo
tool-hint-click-arc-start-point = Click arc start point
tool-hint-click-point-on-arc = Click point on arc
tool-hint-click-arc-end-point = Click arc end point
tool-hint-click-circle-center = Click circle center
tool-hint-click-circle-radius-point = Click circle radius point
tool-hint-click-first-corner = Click first corner
tool-hint-click-opposite-corner = Click opposite corner
tool-hint-click-first-vertex = Click first vertex
tool-hint-click-next-vertex = Click next vertex
tool-hint-click-first-control-point = Click first control point
tool-hint-click-second-control-point = Click second control point
tool-hint-drag-to-move = Drag to move
tool-hint-drag-selection-rectangle = Drag selection rectangle
tool-hint-drag-to-move-component = Drag to move component
tool-hint-placement-mode-click-and-drag-component = Placement mode: click and drag component
tool-hint-click-start = Click start
tool-hint-click-corner = Click corner
tool-hint-backspace-back = Backspace back
tool-hint-enter-confirm = Enter confirm
tool-hint-esc-clear = Esc clear
tool-hint-click-second-point = Click second point
tool-hint-measure-click-first-point = Measure: click first point
tool-hint-measure-click-second-object = Measure: click second object
tool-hint-measure-click-first-object = Measure: click first object

# Preferences pages and Display settings (T2.601)
prefs-page-selection = Selection
prefs-page-editor = Editor
prefs-page-view = View
prefs-page-interface = Interface
prefs-page-input = Input
prefs-page-session = Session
prefs-page-updates = Updates
prefs-page-data-collection = Data Collection
prefs-page-packages = Packages
prefs-page-part-providers = Part Providers
prefs-page-help = Help
prefs-page-libraries = Libraries
pref-display-canvas-scale-title = Canvas scale:
pref-display-icon-scale-title = Icon scale:
pref-display-font-scale-title = Font scale:
pref-display-labels-track-nets-title = Track net names:
pref-display-labels-pad-nets-title = Pad net names:
pref-display-labels-via-nets-title = Via net names:
pref-display-labels-pad-numbers-title = Pad numbers:
pref-display-labels-via-spans-title = Via layer spans:
pref-display-console-short-names-title = Short command names in Console:
pref-display-antialiasing-title = Canvas antialiasing:
pref-display-antialiasing-opt-off = Off
pref-display-antialiasing-opt-fast = Fast
pref-display-antialiasing-opt-high = High
pref-display-cursor-readout-title = Cursor readout overlay:

# Violation marker status (T2.601)
violation-marker-status = { $label }
violation-marker-status-detail = { $label } · { $detail }
pref-display-clearance-outlines-title = Clearance outlines:
pref-display-clearance-outlines-opt-never = Never
pref-display-clearance-outlines-opt-while-routing = While Routing
pref-display-clearance-outlines-opt-while-routing-and-editing = While Routing and Editing
pref-display-clearance-outlines-opt-always = Always
pref-display-cursor-crosshair-style-title = Crosshair cursor style:
pref-display-cursor-crosshair-style-opt-small = Small
pref-display-cursor-crosshair-style-opt-full = Full
pref-display-cursor-crosshair-style-opt-45-deg = 45°
pref-display-cursor-always-visible-title = Always show crosshair:
pref-display-grid-style-title = Grid display style:
pref-display-grid-style-opt-dots = Dots
pref-display-grid-style-opt-lines = Lines
pref-display-grid-style-opt-crosses = Crosses
pref-display-grid-thickness-px-title = Grid thickness (px):
pref-display-grid-min-spacing-px-title = Minimum grid spacing (px):
pref-display-hover-highlight-title = Hover pre-highlight:
pref-display-hover-mode-title = Hover pre-highlight mode:
pref-display-hover-mode-opt-object = Object
pref-display-hover-mode-opt-net = Net
pref-display-hover-card-title = Hover info card:
pref-session-reopen-files-title = Reopen previous session files:
pref-session-restore-view-title = Restore view and layer state:
pref-display-polar-coords-title = Polar coordinate readout:
pref-view-zoom-on-list-selection-title = Zoom to panel selection:
pref-editor-angle-mode-placement-title = Placement angle constraint:
pref-editor-angle-mode-graphics-title = Graphics angle constraint:
pref-editor-autosave-history-title = Autosave versions to history:
pref-editor-autosave-history-interval-secs-title = Autosave history interval (seconds):
pref-drc-always-refill-zones-title = Always refill zones before DRC:
pref-ui-toolbar-layout-title = Toolbar layout:
pref-ui-menu-layout-title = Menu layout:
pref-input-gesture-enabled-title = Enable mouse stroke gestures:
pref-input-gesture-button-title = Stroke gesture button:
pref-editor-snap-guide-distance-nm-title = Guide snap distance (nm):
pref-editor-layer-cycle-skip-hidden-title = Skip hidden layers when cycling:
pref-editor-y-axis-direction-title = Y-axis direction:
pref-editor-readout-origin-title = Coordinate readout origin:
pref-editor-rotation-step-placement-title = Placement rotation increment (udeg):
pref-editor-rotation-step-graphics-title = Graphics rotation increment (udeg):
pref-select-locked-selectable-title = Select locked objects:
pref-select-filter-types-title = Selection filter object types:
pref-select-filter-side-title = Selection filter side:
pref-select-filter-side-opt-all = All
pref-select-filter-side-opt-front = Front
pref-select-filter-side-opt-back = Back
pref-select-filter-layer-title = Selection filter layer:
pref-select-filter-locked-title = Selection filter locked state:
pref-select-filter-locked-opt-all = All
pref-select-filter-locked-opt-unlocked = Unlocked
pref-select-filter-locked-opt-locked = Locked
pref-editor-snap-suspend-grid-modifier-title = Suspend grid snap modifier:
pref-editor-snap-suspend-grid-modifier-opt-alt = Alt
pref-editor-snap-suspend-grid-modifier-opt-ctrl = Ctrl
pref-editor-snap-suspend-grid-modifier-opt-shift = Shift
pref-editor-snap-suspend-grid-modifier-opt-ctrl-shift = Ctrl+Shift
pref-editor-snap-suspend-grid-modifier-opt-none = None
pref-editor-snap-grid-enabled-title = Enable grid snapping:
pref-editor-snap-align-enabled-title = Enable alignment guides:
pref-editor-snap-align-distance-nm-title = Alignment guide snap distance (nm):
pref-editor-snap-alignment-guides-enabled-title = Enable dynamic alignment guides:
pref-editor-snap-alignment-guide-tolerance-nm-title = Alignment guide tolerance (nm):
pref-editor-snap-alignment-guide-range-nm-title = Alignment guide fallback range (nm):
pref-editor-snap-alignment-guide-scope-title = Alignment guide layer scope:
pref-editor-snap-alignment-guide-scope-opt-all-layers = All Layers
pref-editor-snap-alignment-guide-scope-opt-active-layer = Active Layer
pref-editor-snap-alignment-guide-scope-opt-off = Off
pref-editor-snap-alignment-guide-suspend-modifier-title = Suspend alignment guide modifier:
pref-editor-snap-alignment-guide-suspend-modifier-opt-alt = Alt
pref-editor-snap-alignment-guide-suspend-modifier-opt-ctrl = Ctrl
pref-editor-snap-alignment-guide-suspend-modifier-opt-shift = Shift
pref-editor-snap-alignment-guide-suspend-modifier-opt-ctrl-shift = Ctrl+Shift
pref-editor-snap-alignment-guide-suspend-modifier-opt-none = None
pref-editor-snap-object-scope-title = Object snap layer scope:
pref-editor-snap-object-scope-opt-all-layers = All Layers
pref-editor-snap-object-scope-opt-active-layer = Active Layer
pref-editor-snap-object-scope-opt-off = Off
pref-editor-snap-object-distance-nm-title = Object snap distance (nm):
pref-editor-snap-suspend-object-modifier-title = Suspend object snap modifier:
pref-editor-snap-suspend-object-modifier-opt-alt = Alt
pref-editor-snap-suspend-object-modifier-opt-ctrl = Ctrl
pref-editor-snap-suspend-object-modifier-opt-shift = Shift
pref-editor-snap-suspend-object-modifier-opt-ctrl-shift = Ctrl+Shift
pref-editor-snap-suspend-object-modifier-opt-none = None
pref-select-left-drag-mode-title = Left-drag mode:
pref-select-left-drag-mode-opt-rectangle = Rectangle
pref-select-left-drag-mode-opt-move = Move
pref-select-drag-unselected-title = Drag unselected objects:
pref-input-touchpad-pan-title = Touchpad two-finger pan:
pref-input-touchpad-pinch-zoom-title = Touchpad pinch zoom:
pref-input-touchpad-pan-speed-title = Touchpad pan speed:
pref-input-touchpad-pinch-speed-title = Touchpad pinch zoom speed:
pref-input-touchpad-reverse-pan-title = Reverse touchpad pan direction:
pref-view-autopan-enabled-title = Auto-pan at window edge:
pref-view-autopan-speed-title = Auto-pan speed:
pref-view-zoom-fit-margin-title = Zoom-to-fit margin:
pref-view-pan-drag-button-title = Pan drag button:
pref-view-pan-step-fraction-title = Pan step fraction:
pref-view-wheel-pan-vertical-modifier-title = Vertical wheel pan modifier:
pref-view-wheel-pan-horizontal-modifier-title = Horizontal wheel pan modifier:
pref-view-wheel-pan-reverse-title = Reverse wheel pan direction:
pref-view-zoom-speed-title = Zoom speed:
pref-view-zoom-acceleration-title = Zoom acceleration:
pref-view-zoom-reverse-scroll-title = Reverse zoom scroll direction:
pref-editor-snap-pad-centers-title = Snap to pad centres:
pref-editor-snap-component-origins-title = Snap to component origins:
pref-editor-snap-track-ends-title = Snap to track ends:
pref-editor-snap-track-midpoints-title = Snap to track midpoints:
pref-editor-snap-line-ends-title = Snap to line ends:
pref-editor-snap-line-midpoints-title = Snap to line midpoints:
pref-editor-snap-arc-centers-title = Snap to arc and circle centres:
pref-editor-snap-graphic-points-title = Snap to graphic points:
pref-editor-snap-intersections-title = Snap to intersections:
pref-select-modifier-add-title = Add to selection modifier:
pref-select-modifier-remove-title = Remove from selection modifier:
pref-select-modifier-toggle-title = Toggle selection modifier:
pref-gpu-compute-title = GPU compute:
pref-gpu-compute-opt-auto = Auto
pref-gpu-compute-opt-on = On
pref-gpu-compute-opt-off = Off
pref-gpu-render-adapter-title = Render adapter:
pref-gpu-compute-adapters-title = Compute adapters:
pref-updates-notify-title = Notify about new releases:
pref-updates-notify-plugins-title = Notify about plugin updates:
pref-updates-include-prereleases-title = Include pre-releases:
pref-usage-send-title = Send anonymous usage data:
pref-usage-endpoint-title = Usage data address:
pref-packages-repositories-title = Package repositories:
pref-parts-providers-title = Part providers:
pref-help-docs-root-title = Documentation folder:
pref-library-recent-footprints-title = Recently used footprints:

# Object list fallback item label (T2.603)
object-list-item-label = { $kind } { $id }

# Built-in DRC rule display titles (T2.603)
drc-rule-via-dangling = via is not connected or connected on only one layer
drc-rule-track-dangling = track has unconnected end
drc-rule-footprint-missing-courtyard = footprint has no courtyard
drc-rule-footprint-malformed-courtyard = footprint courtyard is not a simple closed outline
drc-rule-footprint-shorting-pads = footprint shorts pads with different numbers
drc-rule-footprint-drill-larger-than-pad = drill is larger than its pad
drc-rule-footprint-pad-without-hole = through-hole pad has no hole
drc-rule-footprint-missing-mask = footprint SMD pad has no mask opening
drc-rule-footprint-missing-paste = footprint SMD pad has no paste
drc-rule-footprint-smd-on-inner-layer = SMD pad on an inner layer
drc-rule-footprint-silk-over-pad = silkscreen over a pad or mask opening
drc-rule-footprint-invalid-net-tie = invalid net-tie pad group
drc-rule-footprint-attribute-mismatch = footprint attribute does not match its pads

# Constraints panel (T3.038)
panel-constraints-title = Constraints
panel-constraints-no-board = Open a board to edit constraints.
constraints-panel-loading = Computing constraints…
constraints-tab-nets = Nets
constraints-tab-classes = Net Classes
constraints-tab-pairs = Differential Pairs
constraints-tab-groups = Groups
constraints-col-net = Net
constraints-col-class = Class
constraints-col-patterns = Patterns
constraints-col-pair = Pair
constraints-col-pair-nets = Nets
constraints-col-group = Group
constraints-col-members = Members
constraints-col-width = Width
constraints-col-clearance = Clearance
constraints-col-via = Via
constraints-col-length-min = Length Min
constraints-col-length-max = Length Max
constraints-col-pair-gap = Pair Gap
constraints-col-impedance = Impedance
constraints-empty-nets = No nets on this board.
constraints-empty-classes = No net classes defined.
constraints-empty-pairs = No differential pairs defined.
constraints-empty-groups = No net groups defined.
constraints-commit-set = Set constraint
constraints-commit-clear = Clear constraint
constraints-batch-disconnected = Failed to apply constraint update.
# Placement density and congestion overlay (T3.025)
density-legend-placement = Placement density
density-legend-congestion = Connection congestion
density-legend-low = Low (dotted)
density-legend-medium = Medium (dashed)
density-legend-high = High (solid)

# Model Paths panel (T4.034)
panel-model-paths-title = Model Paths
panel-model-paths-no-board = Open a board to view its 3D model paths.
model-paths-loading = Checking model files…
model-paths-empty = No footprint on this board has a 3D model.
model-paths-col-reference = Reference
model-paths-col-status = Status
model-paths-col-path = Model path
model-paths-found = Found
model-paths-embedded = Embedded
model-paths-missing = Missing
model-paths-unresolved = Undefined variable

# Unplaced Components panel (T3.026)
panel-unplaced-title = Unplaced Components
panel-unplaced-no-board = Open a board to view unplaced components.
unplaced-loading = Scanning unplaced components…
unplaced-empty = All components are placed.
unplaced-col-reference = Reference
unplaced-col-value = Value
unplaced-col-footprint = Footprint
unplaced-col-sheet = Sheet

## Library browser (T4.033)
panel-library-browser-title = Library Browser
library-col-part = Part
library-col-value = Value
library-loading = Loading libraries…
library-empty-no-libraries = No footprint libraries. Run lib.table_add, then Reload Libraries.
library-empty-no-parts = The libraries hold no footprints.
library-empty-no-match = No parts match. Change or remove a filter.
library-filter-parameter = Filter parameter
library-filter-parameter-none = Parameter
library-filter-operator = Filter operator
library-filter-value = Filter value
library-filter-value-hint = 100 nF
library-filter-not-number = Enter a number with an optional unit, such as 100 nF.
library-filter-remove = Remove
library-filter-add = Add Filter
library-reload = Reload Libraries
library-problems = Library items not read: { $count }

# Libraries panel (T3.139)
panel-libraries-title = Libraries
libraries-search = Search footprints
libraries-regex = Regular expression
libraries-regex-invalid = Not a valid regular expression.
libraries-library-label = Library:
libraries-library-filter = Library filter
libraries-all = All libraries
libraries-pads-label = Pads:
libraries-pads = Pad count
libraries-pads-hint = 8 or 4-8
libraries-pads-invalid = Enter a pad count such as 8 or 4-8.
libraries-filters-label = Filters:
libraries-filters = Footprint filters
libraries-filters-hint = R_* C_*
libraries-from-selection = From Selection
libraries-no-filters = Select a component with footprint filters.
libraries-tree = Footprint libraries
libraries-favourites = Favourites
libraries-recent = Recent
libraries-row-library = Library { $name }
libraries-row-favourite = Favourite library { $name }
libraries-row-recent = Recent footprint { $id }
libraries-unavailable = { $name } (not available)
libraries-no-favourites = No favourites. Run lib.pin.
libraries-no-recent = Footprints you place appear here.
libraries-pin = Pin to Favourites
libraries-unpin = Unpin from Favourites
libraries-loading = Loading libraries…
libraries-indexing = Indexing libraries
libraries-empty = No footprint libraries. Run lib.table_add to add one.
libraries-no-match = No footprints match the search and filters.
libraries-found = Footprints found: { $count }
libraries-problems = Library items not read: { $count }
libraries-select = Select a footprint to preview it.
libraries-tab-2d = 2D
libraries-tab-3d = 3D
libraries-no-3d = The 3D preview is not available yet.
libraries-preview = Footprint preview of { $id }
libraries-preview-drawing = Drawing the preview…
libraries-preview-no-gpu = No preview: there is no graphics device to draw it.
libraries-preview-failed = No preview: { $reason }
libraries-meta-description = Description: { $value }
libraries-meta-keywords = Keywords: { $value }
libraries-meta-pads = Pads: { $count }
libraries-meta-attributes = Attributes: { $value }
libraries-meta-library = Library: { $value }
libraries-meta-path = Path: { $value }

# Update Footprints from Library dialog (T3.155)
dialog-fpupdate-title = Update Footprints from Library
dialog-fpupdate-scope-label = Scope:
dialog-fpupdate-scope-all = All footprints
dialog-fpupdate-scope-selection = Selected footprints
dialog-fpupdate-scope-reference = By reference
dialog-fpupdate-scope-value = By value
dialog-fpupdate-scope-library = By library identifier
dialog-fpupdate-match-label = Match:
dialog-fpupdate-keep-label = Keep:
dialog-fpupdate-keep-positions = Text positions
dialog-fpupdate-keep-content = Text content
dialog-fpupdate-keep-effects = Text effects and layers
dialog-fpupdate-keep-fabrication = Fabrication attributes
dialog-fpupdate-keep-overrides = Clearance and other local overrides
dialog-fpupdate-keep-models = 3D models
dialog-fpupdate-remove-label = Remove:
dialog-fpupdate-remove-missing = Items that the library footprint does not have
dialog-fpupdate-col-reference = Reference
dialog-fpupdate-col-library = Library item
dialog-fpupdate-col-item = Item
dialog-fpupdate-col-property = Property
dialog-fpupdate-col-current = Now
dialog-fpupdate-col-new = After update
dialog-fpupdate-empty = No footprint differs from its library.
dialog-fpupdate-computing = Comparing with the library...
dialog-fpupdate-count = { $count ->
    [one] 1 footprint to update
   *[other] { $count } footprints to update
}
dialog-fpupdate-truncated = { $count ->
    [one] 1 more difference is not listed. The update covers every footprint counted below.
   *[other] { $count } more differences are not listed. The update covers every footprint counted below.
}
dialog-fpupdate-action = Update Footprints
dialog-fpupdate-close = Close

# Update Matching Footprints dialog (T3.183)
dialog-fpglobal-title = Update Matching Footprints
dialog-fpglobal-reference-label = Reference:
dialog-fpglobal-value-label = Value:
dialog-fpglobal-library-label = Library identifier:
dialog-fpglobal-name-label = Footprint name:
dialog-fpglobal-side-label = Side:
dialog-fpglobal-side-both = Both sides
dialog-fpglobal-side-front = Front
dialog-fpglobal-side-back = Back
dialog-fpglobal-selected-label = Selection:
dialog-fpglobal-selected = Selected footprints only
dialog-fpglobal-change-label = Change to:
dialog-fpglobal-change-hint = Each footprint's own library item
dialog-fpglobal-col-value = Value
dialog-fpglobal-col-side = Side
dialog-fpglobal-empty = No component matches the filter.
dialog-fpglobal-action-change = Change Footprints
dialog-fpglobal-matching = { $count ->
    [one] 1 matching component
   *[other] { $count } matching components
}
dialog-fpglobal-to-change = { $count ->
    [one] 1 footprint to change
   *[other] { $count } footprints to change
}
dialog-fpglobal-truncated = { $count ->
    [one] 1 more component is not listed. The change covers every matching component.
   *[other] { $count } more components are not listed. The change covers every matching component.
}

# Clean Up Tracks and Vias dialog (T3.015)
dialog-cleanup-title = Clean Up Routing
dialog-cleanup-scope-label = Scope:
dialog-cleanup-scope-board = Entire Board
dialog-cleanup-scope-net = Net
dialog-cleanup-scope-net-class = Net Class
dialog-cleanup-scope-layer = Layer
dialog-cleanup-scope-selection = Selection
dialog-cleanup-target-label = Target:
dialog-cleanup-opt-single-layer-vias = Single-layer vias
dialog-cleanup-opt-dangling-tracks = Dangling tracks
dialog-cleanup-opt-tracks-inside-pads = Tracks inside pads
dialog-cleanup-opt-duplicates = Duplicate and zero-length segments
dialog-cleanup-opt-collinear = Merge collinear segments
dialog-cleanup-opt-shorts = Shorting tracks
dialog-cleanup-col-item = Item
dialog-cleanup-col-reason = Reason
dialog-cleanup-col-net = Net
dialog-cleanup-col-layer = Layer
dialog-cleanup-empty = No redundant tracks or vias found.
dialog-cleanup-action = Clean Up
dialog-cleanup-close = Close
dialog-cleanup-count = { $count ->
    [one] 1 item to clean up
   *[other] { $count } items to clean up
}
dialog-cleanup-computing = Computing preview…
dialog-cleanup-reason-single-layer-via = Single-layer via
dialog-cleanup-reason-dangling-track = Dangling track
dialog-cleanup-reason-track-inside-pad = Track inside pad
dialog-cleanup-reason-duplicate-segment = Duplicate segment
dialog-cleanup-reason-zero-length-segment = Zero-length segment
dialog-cleanup-reason-collinear-merge = Collinear merge
dialog-cleanup-reason-shorting-nets = Shorting nets
dialog-cleanup-item-track = Track ({ $x1 }, { $y1 }) -> ({ $x2 }, { $y2 })
dialog-cleanup-item-via = Via at ({ $x }, { $y })

## Import Board dialog and report (T4.084)
cmd-import-board-title = Import Board…
dialog-import-board-title = Import Board
import-file-label = File to import:
import-read-layers = Read Layers
import-reading = Reading the file…
import-read-failed = The file could not be read.
import-format = Format: { $format }
import-filter-label = Filter layers
import-column-foreign = Foreign Layer
import-column-objects = Objects
import-column-native = Native Layer
import-native-for = Native layer for { $layer }: { $native }
import-drop-layer = Drop layer
import-no-layers = No layers to map in this file.
import-mapping-loaded = Applied the saved layer mapping.
import-mapping-partial = Applied the saved layer mapping. Ignored entries that match no layer: { $count }.
import-mapping-saved = Saved the layer mapping to { $file }
import-replaces-unsaved = Importing replaces the open board and its unsaved changes.
import-save-mapping = Save Mapping
import-confirm = Import
import-cancel = Cancel
panel-import-report = Import Report
import-report-clean = Nothing was dropped or approximated.
import-report-empty = No import report. Run Import Board to make one.
import-report-kind = Kind
import-report-item = Item
import-report-location = Location
import-report-reason = Reason
import-report-summary = Imported objects: { $objects }. Imported rules: { $rules }. Dropped or approximated: { $losses }.
import-kind-dropped-object = Dropped object
import-kind-approximated-object = Approximated object
import-kind-dropped-rule = Dropped rule
import-kind-approximated-rule = Approximated rule

## Manual mapping for layout reuse (T3.083)
reuse-mapping-reading = Reading components…
reuse-mapping-failed = The components could not be read: { $reason }
reuse-mapping-unmatched = Components without a target: { $count }
reuse-mapping-filter = Filter components
reuse-mapping-column-source = Source
reuse-mapping-column-value = Value
reuse-mapping-column-footprint = Footprint
reuse-mapping-column-target = Target
reuse-mapping-column-target-value = Target Value
reuse-mapping-column-target-footprint = Target Footprint
reuse-mapping-column-set = Target Set
reuse-mapping-unmapped = Not mapped
reuse-mapping-choice = { $reference }, { $value }
reuse-mapping-target-for = Target for { $source }: { $target }
reuse-mapping-empty = There are no components to map.
reuse-mapping-no-match = No components match the filter.
reuse-mapping-refused-shared = { $target } is already mapped to { $source }.
reuse-mapping-refused-footprint = { $source } and { $target } have different footprints.
reuse-mapping-refused-split = Net { $net } would be split over { $nets }.
reuse-mapping-refused-merged = Nets { $nets } would be merged into { $net }.
reuse-mapping-incomplete = Choose a target for every component.
reuse-mapping-cancel = Cancel
## First-run tour (T5.008)

# Title of a first-run tour step
tour-pan-title = Pan the Board
# Text of the first-run tour step "Pan the Board"
tour-pan-text = Drag with the middle mouse button to move around the board. The arrow keys pan too.

# Title of a first-run tour step
tour-zoom-title = Zoom the Board
# Text of the first-run tour step "Zoom the Board"
tour-zoom-text = Turn the mouse wheel to zoom about the pointer. Zoom to Fit Board shows the whole board again.

# Title of a first-run tour step
tour-palette-title = Command Palette
# Text of the first-run tour step "Command Palette"
tour-palette-text = Press Ctrl+Shift+P to search every command by name. Choose a result to run it.

# Title of a first-run tour step
tour-properties-title = Properties
# Text of the first-run tour step "Properties"
tour-properties-text = This panel shows the properties of the selection. With nothing selected, it shows the board.

# Title of a first-run tour step
tour-layers-title = Layers
# Text of the first-run tour step "Layers"
tour-layers-text = Choose the active layer here. You can also show, hide and colour each layer.

# Title of a first-run tour step
tour-objects-title = Object List
# Text of the first-run tour step "Object List"
tour-objects-text = This table lists the selected or filtered objects. You can change many of its values here.

# Title of a first-run tour step
tour-nets-title = Nets
# Text of the first-run tour step "Nets"
tour-nets-text = This table lists the nets of the board. Use it to find a net and see its length.

# Title of a first-run tour step
tour-select-filter-title = Selection Filter
# Text of the first-run tour step "Selection Filter"
tour-select-filter-text = Choose which types of object a click can select. Clear a type to leave those objects alone.

# Title of a first-run tour step
tour-console-title = Console
# Text of the first-run tour step "Console"
tour-console-text = Every command you run is shown here as tl text. Command output and messages appear here too.

# Title of a first-run tour step
tour-violations-title = Violations
# Text of the first-run tour step "Violations"
tour-violations-text = DRC results are listed here by rule. Choose a violation to see it on the board.

# Title of a first-run tour step
tour-history-title = History
# Text of the first-run tour step "History"
tour-history-text = This panel lists your changes to the board. Go back to any of them from the list.

panel-analysis-title = Analysis
analysis-choose = Analysis
analysis-run = Run
analysis-show-overlay = Show Overlay
analysis-cancel = Cancel
analysis-param-label = { $name } ({ $unit })
analysis-param-spaces = { $name } must not contain spaces.
analysis-progress = Running analysis
analysis-stale = Stale: the board changed since this ran.
analysis-none = No analyses are available.
analysis-empty-not-run = No results. Run the analysis to fill this table.
analysis-empty-found-none = The analysis found nothing to report.
analysis-legend-stale = Stale: the board changed
analysis-legend-truncated = Showing { $shown } of { $total } items
analysis-title-decoupling = Decoupling
analysis-title-quality = Route quality
analysis-decoupling-components = Components
analysis-decoupling-components-help = Reference patterns, comma-separated, of the parts whose power pins are analysed; empty for all.
analysis-decoupling-prefix = Capacitor prefix
analysis-decoupling-prefix-help = Reference prefixes, comma-separated, of capacitors: a prefix followed by a number.
analysis-decoupling-class = Capacitor class
analysis-decoupling-class-help = Component classes, comma-separated, whose parts are capacitors too.
analysis-decoupling-grounds = Ground nets
analysis-decoupling-grounds-help = Patterns, comma-separated, of the ground nets; empty for names holding GND, starting VSS or equal to 0V.
analysis-decoupling-distance = Max distance
analysis-decoupling-distance-help = A power pin with no capacitor within this distance is listed as lacking one.
analysis-quality-manhattan = Right angles only
analysis-quality-manhattan-help = Measure the shortest length with right angles only, not with 45 degree runs.
analysis-quality-detour = Detour, grade { $grade }
analysis-quality-detour-help = Largest routed length over shortest length graded { $grade }.
analysis-quality-via = Excess vias, grade { $grade }
analysis-quality-via-help = Most vias beyond those needed graded { $grade }.
analysis-quality-segment = Segments, grade { $grade }
analysis-quality-segment-help = Largest segment count over segments needed graded { $grade }.
analysis-quality-phase = Phase mismatch, grade { $grade }
analysis-quality-phase-help = Largest differential pair length mismatch along the route graded { $grade }.

# Padstack Editor panel (T3.149)
panel-padstack-editor-title = Padstack Editor
padstack-editor-library = Library:
padstack-editor-open = Open padstack:
padstack-editor-choose = Choose
padstack-editor-scope-project = Project
padstack-editor-scope-global = Global
btn-padstack-new-pad = New Pad
btn-padstack-new-via = New Via
btn-padstack-save = Save
btn-padstack-save-as = Save As
padstack-editor-empty = No padstack open. Use New Pad, New Via or Open.
padstack-editor-name-needed = Enter a name before saving.
padstack-editor-name-unused = The name '{ $name }' was not used. Use Save As to save under it.
padstack-editor-preview-layer = Preview layer:
padstack-editor-top-view = Top view of { $layer }
padstack-editor-cross-section = Cross-section
padstack-editor-bad-shape = Unknown shape '{ $shape }': use circle, rect, oval or roundrect.
padstack-editor-via-round = A via pad is round.
padstack-editor-positive = The size must be greater than zero.
padstack-editor-few-layers = The layer stack has too few copper layers for this via type.
padstack-editor-corner-range = The corner ratio is from 0 to 0.5.
padstack-editor-bad-angle = Enter an angle in degrees.
padstack-editor-bad-number = Enter a number.
padstack-editor-bad-machining = These measures give no counterbore or countersink.
padstack-editor-backdrill-size = A back-drill must be wider than the hole.
padstack-editor-section-identity = Identity
padstack-editor-section-geometry = Geometry
padstack-editor-section-drill = Drill
padstack-editor-section-mask = Mask and Paste
padstack-editor-section-post = Post-machining
padstack-editor-section-backdrill = Back-drill
padstack-editor-field-name = Name
padstack-editor-field-type = Pad type
padstack-editor-type-smd = Surface mount
padstack-editor-type-thru = Through hole
padstack-editor-type-npth = Unplated hole
padstack-editor-type-connect = Edge connector
padstack-editor-field-via-type = Via type
padstack-editor-via-through = Through
padstack-editor-via-blind = Blind
padstack-editor-via-buried = Buried
padstack-editor-via-micro = Micro
padstack-editor-via-stacked = Stacked micro
padstack-editor-via-staggered = Staggered micro
padstack-editor-field-start = Start layer
padstack-editor-field-end = End layer
padstack-editor-field-diameter = Pad diameter
padstack-editor-field-shape = Shape
padstack-editor-shape-circle = Circle
padstack-editor-shape-rect = Rectangle
padstack-editor-shape-oval = Oval
padstack-editor-shape-roundrect = Rounded rectangle
padstack-editor-field-width = Pad width
padstack-editor-field-height = Pad height
padstack-editor-field-corner = Corner ratio
padstack-editor-field-slot = Slot
padstack-editor-slot-none = None
padstack-editor-slot-oval = Oval
padstack-editor-slot-rect = Rectangle
padstack-editor-field-hole = Hole shape
padstack-editor-hole-round = Round
padstack-editor-hole-slot = Slot
padstack-editor-field-plated = Plated
padstack-editor-field-slot-length = Slot length
padstack-editor-field-slot-width = Slot width
padstack-editor-field-slot-height = Slot height
padstack-editor-field-rotation = Slot rotation
padstack-editor-field-drill = Hole diameter
padstack-editor-field-offset-x = Hole offset X
padstack-editor-field-offset-y = Hole offset Y
padstack-editor-field-tol-plus = Plus tolerance
padstack-editor-field-tol-minus = Minus tolerance
padstack-editor-field-mask = Mask expansion
padstack-editor-field-paste = Paste expansion
padstack-editor-field-paste-ratio = Paste ratio
padstack-editor-field-thermal-gap = Thermal gap
padstack-editor-field-spoke = Spoke width
padstack-editor-none = None
padstack-editor-counterbore = Counterbore
padstack-editor-countersink = Countersink
padstack-editor-field-pm-top = Top machining
padstack-editor-field-pm-bottom = Bottom machining
padstack-editor-field-pm-top-size = Top machining diameter
padstack-editor-field-pm-bottom-size = Bottom machining diameter
padstack-editor-field-pm-top-depth = Top machining depth
padstack-editor-field-pm-bottom-depth = Bottom machining depth
padstack-editor-field-pm-top-angle = Top countersink angle
padstack-editor-field-pm-bottom-angle = Bottom countersink angle
padstack-editor-to-layer = To layer
padstack-editor-to-stub = To stub length
padstack-editor-field-bd-top = Top back-drill
padstack-editor-field-bd-bottom = Bottom back-drill
padstack-editor-field-bd-top-size = Top back-drill diameter
padstack-editor-field-bd-bottom-size = Bottom back-drill diameter
padstack-editor-field-bd-top-layer = Top stop layer
padstack-editor-field-bd-bottom-layer = Bottom stop layer
padstack-editor-field-bd-top-stub = Top stub length
padstack-editor-field-bd-bottom-stub = Bottom stub length
padstack-editor-col-layer = Layer
padstack-editor-col-shape = Shape
padstack-editor-col-width = Width
padstack-editor-col-height = Height
padstack-editor-col-offset = Hole offset
padstack-editor-col-anti-pad = Anti-pad
padstack-editor-col-thermal = Thermal
padstack-editor-no-layers = No copper layers.
project-files-no-board = Open a board to list its project files.
project-files-loading = Reading project files…
project-files-empty = The project folder has no files.
project-files-no-repository = This project is not in a Git repository.
project-files-init = Initialise Git Repository
project-files-stage = Stage
project-files-unstage = Unstage
project-files-compare = Compare With Last Commit
project-files-unmodified = Unmodified
project-files-modified = Modified
project-files-staged = Staged
project-files-untracked = Untracked
project-files-ignored = Ignored
project-files-conflicted = Conflicted
project-files-tip-unmodified = The same as in the last commit.
project-files-tip-modified = Has changes that are not staged.
project-files-tip-staged = Changes are staged for the next commit.
project-files-tip-untracked = New, and not yet known to Git.
project-files-tip-ignored = Left out by a Git ignore rule.
project-files-tip-conflicted = A merge left conflicting changes.

## 3D board view (T4.088)
view3d-2d = 2D
view3d-top = Top
view3d-bottom = Bottom
view3d-front = Front
view3d-back = Back
view3d-left = Left
view3d-right = Right
view3d-isometric = Isometric
view3d-fit = Fit

## Project panel (T5.023)
panel-project-title = Project
project-panel-no-board = Open a board to see its project.
project-panel-loading = Reading the project…
project-panel-open = Open
project-panel-boards = Boards
project-panel-rules = Rules
project-panel-libraries = Libraries
project-panel-outputs = Outputs
project-panel-other = Other
project-panel-library = { $name } ({ $path })
project-panel-unsaved = Unsaved
project-panel-missing = Missing
project-panel-file-missing = { $file } is missing, so it cannot be opened. Restore the file, then try again.
project-panel-rules-other-board = { $file } belongs to another board. Open that board to see its rules.
project-panel-library-unlisted = { $file } is not in the project's library table, so all libraries are shown.
project-panel-open-failed = Could not open { $file }: { $error }
project-panel-compare-unavailable = Comparing boards is not available yet.

## Output Jobs panel (T4.144)
panel-output-jobs-title = Output Jobs
jobs-no-board = Open a board to see its output jobs.
jobs-loading = Reading output jobs…
jobs-none = No output jobs. Run job.new NAME to create one.
jobs-no-steps = { $job } has no steps. Run job.add_step to add one.
jobs-run-job = Run Job
jobs-run-step = Run Step
jobs-preview = Preview Step
jobs-open-folder = Open Folder
jobs-busy = A job is running.
jobs-no-enabled-step = No step of this job is enabled.
jobs-pick-step = Select a step first.
jobs-step-disabled = This step is disabled. Enable it in Properties.
jobs-preview-unavailable = Previewing outputs is not available yet.
jobs-no-folder = Nothing has been written yet. Run the job first.
jobs-open-failed = Could not open { $folder }: { $error }
jobs-col-step = Step
jobs-col-generator = Generator
jobs-col-variant = Variant
jobs-col-source = Source
jobs-col-destination = Destination
jobs-col-status = Status
jobs-col-fresh = Freshness
jobs-col-message = Message
jobs-status-running = Running
jobs-status-not-run = Not run
jobs-status-done = Succeeded
jobs-status-failed = Failed
jobs-status-disabled = Disabled
jobs-status-cancelled = Cancelled
jobs-fresh-none = Not generated
jobs-fresh-current = Up to date
jobs-fresh-stale = Out of date
jobs-fresh-changed = Changed
jobs-fresh-missing = Missing
jobs-fresh-unknown = Unknown
jobs-source-board = Board
jobs-source-panel = Panel
jobs-source-drawing = Drawing
jobs-variant-active = Active
jobs-variant-base = Base
jobs-enabled = Enabled
jobs-default = Default
jobs-yes = Yes
jobs-no = No
jobs-section-step = Step
jobs-section-settings = Settings
jobs-step-heading = Step { $step }: { $generator }
jobs-summary = { $total ->
    [one] { $done } of { $total } step succeeded
   *[other] { $done } of { $total } steps succeeded
}
jobs-summary-cancelled = Run cancelled. Nothing was written.
jobs-run-lost = The run ended without an answer.
jobs-notify-title = ticad output job
jobs-notify-done = Output job { $job } finished.
jobs-notify-failed = Output job { $job } failed.
