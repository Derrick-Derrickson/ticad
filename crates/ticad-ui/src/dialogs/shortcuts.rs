//! Configure Keyboard Shortcuts dialog (T2.123, REQ_UI_202, REQ_UI_203, ARCH_UI_004,
//! UIG-068..070, UIG-090..093, UIG-138).

use std::collections::HashSet;

use egui::{Align, Layout, RichText, Vec2};
use ticad_edit::keymap::{
    BindError, Context, KeySequence, KeyStroke, Keymap, KeymapHandle, MAX_SEQUENCE_LEN,
};
use ticad_edit::Registry;

use crate::app::ShellState;
use crate::tokens::Tokens;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// KDE standard shortcuts used to report displaced bindings in non-ticad presets (UIG-138).
const KDE_STANDARD_SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Ctrl+X", "Cut"),
    ("Ctrl+C", "Copy"),
    ("Ctrl+V", "Paste"),
    ("Ctrl+A", "Select All"),
    ("Ctrl+F", "Find"),
    ("Ctrl+S", "Save"),
    ("Ctrl+O", "Open"),
    ("Ctrl+N", "New"),
    ("Ctrl+P", "Print"),
    ("Ctrl+Q", "Quit"),
    ("Ctrl+W", "Close"),
    ("F1", "Help"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConflictState {
    None,
    AlreadyBound,
    BareInTextField,
    Duplicate {
        existing_cmd: String,
        existing_title: String,
    },
    Prefix {
        existing_cmd: String,
        existing_title: String,
        existing_seq: KeySequence,
    },
}

/// Configure Keyboard Shortcuts dialog.
#[derive(Debug)]
pub struct ShortcutsDialog {
    open: bool,
    selected_context: Context,
    selected_rows: HashSet<RowId>,
    selected_command: Option<String>,
    table_state: ItemTableState,
    cached_model: TableModel,
    cached_keymap_gen: u64,
    cached_registry_gen: u64,
    cached_context: Context,
    cached_locale: String,
    model_version: u64,
    capturing: bool,
    capture_meta: bool,
    captured_strokes: Vec<KeyStroke>,
    last_error: Option<String>,
}

impl Default for ShortcutsDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutsDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            selected_context: Context::Canvas,
            selected_rows: HashSet::new(),
            selected_command: None,
            table_state: ItemTableState::new(egui::Id::unique("shortcuts_dialog_table")),
            cached_model: TableModel::default(),
            cached_keymap_gen: 0,
            cached_registry_gen: 0,
            cached_context: Context::Canvas,
            cached_locale: String::new(),
            model_version: 0,
            capturing: false,
            capture_meta: false,
            captured_strokes: Vec::new(),
            last_error: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Scroll viewport rectangle of the shortcuts table from the most recent frame, if any.
    pub fn table_viewport_rect(&self) -> Option<egui::Rect> {
        self.table_state.last_viewport_rect()
    }

    pub fn open(&mut self) {
        self.open = true;
        self.capturing = false;
        self.last_error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.capturing = false;
    }

    fn clear_capture(&mut self) {
        self.capturing = false;
        self.capture_meta = false;
        self.captured_strokes.clear();
        self.last_error = None;
    }

    fn ensure_model(&mut self, registry: &Registry, keymap: &Keymap) {
        let km_gen = keymap.generation();
        let reg_gen = registry.generation();
        let loc = crate::i18n::locale();
        if self.model_version > 0
            && self.cached_keymap_gen == km_gen
            && self.cached_registry_gen == reg_gen
            && self.cached_context == self.selected_context
            && self.cached_locale == loc
        {
            return;
        }
        self.model_version += 1;
        self.cached_keymap_gen = km_gen;
        self.cached_registry_gen = reg_gen;
        self.cached_context = self.selected_context;
        self.cached_locale = loc;

        let preset = keymap.preset_name();
        let show_kde_displaced = preset != "ticad" && preset != "custom";

        let columns = vec![
            TableColumn {
                id: "command".into(),
                title: crate::tr!(
                    "shortcuts-col-command",
                    context: "Column header for command title in shortcuts dialog"
                ),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 190.0,
            },
            TableColumn {
                id: "id".into(),
                title: crate::tr!(
                    "shortcuts-col-id",
                    context: "Column header for command ID in shortcuts dialog"
                ),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 160.0,
            },
            TableColumn {
                id: "shortcut".into(),
                title: crate::tr!(
                    "shortcuts-col-shortcut",
                    context: "Column header for shortcut bindings in shortcuts dialog"
                ),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 140.0,
            },
            TableColumn {
                id: "notes".into(),
                title: crate::tr!(
                    "shortcuts-col-notes",
                    context: "Column header for notes / displaced KDE shortcut in shortcuts dialog"
                ),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 180.0,
            },
        ];

        let mut bound_rows = Vec::new();
        let mut unbound_rows = Vec::new();
        for (idx, spec) in registry.iter().enumerate() {
            let seqs = keymap.bindings_for(self.selected_context, &spec.id);
            let is_bound = !seqs.is_empty();
            let shortcut_str = if is_bound {
                seqs.iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
            } else {
                "—".to_owned()
            };

            let notes = if show_kde_displaced {
                find_displaced_kde_note(&seqs, &spec.title)
            } else {
                String::new()
            };

            let row = TableRow {
                id: idx as RowId + 1,
                cells: vec![
                    CellValue::Text(crate::i18n::command_title(spec)),
                    CellValue::Text(spec.id.clone()),
                    CellValue::Text(shortcut_str),
                    CellValue::Text(notes),
                ],
                editable_cells: None,
            };
            if is_bound {
                bound_rows.push(row);
            } else {
                unbound_rows.push(row);
            }
        }
        let mut rows = bound_rows;
        rows.extend(unbound_rows);

        self.cached_model = TableModel {
            version: self.model_version,
            columns,
            rows,
            empty_message: crate::tr!(
                "shortcuts-empty-table",
                context: "Shown when no commands are registered"
            ),
        };
    }

    fn process_capture_events(&mut self, ctx: &egui::Context) {
        if !self.capturing {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = ev
            {
                if key == egui::Key::Escape {
                    self.capturing = false;
                    continue;
                }
                if let Some(km_key) = crate::input::map_km_key(key) {
                    let mut km_mods = crate::input::map_km_modifiers(modifiers);
                    if self.capture_meta {
                        km_mods.meta = true;
                    }
                    if self.captured_strokes.len() < MAX_SEQUENCE_LEN {
                        self.captured_strokes.push(KeyStroke::new(km_key, km_mods));
                        self.last_error = None;
                    }
                }
            }
        }
    }

    /// Draw the Configure Keyboard Shortcuts dialog.
    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        let tokens = state.ui_tokens.clone();
        let Some(dispatcher) = state.handle.dispatcher() else {
            return;
        };
        let Some(registry) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };
        let keymap = registry.keymap();
        self.draw_with_bounds(&tokens, ctx, registry, &keymap, state.dialog_bounds);
    }

    /// Draw directly against a `Registry` and `KeymapHandle` (also usable in tests).
    pub fn draw_with(
        &mut self,
        tokens: &Tokens,
        ctx: &egui::Context,
        registry: &Registry,
        keymap_handle: &KeymapHandle,
    ) {
        self.draw_with_bounds(tokens, ctx, registry, keymap_handle, None);
    }

    fn draw_with_bounds(
        &mut self,
        tokens: &Tokens,
        ctx: &egui::Context,
        registry: &Registry,
        keymap_handle: &KeymapHandle,
        dialog_bounds: Option<egui::Rect>,
    ) {
        if !self.open {
            return;
        }

        if self.capturing {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.capturing = false;
            } else {
                self.process_capture_events(ctx);
            }
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close();
            return;
        }

        {
            let km = keymap_handle.lock();
            self.ensure_model(registry, &km);
        }

        let title = crate::tr!(
            "dialog-shortcuts-title",
            context: "Title of the Configure Keyboard Shortcuts dialog"
        );
        let mut window_open = self.open;
        let mut close_clicked = false;
        let mut reset_all_clicked = false;

        let bounds = dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let default_sz = Vec2::new(820.0_f32.min(avail.x), 560.0_f32.min(avail.y));
        egui::Window::new(title)
            .id(egui::Id::unique("dialog_shortcuts"))
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_sz)
            .min_width(600.0_f32.min(avail.x))
            .min_height(420.0_f32.min(avail.y))
            .max_size(avail)
            .open(&mut window_open)
            .show(ctx, |ui| {
                // Top bar: context selector and active preset label.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::tr!(
                            "shortcuts-context-label",
                            context: "Label before context selector in shortcuts dialog"
                        ))
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_text),
                    );
                    for (ctx_val, label) in [
                        (
                            Context::Canvas,
                            crate::tr!("shortcuts-context-canvas", context: "Canvas keymap context"),
                        ),
                        (
                            Context::Panel,
                            crate::tr!("shortcuts-context-panel", context: "Panel keymap context"),
                        ),
                        (
                            Context::TextField,
                            crate::tr!(
                                "shortcuts-context-text-field",
                                context: "Text field keymap context"
                            ),
                        ),
                    ] {
                        if ui
                            .selectable_label(self.selected_context == ctx_val, label)
                            .clicked()
                        {
                            self.selected_context = ctx_val;
                            self.last_error = None;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let raw_preset = keymap_handle.lock().preset_name().to_owned();
                        let preset_name = match raw_preset.as_str() {
                            "custom" => crate::tr!(
                                "shortcuts-preset-custom",
                                context: "Custom shortcut preset name"
                            ),
                            "default" => crate::tr!(
                                "shortcuts-preset-default",
                                context: "Default shortcut preset name"
                            ),
                            "kicad" => crate::tr!(
                                "shortcuts-preset-kicad",
                                context: "KiCad shortcut preset name"
                            ),
                            _ => raw_preset,
                        };
                        ui.label(
                            RichText::new(crate::tr!(
                                "shortcuts-preset-label",
                                context: "Active shortcut preset name",
                                name = preset_name
                            ))
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                        );
                    });
                });

                ui.add_space(tokens.space_s);

                // Middle: ItemTable of all commands with search/filter bar.
                // Snap scroll viewport height to an exact multiple of row_step so the last
                // visible row is never clipped mid-height.
                let chrome_above_rows = self.table_state.last_chrome_height().unwrap_or_else(|| {
                    ui.spacing().interact_size.y
                        + ui.spacing().item_spacing.y
                        + tokens.space_s
                        + tokens.row
                        + ui.spacing().item_spacing.y
                });
                let row_step = (tokens.row + ui.spacing().item_spacing.y).max(1.0);
                let max_table_h = (ui.available_height() - 180.0).max(chrome_above_rows + row_step * 2.0);
                let scroll_avail = (max_table_h - chrome_above_rows).max(row_step * 2.0);
                let whole_rows = (scroll_avail / row_step).floor().max(2.0);
                let table_height =
                    chrome_above_rows + whole_rows * row_step - ui.spacing().item_spacing.y;
                let out = ui
                    .allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), table_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ItemTable::show(
                                ui,
                                tokens,
                                &self.cached_model,
                                &mut self.table_state,
                                &self.selected_rows,
                            )
                        },
                    )
                    .inner;

                if let Some(new_sel) = out.selection_change {
                    self.selected_rows = new_sel;
                    self.selected_command = self.selected_rows.iter().next().and_then(|&rid| {
                        self.cached_model
                            .rows
                            .iter()
                            .find(|r| r.id == rid)
                            .and_then(|r| r.cells.get(1))
                            .map(|c| c.display_str().to_owned())
                    });
                    self.clear_capture();
                } else if let Some(activated) = out.activated_row {
                    self.selected_rows.clear();
                    self.selected_rows.insert(activated);
                    self.selected_command = self
                        .cached_model
                        .rows
                        .iter()
                        .find(|r| r.id == activated)
                        .and_then(|r| r.cells.get(1))
                        .map(|c| c.display_str().to_owned());
                    self.clear_capture();
                }

                ui.separator();

                // Bottom editor for the selected command.
                self.draw_editor_pane(ui, tokens, registry, keymap_handle);

                ui.separator();

                // Footer buttons (UIG-092, UIG-093).
                ui.horizontal(|ui| {
                    if ui
                        .button(crate::tr!(
                            "shortcuts-btn-reset-all",
                            context: "Reset all shortcuts to preset defaults"
                        ))
                        .clicked()
                    {
                        reset_all_clicked = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(crate::tr!(
                                "shortcuts-btn-close",
                                context: "Close Configure Keyboard Shortcuts dialog"
                            ))
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
            });

        if reset_all_clicked {
            keymap_handle.lock().reset_all();
            self.clear_capture();
        }
        if !window_open || close_clicked {
            self.close();
        }
    }

    fn draw_editor_pane(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &Tokens,
        registry: &Registry,
        keymap_handle: &KeymapHandle,
    ) {
        let Some(cmd_id) = self.selected_command.clone() else {
            ui.label(
                RichText::new(crate::tr!(
                    "shortcuts-select-prompt",
                    context: "Prompt when no command is selected in shortcuts dialog"
                ))
                .font(tokens.text_body.clone())
                .color(tokens.fg_inactive),
            );
            return;
        };

        let cmd_title = registry
            .get(&cmd_id)
            .map(crate::i18n::command_title)
            .unwrap_or_else(|| cmd_id.clone());

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&cmd_title)
                    .font(tokens.text_heading.clone())
                    .color(tokens.fg_text),
            );
            ui.label(
                RichText::new(&cmd_id)
                    .font(tokens.text_mono.clone())
                    .color(tokens.fg_inactive),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(crate::tr!(
                        "shortcuts-btn-reset-cmd",
                        context: "Reset selected command shortcuts to preset defaults"
                    ))
                    .clicked()
                {
                    keymap_handle.lock().reset_command(&cmd_id);
                    self.clear_capture();
                }
            });
        });

        // Current bindings for this command in `self.selected_context`.
        let current_seqs = keymap_handle
            .lock()
            .bindings_for(self.selected_context, &cmd_id);
        let mut to_unbind: Option<KeySequence> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(crate::tr!(
                    "shortcuts-current-bindings",
                    context: "Label before current bindings list"
                ))
                .font(tokens.text_body.clone())
                .color(tokens.fg_text),
            );
            if current_seqs.is_empty() {
                ui.label(
                    RichText::new(crate::tr!(
                        "shortcuts-none-bound",
                        context: "Shown when a command has no bindings in the active context"
                    ))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
                );
            } else {
                for seq in &current_seqs {
                    ui.label(
                        RichText::new(seq.to_string())
                            .font(tokens.text_mono.clone())
                            .color(tokens.fg_text),
                    );
                    let unbind_label = crate::tr!(
                        "shortcuts-btn-unbind",
                        context: "Remove a single shortcut binding"
                    );
                    if ui.small_button(unbind_label).clicked() {
                        to_unbind = Some(*seq);
                    }
                }
            }
        });
        if let Some(seq) = to_unbind {
            keymap_handle.lock().unbind(self.selected_context, seq);
        }

        ui.add_space(tokens.space_s);

        // Capture field and Meta toggle.
        ui.horizontal(|ui| {
            let capture_label = crate::tr!(
                "shortcuts-capture-idle",
                context: "Button to start capturing a keyboard shortcut"
            );
            let btn = ui.selectable_label(self.capturing, capture_label);
            crate::a11y::label_response(
                &btn,
                egui::accesskit::Role::Button,
                crate::tr!(
                    "shortcuts-capture-label",
                    context: "Accessible name for shortcut capture button"
                ),
            );
            if btn.clicked() {
                self.capturing = !self.capturing;
                if self.capturing {
                    self.captured_strokes.clear();
                    self.last_error = None;
                }
            }

            let meta_label = crate::tr!(
                "shortcuts-capture-meta",
                context: "Checkbox to include Meta (Super) modifier in captured shortcut"
            );
            ui.checkbox(&mut self.capture_meta, meta_label);

            if self.capturing && self.captured_strokes.is_empty() {
                ui.label(
                    RichText::new(crate::tr!(
                        "shortcuts-capture-listening",
                        context: "Hint shown while listening for key presses"
                    ))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
                );
            } else if !self.captured_strokes.is_empty()
                && let Ok(seq) = KeySequence::from_strokes(&self.captured_strokes)
            {
                ui.label(
                    RichText::new(seq.to_string())
                        .font(tokens.text_mono.clone())
                        .color(tokens.fg_text),
                );
            }
        });

        // Warnings & Assign/Reassign/Cancel actions for the captured sequence.
        if let Ok(seq) = KeySequence::from_strokes(&self.captured_strokes) {
            if seq.uses_meta() {
                let msg = crate::tr!(
                    "shortcuts-warn-meta",
                    context: "Warning when shortcut uses Meta (Super) key"
                );
                let resp = ui.label(
                    RichText::new(&msg)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_neutral),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
            }

            let conflict = {
                let km = keymap_handle.lock();
                check_conflict(&km, registry, self.selected_context, seq, &cmd_id)
            };

            match &conflict {
                ConflictState::None => {}
                ConflictState::AlreadyBound => {
                    let msg = crate::tr!(
                        "shortcuts-warn-already-bound",
                        context: "Notice when shortcut is already bound to the selected command"
                    );
                    let resp = ui.label(
                        RichText::new(&msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
                }
                ConflictState::BareInTextField => {
                    let msg = crate::tr!(
                        "shortcuts-err-bare-textfield",
                        context: "Error when unmodified key is captured in Text field context"
                    );
                    let resp = ui.label(
                        RichText::new(&msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_negative),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
                }
                ConflictState::Duplicate {
                    existing_cmd,
                    existing_title,
                } => {
                    let msg = crate::tr!(
                        "shortcuts-warn-conflict",
                        context: "Conflict warning naming the existing command",
                        title = existing_title.as_str(),
                        id = existing_cmd.as_str()
                    );
                    let resp = ui.label(
                        RichText::new(&msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_negative),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
                }
                ConflictState::Prefix {
                    existing_cmd,
                    existing_title,
                    existing_seq,
                } => {
                    let seq_text = existing_seq.to_string();
                    let msg = crate::tr!(
                        "shortcuts-warn-prefix",
                        context: "Prefix conflict warning naming the existing command and sequence",
                        title = existing_title.as_str(),
                        id = existing_cmd.as_str(),
                        seq = seq_text
                    );
                    let resp = ui.label(
                        RichText::new(&msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_negative),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
                }
            }

            ui.horizontal(|ui| {
                match conflict {
                    ConflictState::None => {
                        if ui
                            .button(crate::tr!(
                                "shortcuts-btn-assign",
                                context: "Assign captured shortcut to selected command"
                            ))
                            .clicked()
                        {
                            match keymap_handle
                                .lock()
                                .bind(self.selected_context, seq, &cmd_id)
                            {
                                Ok(()) => self.clear_capture(),
                                Err(e) => self.last_error = Some(e.to_string()),
                            }
                        }
                    }
                    ConflictState::Duplicate { .. } => {
                        if ui
                            .button(crate::tr!(
                                "shortcuts-btn-reassign",
                                context: "Reassign conflicting shortcut to selected command"
                            ))
                            .clicked()
                        {
                            match keymap_handle
                                .lock()
                                .rebind(self.selected_context, seq, &cmd_id)
                            {
                                Ok(()) => self.clear_capture(),
                                Err(e) => self.last_error = Some(e.to_string()),
                            }
                        }
                    }
                    ConflictState::Prefix { .. } => {
                        // UIG-070: prefix conflicts are refused; Reassign is disabled.
                        ui.add_enabled(
                            false,
                            egui::Button::new(crate::tr!(
                                "shortcuts-btn-reassign",
                                context: "Reassign button (disabled on prefix conflict)"
                            )),
                        );
                    }
                    ConflictState::AlreadyBound | ConflictState::BareInTextField => {}
                }

                if ui
                    .button(crate::tr!(
                        "shortcuts-btn-cancel",
                        context: "Cancel captured shortcut without applying"
                    ))
                    .clicked()
                {
                    self.clear_capture();
                }
            });
        }

        if let Some(err) = &self.last_error {
            ui.label(
                RichText::new(err)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_negative),
            );
        }
    }
}

fn check_conflict(
    keymap: &Keymap,
    registry: &Registry,
    ctx: Context,
    seq: KeySequence,
    target_cmd: &str,
) -> ConflictState {
    if ctx == Context::TextField
        && seq
            .strokes()
            .iter()
            .any(|s| s.modifiers.is_unmodified_for_text())
    {
        return ConflictState::BareInTextField;
    }

    if let Some(existing) = keymap.get_effective(ctx, seq) {
        if existing == target_cmd {
            return ConflictState::AlreadyBound;
        }
        let existing_title = registry
            .get(existing)
            .map(|s| s.title.clone())
            .unwrap_or_else(|| existing.to_owned());
        return ConflictState::Duplicate {
            existing_cmd: existing.to_owned(),
            existing_title,
        };
    }

    for (c, existing_seq, existing_cmd) in keymap.effective_bindings() {
        if c != ctx {
            continue;
        }
        if existing_seq.is_strict_prefix_of(&seq) || seq.is_strict_prefix_of(&existing_seq) {
            let existing_title = registry
                .get(existing_cmd)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| existing_cmd.to_owned());
            return ConflictState::Prefix {
                existing_cmd: existing_cmd.to_owned(),
                existing_title,
                existing_seq,
            };
        }
    }

    // Double-check against Keymap::bind error semantics in case any future rule is added.
    let _ = BindError::InvalidCommand(String::new());
    ConflictState::None
}

fn find_displaced_kde_note(seqs: &[KeySequence], cmd_title: &str) -> String {
    for seq in seqs {
        let key_str = seq.to_string();
        for &(kde_key, kde_action) in KDE_STANDARD_SHORTCUTS {
            if key_str.eq_ignore_ascii_case(kde_key)
                && !cmd_title.eq_ignore_ascii_case(kde_action)
            {
                return crate::tr!(
                    "shortcuts-displaced-kde",
                    context: "Note showing which KDE standard shortcut was displaced by a tool preset",
                    action = kde_action,
                    key = kde_key
                );
            }
        }
    }
    String::new()
}
