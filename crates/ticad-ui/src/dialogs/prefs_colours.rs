//! Colours page of Preferences: canvas theme selector, duplication, layer & system item
//! colour/opacity editor with live canvas preview, and theme import/export
//! (T2.145, REQ_UI_089, ARCH_UI_012, ARCH_REND_003, UIG-093, UIG-135).

use std::collections::{BTreeMap, BTreeSet};

use egui::{RichText, Stroke, Vec2};
use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_engine::command::Params;
use ticad_edit::registry::Registry;

use crate::app::ShellState;
use crate::tokens::{user_colour, Tokens};

#[derive(Clone, Debug)]
struct ColorPopupState {
    item_key: String,
    display_name: String,
    anchor: egui::Rect,
    hex_draft: String,
    pending_commit: bool,
}

/// State for the Preferences -> Colours theme editor page.
#[derive(Debug, Default)]
pub struct ColoursPage {
    new_theme_name: String,
    file_path: String,
    hex_drafts: BTreeMap<String, String>,
    open_popup: Option<ColorPopupState>,
    last_error: Option<String>,
}

impl ColoursPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset the Colours page to the default built-in theme (`standard-dark`).
    pub fn reset_to_default(&mut self, state: &mut ShellState) {
        state.send_command("view.theme", Params::new().text("name", "standard-dark"));
        self.hex_drafts.clear();
        self.open_popup = None;
        self.last_error = None;
    }

    /// Draw the theme editor controls inside the Preferences Colours page.
    pub fn draw(&mut self, ui: &mut egui::Ui, state: &mut ShellState, tokens: &Tokens) {
        let (appearance, active_theme) = state.appearance_and_theme();
        let active_name = appearance.theme_name().to_owned();
        let is_builtin = CanvasTheme::builtin(&active_name).is_some();

        let all_names: Vec<String> = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.theme_store().names())
            })
            .unwrap_or_else(|| {
                CanvasTheme::builtin_names()
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect()
            });

        self.draw_theme_toolbar(ui, state, tokens, &active_name, is_builtin, &all_names);

        ui.add_space(tokens.space_m);
        ui.separator();
        ui.add_space(tokens.space_s);

        // Layer colours section (most frequently edited, shown first).
        ui.label(
            RichText::new(crate::tr!(
                "prefs-colours-section-layers",
                context: "Section heading for PCB layer colours in Preferences Colours page"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);

        let layer_rows = collect_layer_rows(&active_theme, state);
        for (layer_id, layer_label, color) in layer_rows {
            self.draw_item_row(
                ui,
                state,
                tokens,
                &active_name,
                &layer_id,
                &layer_label,
                color,
            );
        }

        ui.add_space(tokens.space_m);

        // System and overlay items section.
        ui.label(
            RichText::new(crate::tr!(
                "prefs-colours-section-system",
                context: "Section heading for system and overlay colours in Preferences Colours page"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);

        let system_items = system_item_rows(&active_theme);
        for (key, label, color) in system_items {
            self.draw_item_row(ui, state, tokens, &active_name, key, &label, color);
        }

        if let Some(err) = &self.last_error {
            ui.add_space(tokens.space_s);
            let err_resp = ui.label(
                RichText::new(err)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_negative),
            );
            crate::a11y::label_response(&err_resp, egui::accesskit::Role::Label, err);
        }

        self.draw_color_popup(ui, state, tokens, &active_name);
    }

    fn draw_theme_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        tokens: &Tokens,
        active_name: &str,
        is_builtin: bool,
        all_names: &[String],
    ) {
        ui.label(
            RichText::new(crate::tr!(
                "prefs-colours-section-theme",
                context: "Section heading for active canvas theme selection in Preferences Colours page"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);

        // Theme selector + Delete button.
        let mut selected_theme: Option<String> = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::tr!(
                    "prefs-colours-active-theme",
                    context: "Label for the active canvas theme dropdown"
                ))
                .font(tokens.text_body.clone())
                .color(tokens.fg_text),
            );
            let combo_resp = egui::ComboBox::from_id_salt("prefs_colours_theme_combo")
                .selected_text(active_name)
                .show_ui(ui, |ui| {
                    for name in all_names {
                        if ui.selectable_label(name == active_name, name).clicked() {
                            selected_theme = Some(name.clone());
                        }
                    }
                });
            crate::a11y::label_response(
                &combo_resp.response,
                egui::accesskit::Role::ComboBox,
                crate::tr!(
                    "prefs-colours-theme-select-a11y",
                    context: "Accessible label for canvas theme selector"
                ),
            );

            let del_label = crate::tr!(
                "btn-prefs-colours-delete",
                context: "Button to delete the active user colour theme"
            );
            let del_resp = ui.add_enabled(!is_builtin, egui::Button::new(del_label));
            if del_resp.clicked() {
                state.send_command("theme.delete", Params::new().text("name", active_name));
                self.last_error = None;
                self.hex_drafts.clear();
            }
        });
        if let Some(name) = selected_theme {
            state.send_command("view.theme", Params::new().text("name", &name));
            self.last_error = None;
            self.hex_drafts.clear();
        }

        if is_builtin {
            ui.label(
                RichText::new(crate::tr!(
                    "prefs-colours-builtin-note",
                    context: "Note explaining that editing a built-in theme creates a copy"
                ))
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
            );
        }

        ui.add_space(tokens.space_s);

        // Duplicate theme row.
        ui.horizontal(|ui| {
            let dup_hint = crate::tr!(
                "prefs-colours-new-name-hint",
                context: "Placeholder for new user theme name input"
            );
            let dup_te = ui.add(
                egui::TextEdit::singleline(&mut self.new_theme_name)
                    .desired_width(180.0)
                    .hint_text(dup_hint),
            );
            crate::a11y::label_response(
                &dup_te,
                egui::accesskit::Role::TextInput,
                crate::tr!(
                    "prefs-colours-new-name-a11y",
                    context: "Accessible label for new theme name input"
                ),
            );

            let dup_label = crate::tr!(
                "btn-prefs-colours-duplicate",
                context: "Button to duplicate the active colour theme"
            );
            let trimmed = self.new_theme_name.trim().to_owned();
            if ui
                .add_enabled(!trimmed.is_empty(), egui::Button::new(dup_label))
                .clicked()
            {
                self.duplicate_theme(state, &trimmed, active_name);
            }
        });

        ui.add_space(tokens.space_s);

        // Import / Export row.
        ui.horizontal(|ui| {
            let path_hint = crate::tr!(
                "prefs-colours-file-path-hint",
                context: "Placeholder for theme TOML file path input"
            );
            let path_te = ui.add(
                egui::TextEdit::singleline(&mut self.file_path)
                    .desired_width(220.0)
                    .hint_text(path_hint),
            );
            crate::a11y::label_response(
                &path_te,
                egui::accesskit::Role::TextInput,
                crate::tr!(
                    "prefs-colours-file-path-a11y",
                    context: "Accessible label for theme file path input"
                ),
            );

            let path_trimmed = self.file_path.trim().to_owned();
            let import_label = crate::tr!(
                "btn-prefs-colours-import",
                context: "Button to import a colour theme from a TOML file"
            );
            if ui
                .add_enabled(!path_trimmed.is_empty(), egui::Button::new(import_label))
                .clicked()
            {
                let reply = state
                    .handle
                    .invoke_read("theme.import", Params::new().text("file", &path_trimmed));
                if reply.is_error {
                    self.last_error = Some(reply.text);
                } else {
                    if let Some(imported_name) = reply.text.strip_prefix("imported theme ") {
                        state.send_command("view.theme", Params::new().text("name", imported_name));
                    }
                    self.last_error = None;
                    self.hex_drafts.clear();
                }
            }

            let export_label = crate::tr!(
                "btn-prefs-colours-export",
                context: "Button to export the active colour theme to a TOML file"
            );
            if ui
                .add_enabled(!path_trimmed.is_empty(), egui::Button::new(export_label))
                .clicked()
            {
                state.send_command(
                    "theme.export",
                    Params::new()
                        .text("name", active_name)
                        .text("file", &path_trimmed),
                );
                self.last_error = None;
            }
        });
    }

    fn duplicate_theme(&mut self, state: &mut ShellState, new_name: &str, from_name: &str) {
        let reply = state.handle.invoke_read(
            "theme.new",
            Params::new().text("name", new_name).text("from", from_name),
        );
        if !reply.is_error {
            state.send_command("view.theme", Params::new().text("name", new_name));
            self.new_theme_name.clear();
            self.hex_drafts.clear();
            self.last_error = None;
        } else {
            self.last_error = Some(crate::tr!(
                "prefs-colours-duplicate-failed",
                context: "Error message when duplicating a colour theme fails",
                name = new_name.to_owned()
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_item_row(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        tokens: &Tokens,
        active_name: &str,
        item_key: &str,
        display_name: &str,
        color: Color,
    ) {
        let mut commit_color: Option<Color> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tokens.space_s;

            // Colour swatch button carrying the layer/item name (UIG-135).
            let swatch_size = Vec2::splat(tokens.control);
            let (swatch_rect, swatch_resp) =
                ui.allocate_exact_size(swatch_size, egui::Sense::click());
            ui.painter().rect_filled(
                swatch_rect,
                tokens.radius,
                user_colour([color.r, color.g, color.b, color.a]),
            );
            ui.painter().rect_stroke(
                swatch_rect,
                tokens.radius,
                Stroke::new(1.0, tokens.border_control),
                egui::StrokeKind::Inside,
            );
            let swatch_a11y = crate::tr!(
                "prefs-colours-swatch-a11y",
                context: "Accessible label for colour swatch button",
                item = display_name.to_owned()
            );
            crate::a11y::label_response(&swatch_resp, egui::accesskit::Role::Button, swatch_a11y);
            if let Some(popup) = self.open_popup.as_mut()
                && popup.item_key == item_key
            {
                popup.anchor = swatch_rect;
            }
            if swatch_resp.clicked() {
                let already_open = self
                    .open_popup
                    .as_ref()
                    .is_some_and(|p| p.item_key == item_key);
                if already_open {
                    self.open_popup = None;
                } else {
                    self.open_popup = Some(ColorPopupState {
                        item_key: item_key.to_owned(),
                        display_name: display_name.to_owned(),
                        anchor: swatch_rect,
                        hex_draft: color.to_hex(),
                        pending_commit: false,
                    });
                }
            }

            // Visible layer/item name (never colour alone).
            ui.allocate_ui_with_layout(
                Vec2::new(140.0, tokens.control),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(display_name)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_text),
                    );
                },
            );

            // Colour hex field.
            let draft = self
                .hex_drafts
                .entry(item_key.to_owned())
                .or_insert_with(|| color.to_hex());
            let te_resp = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(88.0)
                    .font(tokens.text_mono.clone()),
            );
            let hex_a11y = crate::tr!(
                "prefs-colours-hex-a11y",
                context: "Accessible label for colour hex text field",
                item = display_name.to_owned()
            );
            crate::a11y::label_response(&te_resp, egui::accesskit::Role::TextInput, hex_a11y);

            if !te_resp.has_focus() && !te_resp.lost_focus() {
                let canonical = color.to_hex();
                if *draft != canonical {
                    *draft = canonical;
                }
            }
            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if te_resp.lost_focus() || (te_resp.has_focus() && enter_pressed) {
                match Color::from_hex(draft.trim()) {
                    Ok(parsed) => {
                        if parsed != color {
                            commit_color = Some(parsed);
                        }
                        self.last_error = None;
                    }
                    Err(e) => {
                        if enter_pressed {
                            self.last_error = Some(e);
                        } else {
                            *draft = color.to_hex();
                        }
                    }
                }
            }

            // Opacity control (0..=100%).
            let mut alpha_pct = (f32::from(color.a) / 255.0 * 100.0).round();
            let opacity_resp = ui.add(
                egui::DragValue::new(&mut alpha_pct)
                    .range(0.0..=100.0)
                    .speed(1.0)
                    .suffix("%"),
            );
            let opacity_a11y = crate::tr!(
                "prefs-colours-opacity-a11y",
                context: "Accessible label for opacity control",
                item = display_name.to_owned()
            );
            crate::a11y::label_response(
                &opacity_resp,
                egui::accesskit::Role::SpinButton,
                opacity_a11y,
            );
            if opacity_resp.changed() && !ui.ctx().input(|i| i.pointer.any_down())
                || opacity_resp.drag_stopped()
            {
                let new_a = (alpha_pct / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
                if new_a != color.a {
                    commit_color = Some(Color::rgba(color.r, color.g, color.b, new_a));
                }
            }
        });

        if let Some(next_color) = commit_color {
            let hex = next_color.to_hex();
            state.send_command(
                "theme.set",
                Params::new()
                    .text("name", active_name)
                    .text("item", item_key)
                    .text("colour", &hex),
            );
            self.hex_drafts.insert(item_key.to_owned(), hex);
        }
    }

    fn draw_color_popup(
        &mut self,
        ui: &egui::Ui,
        state: &mut ShellState,
        tokens: &Tokens,
        active_name: &str,
    ) {
        let Some(popup) = self.open_popup.as_mut() else {
            return;
        };
        let mut close = false;
        let mut apply_hex: Option<String> = None;
        let popup_pos = egui::pos2(popup.anchor.left(), popup.anchor.bottom() + 4.0);

        egui::Area::new(ui.make_persistent_id(("prefs_colours_picker", &popup.item_key)))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(
                        RichText::new(&popup.display_name)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_text),
                    );
                    let mut picker_c32 = Color::from_hex(&popup.hex_draft)
                        .map(|c| user_colour([c.r, c.g, c.b, c.a]))
                        .unwrap_or(tokens.fg_text);
                    if egui::color_picker::color_picker_color32(
                        ui,
                        &mut picker_c32,
                        egui::color_picker::Alpha::OnlyBlend,
                    ) {
                        let [r, g, b, a] = picker_c32.to_srgba_unmultiplied();
                        popup.hex_draft = Color::rgba(r, g, b, a).to_hex();
                        popup.pending_commit = true;
                    }
                    if popup.pending_commit && !ui.ctx().input(|i| i.pointer.any_down()) {
                        apply_hex = Some(popup.hex_draft.clone());
                        popup.pending_commit = false;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        popup.pending_commit = false;
                        close = true;
                    }
                    let close_btn = crate::tr!(
                        "btn-prefs-close",
                        context: "Close button in colour picker popup"
                    );
                    if ui.button(close_btn).clicked() {
                        close = true;
                    }
                });
            });

        if let Some(hex) = apply_hex {
            let item_key = popup.item_key.clone();
            state.send_command(
                "theme.set",
                Params::new()
                    .text("name", active_name)
                    .text("item", &item_key)
                    .text("colour", &hex),
            );
            self.hex_drafts.insert(item_key, hex);
        }
        if close {
            self.open_popup = None;
        }
    }
}

fn system_item_rows(theme: &CanvasTheme) -> Vec<(&'static str, String, Color)> {
    vec![
        (
            "background",
            crate::tr!("prefs-colours-item-background", context: "System colour item"),
            theme.background,
        ),
        (
            "default_layer",
            crate::tr!("prefs-colours-item-default-layer", context: "System colour item"),
            theme.default_layer,
        ),
        (
            "grid",
            crate::tr!("prefs-colours-item-grid", context: "Overlay colour item"),
            theme.overlay.grid,
        ),
        (
            "cursor",
            crate::tr!("prefs-colours-item-cursor", context: "Overlay colour item"),
            theme.overlay.cursor,
        ),
        (
            "selection",
            crate::tr!("prefs-colours-item-selection", context: "Overlay colour item"),
            theme.overlay.selection,
        ),
        (
            "highlight",
            crate::tr!("prefs-colours-item-highlight", context: "Overlay colour item"),
            theme.overlay.highlight,
        ),
        (
            "hover",
            crate::tr!("prefs-colours-item-hover", context: "Overlay colour item"),
            theme.overlay.hover,
        ),
        (
            "drc_error",
            crate::tr!("prefs-colours-item-drc-error", context: "Overlay colour item"),
            theme.overlay.error,
        ),
        (
            "drc_warning",
            crate::tr!("prefs-colours-item-drc-warning", context: "Overlay colour item"),
            theme.overlay.warning,
        ),
        (
            "drc_info",
            crate::tr!("prefs-colours-item-drc-info", context: "Overlay colour item"),
            theme.overlay.info,
        ),
        (
            "agent",
            crate::tr!("prefs-colours-item-agent", context: "Overlay colour item"),
            theme.overlay.agent,
        ),
        (
            "ratsnest",
            crate::tr!("prefs-colours-item-ratsnest", context: "Overlay colour item"),
            theme.overlay.ratsnest,
        ),
        (
            "origin",
            crate::tr!("prefs-colours-item-origin", context: "System colour item"),
            theme.system.origin,
        ),
        (
            "plated_holes",
            crate::tr!("prefs-colours-item-plated-holes", context: "System colour item"),
            theme.system.plated_holes,
        ),
        (
            "non_plated_holes",
            crate::tr!("prefs-colours-item-non-plated-holes", context: "System colour item"),
            theme.system.non_plated_holes,
        ),
        (
            "wire_bonds",
            crate::tr!("prefs-colours-item-wire-bonds", context: "System colour item"),
            theme.system.wire_bonds,
        ),
    ]
}

fn collect_layer_rows(theme: &CanvasTheme, state: &ShellState) -> Vec<(String, String, Color)> {
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    if let Some(snap) = &state.snapshot {
        for layer in &snap.board.layers {
            let name = layer.id.name().to_owned();
            if seen.insert(name.clone()) {
                let label = crate::panels::layers::layer_def_display_name(layer);
                rows.push((name, label, theme.layer_color(layer.id)));
            }
        }
    }
    for (layer_id, color) in theme.layers() {
        let name = layer_id.name().to_owned();
        if seen.insert(name.clone()) {
            let label = crate::panels::layers::layer_display_name_for_id(layer_id);
            rows.push((name, label, color));
        }
    }
    rows
}
