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

# Warning when reloading modified board file fails
live-reload-failed = [řḗŀǿȧƌ ǿƒ { $path } ƒȧīŀḗƌ (řḗŧřẏīƞɠ): { $error } ·············]

# Status when reloading board file changed on disk
live-reloading = [řḗŀǿȧƌīƞɠ { $path } (ċħȧƞɠḗƌ ǿƞ ƌīşķ) ·············]

# Warning when external file change is skipped due to unsaved local edits
live-unsaved-skip = [{ $path } ċħȧƞɠḗƌ ǿƞ ƌīşķ; ƞǿŧ řḗŀǿȧƌḗƌ ƀḗċȧŭşḗ ẏǿŭ ħȧṽḗ ŭƞşȧṽḗƌ ḗƌīŧş ħḗřḗ (şȧṽḗ ŧħḗḿ, ǿř řḗǿƥḗƞ ŧħḗ ƀǿȧřƌ, ŧǿ ƒǿŀŀǿẇ ŧħḗ ƒīŀḗ ȧɠȧīƞ) ············································]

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

# Active snap grid spacing in the status bar
status-grid = [Ɠřīƌ: { $grid } ····]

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
