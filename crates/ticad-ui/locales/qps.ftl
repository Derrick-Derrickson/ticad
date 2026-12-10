## ticad UI pseudo-locale catalogue (T2.016, UIG-121: lengthened strings)

# Main window title
app-title = [ŧīċȧƌ ·····]

# Tab title for the main board canvas
pane-board = [Ɓǿȧřƌ ·····]

# Log message when serving the board over TCP
live-serving = [şḗřṽīƞɠ ŧħīş ƀǿȧřƌ ǿƞ 127.0.0.1:{ $port } ············]

# Log message when following a remote ticad serve instance
live-following = [ƒǿŀŀǿẇīƞɠ ŧīċȧƌ şḗřṽḗ :{ $port } ··········]

# Suffix showing how many additional reply lines were omitted
live-extra-lines = { $count ->
    [one]   (+1 ŀīƞḗ ···)
   *[other]   (+{ $count } ŀīƞḗş ···)
}

# Warning when remote ticad serve does not respond
live-serve-unanswered = [ŧīċȧƌ şḗřṽḗ ǿƞ ƥǿřŧ { $port } īş ƞǿŧ ȧƞşẇḗřīƞɠ ({ $error }); řḗŧřẏīƞɠ ················]

# Error when attached client fails to load board update
live-attach-load-failed = [[ȧŧŧȧċħḗƌ :{ $port }] ċǿŭŀƌ ƞǿŧ ŀǿȧƌ ŧħḗ ŭƥƌȧŧḗ: { $error } ················]

# Status when attached client receives board update
live-attach-updated = { $count ->
    [one] [[ȧŧŧȧċħḗƌ :{ $port }] ƀǿȧřƌ ŭƥƌȧŧḗƌ (1 ŭƞřǿŭŧḗƌ ƞḗŧ) ··············]
   *[other] [[ȧŧŧȧċħḗƌ :{ $port }] ƀǿȧřƌ ŭƥƌȧŧḗƌ ({ $count } ŭƞřǿŭŧḗƌ ƞḗŧş) ··············]
}

# Warning when reloading the externally modified board file fails
live-reload-failed = [Řḗŀǿȧƌ ǿƒ { $file } ƒȧīŀḗƌ: { $error } ·············]

# Message bar prompt when the open board file changes on disk (clean)
live-file-changed = [{ $file } ċħȧƞɠḗƌ ǿƞ ƌīşķ. ········]

# Message bar warning when the open board file changes on disk with unsaved local edits
live-file-changed-unsaved = [{ $file } ċħȧƞɠḗƌ ǿƞ ƌīşķ. Řḗŀǿȧƌīƞɠ ẇīŀŀ ƌīşċȧřƌ ẏǿŭř ŭƞşȧṽḗƌ ḗƌīŧş. ·······················]

# Action button on external file change message bar to reload from disk
live-action-reload = [Řḗŀǿȧƌ ··]

# Action button on external file change message bar to keep local in-memory edits
live-action-keep = [Ƙḗḗƥ Ḿẏ Ṽḗřşīǿƞ ·····]

# Message bar warning when saving after keeping local edits over an external disk change
live-save-overwrite-warning = [{ $file } ẇȧş ċħȧƞɠḗƌ ǿƞ ƌīşķ şīƞċḗ ẏǿŭ ǿƥḗƞḗƌ īŧ. Ǿṽḗřẇřīŧḗ ŧħḗ ƒīŀḗ ǿƞ ƌīşķ ẇīŧħ ẏǿŭř ṽḗřşīǿƞ? ······························]

# Action button to confirm overwriting the externally modified file
live-action-overwrite = [Ǿṽḗřẇřīŧḗ ···]

# Action button to cancel overwriting the externally modified file
live-action-cancel = [Ƈȧƞċḗŀ ··]

# Message bar warning when copper zone fills are out of date (REQ_UI_212)
notif-zones-stale = { $count ->
    [one] [1 ċǿƥƥḗř ẑǿƞḗ ƒīŀŀ īş ǿŭŧ ǿƒ ƌȧŧḗ. ·············]
   *[other] [{ $count } ċǿƥƥḗř ẑǿƞḗ ƒīŀŀş ȧřḗ ǿŭŧ ǿƒ ƌȧŧḗ. ··············]
}

# Action button on stale zone fills message bar to refill out-of-date zones
notif-action-refill = [Řḗƒīŀŀ ··]

# Permanent status bar indicator when watching the open board file (UIG-024)
status-live-watching = [Ẇȧŧċħīƞɠ { $file } ·····]

## Registry command titles and descriptions

cmd-ui-theme-title = [Şḗŧ ŬĪ ŧħḗḿḗ ·······]
cmd-ui-theme-desc = [Şḗŧ ŧħḗ ȧƥƥŀīċȧŧīǿƞ ċħřǿḿḗ ŧħḗḿḗ ŧǿ şẏşŧḗḿ, ŀīɠħŧ ǿř ƌȧřķ. ························]

cmd-ui-language-title = [Şḗŧ ŬĪ ŀȧƞɠŭȧɠḗ ·········]
cmd-ui-language-desc = [Şẇīŧċħ ŧħḗ ȧƥƥŀīċȧŧīǿƞ ŬĪ ŀȧƞɠŭȧɠḗ ẇīŧħǿŭŧ řḗşŧȧřŧīƞɠ. ······················]


## Item table widget

table-filter-hint = [Ƒīŀŧḗř… ····]
table-filter-clear = [Ƈŀḗȧř ƒīŀŧḗř ·····]
table-filter-clear-glyph = [× ··]
table-filter-empty = [Ńǿ řǿẇş ḿȧŧċħ "{ $query }". ·········]
table-empty-default = [Ńǿ īŧḗḿş ŧǿ ƌīşƥŀȧẏ. ·········]

## Status bar and message bar (T2.006)

# Cursor coordinates in the status bar
status-cursor = [Ẋ: { $x }  Ŷ: { $y } ····]

# Cursor coordinates placeholder in the status bar when cursor is outside the canvas
status-cursor-empty = [Ẋ: --  Ŷ: -- ····]

# Relative cursor delta and distance in the status bar
status-delta = [ƌẊ: { $dx }  ƌŶ: { $dy }  Ɗ: { $dist } ····]

# Relative cursor polar radius and angle in the status bar
status-delta-polar = [Ř: { $r }  ∠: { $angle } ····]

# Active snap grid spacing in the status bar
status-grid = [Ɠřīƌ: { $grid } ····]

# Status bar label when snap grid is hidden (toggled off or below minimum spacing)
status-grid-hidden = [Ɠřīƌ: { $grid } (ħīƌƌḗƞ) ····]

# Status bar label when snap grid is disabled
status-grid-off = [Ɠřīƌ: Ǿƒƒ ····]

# Default active tool or mode label in the status bar when no tool is active
status-mode-select = [Şḗŀḗċŧ ····]

# Number of unrouted nets shown in the status bar
status-unrouted = [Ŭƞřǿŭŧḗƌ: { $count } ·····]

# Status bar indicator when running with a software GPU renderer
status-software-renderer = [Şǿƒŧẇȧřḗ řḗƞƌḗřḗř ········]

# Button in the status bar to cancel a running background job
status-job-cancel = [Ƈȧƞċḗŀ ····]

# Status bar message when a long operation is cancelled
status-job-cancelled = [Ƈȧƞċḗŀŀḗƌ: { $title } ········]

# Indeterminate progress label shown on the canvas during board load
progress-loading = [Łǿȧƌīƞɠ… ·····]

# Label shown after Cancel is clicked while a job is stopping
progress-cancelling = [Ƈȧƞċḗŀŀīƞɠ… ·······]

# Active recovery journal size in bytes in the status bar
status-journal-b = [Ĵǿŭřƞȧŀ: { $size } Ɓ ·····]

# Active recovery journal size in kilobytes in the status bar
status-journal-kb = [Ĵǿŭřƞȧŀ: { $size } ƘƁ ·····]

# Active recovery journal size in megabytes in the status bar
status-journal-mb = [Ĵǿŭřƞȧŀ: { $size } ḾƁ ·····]

# Severity badge for an informational message bar
msg-badge-info = [Īƞƒǿ ···]

# Severity badge for a warning message bar
msg-badge-warning = [Ẇȧřƞīƞɠ ····]

# Severity badge for an error message bar
msg-badge-error = [Ḗřřǿř ···]

# Button to dismiss a non-modal message bar
msg-dismiss = [Ɗīşḿīşş ····]

## Shell regions and accessibility (T2.036)

region-menubar = [Mḗƞŭ ƀȧř ···]
region-toolbar = [Mȧīƞ ŧǿǿŀƀȧř ····]
region-tool-options = [Ŧǿǿŀ ǿƥŧīǿƞş ····]
region-toolbox = [Ŧǿǿŀƀǿẋ ···]
region-dock-area = [Ẇǿřķşƥȧċḗ ····]
region-bottom-dock = [Ɓǿŧŧǿḿ ƥȧƞḗŀş ····]
region-command-line = [Ƈǿḿḿȧƞƌ ŀīƞḗ ····]
region-status-bar = [Şŧȧŧŭş ƀȧř ····]
canvas-name = [Ɓǿȧřƌ ċȧƞṽȧş ····]
tool-select = [Şḗŀḗċŧ ···]
canvas-state = { $count ->
    [one] [Ŧǿǿŀ: { $tool }, 1 īŧḗḿ şḗŀḗċŧḗƌ ········]
   *[other] [Ŧǿǿŀ: { $tool }, { $count } īŧḗḿş şḗŀḗċŧḗƌ ········]
}

## Command palette (T2.033)

palette-search-hint = [Ŧẏƥḗ ȧ ċǿḿḿȧƞƌ ƞȧḿḗ, ķḗẏẇǿřƌ, ǿř ƌḗşċřīƥŧīǿƞ… ·······················]
palette-no-matches = [Ńǿ ḿȧŧċħīƞɠ ċǿḿḿȧƞƌş ··········]
palette-step-progress = [Şŧḗƥ { $current } / { $total } ······]
palette-param-required = [řḗɋŭīřḗƌ ····]
palette-param-optional = [ǿƥŧīǿƞȧŀ ····]
palette-param-header = [{ $name } ({ $ty }, { $req }) ·······]
palette-param-header-unit = [{ $name } ({ $ty }, { $unit }, { $req }) ·········]
palette-step-help = [Ŧȧƀ / Şħīƒŧ+Ŧȧƀ: şŧḗƥ ƥȧřȧḿḗŧḗřş · Ḗƞŧḗř: řŭƞ · Ḗşċ: ċȧƞċḗŀ ······························]
palette-disabled-reason = [Ḓīşȧƀŀḗƌ: { $reason } ·········]
palette-goto-no-matches = [Ńǿ ḿȧŧċħīƞɠ ŧȧřɠḗŧş ··········]
palette-goto-searching = [Şḗȧřċħīƞɠ… ·····]
palette-goto-kind-coord = [Ƈǿǿřƌ ···]
palette-goto-kind-ref = [Řḗƒ ·]
palette-goto-kind-net = [Ńḗŧ ·]
palette-goto-kind-pad = [Ƥȧƌ ·]
palette-goto-kind-marker = [Ḿȧřķḗř ···]

## Menus, toolbars, and context menus (T2.032)

menu-file = [Ƒīŀḗ ···]
menu-edit = [Ḗƌīŧ ···]
menu-view = [Ṽīḗẇ ···]
menu-place = [Ƥŀȧċḗ ···]
menu-route = [Řǿŭŧḗ ···]
menu-inspect = [Īƞşƥḗċŧ ····]
menu-tools = [Ŧǿǿŀş ···]
menu-settings = [Şḗŧŧīƞɠş ····]
menu-help = [Ħḗŀƥ ···]
menu-button-label = [Mḗƞŭ ▾ ···]
menu-button-name = [Mḗƞŭ ···]
menu-show-menubar = [Şħǿẇ Mḗƞŭƀȧř ······]
context-menu-empty = [Ńǿ ȧċŧīǿƞş ȧṽȧīŀȧƀŀḗ ··········]
tooltip-disabled-reason = [Ḓīşȧƀŀḗƌ: { $reason } ·········]
status-show-menubar-hint = [Mḗƞŭƀȧř ħīƌƌḗƞ (Ƈŧřŀ+M ǿř Mḗƞŭ ▾ → Şḗŧŧīƞɠş → Şħǿẇ Mḗƞŭƀȧř ŧǿ řḗşŧǿřḗ) ·······························]

## Latency debug overlay

latency-headline = { $count ->
    [one] [Ŀȧŧḗƞċẏ: ḿȧẋ { $max_ms } ḿş (1 ḗṽḗƞŧ) ················]
   *[other] [Ŀȧŧḗƞċẏ: ḿȧẋ { $max_ms } ḿş ({ $count } ḗṽḗƞŧş) ·················]
}
latency-histogram-axis = [1ŭş .. 5ḿş .. 33ḿş (ŀǿɠ2) ············]

## Panel dock/float/tab actions

menu-panels = [Ƥȧƞḗŀş ···]
menu-workspaces = [Ẇǿřķşƥȧƈḗş ·····]
workspace-reset-item = [Řḗşḗŧ Ẇǿřķşƥȧƈḗ ········]
panel-action-float = [Ƒŀǿȧŧ ···]
panel-action-hide = [Ħīƌḗ ···]
panel-action-dock-leading = [Ḓǿċķ Ŀḗȧƌīƞɠ ·····]
panel-action-dock-trailing = [Ḓǿċķ Ŧřȧīŀīƞɠ ······]
panel-action-dock-top = [Ḓǿċķ Ŧǿƥ ····]
panel-action-dock-bottom = [Ḓǿċķ Ɓǿŧŧǿḿ ·····]
panel-action-dock-center = [Ḓǿċķ Ƈḗƞŧḗř ·····]
panel-action-tab-with = [Ŧȧƀ Ẇīŧħ ····]
panel-actions-button = [⋯ ·]
panel-actions-label = [{ $panel } ȧƈŧīǿƞş ·······]

## Online DRC mode in status bar

status-drc-block = [ḒŘƇ: Ɓŀǿƈķ ·····]
status-drc-highlight = [ḒŘƇ: Ħīɠħŀīɠħŧ ·······]
status-drc-ignore = [ḒŘƇ: Īɠƞǿřḗ ······]

## Crash recovery message bar

recovery-restored-msg = [Řḗşŧǿřḗƌ { $count } ŭƞƈǿḿḿīŧŧḗƌ ƈħȧƞɠḗ(ş) ƒřǿḿ řḗƈǿṽḗřẏ ĵǿŭřƞȧŀ (ŭƥ ŧǿ { $time }). ······················]
recovery-restored-msg-notime = [Řḗşŧǿřḗƌ { $count } ŭƞƈǿḿḿīŧŧḗƌ ƈħȧƞɠḗ(ş) ƒřǿḿ řḗƈǿṽḗřẏ ĵǿŭřƞȧŀ. ·················]
recovery-action-compare = [Ƈǿḿƥȧřḗ Ẇīŧħ Şȧṽḗƌ Ɓǿȧřƌ ········]
recovery-action-discard = [Ḓīşƈȧřƌ Řḗƈǿṽḗřḗƌ Ƈħȧƞɠḗş ·········]
recovery-failed-msg = [Řḗƈǿṽḗřẏ ĵǿŭřƞȧŀ ȧŧ { $path } ƈǿŭŀƌ ƞǿŧ ƀḗ ȧƥƥŀīḗƌ ({ $reason }) ȧƞƌ ẇȧş ķḗƥŧ ŭƞŧǿŭƈħḗƌ. ···························]
recovery-compare-msg = [Ƈħȧƞɠḗş ṽş şȧṽḗƌ ƀǿȧřƌ: { $diff } ··········]
recovery-compare-failed = [Ƈǿŭŀƌ ƞǿŧ ƈǿḿƥȧřḗ ẇīŧħ şȧṽḗƌ ƀǿȧřƌ: { $reason } ···········]
recovery-discard-failed = [Ƈǿŭŀƌ ƞǿŧ ƌīşƈȧřƌ řḗƈǿṽḗřḗƌ ƈħȧƞɠḗş: { $reason } ···········]

## Netlist changes review panel (T2.552)

eco-panel-title = [Ńḗŧŀīşŧ Ƈħȧƞɠḗş ········]
eco-no-plan = [Ńǿ ƞḗŧŀīşŧ ċħȧƞɠḗş. Ŭşḗ Ƒīŀḗ > Ƥŀȧƞ ƞḗŧŀīşŧ ŭƥƌȧŧḗ ŧǿ řḗṽīḗẇ ŭƥƌȧŧḗş. ····································]
eco-empty-plan = [Ńǿ ċħȧƞɠḗş ƒǿŭƞƌ. Ŧħḗ ƀǿȧřƌ ḿȧŧċħḗş ŧħḗ ƞḗŧŀīşŧ. ························]
eco-col-include = [Īƞċŀŭƌḗ ····]
eco-col-kind = [Ƙīƞƌ ···]
eco-col-reference = [Řḗƒḗřḗƞċḗ ·····]
eco-col-what = [Ẇħȧŧ Ƈħȧƞɠḗş ·······]
eco-col-from = [Ƒřǿḿ ···]
eco-col-to = [Ŧǿ ··]
eco-opt-match-ref = [Ḿȧŧċħ ƀẏ řḗƒḗřḗƞċḗ ··········]
eco-opt-replace-fp = [Řḗƥŀȧċḗ ƒǿǿŧƥřīƞŧş ··········]
eco-opt-remove-extra = [Ɗḗŀḗŧḗ ḗẋŧřȧ ƒǿǿŧƥřīƞŧş ·············]
eco-opt-override-locks = [Ǿṽḗřřīƌḗ ŀǿċķş ········]
eco-opt-update-fields = [Ŭƥƌȧŧḗ ƒīḗŀƌş ········]
eco-opt-remove-extra-fields = [Řḗḿǿṽḗ ḗẋŧřȧ ƒīḗŀƌş ············]
eco-opt-transfer-groups = [Ŧřȧƞşƒḗř ɠřǿŭƥş ········]
eco-opt-apply-design-blocks = [Ąƥƥŀẏ ƌḗşīɠƞ ƀŀǿċķ ŀȧẏǿŭŧş ···············]
eco-btn-apply = [Ąƥƥŀẏ Ƈħȧƞɠḗş ········]
eco-btn-discard = [Ɗīşċȧřƌ ····]
eco-kind-add-footprint = [Ąƌƌ Ƒǿǿŧƥřīƞŧ ·······]
eco-kind-remove-footprint = [Řḗḿǿṽḗ Ƒǿǿŧƥřīƞŧ ··········]
eco-kind-replace-footprint = [Řḗƥŀȧċḗ Ƒǿǿŧƥřīƞŧ ···········]
eco-kind-rename-reference = [Řḗƞȧḿḗ Řḗƒḗřḗƞċḗ ··········]
eco-kind-change-value = [Ƈħȧƞɠḗ Ṽȧŀŭḗ ········]
eco-kind-change-field = [Ƈħȧƞɠḗ Ƒīḗŀƌ ········]
eco-kind-remove-field = [Řḗḿǿṽḗ Ƒīḗŀƌ ········]
eco-kind-transfer-group = [Ŧřȧƞşƒḗř Ɠřǿŭƥ ·········]
eco-kind-apply-design-block = [Ąƥƥŀẏ Ɗḗşīɠƞ Ɓŀǿċķ ···········]
eco-kind-link-symbol-path = [Ŀīƞķ Şẏḿƀǿŀ Ƥȧŧħ ···········]
eco-kind-change-net = [Ƈħȧƞɠḗ Ńḗŧ ·······]
eco-kind-change-pin-info = [Ƈħȧƞɠḗ Ƥīƞ Īƞƒǿ ········]
eco-kind-change-net-class = [Ƈħȧƞɠḗ Ńḗŧ Ƈŀȧşş ··········]
eco-kind-import-net-class = [Īḿƥǿřŧ Ńḗŧ Ƈŀȧşş ··········]
eco-kind-import-diff-pair = [Īḿƥǿřŧ Ɗīƒƒ Ƥȧīř ··········]
eco-kind-import-rule-directive = [Īḿƥǿřŧ Řŭŀḗ Ɗīřḗċŧīṽḗ ··············]
eco-kind-import-length-group = [Īḿƥǿřŧ Ŀḗƞɠŧħ Ɠřǿŭƥ ·············]
eco-what-footprint = [Ƒǿǿŧƥřīƞŧ ·····]
eco-what-reference = [Řḗƒḗřḗƞċḗ ·····]
eco-what-value = [Ṽȧŀŭḗ ···]
eco-what-group = [Ɠřǿŭƥ ···]
eco-what-layout = [Ŀȧẏǿŭŧ ····]
eco-what-symbol-path = [Şẏḿƀǿŀ ƥȧŧħ ·······]
eco-what-pad = [Ƥȧƌ { $pad } ····]
eco-what-net-class = [Ńḗŧ ċŀȧşş ·····]
eco-what-diff-pair = [Ɗīƒƒ ƥȧīř ·····]
eco-what-rule-directive = [Řŭŀḗ ƌīřḗċŧīṽḗ ·········]
eco-what-length-group = [Ŀḗƞɠŧħ ɠřǿŭƥ ·······]
eco-state-present = [Ƥřḗşḗƞŧ ····]
eco-state-defined = [Ɗḗƒīƞḗƌ ····]
eco-state-updated = [Ŭƥƌȧŧḗƌ ····]
eco-state-removed = [Řḗḿǿṽḗƌ ····]
eco-state-default = [Ɗḗƒȧŭŀŧ ····]

## Undo History panel (T2.162)

panel-history-title = [Ħīşŧǿřẏ ···]
history-empty-no-board = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ṽīḗẇ īŧş ŭƞƌǿ ħīşŧǿřẏ. ·························]
history-empty-no-entries = [Ƞǿ ŭƞƌǿ ħīşŧǿřẏ ẏḗŧ. Ɇƌīŧ ŧħḗ ƀǿȧřƌ ŧǿ řḗƈǿřƌ şŧḗƥş. ························]
history-current-marker = [— Ƈŭřřḗƞŧ ƥǿşīŧīǿƞ — ··········]
history-entry-applied = [{ $title } — ŭşḗř { $user } ········]
history-entry-current = [{ $title } — ŭşḗř { $user } (ƈŭřřḗƞŧ) ···········]
history-entry-undone = [{ $title } — ŭşḗř { $user } (ŭƞƌǿƞḗ) ··········]
history-checkpoint-row = [Ƈħḗƈķƥǿīƞŧ: { $name } ·········]
history-btn-restore = [Řḗşŧǿřḗ ···]
history-btn-restore-named = [Řḗşŧǿřḗ { $name } ········]

## Versions panel (T2.554)

panel-versions-title = [Ṽḗřşīǿƞş ····]
versions-col-time = [Ŧīḿḗ ··]
versions-col-kind = [Ķīƞƌ ··]
versions-col-size = [Şīẑḗ ··]
versions-col-summary = [Ƈħȧƞɠḗş ···]
versions-kind-save = [Şȧṽḗ ··]
versions-kind-autosave = [Ȧŭŧǿşȧṽḗ ····]
versions-summary-initial = [Īƞīŧīȧŀ ṽḗřşīǿƞ ·······]
versions-summary-none = [Ƞǿ ĉħȧƞɠḗş ·····]
versions-summary-unavailable = [Şŭḿḿȧřẏ ŭƞȧṽȧīŀȧƀŀḗ ··········]
versions-empty-no-board = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ǿř şȧṽḗ ȧ ƀǿȧřƌ ŧǿ řḗƈǿřƌ ŀǿƈȧŀ ħīşŧǿřẏ. ·····························]
versions-empty-no-history = [Ƞǿ ŀǿƈȧŀ ħīşŧǿřẏ ṽḗřşīǿƞş ẏḗŧ. Şȧṽḗ ŧħḗ ƀǿȧřƌ ŧǿ řḗƈǿřƌ ȧ ṽḗřşīǿƞ. ··································]
versions-btn-restore = [Řḗşŧǿřḗ Ṽḗřşīǿƞ ········]
versions-btn-diff = [Şħǿẇ Ḓīƒƒḗřḗƞƈḗş ········]
versions-btn-hide-diff = [Ħīƌḗ Ḓīƒƒḗřḗƞƈḗş ········]
versions-btn-refresh = [Řḗƒřḗşħ ···]
versions-diff-heading = [Ḓīƒƒḗřḗƞƈḗş ƒǿř { $time } ·············]
versions-diff-none = [Ƞǿ īŧḗḿ ƌīƒƒḗřḗƞƈḗş ƒřǿḿ ŧħḗ ƥřḗṽīǿŭş ṽḗřşīǿƞ. ························]
versions-diff-initial = [Īƞīŧīȧŀ ṽḗřşīǿƞ — ƞǿ ƥřḗṽīǿŭş ṽḗřşīǿƞ ŧǿ ƈǿḿƥȧřḗ. ··························]
versions-diff-added = [Ȧƌƌḗƌ ···]
versions-diff-modified = [Mǿƌīƒīḗƌ ····]
versions-diff-removed = [Řḗḿǿṽḗƌ ····]
versions-diff-item-footprint = [Ƒǿǿŧƥřīƞŧ { $name } ·········]
versions-diff-item-track = [Ŧřȧƈķ ({ $net }) ·······]
versions-diff-item-via = [Ṽīȧ ({ $net }) ·····]
versions-diff-item-zone = [Ẑǿƞḗ ({ $net }) ······]
versions-diff-item-graphic = [Ɠřȧƥħīƈ ({ $kind }) ·········]
versions-diff-item-text = [Ŧḗẋŧ ({ $text }) ·······]

## Overview panel (T2.081)

panel-overview-title = [Ǿṽḗřṽīḗẇ ····]
overview-no-board = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. ·······]

## Layers panel (T2.084)

panel-layers-title = [Ŀȧẏḗřş ···]
panel-layers-empty = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ṽīḗẇ īŧş ŀȧẏḗřş. ························]
layers-col-active = [Ȧƈŧ ·]
layers-col-visible = [Ṽīş ·]
layers-col-color = [Ƈǿŀ ·]
layers-col-name = [Ŀȧẏḗř ··]
layers-col-type = [Ŧẏƥḗ ··]
layers-col-side = [Şīƌḗ ··]
layers-section-objects = [Ǿƀĵḗƈŧ Ƈŀȧşşḗş ·······]
layers-side-front-short = [Ƒ ·]
layers-side-back-short = [Ɓ ·]
layers-side-inner-short = [Īƞ ·]
layers-side-shared-short = [— ·]
layers-side-front = [Ƒřǿƞŧ ··]
layers-side-back = [Ɓȧƈķ ··]
layers-side-inner = [Īƞƞḗř ··]
layers-side-shared = [Şħȧřḗƌ ···]
layers-type-signal = [Şīɠƞȧŀ ···]
layers-type-power = [Ƥǿẇḗř ··]
layers-type-mixed = [Mīẋḗƌ ··]
layers-type-jumper = [Ĵŭḿƥḗř ···]
layers-type-copper = [Ƈǿƥƥḗř ···]
layers-type-mask = [Şǿŀƌḗř Mȧşķ ·····]
layers-type-silk = [Şīŀķşƈřḗḗƞ ·····]
layers-type-paste = [Şǿŀƌḗř Ƥȧşŧḗ ······]
layers-type-adhes = [Ȧƌħḗşīṽḗ ····]
layers-type-courtyard = [Ƈǿŭřŧẏȧřƌ ·····]
layers-type-fab = [Ƒȧƀřīƈȧŧīǿƞ ·····]
layers-type-edge = [Ɓǿȧřƌ Ǿŭŧŀīƞḗ ·······]
layers-type-margin = [Mȧřɠīƞ ···]
layers-type-user = [Ŭşḗř ··]
layers-a11y-active = [Şḗŧ ȧƈŧīṽḗ ŀȧẏḗř { $layer } ···········]
layers-a11y-visible = [Ŧǿɠɠŀḗ ṽīşīƀīŀīŧẏ ƒǿř { $layer } ··············]
layers-a11y-color = [Ƈǿŀǿŭř şẇȧŧƈħ ƒǿř { $layer } ···········]
layers-a11y-color-hex = [Ŧħḗḿḗ ƈǿŀǿŭř ħḗẋ ƒǿř { $layer } ·············]
layers-a11y-class = [Ŧǿɠɠŀḗ ǿƀĵḗƈŧ ƈŀȧşş { $class } ············]
layers-class-track = [Ŧřȧƈķş ···]
layers-class-via = [Ṽīȧş ··]
layers-class-pad-front = [Ƥȧƌş (Ƒřǿƞŧ) ······]
layers-class-pad-back = [Ƥȧƌş (Ɓȧƈķ) ·····]
layers-class-pad-thru = [Ƥȧƌş (Ŧħřŭ) ·····]
layers-class-zone = [Ẑǿƞḗş ··]
layers-class-graphic = [Ɠřȧƥħīƈş ····]
layers-class-text = [Ŧḗẋŧ ··]
layers-class-reference = [Řḗƒḗřḗƞƈḗş ·····]
layers-class-value = [Ṽȧŀŭḗş ···]
layers-class-footprint-front = [Ƒǿǿŧƥřīƞŧş (Ƒřǿƞŧ) ·········]
layers-class-footprint-back = [Ƒǿǿŧƥřīƞŧş (Ɓȧƈķ) ········]
layers-class-ratsnest = [Řȧŧşƞḗşŧ ····]
layers-class-drc-marker = [ḒŘƇ Mȧřķḗřş ·····]
layers-class-image = [Īḿȧɠḗş ···]

route-hud-net = [Ƞḗŧ: { $net } ·]
route-hud-layer = [Ŀȧẏḗř: { $layer } ·]
route-hud-width = [Ẇīƌŧħ: { $width } ·]
route-hud-via = [Ṽīȧ: { $via } ·]
route-hud-via-auto = [Ȧŭŧǿ ·]
route-hud-mode = [Mǿƌḗ: { $mode } ·]
route-hud-length = [Ŀḗƞɠŧħ: { $routed } ·]
route-hud-length-target = [Ŀḗƞɠŧħ: { $routed } / { $target } ·]

snap-target-grid = [Ɠřīƌ ·]
snap-target-hotspot = [Ħǿŧşƥǿŧ ·]
snap-target-align = [Ȧŀīɠƞ ·]
snap-target-guide = [Ɠŭīƌḗ ·]

## Back-drill overlay
backdrill-label-top = [Ŧǿƥ ƁƊ: { $depth } (şŧŭƀ { $stub }) ·]
backdrill-label-bottom = [Ɓǿŧŧǿm ƁƊ: { $depth } (şŧŭƀ { $stub }) ·]

## Selection Filter panel (T2.105)
panel-select-filter-title = [Şḗŀḗƈŧīǿƞ Ƒīŀŧḗř ·······]
panel-select-filter-empty = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ƒīŀŧḗř şḗŀḗƈŧīǿƞ. ·······················]
select-filter-section-types = [Ǿƀĵḗƈŧ Ŧẏƥḗş ·····]
select-filter-type-footprints = [Ƒǿǿŧƥřīƞŧş ····]
select-filter-type-tracks = [Ŧřȧƈķş ···]
select-filter-type-vias = [Ṽīȧş ··]
select-filter-type-pads = [Ƥȧƌş ··]
select-filter-type-zones = [Ẑǿƞḗş ··]
select-filter-type-rule-areas = [Řŭŀḗ Ȧřḗȧş ····]
select-filter-type-text = [Ŧḗẋŧ ··]
select-filter-type-graphics = [Ɠřȧƥħīƈş ····]
select-filter-type-dimensions = [Ḓīḿḗƞşīǿƞş ····]
select-filter-type-points = [Ƥǿīƞŧş ···]
select-filter-type-locked = [Ŀǿƈķḗƌ īŧḗḿş ·····]
select-filter-type-other = [Ǿŧħḗř ··]
select-filter-section-scope = [Şƈǿƥḗ ··]
select-filter-side-label = [Şīƌḗ ··]
select-filter-side-all = [Ȧŀŀ ·]
select-filter-side-front = [Ƒřǿƞŧ ··]
select-filter-side-back = [Ɓȧƈķ ··]
select-filter-layer-label = [Ŀȧẏḗř ··]
select-filter-layer-all = [Ȧŀŀ ŀȧẏḗřş ····]
select-filter-locked-label = [Ŀǿƈķḗƌ ···]
select-filter-locked-all = [Ȧŀŀ ·]
select-filter-locked-unlocked = [Ŭƞŀǿƈķḗƌ ····]
select-filter-locked-locked = [Ŀǿƈķḗƌ ǿƞŀẏ ·····]
select-filter-reset = [Řḗşḗŧ Ƒīŀŧḗř ·····]
status-select-filter = [Ƒīŀŧḗř: { $summary } ·····]
status-select-filter-none = [ƞǿƞḗ ··]
status-select-filter-types-count = [{ $count }/{ $total } ŧẏƥḗş ·····]
status-select-filter-side = [şīƌḗ { $side } ····]
status-select-filter-layer = [ŀȧẏḗř { $layer } ·····]
status-select-filter-no-locked = [ŭƞŀǿƈķḗƌ ǿƞŀẏ ······]

## Query Builder panel (T2.109)
panel-query-builder-title = [Ɋŭḗřẏ ··]
panel-query-builder-empty = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ƀŭīŀƌ ɋŭḗřīḗş. ·························]
query-builder-group-all = [Ȧŀŀ ·]
query-builder-group-any = [Ȧƞẏ ·]
query-builder-match-label = [Ḿȧŧƈħ ··]
query-builder-add-condition = [Ȧƌƌ Řǿẇ ···]
query-builder-add-group = [Ȧƌƌ Ɠřǿŭƥ ····]
query-builder-remove-row = [Řḗḿǿṽḗ ···]
query-builder-property-label = [Ƥřǿƥḗřŧẏ ····]
query-builder-operator-label = [Ǿƥḗřȧŧǿř ····]
query-builder-value-label = [Ṽȧŀŭḗ ··]
query-builder-value-required = [Ṽȧŀŭḗ īş řḗɋŭīřḗƌ. ·········]
query-builder-empty-expr = [Ɇƞŧḗř ȧ ɋŭḗřẏ ḗẋƥřḗşşīǿƞ. ·············]
query-builder-advanced-text-note = [Ɇẋƥřḗşşīǿƞ ŭşḗş şẏƞŧȧẋ ƞǿŧ şħǿẇƞ īƞ řǿẇş; ḗƌīŧ ŧḗẋŧ ƌīřḗƈŧŀẏ. ································]
query-builder-expression-label = [Ɋŭḗřẏ ḗẋƥřḗşşīǿƞ ·········]
query-builder-action-select = [Şḗŀḗƈŧ ···]
query-builder-action-filter = [Ƒīŀŧḗř ···]
query-builder-action-clear-filter = [Ƈŀḗȧř Ƒīŀŧḗř ·····]
query-builder-action-save = [Şȧṽḗ ··]
query-builder-save-unavailable = [Şȧṽīƞɠ ɋŭḗřīḗş īş ƞǿŧ ȧṽȧīŀȧƀŀḗ ẏḗŧ. ····················]
query-builder-save-name-label = [Ƞȧḿḗ ··]
query-builder-history-heading = [Ħīşŧǿřẏ ···]
query-builder-history-empty = [Ƞǿ ɋŭḗřīḗş řŭƞ ẏḗŧ. ··········]
query-builder-bool-true = [ŧřŭḗ ·]
query-builder-bool-false = [ƒȧŀşḗ ··]


## Hover pre-highlight & hover card (T2.110)

hover-status-short = [{ $kind } · { $layer } · { $dim } ·····]
hover-status-full = [{ $kind }: { $refnet } · { $layer } · { $dim } ·····]
hover-card-layer = [Ŀȧẏḗř: { $layer } ····]
hover-card-dim = [Şīẑḗ: { $dim } ···]
hover-rule-clearance = [Ƈŀḗȧřȧƞċḗ: { $clearance } ·····]
hover-rule-netclass = [Ƞḗŧ ċŀȧşş: { $netclass } ·····]
hover-rule-locked = [Ŀǿċķḗƌ ··]
hover-kind-track = [Ŧřȧċķ ··]
hover-kind-via = [Ṽīȧ ·]
hover-kind-pad = [Ƥȧƌ ·]
hover-kind-footprint = [Ƒǿǿŧƥřīƞŧ ····]
hover-kind-zone = [Ƈǿƥƥḗř ẑǿƞḗ ·····]
hover-kind-area = [Řŭŀḗ ȧřḗȧ ····]
hover-kind-text = [Ŧḗẋŧ ·]
hover-kind-graphic = [Ɠřȧƥħīċ ···]
hover-kind-dimension = [Ɗīḿḗƞşīǿƞ ····]
hover-kind-barcode = [Ɓȧřċǿƌḗ ···]
hover-kind-object = [Ǿƀĵḗƈŧ ···]


## Properties panel (T2.111)
panel-properties-title = [Ƥřǿƥḗřŧīḗş ·····]
panel-properties-empty = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ īƞşƥḗƈŧ ȧƞƌ ḗƌīŧ ƥřǿƥḗřŧīḗş. ·································]
properties-computing = [Ƈǿḿƥŭŧīƞɠ ƥřǿƥḗřŧīḗş... ············]
properties-no-shared = [Şḗŀḗƈŧḗƌ ǿƀĵḗƈŧş şħȧřḗ ƞǿ ƥřǿƥḗřŧīḗş. ····················]
properties-selection-count = [{ $count } ǿƀĵḗƈŧş şḗŀḗƈŧḗƌ ··········]
properties-multi-edit-disabled = [Ḿŭŀŧī-ǿƀĵḗƈŧ ḗƌīŧīƞɠ īş ŭƞȧṽȧīŀȧƀŀḗ (edit.set ƞǿŧ řḗɠīşŧḗřḗƌ). ································]
properties-section-board-settings = [Ɓǿȧřƌ şḗŧŧīƞɠş ·······]
properties-section-board-stats = [Ɓǿȧřƌ şŧȧŧīşŧīƈş ········]
properties-board-units = [Ŭƞīŧş ··]
properties-board-active-grid = [Ȧƈŧīṽḗ ɠřīƌ ·····]
properties-board-grid-spacing = [Ɠřīƌ şƥȧƈīƞɠ ······]
properties-board-size = [Ɓǿȧřƌ şīẑḗ ·····]
properties-board-layers = [Ŀȧẏḗřş ···]
properties-board-none = [Ƞǿƞḗ ··]
properties-stat-footprints = [Ƒǿǿŧƥřīƞŧş ····]
properties-stat-tracks = [Ŧřȧƈķş ···]
properties-stat-vias = [Ṽīȧş ··]
properties-stat-pads = [Ƥȧƌş ··]
properties-stat-zones = [Ƶǿƞḗş ··]
properties-stat-nets = [Ƞḗŧş ··]
properties-stat-graphics = [Ɠřȧƥħīƈş ····]
properties-stat-texts = [Ŧḗẋŧ īŧḗḿş ·····]
properties-stat-dimensions = [Ɗīḿḗƞşīǿƞş ·····]

panel-object-list-title = [Ǿƀĵḗƈŧ Ŀīşŧ ·····]
panel-object-list-empty = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ. Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ŀīşŧ ȧƞƌ ḗƌīŧ ǿƀĵḗƈŧş. ·························]
object-list-loading = [Ŀǿȧƌīƞɠ ǿƀĵḗƈŧş… ·········]
object-list-empty-rows = [Ƞǿ ǿƀĵḗƈŧş ǿƞ ƀǿȧřƌ. ·········]
object-list-copy = [Ƈǿƥẏ ··]
object-list-paste = [Ƥȧşŧḗ ···]
object-list-scope-selected = [Şḗŀḗƈŧḗƌ ({ $count }) ·········]
object-list-scope-all = [Ȧŀŀ ǿƀĵḗƈŧş ({ $count }) ············]
object-list-col-kind = [Ķīƞƌ ··]
object-list-col-summary = [Ƞȧḿḗ ··]
object-list-col-layer = [Ŀȧẏḗř ···]
object-list-col-net = [Ƞḗŧ ··]
object-list-col-locked = [Ŀǿƈķḗƌ ···]
object-list-col-uuid = [ŬŬĪƊ ··]
object-list-paste-empty = [Ƞǿŧħīƞɠ ŧǿ ƥȧşŧḗ. ·········]
object-list-paste-no-target = [Şḗŀḗƈŧ ȧŧ ŀḗȧşŧ ǿƞḗ ƈḗŀŀ ǿř řǿẇ ƀḗƒǿřḗ ƥȧşŧīƞɠ. ························]
object-list-paste-readonly = [Ƈȧƞƞǿŧ ƥȧşŧḗ īƞŧǿ řḗȧƌ-ǿƞŀẏ ƈḗŀŀ ({ $cell }). ······················]
object-list-paste-invalid = [Īƞṽȧŀīƌ ṽȧŀŭḗ '{ $value }' ƒǿř ƈḗŀŀ ({ $cell }). ······················]
object-list-paste-out-of-range = [Ƥȧşŧḗ ŧȧřɠḗŧ ǿŭŧ ǿƒ ƀǿŭƞƌş ȧŧ ƈḗŀŀ ({ $cell }). ·······················]
object-list-cell-name = [řǿẇ { $row } ({ $label }), { $column } ·········]
object-list-cell-column-fallback = [řǿẇ { $row } ({ $label }), ƈǿŀŭḿƞ { $column } ·············]
object-list-paste-commit-title = [Ƥȧşŧḗ ƈḗŀŀş ······]

## Preferences dialog (T2.125)
menu-configure-ticad = [Ƈǿƞƒīɠŭřḗ ŧīƈȧƌ… ······]
dialog-preferences-title = [Ƈǿƞƒīɠŭřḗ ŧīƈȧƌ ·····]
prefs-search-label = [Şḗȧřƈħ ƥřḗƒḗřḗƞƈḗş ······]
prefs-search-hint = [Şḗȧřƈħ şḗŧŧīƞɠş… ·····]
prefs-search-no-matches = [Ƞǿ ḿȧŧƈħīƞɠ şḗŧŧīƞɠş. ·······]
prefs-page-empty = [Ƞǿ şḗŧŧīƞɠş řḗɠīşŧḗřḗƌ ǿƞ ŧħīş ƥȧɠḗ. ·············]
prefs-unavailable = [Ƥřḗƒḗřḗƞƈḗş şŧǿřḗ īş ŭƞȧṽȧīŀȧƀŀḗ. ···········]
btn-prefs-reset-page = [Řḗşḗŧ Ƥȧɠḗ ŧǿ Ɗḗƒȧŭŀŧş ········]
btn-prefs-close = [Ƈŀǿşḗ ··]

## Search panel (T2.113)
panel-search-title = [Şḗȧřƈħ ··]
panel-search-empty = [Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ şḗȧřƈħ ǿƀĵḗƈŧş. ···········]
search-loading = [Ŀǿȧƌīƞɠ şḗȧřƈħ řḗşŭŀŧş… ········]
search-tab-footprints = [Ƒǿǿŧƥřīƞŧş ···]
search-tab-nets = [Ƞḗŧş ·]
search-tab-text = [Ŧḗẋŧ ·]
search-tab-zones = [Żǿƞḗş ··]
search-tab-groups = [Ɠřǿŭƥş ··]
search-tab-drills = [Ɗřīŀŀş ··]
search-tab-ratsnest = [Řȧŧşƞḗşŧ ···]
search-col-reference = [Řḗƒḗřḗƞƈḗ ···]
search-col-value = [Ṽȧŀŭḗ ··]
search-col-footprint = [Ƒǿǿŧƥřīƞŧ ···]
search-col-layer = [Ŀȧẏḗř ··]
search-col-x = [Ẋ ·]
search-col-y = [Ẏ ·]
search-col-rotation = [Řǿŧȧŧīǿƞ ···]
search-col-pads = [Ƥȧƌş ·]
search-col-name = [Ƞȧḿḗ ·]
search-col-netclass = [Ƞḗŧ Ƈŀȧşş ···]
search-col-vias = [Ṽīȧş ·]
search-col-tracks = [Ŧřȧƈķş ··]
search-col-unrouted = [Ŭƞřǿŭŧḗƌ ···]
search-col-text = [Ŧḗẋŧ ·]
search-col-owner = [Ǿẇƞḗř ··]
search-col-height = [Ħḗīɠħŧ ··]
search-col-net = [Ƞḗŧ ·]
search-col-layers = [Ŀȧẏḗřş ··]
search-col-priority = [Ƥřīǿřīŧẏ ···]
search-col-keepout = [Ķḗḗƥǿŭŧ ··]
search-col-filled = [Ƒīŀŀḗƌ ··]
search-col-members = [Ḿḗḿƀḗřş ··]
search-col-uuid = [ŬŬĪƊ ·]
search-col-source = [Şǿŭřƈḗ ··]
search-col-kind = [Ķīƞƌ ·]
search-col-diameter = [Ɗīȧḿḗŧḗř ···]
search-col-plated = [Ƥŀȧŧḗƌ ··]
search-col-length = [Ŀḗƞɠŧħ ··]
search-col-from-x = [Ƒřǿḿ Ẋ ··]
search-col-from-y = [Ƒřǿḿ Ẏ ··]
search-col-to-x = [Ŧǿ Ẋ ·]
search-col-to-y = [Ŧǿ Ẏ ·]
search-text-owner-board = [Ɓǿȧřƌ ··]
search-drill-via = [Ṽīȧ ·]
search-empty-footprints = [Ƞǿ ƒǿǿŧƥřīƞŧş ǿƞ ƀǿȧřƌ. ·········]
search-empty-nets = [Ƞǿ ƞḗŧş ǿƞ ƀǿȧřƌ. ·······]
search-empty-text = [Ƞǿ ŧḗẋŧ īŧḗḿş ǿƞ ƀǿȧřƌ. ·········]
search-empty-zones = [Ƞǿ ẑǿƞḗş ǿƞ ƀǿȧřƌ. ·······]
search-empty-groups = [Ƞǿ ɠřǿŭƥş ǿƞ ƀǿȧřƌ. ········]
search-empty-drills = [Ƞǿ ƌřīŀŀḗƌ ħǿŀḗş ǿƞ ƀǿȧřƌ. ··········]
search-empty-ratsnest = [Ƞǿ ŭƞřǿŭŧḗƌ ƈǿƞƞḗƈŧīǿƞş ǿƞ ƀǿȧřƌ. ··············]

doc-untitled = [Ŭƞŧīŧŀḗƌ ···]
doc-modified-tag = [[ḿǿƌīƒīḗƌ] ····]
doc-tab-bar-a11y = [Ǿƥḗƞ ƀǿȧřƌş ····]
doc-close-tab = [Ƈŀǿşḗ { $file } ····]
doc-close-confirm-title = [Ŭƞşȧṽḗƌ Ƈħȧƞɠḗş ······]
doc-close-confirm-body = [Şȧṽḗ ƈħȧƞɠḗş ŧǿ { $file } ƀḗƒǿřḗ ƈŀǿşīƞɠ? ··············]
doc-close-save = [Şȧṽḗ & Ƈŀǿşḗ ····]
doc-close-discard = [Ɗīşƈȧřƌ Ƈħȧƞɠḗş ······]
doc-close-cancel = [Ƈȧƞƈḗŀ ··]
doc-save-before-close-failed = [Ƈǿŭŀƌ ƞǿŧ şȧṽḗ ƀḗƒǿřḗ ƈŀǿşīƞɠ: { $error } ············]
doc-save-failed-unsaved = [Ɓǿȧřƌ şŧīŀŀ ħȧş ŭƞşȧṽḗƌ ƈħȧƞɠḗş. ··········]
placeholder-title = [Ƞǿ ƀǿȧřƌ ǿƥḗƞ ····]
placeholder-subtitle = [Ǿƥḗƞ ȧƞ ḗẋīşŧīƞɠ ĶīƇȧƌ ƀǿȧřƌ, īḿƥǿřŧ ȧ ƞḗŧŀīşŧ, ǿř ƈřḗȧŧḗ ȧ ƞḗẃ ƀǿȧřƌ ŧǿ şŧȧřŧ. ························]
placeholder-open-board = [Ǿƥḗƞ Ɓǿȧřƌ… ····]
placeholder-import-netlist = [Īḿƥǿřŧ Ƞḗŧŀīşŧ… ·····]
placeholder-new-board = [Ƞḗẃ Ɓǿȧřƌ… ····]
placeholder-recent-heading = [Řḗƈḗƞŧ Ɓǿȧřƌş ····]
placeholder-no-recent = [Ƞǿ řḗƈḗƞŧ ƀǿȧřƌş. ······]
doc-close-glyph = [×]

## Console panel (T2.122)
panel-console-title = [Ƈǿƞşǿŀḗ ···]
console-hide-view-only = [Ħīƌḗ ṽīḗẇ-ǿƞŀẏ ·····]
console-copy = [Ƈǿƥẏ ·]
console-copied-status = [Ƈǿƞşǿŀḗ ŀǿɠ ƈǿƥīḗƌ ŧǿ ƈŀīƥƀǿȧřƌ. ···········]
console-save = [Şȧṽḗ ·]
console-clear = [Ƈŀḗȧř ··]
console-save-path-label = [Şȧṽḗ ƥȧŧħ ···]
console-save-confirm = [Ẇřīŧḗ ƒīŀḗ ····]
console-saved-status = [Ƈǿƞşǿŀḗ ŀǿɠ şȧṽḗƌ ŧǿ { $path }. ··········]
console-save-cancel = [Ƈȧƞċḗŀ ··]
console-unavailable = [Ƈǿḿḿȧƞƌ ḗƈħǿ ŀǿɠ ŭƞȧṽȧīŀȧƀŀḗ. ···········]
console-empty = [Ƞǿ ƈǿḿḿȧƞƌş ḗẋḗċŭŧḗƌ ẏḗŧ. ··········]

## Board Setup dialog (T2.126)
dialog-board-setup-title = [Ƈǿƞƒīɠŭřḗ Ɓǿȧřƌ Şḗŧŭƥ ······]
board-setup-commit-disconnected = [Ɓǿȧřƌ Şḗŧŭƥ ƈǿḿḿīŧ ƈħȧƞƞḗŀ ƌīşƈǿƞƞḗƈŧḗƌ. ············]
board-setup-search-hint = [Şḗȧřƈħ ƥȧɠḗş ǿř şḗŧŧīƞɠş… ·······]
board-setup-search-label = [Şḗȧřƈħ ƀǿȧřƌ şḗŧŭƥ ·····]
board-setup-search-no-matches = [Ƞǿ ḿȧŧƈħīƞɠ ƥȧɠḗş. ·····]
board-setup-readonly-reason = [Řḗȧƌ-ǿƞŀẏ: řḗɋŭīřḗƌ şḗŧŭƥ ƈǿḿḿȧƞƌ(ş) ƞǿŧ řḗɠīşŧḗřḗƌ ({ $cmds }). ···················]
board-setup-no-board = [Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ ƈǿƞƒīɠŭřḗ ƀǿȧřƌ şḗŧŭƥ. ············]
btn-board-setup-reset-page = [Řḗşḗŧ ŧǿ Ḓḗƒȧŭŀŧş ·····]
btn-board-setup-save = [Şȧṽḗ ·]
btn-board-setup-apply = [Ȧƥƥŀẏ ·]
btn-board-setup-cancel = [Ƈȧƞċḗŀ ··]
board-setup-page-layer-stack = [Ŀȧẏḗř Şŧȧƈķ ···]
board-setup-stack-preview = [Şŧȧƈķŭƥ ƈřǿşş-şḗƈŧīǿƞ ·······]
board-setup-field-board-thickness = [Ɓǿȧřƌ ŧħīƈķƞḗşş ·····]
board-setup-field-copper-finish = [Ƈǿƥƥḗř ƒīƞīşħ ····]
board-setup-field-via-plating = [Ṽīȧ ƥŀȧŧīƞɠ ···]
board-setup-field-stack-symmetric = [Şẏḿḿḗŧřīƈ şŧȧƈķŭƥ ·····]
board-setup-field-plated-edge = [Ƥŀȧŧḗƌ ƀǿȧřƌ ḗƌɠḗ ·····]
board-setup-field-castellation = [Ƈȧşŧḗŀŀȧŧīǿƞş ····]
board-setup-field-press-fit = [Ƥřḗşş-ƒīŧ ħǿŀḗş ·····]
board-setup-field-edge-connector = [Ḗƌɠḗ ƈǿƞƞḗƈŧǿř ····]
board-setup-field-edge-bevel = [Ḗƌɠḗ ƀḗṽḗŀ ȧƞɠŀḗ ·····]
board-setup-sec-stackup = [Ƥħẏşīƈȧŀ Şŧȧƈķŭƥ ·····]
board-setup-sec-board-finish = [Ɓǿȧřƌ Ƒīƞīşħ ····]
board-setup-page-layers = [Ŀȧẏḗřş ··]
board-setup-field-board-extents = [Ɓǿȧřƌ ḗẋŧḗƞŧş ····]
board-setup-field-layer-count = [Ŀȧẏḗř ƈǿŭƞŧ ···]
board-setup-sec-board-extents = [Ɓǿȧřƌ Ḗẋŧḗƞŧş ····]
board-setup-sec-enabled-layers = [Ḗƞȧƀŀḗƌ Ŀȧẏḗřş ·····]
board-setup-page-text-graphics = [Ŧḗẋŧ & Ɠřȧƥħīƈş ·····]
board-setup-field-line-width = [Ŀīƞḗ ẇīƌŧħ ···]
board-setup-field-text-size = [Ŧḗẋŧ şīƶḗ ···]
board-setup-field-text-thickness = [Ŧḗẋŧ ŧħīƈķƞḗşş ····]
board-setup-field-italic = [Īŧȧŀīƈ ··]
board-setup-field-keep-upright = [Ƙḗḗƥ ŭƥřīɠħŧ ····]
board-setup-field-fab-line-width = [Ƒȧƀ ŀīƞḗ ẇīƌŧħ ····]
board-setup-field-courtyard-width = [Ƈǿŭřŧẏȧřƌ ŀīƞḗ ẇīƌŧħ ······]
board-setup-field-outline-width = [Ǿŭŧŀīƞḗ ŀīƞḗ ẇīƌŧħ ······]
board-setup-sec-copper-defaults = [Ƈǿƥƥḗř Ŀȧẏḗřş ····]
board-setup-sec-silk-defaults = [Şīŀķşƈřḗḗƞ Ŀȧẏḗřş ······]
board-setup-sec-other-defaults = [Ǿŧħḗř Ŀȧẏḗřş ····]
board-setup-page-design-rules = [Ḓḗşīɠƞ Řŭŀḗş ····]
board-setup-field-clearance = [Ƈŀḗȧřȧƞċḗ ···]
board-setup-field-track-width = [Ŧřȧƈķ ẇīƌŧħ ···]
board-setup-field-via-size = [Ṽīȧ şīƶḗ ··]
board-setup-field-via-drill = [Ṽīȧ ƌřīŀŀ ···]
board-setup-field-min-track-width = [Ḿīƞīḿŭḿ ŧřȧƈķ ẇīƌŧħ ······]
board-setup-field-min-clearance = [Ḿīƞīḿŭḿ ƈŀḗȧřȧƞċḗ ······]
board-setup-field-min-via-diam = [Ḿīƞīḿŭḿ ṽīȧ ƌīȧḿḗŧḗř ·······]
board-setup-field-min-through-hole = [Ḿīƞīḿŭḿ ŧħřǿŭɠħ ħǿŀḗ ·······]
board-setup-field-min-hole-clear = [Ħǿŀḗ ƈŀḗȧřȧƞċḗ ····]
board-setup-field-min-edge-clear = [Ƈǿƥƥḗř ŧǿ ḗƌɠḗ ····]
board-setup-field-min-hole-hole = [Ħǿŀḗ ŧǿ ħǿŀḗ ····]
board-setup-field-min-annular = [Ḿīƞīḿŭḿ ȧƞƞŭŀȧř řīƞɠ ·······]
board-setup-field-min-silk-clear = [Şīŀķşƈřḗḗƞ ƈŀḗȧřȧƞċḗ ·······]
board-setup-field-min-spokes = [Ḿīƞ ŧħḗřḿȧŀ şƥǿķḗş ······]
board-setup-field-zone-clearance = [Ȥǿƞḗ ƈŀḗȧřȧƞċḗ ····]
board-setup-field-zone-min-width = [Ȥǿƞḗ ḿīƞīḿŭḿ ẇīƌŧħ ······]
board-setup-field-zone-pad-conn = [Ƥȧƌ ƈǿƞƞḗƈŧīǿƞ ····]
board-setup-field-zone-thermal-gap = [Ŧħḗřḿȧŀ ɠȧƥ ···]
board-setup-field-zone-bridge = [Ŧħḗřḿȧŀ ƀřīƌɠḗ ẇīƌŧħ ·······]
board-setup-field-zones-auto-refill = [Ȧŭŧǿ-řḗƒīŀŀ ƶǿƞḗş ·····]
board-setup-sec-routing-defaults = [Řǿŭŧīƞɠ Ḓḗƒȧŭŀŧş ·····]
board-setup-sec-constraints = [Ƈǿƞşŧřȧīƞŧş ···]
board-setup-sec-zone-defaults = [Ȥǿƞḗ Ḓḗƒȧŭŀŧş ····]
board-setup-page-net-classes = [Ƞḗŧ Ƈŀȧşşḗş ···]
board-setup-page-mask-paste = [Ḿȧşķ & Ƥȧşŧḗ ····]
board-setup-field-pad-to-mask = [Şǿŀƌḗř ḿȧşķ ḗẋƥȧƞşīǿƞ ·······]
board-setup-field-min-mask-web = [Ḿīƞ şǿŀƌḗř ḿȧşķ ƀřīƌɠḗ ·······]
board-setup-field-mask-copper = [Ḿȧşķ ŧǿ ƈǿƥƥḗř ƈŀḗȧřȧƞċḗ ········]
board-setup-field-tent-front = [Ŧḗƞŧ ƒřǿƞŧ ṽīȧş ·····]
board-setup-field-tent-back = [Ŧḗƞŧ ƀȧƈķ ṽīȧş ····]
board-setup-field-pad-to-paste = [Şǿŀƌḗř ƥȧşŧḗ ƈŀḗȧřȧƞċḗ ·······]
board-setup-field-paste-ratio = [Şǿŀƌḗř ƥȧşŧḗ řȧŧīǿ ······]
board-setup-sec-solder-mask = [Şǿŀƌḗř Ḿȧşķ ···]
board-setup-sec-solder-paste = [Şǿŀƌḗř Ƥȧşŧḗ ····]
board-setup-page-predefined-sizes = [Ƥřḗƌḗƒīƞḗƌ Şīƶḗş ·····]
board-setup-sec-track-widths = [Ŧřȧƈķ Ẇīƌŧħş ····]
board-setup-sec-via-sizes = [Ṽīȧ Şīƶḗş ···]
board-setup-page-formatting = [Ƒǿřḿȧŧŧīƞɠ ···]
board-setup-field-sheet-size = [Ḓřȧẇīƞɠ şħḗḗŧ şīƶḗ ······]
board-setup-field-dim-unit = [Ḓīḿḗƞşīǿƞ ŭƞīŧ ·····]
board-setup-field-dim-precision = [Ḓīḿḗƞşīǿƞ ƥřḗƈīşīǿƞ ·······]
board-setup-field-dim-prefix = [Ḓīḿḗƞşīǿƞ ƥřḗƒīẋ ······]
board-setup-field-dim-suffix = [Ḓīḿḗƞşīǿƞ şŭƒƒīẋ ······]
board-setup-field-dim-arrow = [Ȧřřǿẇ şŧẏŀḗ ···]
board-setup-field-dim-arrow-size = [Ȧřřǿẇ şīƶḗ ···]
board-setup-field-dim-text-size = [Ŧḗẋŧ şīƶḗ ···]
board-setup-field-dim-text-offset = [Ŧḗẋŧ ǿƒƒşḗŧ ···]
board-setup-field-dim-text-orient = [Ŧḗẋŧ ǿřīḗƞŧȧŧīǿƞ ·····]
board-setup-field-dim-ext-offset = [Ḗẋŧḗƞşīǿƞ ǿƒƒşḗŧ ·····]
board-setup-sec-drawing-sheet = [Ḓřȧẇīƞɠ Şħḗḗŧ ····]
board-setup-sec-dimensions = [Ḓīḿḗƞşīǿƞş ···]


## Preferences Colours page (T2.145)
prefs-colours-section-theme = [Ƈȧƞṽȧş Ŧħḗḿḗ ·····]
prefs-colours-active-theme = [Ŧħḗḿḗ: ··]
prefs-colours-theme-select-a11y = [Ȧƈŧīṽḗ ƈȧƞṽȧş ŧħḗḿḗ ·······]
btn-prefs-colours-delete = [Ɗḗŀḗŧḗ Ŧħḗḿḗ ·····]
prefs-colours-builtin-note = [Ɓŭīŀŧ-īƞ ŧħḗḿḗş ȧřḗ řḗȧƌ-ǿƞŀẏ; ḗƌīŧīƞɠ ǿƞḗ ƈřḗȧŧḗş ȧ ƈŭşŧǿḿ ƈǿƥẏ. ·····················]
prefs-colours-new-name-hint = [Ƞḗẇ ŧħḗḿḗ ƞȧḿḗ… ······]
prefs-colours-new-name-a11y = [Ƞḗẇ ŧħḗḿḗ ƞȧḿḗ ·····]
btn-prefs-colours-duplicate = [Ɗŭƥŀīƈȧŧḗ Ŧħḗḿḗ ·······]
prefs-colours-file-path-hint = [Ŧħḗḿḗ ŦǾḾĿ ƒīŀḗ ƥȧŧħ… ·······]
prefs-colours-file-path-a11y = [Ŧħḗḿḗ ƒīŀḗ ƥȧŧħ ·····]
btn-prefs-colours-import = [Īḿƥǿřŧ Ŧħḗḿḗ ·····]
btn-prefs-colours-export = [Ḗẋƥǿřŧ Ŧħḗḿḗ ·····]
prefs-colours-duplicate-failed = [Ƈǿŭŀƌ ƞǿŧ ƈřḗȧŧḗ ŧħḗḿḗ '{$name}'. ············]
prefs-colours-section-system = [Şẏşŧḗḿ & Ǿṽḗřŀȧẏ Ƈǿŀǿŭřş ·········]
prefs-colours-section-layers = [Ŀȧẏḗř Ƈǿŀǿŭřş ·····]
prefs-colours-swatch-a11y = [Ƈǿŀǿŭř şẇȧŧƈħ ƒǿř {$item} ·······]
prefs-colours-hex-a11y = [Ƈǿŀǿŭř ħḗẋ ƒǿř {$item} ·····]
prefs-colours-opacity-a11y = [Ǿƥȧƈīŧẏ ƒǿř {$item} ·····]
prefs-colours-item-background = [Ɓȧƈķɠřǿŭƞƌ ····]
prefs-colours-item-default-layer = [Ɗḗƒȧŭŀŧ Ŀȧẏḗř ·····]
prefs-colours-item-grid = [Ɠřīƌ ·]
prefs-colours-item-cursor = [Ƈŭřşǿř ··]
prefs-colours-item-selection = [Şḗŀḗƈŧīǿƞ ···]
prefs-colours-item-highlight = [Ħīɠħŀīɠħŧ ···]
prefs-colours-item-hover = [Ħǿṽḗř ··]
prefs-colours-item-drc-error = [ƊŘƇ Ḗřřǿř ···]
prefs-colours-item-drc-warning = [ƊŘƇ Ẇȧřƞīƞɠ ····]
prefs-colours-item-drc-info = [ƊŘƇ Īƞƒǿ ···]
prefs-colours-item-agent = [Ȧɠḗƞŧ ··]
prefs-colours-item-ratsnest = [Řȧŧşƞḗşŧ ···]
prefs-colours-item-origin = [Ǿřīɠīƞ ··]
prefs-colours-item-plated-holes = [Ƥŀȧŧḗƌ Ħǿŀḗş ·····]
prefs-colours-item-non-plated-holes = [Ƞǿƞ-Ƥŀȧŧḗƌ Ħǿŀḗş ······]
drc-prefill-title = [Řŭƞ ƊŘƇ ··]
drc-prefill-body = [{$count} ƈǿƥƥḗř ẑǿƞḗ(ş) ħȧṽḗ ǿŭŧ-ǿƒ-ƌȧŧḗ ƒīŀŀş. Řḗƒīŀŀ ŧħḗḿ ƀḗƒǿřḗ řŭƞƞīƞɠ ƊŘƇ? ·····················]
drc-prefill-always = [Ȧŀẇȧẏş řḗƒīŀŀ ǿŭŧ-ǿƒ-ƌȧŧḗ ẑǿƞḗş ƀḗƒǿřḗ ƊŘƇ ·············]
drc-prefill-refill-and-run = [Řḗƒīŀŀ ȧƞƌ Řŭƞ ····]
drc-prefill-run-anyway = [Řŭƞ Ȧƞẏẇȧẏ ···]
drc-prefill-cancel = [Ƈȧƞƈḗŀ ··]

## Routing Settings panel (T2.134)
panel-route-settings-title = [Řǿŭŧīƞɠ Şḗŧŧīƞɠş ·····]
route-settings-reset = [Řḗşḗŧ ŧǿ Ḓḗƒȧŭŀŧş ·····]
route-settings-section-behaviour = [Řǿŭŧīƞɠ Ɓḗħȧṽīǿŭř ·····]
route-settings-section-geometry = [Ƈǿřƞḗř & Şīẑīƞɠ ·····]
route-settings-section-other = [Ȧƌƌīŧīǿƞȧŀ Ǿƥŧīǿƞş ······]
route-settings-opt-mode = [Řǿŭŧḗř ḿǿƌḗ ····]
route-settings-opt-shove-vias = [Ṽīȧ şħǿṽīƞɠ ····]
route-settings-opt-loop-removal = [Ŀǿǿƥ řḗḿǿṽȧŀ ····]
route-settings-opt-pad-optimisation = [Ƥȧƌ ǿƥŧīḿīşȧŧīǿƞ ·····]
route-settings-opt-snapping = [Şƞȧƥƥīƞɠ ···]
route-settings-opt-optimiser = [Ǿƥŧīḿīşȧŧīǿƞ ḗƒƒǿřŧ ······]
route-settings-opt-corner = [Ƈǿřƞḗř şŧẏŀḗ ····]
route-settings-opt-posture = [Ƥǿşŧŭřḗ ··]
route-settings-opt-width = [Ŧřȧƈķ ẇīƌŧħ ····]
route-settings-opt-via = [Ṽīȧ şīẑḗ ···]
route-settings-opt-arc-radius = [Ȧřƈ řȧƌīŭş ···]
route-settings-opt-neck-down = [Ƞḗƈķ-ƌǿẇƞ ···]
route-settings-disabled-reason = [Ƞǿŧ ẏḗŧ řḗɠīşŧḗřḗƌ ƀẏ ŧħḗ īƞŧḗřȧƈŧīṽḗ řǿŭŧḗř. ···············]

## Board view arrangement (T2.137)
view-all-detached = [Ȧŀŀ ƀǿȧřƌ ṽīḗẇş ȧřḗ īƞ şḗƥȧřȧŧḗ ẇīƞƌǿẇş. ············]
view-reattach-all = [Řḗŧŭřƞ Ṽīḗẇş ŧǿ Ḿȧīƞ Ẇīƞƌǿẇ ·······]
view-tile-detach = [Ḓḗŧȧƈħ ŧǿ Ẇīƞƌǿẇ ····]

## Nets panel (T2.114)
panel-nets-title = [Ƞḗŧş ·]
panel-nets-no-board = [Ǿƥḗƞ ȧ ƀǿȧřƌ ŧǿ īƞşƥḗƈŧ ƞḗŧş. ·········]
nets-panel-loading = [Ƈǿḿƥŭŧīƞɠ ƞḗŧ şŧȧŧīşŧīƈş… ········]
nets-panel-no-nets = [Ƞǿ ƞḗŧş ǿƞ ŧħīş ƀǿȧřƌ. ·······]
nets-panel-no-matches = [Ƞǿ ƞḗŧş ḿȧŧƈħ ŧħḗ ƈŭřřḗƞŧ ƒīŀŧḗř. ···········]
nets-panel-count = [{$count} ƞḗŧş ··]
nets-panel-group-label = [Ɠřǿŭƥ: ·]
nets-col-name = [Ƞḗŧ Ƞȧḿḗ ··]
nets-col-class = [Ƞḗŧ Ƈŀȧşş ···]
nets-col-pads = [Ƥȧƌş ·]
nets-col-vias = [Ṽīȧş ·]
nets-col-routed-length = [Řǿŭŧḗƌ Ŀḗƞɠŧħ ····]
nets-col-unrouted = [Ŭƞřǿŭŧḗƌ ···]
nets-col-user-group = [Ŭşḗř Ɠřǿŭƥ ···]
nets-group-none = [Ƞǿƞḗ ·]
nets-group-constraint = [Ƈǿƞşŧřȧīƞŧ ···]
nets-group-user = [Ŭşḗř Ɠřǿŭƥş ····]
nets-constraint-clearance = [Ƈŀḗȧřȧƞƈḗ ···]
nets-constraint-track-width = [Ŧřȧƈķ Ẇīƌŧħ ····]
nets-constraint-via-diameter = [Ṽīȧ Ḓīȧḿḗŧḗř ····]
nets-constraint-hole-size = [Ħǿŀḗ Şīẑḗ ···]
nets-constraint-diff-width = [Ḓīƒƒ Ƥȧīř Ẇīƌŧħ ·····]
nets-constraint-diff-gap = [Ḓīƒƒ Ƥȧīř Ɠȧƥ ····]
nets-constraint-length = [Ŀḗƞɠŧħ ··]
nets-constraint-delay = [Ḓḗŀȧẏ ·]
nets-filter-all-classes = [Ȧŀŀ Ƈŀȧşşḗş ····]
nets-filter-all-groups = [Ȧŀŀ Ɠřǿŭƥş ···]
nets-user-groups-btn = [Ɠřǿŭƥş… ··]
nets-group-name-hint = [Ɠřǿŭƥ ƞȧḿḗ ···]
nets-group-patterns-hint = [Ƥȧŧŧḗřƞş (ḗ.ɠ. ŬŞƁ_*, ṼƇƇ*) ·········]
nets-group-add = [Ȧƌƌ ·]
nets-group-remove = [Řḗḿǿṽḗ ··]

## Software renderer notice (T2.121)
sw-renderer-reason-no-device = [ƞǿ Ṽŭŀķȧƞ 1.2 ƌḗṽīƈḗ ƒǿŭƞƌ ·········]
sw-renderer-notice = [Ŭşīƞɠ şǿƒŧẇȧřḗ řḗƞƌḗřḗř ({ $reason }). Ƥḗřƒǿřḿȧƞƈḗ ḿȧẏ ƀḗ řḗƌŭƈḗƌ. ······················]

## Shortcuts dialog (T2.123)
menu-configure-shortcuts = [Ƈǿƞƒīɠŭřḗ Ķḗẏƀǿȧřƌ Şħǿřŧƈŭŧş… ············]
dialog-shortcuts-title = [Ƈǿƞƒīɠŭřḗ Ķḗẏƀǿȧřƌ Şħǿřŧƈŭŧş ···········]
shortcuts-col-command = [Ƈǿḿḿȧƞƌ ··]
shortcuts-col-id = [ĪƊ]
shortcuts-col-shortcut = [Şħǿřŧƈŭŧ ···]
shortcuts-col-notes = [Ƞǿŧḗş ·]
shortcuts-empty-table = [Ƞǿ ƈǿḿḿȧƞƌş řḗɠīşŧḗřḗƌ. ·········]
shortcuts-context-label = [Ƈǿƞŧḗẋŧ: ···]
shortcuts-context-canvas = [Ƈȧƞṽȧş ··]
shortcuts-context-panel = [Ƥȧƞḗŀ ·]
shortcuts-context-text-field = [Ŧḗẋŧ ƒīḗŀƌ ····]
shortcuts-select-prompt = [Şḗŀḗƈŧ ȧ ƈǿḿḿȧƞƌ ƒřǿḿ ŧħḗ ŧȧƀŀḗ ŧǿ ṽīḗẇ ǿř ḗƌīŧ īŧş şħǿřŧƈŭŧş. ······················]
shortcuts-current-bindings = [Ƈŭřřḗƞŧ ƀīƞƌīƞɠş: ······]
shortcuts-none-bound = [(ƞǿƞḗ) ··]
shortcuts-capture-label = [Ƈȧƥŧŭřḗ şħǿřŧƈŭŧ ·····]
shortcuts-capture-idle = [Ƈȧƥŧŭřḗ şħǿřŧƈŭŧ ·····]
shortcuts-capture-listening = [Ŀīşŧḗƞīƞɠ… ƥřḗşş ŭƥ ŧǿ 4 ķḗẏş (Escape ŧǿ şŧǿƥ) ················]
shortcuts-capture-meta = [Ḿḗŧȧ ·]
shortcuts-btn-assign = [Ȧşşīɠƞ ··]
shortcuts-btn-reassign = [Řḗȧşşīɠƞ ···]
shortcuts-btn-cancel = [Ƈȧƞƈḗŀ ··]
shortcuts-btn-unbind = [Ŭƞƀīƞƌ ··]
shortcuts-btn-reset-cmd = [Řḗşḗŧ Ƈǿḿḿȧƞƌ ·····]
shortcuts-btn-reset-all = [Řḗşḗŧ ŧǿ Ɗḗƒȧŭŀŧş ······]
shortcuts-btn-close = [Ƈŀǿşḗ ·]
shortcuts-warn-meta = [Ḿḗŧȧ (Şŭƥḗř) ḿȧẏ ƀḗ īƞŧḗřƈḗƥŧḗƌ ƀẏ ŧħḗ ƌḗşķŧǿƥ. ···············]
shortcuts-err-bare-textfield = [Ŭƞḿǿƌīƒīḗƌ ķḗẏş ƈȧƞƞǿŧ ƀḗ ƀǿŭƞƌ īƞ Ŧḗẋŧ ƒīḗŀƌ ƈǿƞŧḗẋŧ. ···················]
shortcuts-warn-already-bound = [Ȧŀřḗȧƌẏ ƀǿŭƞƌ ŧǿ ŧħīş ƈǿḿḿȧƞƌ. ··········]
shortcuts-warn-conflict = [Ƈǿƞƒŀīƈŧş ẇīŧħ "{ $title }" ({ $id }). ··········]
shortcuts-warn-prefix = [Ƥřḗƒīẋ ƈǿƞƒŀīƈŧ ẇīŧħ "{ $title }" ({ $id }) ǿƞ { $seq }. ··················]
shortcuts-displaced-kde = [Ɗīşƥŀȧƈḗş ĶƊḖ: { $action } ({ $key }) ·········]
shortcuts-preset-label = [Ƥřḗşḗŧ: { $name } ····]
## Session restore (T2.146)
session-missing-file = [Ƈǿŭŀƌ ƞǿŧ řḗǿƥḗƞ { $path }: ƒīŀḗ ƞǿŧ ƒǿŭƞƌ. ·············]
