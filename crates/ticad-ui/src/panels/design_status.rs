//! Dockable Design Status summary panel (`REQ_RUL_183`, `ARCH_UI_017`, `UIG-099`, `UIG-103`).
//!
//! Displays unrouted connections, DRC counts by severity, out-of-date copper zones, and waived
//! items from published snapshot and [`ViolationSource`] data without running any engine work
//! on the UI thread.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_drc::Severity;
use ticad_edit::violation_view::{
    effective_row_severity, SeverityFilter, SnapshotViolationSource, ViolationSource,
};
use ticad_engine::command::{Params, Value};

use crate::app::{Shell, ShellState};
use crate::notifications::stale_zone_count;
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::status_unrouted::{unrouted_count_from_snapshot, NEXT_UNROUTED_COMMAND};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show design_status` (UIG-021).
pub const PANEL_ID: &str = "design_status";

/// Aggregated design status counts derived from published snapshot and violation source data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesignStatusSummary {
    pub unrouted_connections: Option<usize>,
    pub drc_errors: usize,
    pub drc_warnings: usize,
    pub drc_ignored: usize,
    pub waived_items: usize,
    pub stale_zones: usize,
    pub drc_has_run: bool,
    pub drc_stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SummaryCacheKey {
    board_ptr: usize,
    snapshot_rev: u64,
    markers_ptr: usize,
    violations_ptr: usize,
    conn_ptr: usize,
    stale_zones_ptr: usize,
    drc_stale: bool,
}

/// Dockable Design Status summary panel (`REQ_RUL_183`).
pub struct DesignStatusPanel {
    title: String,
    source: Box<dyn ViolationSource>,
    last_drc_rev: Option<u64>,
    cached_key: Option<SummaryCacheKey>,
    summary: Option<DesignStatusSummary>,
}

impl Default for DesignStatusPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl DesignStatusPanel {
    /// Create the default Design Status panel backed by [`SnapshotViolationSource`].
    pub fn new() -> Self {
        Self::with_source(Box::new(SnapshotViolationSource))
    }

    /// Create a Design Status panel backed by a custom [`ViolationSource`].
    pub fn with_source(source: Box<dyn ViolationSource>) -> Self {
        Self {
            title: tr!(
                "panel-design-status-title",
                context: "Title of the Design Status panel"
            ),
            source,
            last_drc_rev: None,
            cached_key: None,
            summary: None,
        }
    }

    /// Default placement: hidden on the trailing dock edge until opened via `View > Panels` or `panel.show design_status`.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Design Status panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Most recently computed [`DesignStatusSummary`], if a board snapshot is loaded.
    pub fn summary(&self) -> Option<&DesignStatusSummary> {
        self.summary.as_ref()
    }

    /// Compute a [`DesignStatusSummary`] directly from published snapshot and violation-source data.
    pub fn compute_summary(
        snapshot: &Snapshot,
        source: &dyn ViolationSource,
        drc_stale: bool,
    ) -> DesignStatusSummary {
        let markers_store = ticad_engine::markers::any_from_snapshot(snapshot);
        let violations_arc = snapshot.violations();
        let rows = source.violations(snapshot);
        let drc_has_run =
            markers_store.is_some() || violations_arc.is_some() || !rows.is_empty();

        let mut drc_errors = 0usize;
        let mut drc_warnings = 0usize;
        let mut drc_ignored = 0usize;
        let mut waived_items = 0usize;

        for row in rows {
            let sev = effective_row_severity(&row, &snapshot.board).unwrap_or(Severity::Ignore);
            if row.waived {
                waived_items += 1;
            } else {
                match sev {
                    Severity::Error => drc_errors += 1,
                    Severity::Warning => drc_warnings += 1,
                    Severity::Ignore => drc_ignored += 1,
                }
            }
        }

        if !drc_has_run {
            waived_items = ticad_model::waivers::kicad_exclusions(&snapshot.board.waivers).len();
        }

        DesignStatusSummary {
            unrouted_connections: unrouted_count_from_snapshot(snapshot),
            drc_errors,
            drc_warnings,
            drc_ignored,
            waived_items,
            stale_zones: stale_zone_count(snapshot),
            drc_has_run,
            drc_stale: !drc_has_run && drc_stale,
        }
    }

    fn rebuild_if_needed(&mut self, snapshot: &Snapshot) {
        let markers_store = ticad_engine::markers::any_from_snapshot(snapshot);
        let violations_arc = snapshot.violations();
        let drc_present = markers_store.is_some() || violations_arc.is_some();
        if drc_present {
            self.last_drc_rev = Some(snapshot.rev);
        }
        let drc_stale = !drc_present && self.last_drc_rev.is_some();

        let conn_ptr = snapshot
            .resolved_connectivity()
            .map_or(0, |c| std::ptr::from_ref(c) as usize);
        let stale_zones_ptr = snapshot
            .stage(ticad_engine::pipeline::zones::KEY)
            .map_or(0, |z| Arc::as_ptr(z).cast::<()>() as usize);

        let key = SummaryCacheKey {
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            snapshot_rev: snapshot.rev,
            markers_ptr: markers_store.as_ref().map_or(0, |a| Arc::as_ptr(a) as usize),
            violations_ptr: violations_arc.map_or(0, |a| Arc::as_ptr(a) as usize),
            conn_ptr,
            stale_zones_ptr,
            drc_stale,
        };
        if self.cached_key.as_ref() == Some(&key) {
            return;
        }
        self.cached_key = Some(key);
        self.summary = Some(Self::compute_summary(
            snapshot,
            self.source.as_ref(),
            drc_stale,
        ));
    }
}

impl Panel for DesignStatusPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snapshot) = state.snapshot.clone() else {
            self.cached_key = None;
            self.summary = None;
            let msg = tr!(
                "design-status-empty-no-board",
                context: "Empty state placeholder in Design Status panel when no board is open"
            );
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(&msg)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_inactive),
                )
                .selectable(true),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &msg);
            return;
        };

        self.rebuild_if_needed(&snapshot);
        let Some(summary) = self.summary.clone() else {
            return;
        };

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                ui.spacing_mut().item_spacing.y = tokens.space_s;

                section_heading(
                    ui,
                    &tokens,
                    &tr!(
                        "design-status-section-connectivity",
                        context: "Connectivity section heading in Design Status panel"
                    ),
                );
                let unrouted_label = match summary.unrouted_connections {
                    Some(count) => tr!(
                        "design-status-unrouted",
                        context: "Unrouted connections count link in Design Status panel",
                        count = count
                    ),
                    None => tr!(
                        "design-status-unrouted-unknown",
                        context: "Unrouted connections link when connectivity is not yet computed"
                    ),
                };
                let unrouted_color = match summary.unrouted_connections {
                    Some(n) if n > 0 => tokens.fg_link,
                    _ => tokens.fg_text,
                };
                if status_link(ui, &tokens, &unrouted_label, unrouted_color) {
                    if summary.unrouted_connections.unwrap_or(0) > 0 {
                        state.send_command(NEXT_UNROUTED_COMMAND, Params::new());
                    } else {
                        show_panel_command(state, crate::panels::nets::PANEL_ID);
                    }
                }

                ui.add_space(tokens.space_m);
                section_heading(
                    ui,
                    &tokens,
                    &tr!(
                        "design-status-section-drc",
                        context: "Design Rule Check section heading in Design Status panel"
                    ),
                );
                if !summary.drc_has_run {
                    let status_text = if summary.drc_stale {
                        tr!(
                            "design-status-drc-stale",
                            context: "Warning in Design Status panel when DRC results are out of date"
                        )
                    } else {
                        tr!(
                            "design-status-drc-not-run",
                            context: "Placeholder in Design Status panel when DRC has not been run yet"
                        )
                    };
                    let status_color = if summary.drc_stale {
                        tokens.fg_neutral
                    } else {
                        tokens.fg_inactive
                    };
                    let resp = ui.add(
                        egui::Label::new(
                            RichText::new(&status_text)
                                .font(tokens.text_body.clone())
                                .color(status_color),
                        )
                        .selectable(true),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &status_text);
                    let run_drc_label = tr!(
                        "design-status-run-drc",
                        context: "Action link in Design Status panel to run DRC"
                    );
                    if status_link(ui, &tokens, &run_drc_label, tokens.fg_link) {
                        state.send_command("check.drc", Params::new());
                    }
                } else {
                    let err_label = tr!(
                        "design-status-drc-errors",
                        context: "DRC error count link in Design Status panel",
                        count = summary.drc_errors
                    );
                    let err_color = if summary.drc_errors > 0 {
                        tokens.fg_negative
                    } else {
                        tokens.fg_link
                    };
                    if status_link(ui, &tokens, &err_label, err_color) {
                        open_violations_filtered(
                            state,
                            SeverityFilter {
                                show_errors: true,
                                show_warnings: false,
                                show_ignored: false,
                                show_waived: false,
                            },
                        );
                    }

                    let warn_label = tr!(
                        "design-status-drc-warnings",
                        context: "DRC warning count link in Design Status panel",
                        count = summary.drc_warnings
                    );
                    let warn_color = if summary.drc_warnings > 0 {
                        tokens.fg_neutral
                    } else {
                        tokens.fg_link
                    };
                    if status_link(ui, &tokens, &warn_label, warn_color) {
                        open_violations_filtered(
                            state,
                            SeverityFilter {
                                show_errors: false,
                                show_warnings: true,
                                show_ignored: false,
                                show_waived: false,
                            },
                        );
                    }

                    let ign_label = tr!(
                        "design-status-drc-ignored",
                        context: "DRC ignored count link in Design Status panel",
                        count = summary.drc_ignored
                    );
                    if status_link(ui, &tokens, &ign_label, tokens.fg_link) {
                        open_violations_filtered(
                            state,
                            SeverityFilter {
                                show_errors: false,
                                show_warnings: false,
                                show_ignored: true,
                                show_waived: false,
                            },
                        );
                    }
                }

                let waived_label = tr!(
                    "design-status-waived",
                    context: "Waived DRC items count link in Design Status panel",
                    count = summary.waived_items
                );
                if status_link(ui, &tokens, &waived_label, tokens.fg_link) {
                    open_violations_filtered(state, SeverityFilter::default());
                }

                ui.add_space(tokens.space_m);
                section_heading(
                    ui,
                    &tokens,
                    &tr!(
                        "design-status-section-zones",
                        context: "Copper zones section heading in Design Status panel"
                    ),
                );
                let zones_label = tr!(
                    "design-status-stale-zones",
                    context: "Out-of-date copper zones count link in Design Status panel",
                    count = summary.stale_zones
                );
                let zones_color = if summary.stale_zones > 0 {
                    tokens.fg_neutral
                } else {
                    tokens.fg_link
                };
                if status_link(ui, &tokens, &zones_label, zones_color) {
                    state.send_command("zone.fill_stale", Params::new());
                }
            });
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn section_heading(ui: &mut egui::Ui, tokens: &Tokens, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(tokens.text_heading.clone())
                .color(tokens.fg_text),
        )
        .selectable(true),
    );
}

fn status_link(ui: &mut egui::Ui, tokens: &Tokens, label: &str, color: egui::Color32) -> bool {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(tokens.text_body.clone())
            .color(color),
    )
    .frame(false)
    .min_size(egui::vec2(0.0, 24.0));
    let resp = ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::a11y::label_response(&resp, egui::accesskit::Role::Link, label);
    resp.clicked()
}

fn show_panel_command(state: &mut ShellState, panel_id: &str) {
    let mut map = BTreeMap::new();
    map.insert("id".to_owned(), Value::Text(panel_id.to_owned()));
    state.send_command("panel.show", Params(map));
}

fn open_violations_filtered(state: &mut ShellState, filter: SeverityFilter) {
    state.pending_violations_filter = Some(filter);
    show_panel_command(state, crate::panels::violations::PANEL_ID);
}
