//! Violations panel navigation, severity context menu, and rule-link actions
//! (T2.159, REQ_RUL_157, REQ_RUL_164, REQ_RUL_165, ARCH_UI_017).

use std::collections::HashSet;
use std::sync::Arc;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_drc::Severity;
use ticad_edit::violation_view::{severity_command_target, ViolationRow};
use ticad_engine::command::Params;

use crate::app::ShellState;
use crate::icons::IconSize;
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{DisplayEntry, ItemTableState, SortSpec};

/// Cache key for [`sync_violation_nav_bridge`] so the published panel order is only
/// rebuilt when the board/revision, row model, or table projection changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViolationNavCacheKey {
    board_ptr: usize,
    snapshot_rev: u64,
    model_version: u64,
    filter: String,
    sort: Option<SortSpec>,
    group_by: Option<usize>,
    collapsed_groups: HashSet<String>,
}

/// Active context menu state for a violation row in the Violations panel.
#[derive(Clone, Debug)]
pub struct ViolationContextMenu {
    pub row: ViolationRow,
    pub pos: egui::Pos2,
}

/// Collect `rows` in the exact display order of `table_state.entries()`.
pub fn ordered_panel_rows(rows: &[ViolationRow], table_state: &ItemTableState) -> Vec<ViolationRow> {
    let entries = table_state.entries();
    if entries.is_empty() {
        return rows.to_vec();
    }
    entries
        .iter()
        .filter_map(|entry| match entry {
            DisplayEntry::Row { row_idx } => rows.get(*row_idx).cloned(),
            DisplayEntry::Group { .. } => None,
        })
        .collect()
}

/// Publish the visible Violations panel row order to `state.violation_nav_handle` so
/// `drc.next` and `drc.prev` invoked from the canvas step in the panel's exact order.
pub fn sync_violation_nav_bridge(
    state: &ShellState,
    snapshot: &Snapshot,
    model_version: u64,
    rows: &[ViolationRow],
    table_state: &ItemTableState,
    cache_key: &mut Option<ViolationNavCacheKey>,
) {
    let Some(handle) = &state.violation_nav_handle else {
        return;
    };
    let key = ViolationNavCacheKey {
        board_ptr: Arc::as_ptr(&snapshot.board) as usize,
        snapshot_rev: snapshot.rev,
        model_version,
        filter: table_state.filter.clone(),
        sort: table_state.sort,
        group_by: table_state.group_by,
        collapsed_groups: table_state.collapsed_groups.clone(),
    };
    if cache_key.as_ref() == Some(&key) {
        return;
    }
    handle.set(snapshot.rev, ordered_panel_rows(rows, table_state));
    *cache_key = Some(key);
}

/// Draw the Previous / Next violation stepping buttons in the Violations panel toolbar.
pub fn draw_nav_buttons(ui: &mut egui::Ui, tokens: &Tokens, state: &mut ShellState) {
    let prev_lbl = tr!(
        "violations-nav-prev",
        context: "Button to step to the previous DRC violation in the Violations panel"
    );
    let next_lbl = tr!(
        "violations-nav-next",
        context: "Button to step to the next DRC violation in the Violations panel"
    );

    let prev_btn = match state
        .icons
        .image(ui, "nav-prev", IconSize::Menu, tokens.fg_text)
    {
        Some(img) => egui::Button::image(img),
        None => egui::Button::new(String::new()),
    }
    .min_size(egui::vec2(24.0, 24.0));
    let prev_resp = ui.add(prev_btn).on_hover_text(prev_lbl.clone());
    crate::a11y::label_response(&prev_resp, egui::accesskit::Role::Button, &prev_lbl);
    if prev_resp.clicked() {
        state.send_command("drc.prev", Params::new());
    }

    let next_btn = match state
        .icons
        .image(ui, "nav-next", IconSize::Menu, tokens.fg_text)
    {
        Some(img) => egui::Button::image(img),
        None => egui::Button::new(String::new()),
    }
    .min_size(egui::vec2(24.0, 24.0));
    let next_resp = ui.add(next_btn).on_hover_text(next_lbl.clone());
    crate::a11y::label_response(&next_resp, egui::accesskit::Role::Button, &next_lbl);
    if next_resp.clicked() {
        state.send_command("drc.next", Params::new());
    }
}

/// A library check's marker opens the list of differences (`REQ_BRD_183`): `lib.compare` on its
/// footprint, shown in the Console. Does nothing for other checks.
pub(crate) fn open_library_differences(state: &mut ShellState, check: &str, item_uuids: &[String]) {
    if !matches!(check, "lib_footprint_mismatch" | "lib_footprint_issues") {
        return;
    }
    let Some(uuid) = item_uuids.first() else {
        return;
    };
    state.send_command("panel.show", Params::new().text("id", crate::panels::console::PANEL_ID));
    state.send_command("lib.compare", Params::new().text("scope", uuid));
}

/// Draw the violation row context menu (Set Severity: Error/Warning/Ignore, Open Rule).
pub fn draw_context_menu(
    ctx: &egui::Context,
    tokens: &Tokens,
    state: &mut ShellState,
    snapshot: &Snapshot,
    menu_slot: &mut Option<ViolationContextMenu>,
) {
    let Some(menu) = menu_slot.clone() else {
        return;
    };

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *menu_slot = None;
        return;
    }

    let mut close_menu = false;
    let area_resp = egui::Area::new(egui::Id::unique("violations_row_context_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(menu.pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(tokens.bg_window)
                .stroke(egui::Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(egui::Margin::same(tokens.space_s as i8))
                .show(ui, |ui| {
                    ui.set_min_width(180.0);

                    let target = severity_command_target(&menu.row, &snapshot.board);
                    for (sev, label) in [
                        (
                            Severity::Error,
                            tr!(
                                "violations-ctx-set-error",
                                context: "Context menu item to set violation type severity to Error"
                            ),
                        ),
                        (
                            Severity::Warning,
                            tr!(
                                "violations-ctx-set-warning",
                                context: "Context menu item to set violation type severity to Warning"
                            ),
                        ),
                        (
                            Severity::Ignore,
                            tr!(
                                "violations-ctx-set-ignore",
                                context: "Context menu item to set violation type severity to Ignore"
                            ),
                        ),
                    ] {
                        let sev_arg = match sev {
                            Severity::Error => "error",
                            Severity::Warning => "warning",
                            Severity::Ignore => "ignore",
                        };
                        let resp = ui.button(RichText::new(&label).font(tokens.text_body.clone()));
                        crate::a11y::label_response(&resp, egui::accesskit::Role::MenuItem, &label);
                        if resp.clicked() {
                            state.send_command(
                                "check.severity",
                                Params::new()
                                    .text("name", &target)
                                    .text("severity", sev_arg),
                            );
                            close_menu = true;
                        }
                    }

                    ui.separator();

                    let open_rule_lbl = tr!(
                        "violations-ctx-open-rule",
                        context: "Context menu item to open Board Setup at the rule that produced the violation"
                    );
                    let open_resp =
                        ui.button(RichText::new(&open_rule_lbl).font(tokens.text_body.clone()));
                    crate::a11y::label_response(
                        &open_resp,
                        egui::accesskit::Role::MenuItem,
                        &open_rule_lbl,
                    );
                    if open_resp.clicked() {
                        state.send_command(
                            "board.setup",
                            Params::new().text("page", "design_rules"),
                        );
                        state.pending_open_rule = Some(menu.row.rule.clone());
                        close_menu = true;
                    }
                });
        });

    let clicked_outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area_resp.response.rect.contains(p))
    });
    if close_menu || clicked_outside {
        *menu_slot = None;
    }
}
