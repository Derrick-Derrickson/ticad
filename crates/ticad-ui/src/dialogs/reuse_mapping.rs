//! Manual mapping dialog for layout reuse (T3.083, REQ_BRD_169, UIG-090, UIG-092, UIG-100
//! to UIG-103).
//!
//! It serves any reuse command: when a command's reply holds
//! [`PartialMapping`] lines, the dialog lists each source component beside its target, offers
//! the compatible candidates for the unmatched ones, and confirming sends the same command
//! again with the completed `map=` parameter.

use std::path::PathBuf;

use egui::accesskit::Role;
use egui::{Align2, RichText, Vec2};
use ticad_core::jobs::{JobClass, JobHandle};
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::reuse::{empty_mapping, Conflict, Mapping, PartialMapping};
use ticad_model::board::Board;

use crate::a11y;
use crate::app::ShellState;
use crate::tr;

/// A reuse command that came back with a partial mapping: what to send again.
#[derive(Clone, Debug)]
pub struct ReuseRequest {
    pub command: String,
    pub params: Params,
    /// Sent from the command line, so it is sent again that way.
    pub from_cmdline: bool,
    pub partial: Vec<PartialMapping>,
}

/// A component as a row or a drop-down shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Component {
    /// Its name in mapping text: the reference, or the UUID where references repeat.
    pub name: String,
    pub uuid: String,
    pub reference: String,
    pub value: String,
    pub footprint: String,
}

/// One source component and its target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingRow {
    /// Which target set of the request the row belongs to.
    pub set: usize,
    pub source: Component,
    /// The target's name in mapping text.
    pub target: Option<String>,
    /// Matched by the command: shown filled, without a chooser.
    pub fixed: bool,
    /// The candidates with the source's footprint; empty for a fixed row.
    pub choices: Vec<Component>,
    /// The matched target of a fixed row.
    matched: Component,
}

impl MappingRow {
    /// The component the row maps to.
    pub fn chosen(&self) -> Option<&Component> {
        if self.fixed {
            return Some(&self.matched);
        }
        let name = self.target.as_deref()?;
        self.choices.iter().find(|c| c.name == name)
    }
}

type Prepared = Result<(Vec<Mapping>, Vec<MappingRow>), String>;

fn component(board: &Board, name: &str, uuid: &str) -> Component {
    let footprint = board.footprints.iter().find(|f| f.uuid == uuid);
    let text = |s: Option<&String>| s.cloned().unwrap_or_default();
    Component {
        name: name.to_owned(),
        uuid: uuid.to_owned(),
        reference: text(footprint.map(|f| &f.reference)),
        value: text(footprint.map(|f| &f.value)),
        footprint: text(footprint.map(|f| &f.lib_id)),
    }
}

/// The rows of the dialog. Runs in a job: it walks the whole board (UIG-107).
fn prepare(board: &Board, partial: &[PartialMapping]) -> Prepared {
    let mut mappings = Vec::new();
    let mut rows = Vec::new();
    for (set, p) in partial.iter().enumerate() {
        let mut mapping = empty_mapping(board, &p.source, &p.candidates).map_err(|e| e.to_string())?;
        mapping.apply_text(&p.map).map_err(|e| e.to_string())?;
        for name in mapping.source_names() {
            let candidate = |target: &str| {
                mapping.candidate_uuid(target).map(|uuid| component(board, target, uuid))
            };
            let target = mapping.target_of(name).map_err(|e| e.to_string())?;
            let choices = match target {
                Some(_) => Vec::new(),
                None => mapping
                    .compatible_targets(name)
                    .and_then(|list| list.into_iter().map(candidate).collect())
                    .map_err(|e| e.to_string())?,
            };
            rows.push(MappingRow {
                set,
                source: component(board, name, mapping.source_uuid(name).map_err(|e| e.to_string())?),
                target: target.map(str::to_owned),
                fixed: target.is_some(),
                choices,
                matched: target.map(candidate).transpose().map_err(|e| e.to_string())?.unwrap_or_default(),
            });
        }
        mappings.push(mapping);
    }
    Ok((mappings, rows))
}

fn refusal(conflict: &Conflict, source: &str) -> String {
    match conflict {
        Conflict::SharedTarget { target, sources } => tr!(
            "reuse-mapping-refused-shared",
            context: "Why a target choice is refused: another component already has it",
            target = target.clone(),
            source = sources.iter().find(|s| *s != source).cloned().unwrap_or_default()
        ),
        Conflict::Footprint { source, target } => tr!(
            "reuse-mapping-refused-footprint",
            context: "Why a target choice is refused: the footprints differ",
            source = source.clone(),
            target = target.clone()
        ),
        Conflict::SplitNet { source, targets } => tr!(
            "reuse-mapping-refused-split",
            context: "Why a target choice is refused: one source net would get several target nets",
            net = source.clone(),
            nets = targets.join(", ")
        ),
        Conflict::MergedNet { target, sources } => tr!(
            "reuse-mapping-refused-merged",
            context: "Why a target choice is refused: several source nets would get one target net",
            net = target.clone(),
            nets = sources.join(", ")
        ),
    }
}

/// The table's columns; `Set` is shown only with several target sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Source,
    Value,
    Footprint,
    Target,
    TargetValue,
    TargetFootprint,
    Set,
}

const COLUMNS: [Column; 7] = [
    Column::Source,
    Column::Value,
    Column::Footprint,
    Column::Target,
    Column::TargetValue,
    Column::TargetFootprint,
    Column::Set,
];

impl Column {
    fn title(self) -> String {
        match self {
            Column::Source => tr!("reuse-mapping-column-source", context: "Table header: source component"),
            Column::Value => tr!("reuse-mapping-column-value", context: "Table header: source component value"),
            Column::Footprint => tr!("reuse-mapping-column-footprint", context: "Table header: source footprint"),
            Column::Target => tr!("reuse-mapping-column-target", context: "Table header: target component"),
            Column::TargetValue => tr!("reuse-mapping-column-target-value", context: "Table header: target component value"),
            Column::TargetFootprint => tr!("reuse-mapping-column-target-footprint", context: "Table header: target footprint"),
            Column::Set => tr!("reuse-mapping-column-set", context: "Table header: number of the target set"),
        }
    }

    /// The full text of the cell.
    fn text(self, row: &MappingRow) -> String {
        let target = |f: fn(&Component) -> &String| row.chosen().map(f).cloned().unwrap_or_default();
        match self {
            Column::Source => row.source.reference.clone(),
            Column::Value => row.source.value.clone(),
            Column::Footprint => row.source.footprint.clone(),
            Column::Target => target(|c| &c.reference),
            Column::TargetValue => target(|c| &c.value),
            Column::TargetFootprint => target(|c| &c.footprint),
            Column::Set => (row.set + 1).to_string(),
        }
    }
}

/// A line of text that assistive technology can read.
fn label(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    let response = ui.label(&text);
    a11y::label_response(&response, Role::Label, text);
    response
}

/// A footprint's name without its library; the whole ID is the tooltip.
fn footprint_label(ui: &mut egui::Ui, id: &str) -> egui::Response {
    let response = label(ui, id.rsplit(':').next().unwrap_or(id));
    if id.is_empty() { response } else { response.on_hover_text(id) }
}

fn unmapped_label() -> String {
    tr!("reuse-mapping-unmapped", context: "Shown for a component with no target chosen")
}

/// The manual mapping dialog.
#[derive(Default)]
pub struct ReuseMappingDialog {
    open: bool,
    request: Option<ReuseRequest>,
    /// The board the request was made on; another one closes the dialog.
    board_path: Option<PathBuf>,
    job: Option<JobHandle<Prepared>>,
    mappings: Vec<Mapping>,
    rows: Vec<MappingRow>,
    filter: String,
    sort: Option<(Column, bool)>,
    error: Option<String>,
    /// The entry under the cursor of the open drop-down: row index and choice index.
    cursor: Option<(usize, usize)>,
    /// Put the keyboard focus on the first chooser once it is drawn.
    focus_chooser: bool,
}

impl ReuseMappingDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The rows, in target set and then reference order; empty while they are being read.
    pub fn rows(&self) -> &[MappingRow] {
        &self.rows
    }

    /// Open for `request`, replacing whatever the dialog showed.
    pub fn open(&mut self, state: &mut ShellState, request: ReuseRequest) {
        self.close(state);
        let snapshot = state.snapshot.clone();
        let partial = request.partial.clone();
        self.job = snapshot.map(|snapshot| {
            state.jobs().spawn_titled(
                JobClass::Foreground,
                "reuse.mapping",
                tr!("reuse-mapping-reading", context: "Shown while the components are being read"),
                move |_| prepare(&snapshot.board, &partial),
            )
        });
        self.open = true;
        self.board_path = state.board_path.clone();
        self.request = Some(request);
        self.focus_chooser = true;
    }

    pub fn close(&mut self, state: &mut ShellState) {
        *self = Self::default();
        state.reuse_highlight.clear();
    }

    fn poll(&mut self) {
        let Some(result) = self.job.as_ref().and_then(JobHandle::try_recv) else {
            return;
        };
        self.job = None;
        let failed = |reason: String| {
            tr!("reuse-mapping-failed", context: "Error when the components cannot be read", reason = reason)
        };
        match result {
            Ok(Ok((mappings, rows))) => (self.mappings, self.rows) = (mappings, rows),
            Ok(Err(e)) => self.error = Some(failed(e)),
            Err(_) => self.error = Some(failed(String::new())),
        }
    }

    /// Give the unmatched row `index` the target `name`, or none. A choice that contradicts
    /// the rest of the mapping is refused with the reason and changes nothing.
    fn choose(&mut self, index: usize, name: Option<&str>) {
        let row = &self.rows[index];
        let (set, source) = (row.set, row.source.name.clone());
        let mut next = self.mappings[set].clone();
        let outcome = match name {
            None => next.unset(&source).map_err(|e| e.to_string()),
            Some(name) => {
                // Another target set may already use the component.
                let uuid = row.choices.iter().find(|c| c.name == name).map(|c| &c.uuid);
                let other = self
                    .rows
                    .iter()
                    .find(|r| r.set != set && r.chosen().map(|c| &c.uuid) == uuid);
                match (other, next.set(&source, name)) {
                    (Some(other), _) => Err(refusal(
                        &Conflict::SharedTarget {
                            target: name.to_owned(),
                            sources: vec![other.source.reference.clone()],
                        },
                        "",
                    )),
                    (None, Err(e)) => Err(e.to_string()),
                    (None, Ok(())) => {
                        let before = self.mappings[set].conflicts();
                        match next.conflicts().into_iter().find(|c| !before.contains(c)) {
                            Some(c) => Err(refusal(&c, &row.source.reference)),
                            None => Ok(()),
                        }
                    }
                }
            }
        };
        match outcome {
            Ok(()) => {
                self.mappings[set] = next;
                self.rows[index].target = name.map(str::to_owned);
                self.error = None;
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    pub fn is_complete(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|r| r.target.is_some())
    }

    /// The pairs made so far in the form of the `map=` parameter.
    pub fn map_param(&self) -> String {
        let pairs: Vec<String> = self
            .rows
            .iter()
            .filter_map(|r| r.target.as_ref().map(|t| format!("{}:{t}", r.source.name)))
            .collect();
        pairs.join(",")
    }

    fn columns(&self) -> impl Iterator<Item = Column> {
        let sets = self.mappings.len() > 1;
        COLUMNS.into_iter().filter(move |c| sets || *c != Column::Set)
    }

    /// Indices of the rows that pass the filter, in the sorted order.
    fn visible_rows(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.columns().any(|c| c.text(&self.rows[i]).to_lowercase().contains(&needle)))
            .collect();
        if let Some((column, ascending)) = self.sort {
            shown.sort_by(|&a, &b| {
                let (a, b) = (&self.rows[a], &self.rows[b]);
                let order = match column {
                    Column::Set => a.set.cmp(&b.set),
                    _ => column.text(a).to_lowercase().cmp(&column.text(b).to_lowercase()),
                };
                if ascending { order } else { order.reverse() }
            });
        }
        shown
    }

    /// The visible rows as tab-separated text, as Ctrl+C copies them.
    pub fn tsv(&self) -> String {
        self.visible_rows()
            .into_iter()
            .map(|i| {
                let cells: Vec<String> = self.columns().map(|c| c.text(&self.rows[i])).collect();
                cells.join("\t") + "\n"
            })
            .collect()
    }

    fn header(&mut self, ui: &mut egui::Ui, column: Column) {
        let title = column.title();
        let arrow = match self.sort {
            Some((c, true)) if c == column => " ^",
            Some((c, false)) if c == column => " v",
            _ => "",
        };
        let text = format!("{title}{arrow}");
        let response = ui.button(text);
        a11y::label_response(&response, Role::Button, title);
        if response.clicked() {
            let ascending = self.sort != Some((column, true));
            self.sort = Some((column, ascending));
        }
    }

    /// Keys of the table, handled before the choosers are drawn: Up and Down move between
    /// them, Enter, F2 or Space open one, and in an open one the arrows move the cursor and
    /// Enter or Space confirm. `ids` are the choosers of the rows `rows`.
    fn table_keys(&mut self, ctx: &egui::Context, rows: &[usize], ids: &[egui::Id]) {
        let Some(at) = ctx
            .memory(|m| m.focused())
            .and_then(|focused| ids.iter().position(|id| *id == focused))
        else {
            return;
        };
        let pressed = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let popup = ids[at].with("popup");
        if !egui::ComboBox::is_open(ctx, ids[at]) {
            if pressed(egui::Key::ArrowUp) {
                ctx.memory_mut(|m| m.request_focus(ids[at.saturating_sub(1)]));
            } else if pressed(egui::Key::ArrowDown) {
                ctx.memory_mut(|m| m.request_focus(ids[(at + 1).min(ids.len() - 1)]));
            } else if pressed(egui::Key::F2) {
                // Enter and Space open it as a click on the focused button.
                egui::Popup::open_id(ctx, popup);
            }
            return;
        }
        let row = rows[at];
        // Entry 0 leaves the component unmapped; the choices follow.
        let choices = &self.rows[row].choices;
        let current = match self.cursor {
            Some((r, c)) if r == row => c,
            _ => choices
                .iter()
                .position(|c| Some(&c.name) == self.rows[row].target.as_ref())
                .map_or(0, |i| i + 1),
        };
        if pressed(egui::Key::ArrowUp) {
            self.cursor = Some((row, current.saturating_sub(1)));
        } else if pressed(egui::Key::ArrowDown) {
            self.cursor = Some((row, (current + 1).min(choices.len())));
        } else if pressed(egui::Key::Enter) || pressed(egui::Key::Space) {
            let name = current.checked_sub(1).map(|i| choices[i].name.clone());
            self.choose(row, name.as_deref());
            egui::Popup::close_id(ctx, popup);
        }
    }

    /// The table. Returns the UUIDs of the pair under the pointer, or else of the focused row.
    fn table(&mut self, ui: &mut egui::Ui, state: &ShellState, height: f32) -> Vec<String> {
        let tokens = &state.ui_tokens;
        let filter_label = tr!("reuse-mapping-filter", context: "Accessible name of the component filter field");
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text(tr!("table-filter-hint", context: "Hint of a table filter field"))
                .desired_width(f32::INFINITY),
        );
        a11y::label_response(&filter, Role::TextInput, filter_label);
        let (mut hovered, mut focused) = (None, None);
        let columns: Vec<Column> = self.columns().collect();
        egui::ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("reuse_mapping_rows")
                    .num_columns(columns.len())
                    .striped(true)
                    .spacing([tokens.space_l, tokens.space_s])
                    .show(ui, |ui| {
                        for &column in &columns {
                            self.header(ui, column);
                        }
                        ui.end_row();
                        let shown = self.visible_rows();
                        let (choosers, ids): (Vec<usize>, Vec<egui::Id>) = shown
                            .iter()
                            .filter(|&&i| !self.rows[i].fixed)
                            .map(|&i| (i, ui.make_persistent_id(egui::IdSalt::new(("reuse_target", i)))))
                            .unzip();
                        self.table_keys(ui.ctx(), &choosers, &ids);
                        for i in shown {
                            let (rect, chooser_focused, chooser_hovered) = self.row(ui, i, &columns);
                            let row = &self.rows[i];
                            let pair = |target: Option<&Component>| {
                                let mut uuids = vec![row.source.uuid.clone()];
                                uuids.extend(target.map(|c| c.uuid.clone()));
                                uuids
                            };
                            if let Some(choice) = chooser_hovered {
                                hovered = Some(pair(row.choices.iter().find(|c| c.uuid == choice)));
                            } else if ui.rect_contains_pointer(rect) {
                                hovered = Some(pair(row.chosen()));
                            }
                            if chooser_focused {
                                focused = Some(pair(row.chosen()));
                            }
                        }
                    });
            });
        if self.rows.is_empty() {
            label(ui, tr!("reuse-mapping-empty", context: "Placeholder when there are no components to map"));
        } else if self.visible_rows().is_empty() {
            label(ui, tr!("reuse-mapping-no-match", context: "Placeholder when the filter hides every row"));
        }
        hovered.or(focused).unwrap_or_default()
    }

    /// One row. Returns its rectangle, whether its chooser has the focus, and the UUID of the
    /// drop-down entry under the cursor.
    fn row(&mut self, ui: &mut egui::Ui, i: usize, columns: &[Column]) -> (egui::Rect, bool, Option<String>) {
        let mut rect = egui::Rect::NOTHING;
        let (mut focused, mut under_cursor, mut chosen) = (false, None, None);
        for &column in columns {
            let row = &self.rows[i];
            let cell = match column {
                Column::Target if !row.fixed => {
                    let selected = row.chosen().map_or_else(unmapped_label, |c| c.reference.clone());
                    let cursor = self.cursor.filter(|(r, _)| *r == i).map(|(_, c)| c);
                    let combo = egui::ComboBox::from_id_salt(("reuse_target", i))
                        .selected_text(selected.clone())
                        .show_ui(ui, |ui| {
                            let unmapped = std::iter::once((None, unmapped_label()));
                            let entries = unmapped.chain(row.choices.iter().map(|c| {
                                let label = tr!(
                                    "reuse-mapping-choice",
                                    context: "Drop-down entry: a candidate and its value",
                                    reference = c.reference.clone(),
                                    value = c.value.clone()
                                );
                                (Some(c), label)
                            }));
                            for (index, (choice, label)) in entries.enumerate() {
                                let current = cursor.map_or(
                                    row.target.as_ref() == choice.map(|c| &c.name),
                                    |c| c == index,
                                );
                                let item = ui.selectable_label(current, label.clone());
                                a11y::label_response(&item, Role::Button, label);
                                if item.clicked() {
                                    chosen = Some(choice.map(|c| c.name.clone()));
                                }
                                if item.hovered() || cursor == Some(index) {
                                    under_cursor = choice.map(|c| c.uuid.clone());
                                }
                                if cursor == Some(index) {
                                    item.scroll_to_me(None);
                                }
                            }
                        });
                    let open = combo.inner.is_some();
                    if !open && cursor.is_some() {
                        self.cursor = None;
                    }
                    let name = tr!(
                        "reuse-mapping-target-for",
                        context: "Accessible name of a target drop-down",
                        source = row.source.reference.clone(),
                        target = selected
                    );
                    a11y::label_response(&combo.response, Role::ComboBox, name);
                    if std::mem::take(&mut self.focus_chooser) {
                        combo.response.request_focus();
                    }
                    if combo.response.gained_focus() {
                        combo.response.scroll_to_me(None);
                    }
                    focused = combo.response.has_focus();
                    if focused {
                        // Keep the arrows, and Escape while the drop-down is open, from moving
                        // or dropping the focus.
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                combo.response.id,
                                egui::EventFilter { vertical_arrows: true, escape: open, ..Default::default() },
                            );
                        });
                        ui.painter().rect_stroke(
                            combo.response.rect.expand(2.0),
                            ui.visuals().widgets.hovered.corner_radius,
                            ui.visuals().selection.stroke,
                            egui::StrokeKind::Outside,
                        );
                    }
                    combo.response
                }
                Column::Footprint | Column::TargetFootprint => footprint_label(ui, &column.text(row)),
                Column::Set => {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        label(ui, column.text(row))
                    })
                    .inner
                }
                _ => label(ui, column.text(row)),
            };
            rect = rect.union(cell.rect);
        }
        ui.end_row();
        if let Some(name) = chosen {
            self.choose(i, name.as_deref());
            ui.ctx().request_repaint();
        }
        (rect, focused, under_cursor)
    }

    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        if self.board_path != state.board_path {
            self.close(state);
            return;
        }
        self.poll();
        // Read before drawing: an open drop-down closes itself on the Escape that must not also
        // close the dialog.
        let popup_was_open = egui::Popup::is_any_open(ctx);
        if self.job.is_some() {
            ctx.request_repaint();
        }
        let Some(request) = &self.request else {
            return;
        };
        // The command's own name titles the dialog and its confirming button (UIG-092).
        let action = state
            .handle
            .dispatcher()
            .and_then(|d| {
                let registry = d.as_any().downcast_ref::<Registry>()?;
                registry.get(&request.command).map(crate::i18n::command_title)
            })
            .unwrap_or_else(|| request.command.clone());
        let action = action.trim_end_matches('…').to_owned();
        let tokens = state.ui_tokens.clone();
        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let width = 620.0_f32.min(avail.x);
        let (mut open, mut confirm, mut cancel) = (true, false, false);
        let mut highlight = Vec::new();
        // Low and to one side, so that the pair it marks on the canvas stays in view.
        egui::Window::new(action.as_str())
            .id(egui::Id::unique("reuse_mapping_dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .constrain_to(bounds)
            .pivot(Align2::RIGHT_BOTTOM)
            .default_pos(bounds.right_bottom() - Vec2::splat(tokens.space_l))
            .default_width(width)
            .max_size(avail)
            .show(ctx, |ui| {
                ui.set_width(width);
                if self.job.is_some() {
                    label(ui, tr!("reuse-mapping-reading", context: "Shown while the components are being read"));
                } else {
                    let unmatched = self.rows.iter().filter(|r| r.target.is_none()).count();
                    label(ui, tr!(
                        "reuse-mapping-unmatched",
                        context: "Count above the mapping table",
                        count = unmatched
                    ));
                    highlight = self.table(ui, state, (avail.y * 0.3).clamp(80.0, 280.0));
                }
                if let Some(error) = &self.error {
                    let response = ui.label(RichText::new(error).color(tokens.fg_negative));
                    a11y::label_response(&response, Role::Label, error.clone());
                }
                ui.add_space(tokens.space_m);
                // In a row of its own: alone, the right-to-left layout takes all the height left.
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let button = ui
                            .add_enabled(self.is_complete(), egui::Button::new(&action))
                            .on_disabled_hover_text(tr!(
                                "reuse-mapping-incomplete",
                                context: "Why the confirming button is disabled"
                            ));
                        a11y::label_response(&button, Role::Button, action.clone());
                        confirm = button.clicked();
                        let cancel_label = tr!("reuse-mapping-cancel", context: "Cancel button of the mapping dialog");
                        let cancel_button = ui.button(&cancel_label);
                        a11y::label_response(&cancel_button, Role::Button, cancel_label);
                        cancel = cancel_button.clicked();
                    });
                });
            });

        if !ctx.text_edit_focused() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            ctx.copy_text(self.tsv());
        }
        if !popup_was_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            cancel = true;
        }
        if state.reuse_highlight != highlight {
            state.reuse_highlight = highlight;
            ctx.request_repaint();
        }
        if confirm {
            let map = Value::Text(self.map_param());
            if let Some(request) = self.request.take() {
                let params = request.params.with("map", map);
                if request.from_cmdline {
                    state.send_command_from_cmdline(&request.command, params);
                } else {
                    state.send_command(&request.command, params);
                }
            }
            self.close(state);
        } else if cancel || !open {
            self.close(state);
        }
    }
}
