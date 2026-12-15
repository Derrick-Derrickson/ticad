//! Selection Rules panel: for the current selection, each rule kind with the value that applies
//! and the rule it comes from, editable in place (T3.040, REQ_RUL_012, ARCH_UI_016, UIG-095 to
//! UIG-099).
//!
//! The rows come from the resolver's explanation of each selected copper item
//! ([`Resolver::explain_item`]), computed on a worker thread whenever the board revision or the
//! selection changes. Items that differ show "(mixed)" (UIG-097). An edit changes the custom rule
//! that supplies the value (`rule.set`), or, when the value comes from a net class or the board
//! default, when several rules supply it, or when the user asks for an override, adds a rule
//! scoped to the selected items (`rule.add` with `A.UUID == '…'`). Jump to Rule opens the rule in
//! Board Setup's Design Rules page.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use egui::{Grid, RichText, TextEdit, Ui};
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_geom::{CopperIndex, CopperItem, ItemRef};
use ticad_model::numeric::LengthUnit;
use ticad_model::{Board, LayerId, Nm};
use ticad_rules::resolver::copper_subject;
use ticad_rules::{Resolver, RuleKind, RuleSet};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::fields::{eval_length_expr, format_length_field};

/// Stable panel identifier used in saved layouts and `panel.show selection_rules` (UIG-021).
pub const PANEL_ID: &str = "selection_rules";

/// A value the selected items share, or `Mixed` when they differ (UIG-097).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown<T> {
    One(T),
    Mixed,
}

impl<T: PartialEq + Clone> Shown<T> {
    fn merge(&mut self, other: &T) {
        if let Shown::One(v) = self
            && v != other
        {
            *self = Shown::Mixed;
        }
    }

    /// The shared value, or `None` when the items differ.
    pub fn one(&self) -> Option<&T> {
        match self {
            Shown::One(v) => Some(v),
            Shown::Mixed => None,
        }
    }
}

/// One rule kind as it applies to the selection: the resolved values and their sources (a rule
/// name, `net class X`, `board default` or `object override`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleRow {
    pub kind: RuleKind,
    pub min: Shown<Option<Nm>>,
    pub opt: Shown<Option<Nm>>,
    pub max: Shown<Option<Nm>>,
    /// The source of the minimum and the maximum.
    pub source: Shown<String>,
    /// The source of the preferred value.
    pub opt_source: Shown<String>,
}

/// Which value of a row an edit sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Min,
    Opt,
    Max,
}

impl Slot {
    fn key(self) -> &'static str {
        match self {
            Slot::Min => "min",
            Slot::Opt => "opt",
            Slot::Max => "max",
        }
    }
}

/// The rows for the copper items among `uuids`: each rule kind that applies to any of them, with
/// the values merged across the items. Items without copper (graphics, footprints) are skipped;
/// a kind that applies to some items and not others is mixed.
pub fn explain_selection(b: &Board, uuids: &[String]) -> Vec<RuleRow> {
    if uuids.is_empty() {
        return Vec::new();
    }
    let idx = CopperIndex::build(b);
    let res = Resolver::new(b);
    let mut rows: Vec<RuleRow> = Vec::new();
    let mut seen = 0usize;
    for u in uuids {
        let Some(c) = idx.items.iter().find(|c| copper_uuid(b, c.item) == Some(u.as_str())) else { continue };
        let explained = res.explain_item(b, copper_subject(c), own_layer(b, c));
        for row in rows.iter_mut() {
            if !explained.iter().any(|r| r.kind == row.kind) {
                row.min = Shown::Mixed;
                row.opt = Shown::Mixed;
                row.max = Shown::Mixed;
                row.source = Shown::Mixed;
                row.opt_source = Shown::Mixed;
            }
        }
        for r in explained {
            match rows.iter_mut().find(|x| x.kind == r.kind) {
                Some(row) => {
                    row.min.merge(&r.value.min);
                    row.opt.merge(&r.value.opt);
                    row.max.merge(&r.value.max);
                    row.source.merge(&r.limit_source);
                    row.opt_source.merge(&r.opt_source);
                }
                None => rows.push(RuleRow {
                    kind: r.kind,
                    min: if seen == 0 { Shown::One(r.value.min) } else { Shown::Mixed },
                    opt: if seen == 0 { Shown::One(r.value.opt) } else { Shown::Mixed },
                    max: if seen == 0 { Shown::One(r.value.max) } else { Shown::Mixed },
                    source: if seen == 0 { Shown::One(r.limit_source) } else { Shown::Mixed },
                    opt_source: if seen == 0 { Shown::One(r.opt_source) } else { Shown::Mixed },
                }),
            }
        }
        seen += 1;
    }
    rows
}

/// The layer a copper item is on when it is on one layer only (a track, a one-layer pad).
fn own_layer(b: &Board, c: &CopperItem) -> Option<LayerId> {
    let mut it = c.layers.iter().filter(|l| b.copper_layers().contains(*l));
    match (it.next(), it.next()) {
        (Some(l), None) => Some(l),
        _ => None,
    }
}

/// The uuid of a copper entry's item.
fn copper_uuid(b: &Board, it: ItemRef) -> Option<&str> {
    Some(match it {
        ItemRef::Track(i) => b.tracks.nth(i as usize)?.uuid.as_str(),
        ItemRef::Via(i) => b.vias.nth(i as usize)?.uuid.as_str(),
        ItemRef::Pad { fp, pad } => b.footprints.nth(fp as usize)?.pads.get(pad as usize)?.uuid.as_str(),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize)?.uuid.as_str(),
        ItemRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?.uuid.as_str(),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize)?.uuid.as_str(),
        _ => return None,
    })
}

/// The kinds whose values are lengths, which the panel edits.
fn is_length(kind: &RuleKind) -> bool {
    matches!(
        kind,
        RuleKind::TrackWidth
            | RuleKind::ViaDiameter
            | RuleKind::HoleSize
            | RuleKind::AnnularWidth
            | RuleKind::Clearance
            | RuleKind::HoleClearance
            | RuleKind::DiffPairWidth
            | RuleKind::DiffPairGap
    )
}

/// The query the shown rows answer: the board revision and the selection.
type Query = (u64, Vec<String>);

pub struct SelectionRulesPanel {
    rows: Vec<RuleRow>,
    shown_for: Option<Query>,
    running: Option<(Query, Receiver<Vec<RuleRow>>)>,
    override_mode: bool,
    drafts: BTreeMap<(String, &'static str), String>,
    error: Option<String>,
}

impl Default for SelectionRulesPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionRulesPanel {
    pub fn new() -> Self {
        Self { rows: Vec::new(), shown_for: None, running: None, override_mode: false, drafts: BTreeMap::new(), error: None }
    }

    /// Default placement: hidden on the trailing dock edge until opened.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Selection Rules panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// The rows shown.
    pub fn rows(&self) -> &[RuleRow] {
        &self.rows
    }

    /// The row of `kind`, if it applies to the selection.
    pub fn row(&self, kind: &RuleKind) -> Option<&RuleRow> {
        self.rows.iter().find(|r| &r.kind == kind)
    }

    /// The selection the shown rows are for.
    pub fn shown_selection(&self) -> Option<&[String]> {
        self.shown_for.as_ref().map(|q| q.1.as_slice())
    }

    /// Whether an edit adds an override rule for the selection even when one rule supplies the
    /// value.
    pub fn set_override_mode(&mut self, on: bool) {
        self.override_mode = on;
    }

    /// The reason the last edit was refused (UIG-098).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Start the resolver query for the current board and selection on a worker thread when they
    /// changed, and take its result when it is ready. Returns `true` when the shown rows are for
    /// the current board and selection.
    pub fn refresh(&mut self, state: &ShellState) -> bool {
        let Some(snap) = state.snapshot.clone() else {
            self.rows.clear();
            self.shown_for = None;
            return true;
        };
        let query: Query = (snap.rev, selection_uuids(state));
        if let Some((q, rx)) = &self.running
            && let Ok(rows) = rx.try_recv()
        {
            self.shown_for = Some(q.clone());
            self.rows = rows;
            self.running = None;
        }
        if self.shown_for.as_ref() == Some(&query) {
            return true;
        }
        if self.running.as_ref().is_none_or(|(q, _)| q != &query) {
            let (tx, rx) = mpsc::channel();
            let board: Arc<Board> = snap.board.clone();
            let uuids = query.1.clone();
            std::thread::spawn(move || {
                let _ = tx.send(explain_selection(&board, &uuids));
            });
            self.running = Some((query, rx));
        }
        false
    }

    /// Set the value `slot` of the rule kind `kind` for the selection to the length `text` (an
    /// expression with an optional unit). The rule that supplies the value is changed when there
    /// is one and override mode is off; otherwise an override rule scoped to the selected items
    /// is added. A value that is not a length or is negative is refused, and the board is not
    /// changed (UIG-098).
    pub fn edit_value(&mut self, state: &mut ShellState, kind: &RuleKind, slot: Slot, text: &str) -> Result<(), String> {
        let result = self.edit_inner(state, kind, slot, text);
        match &result {
            Ok(()) => self.error = None,
            Err(e) => {
                self.error = Some(e.clone());
                state.status.set_transient(e.clone());
            }
        }
        result
    }

    fn edit_inner(&mut self, state: &mut ShellState, kind: &RuleKind, slot: Slot, text: &str) -> Result<(), String> {
        let Some(snap) = state.snapshot.clone() else {
            return Err(tr!("selection-rules-no-board", context: "Selection rules panel: no board is open"));
        };
        if !is_length(kind) {
            return Err(tr!("selection-rules-not-length", context: "Selection rules panel: an edit was refused because the rule kind is not a length"));
        }
        let Some(row) = self.row(kind).cloned() else {
            return Err(tr!("selection-rules-no-row", context: "Selection rules panel: the rule kind does not apply to the selection"));
        };
        let current = match slot {
            Slot::Min => row.min.one().copied().flatten(),
            Slot::Opt => row.opt.one().copied().flatten(),
            Slot::Max => row.max.one().copied().flatten(),
        };
        let nm = eval_length_expr(text.trim(), current.unwrap_or(0), active_unit(state))?;
        if nm < 0 {
            return Err(tr!("selection-rules-negative", context: "Selection rules panel: an edit was refused because the value is negative"));
        }
        let value = format!("{}={}", slot.key(), ticad_model::units::fmt_mm(nm));
        let source = match slot {
            Slot::Opt => row.opt_source.one().cloned(),
            Slot::Min | Slot::Max => row.source.one().cloned(),
        };
        let rules = RuleSet::parse(&snap.board.custom_rules);
        match source.filter(|s| !self.override_mode && rules.iter().any(|r| &r.name == s)) {
            Some(rule) => state.send_command("rule.set", Params::new().text("name", &rule).text("values", &value)),
            None => {
                let uuids = self.shown_selection().map(<[String]>::to_vec).unwrap_or_default();
                if uuids.is_empty() {
                    return Err(tr!("selection-rules-nothing-selected", context: "Selection rules panel: nothing is selected"));
                }
                let scope = uuids.iter().map(|u| format!("A.UUID == '{u}'")).collect::<Vec<_>>().join(" || ");
                let mut n = 1;
                let name = loop {
                    let name = format!("selection_{}_{n}", kind.as_str());
                    if !rules.iter().any(|r| r.name == name) {
                        break name;
                    }
                    n += 1;
                };
                let p = Params::new().text("name", &name).text("kind", kind.as_str()).text("scope_a", &scope).text("scope_b", "-").text("values", &value);
                state.send_command("rule.add", p);
            }
        }
        Ok(())
    }

    fn value_field(&mut self, ui: &mut Ui, state: &mut ShellState, row: &RuleRow, slot: Slot, unit: LengthUnit) {
        let shown = match slot {
            Slot::Min => &row.min,
            Slot::Opt => &row.opt,
            Slot::Max => &row.max,
        };
        let text = match shown {
            Shown::One(Some(v)) => format_value(&row.kind, *v, unit),
            Shown::One(None) => String::new(),
            Shown::Mixed => String::new(),
        };
        let key = (row.kind.as_str().to_owned(), slot.key());
        let hint = match shown {
            Shown::Mixed => tr!("selection-rules-mixed", context: "Selection rules panel: the selected items have different values (UIG-097)"),
            _ => String::new(),
        };
        if !is_length(&row.kind) {
            ui.label(if text.is_empty() { hint } else { text });
            return;
        }
        let draft = self.drafts.entry(key.clone()).or_insert_with(|| text.clone());
        let resp = ui.add(TextEdit::singleline(draft).hint_text(hint).desired_width(80.0));
        if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drafts.remove(&key);
            resp.surrender_focus();
            return;
        }
        if resp.lost_focus() {
            let draft = self.drafts.remove(&key).unwrap_or_default();
            if draft.trim() != text.trim() && !draft.trim().is_empty() {
                let kind = row.kind.clone();
                let _ = self.edit_value(state, &kind, slot, &draft);
            }
        } else if !resp.has_focus() {
            self.drafts.insert(key, text);
        }
    }
}

impl Panel for SelectionRulesPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-selection-rules-title", context: "Title of the Selection Rules panel")
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        if !self.refresh(state) {
            ui.ctx().request_repaint();
        }
        if self.shown_selection().is_none_or(<[String]>::is_empty) || self.rows.is_empty() {
            ui.label(
                RichText::new(tr!("selection-rules-empty", context: "Selection rules panel: nothing with copper is selected"))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            return;
        }
        let unit = active_unit(state);
        ui.checkbox(
            &mut self.override_mode,
            tr!("selection-rules-override", context: "Selection rules panel: checkbox; an edit adds a rule for the selected items instead of changing the rule that applies"),
        );
        ui.add_space(tokens.space_s);
        let rows = self.rows.clone();
        let mixed = tr!("selection-rules-mixed", context: "Selection rules panel: the selected items have different values (UIG-097)");
        Grid::new("selection_rules_grid").num_columns(5).striped(true).spacing([tokens.space_m, tokens.space_s]).show(ui, |ui| {
            ui.label(RichText::new(tr!("selection-rules-col-rule", context: "Selection rules panel column: rule kind")).strong());
            ui.label(RichText::new(tr!("selection-rules-col-min", context: "Selection rules panel column: minimum")).strong());
            ui.label(RichText::new(tr!("selection-rules-col-opt", context: "Selection rules panel column: preferred value")).strong());
            ui.label(RichText::new(tr!("selection-rules-col-max", context: "Selection rules panel column: maximum")).strong());
            ui.label(RichText::new(tr!("selection-rules-col-source", context: "Selection rules panel column: the rule or default the value comes from")).strong());
            ui.end_row();
            let rules = state.snapshot.as_ref().map(|s| RuleSet::parse(&s.board.custom_rules)).unwrap_or_default();
            for row in &rows {
                ui.label(row.kind.as_str());
                self.value_field(ui, state, row, Slot::Min, unit);
                self.value_field(ui, state, row, Slot::Opt, unit);
                self.value_field(ui, state, row, Slot::Max, unit);
                ui.horizontal(|ui| match &row.source {
                    Shown::One(src) => {
                        ui.label(src);
                        if rules.iter().any(|r| &r.name == src)
                            && ui.small_button(tr!("selection-rules-jump", context: "Selection rules panel: button that opens the rule in the rule editor")).clicked()
                        {
                            state.send_command("board.setup", Params::new().text("page", "design_rules"));
                            state.pending_open_rule = Some(src.clone());
                        }
                    }
                    Shown::Mixed => {
                        ui.label(RichText::new(&mixed).color(tokens.fg_inactive));
                    }
                });
                ui.end_row();
            }
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(tokens.fg_negative));
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// A value of `kind` as text: a length in `unit`; counts and other kinds as plain numbers.
fn format_value(kind: &RuleKind, v: Nm, unit: LengthUnit) -> String {
    if is_length(kind) { format_length_field(v, unit) } else { v.to_string() }
}

fn selection_uuids(state: &ShellState) -> Vec<String> {
    state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.selection().items()))
        .unwrap_or_else(|| state.editor.selection.items().to_vec())
}

fn active_unit(state: &ShellState) -> LengthUnit {
    state.units_handle.as_ref().map_or_else(|| state.editor.display_unit(), |u| u.get().unit)
}
