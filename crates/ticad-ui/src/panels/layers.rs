//! Layers panel: per-layer visibility, theme colour swatch, user-defined name, type/side
//! indicators, active-layer selector, and object-class visibility toggles
//! (T2.084, REQ_UI_079, REQ_UI_092, REQ_UI_093, ARCH_UI_010, ARCH_REND_003).

use ticad_edit::appearance::{Appearance, Color, ObjectClass};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::registry::Registry;
use ticad_engine::command::{Params, Value};
use ticad_model::{Board, LayerDef, LayerId};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::{user_colour, Tokens};
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show layers` (UIG-021).
pub const PANEL_ID: &str = "layers";

const SELECTION_BAR_WIDTH: f32 = 3.0;
const COL_ACTIVE_W: f32 = 24.0;
const COL_VISIBLE_W: f32 = 24.0;
const COL_COLOR_W: f32 = 24.0;
const COL_SIDE_W: f32 = 36.0;
const COL_TYPE_W: f32 = 88.0;

/// Board side of a layer, indicated explicitly in text (REQ_UI_093, UIG-133).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerSide {
    Front,
    Back,
    Inner,
    Shared,
}

impl LayerSide {
    /// Classify a [`LayerId`] into its board side.
    pub fn from_layer_id(id: LayerId) -> Self {
        if id.is_front() {
            Self::Front
        } else if id.is_back() {
            Self::Back
        } else if id.is_copper() {
            Self::Inner
        } else {
            Self::Shared
        }
    }

    /// Short column marker (`F`, `B`, `In`, `—`).
    pub fn short_label(self) -> String {
        match self {
            Self::Front => tr!("layers-side-front-short", context: "Short side marker for front layer"),
            Self::Back => tr!("layers-side-back-short", context: "Short side marker for back layer"),
            Self::Inner => tr!("layers-side-inner-short", context: "Short side marker for inner layer"),
            Self::Shared => tr!("layers-side-shared-short", context: "Short side marker for shared/non-sided layer"),
        }
    }

    /// Full side name for tooltips and accessibility labels.
    pub fn full_label(self) -> String {
        match self {
            Self::Front => tr!("layers-side-front", context: "Full side name for front layer"),
            Self::Back => tr!("layers-side-back", context: "Full side name for back layer"),
            Self::Inner => tr!("layers-side-inner", context: "Full side name for inner layer"),
            Self::Shared => tr!("layers-side-shared", context: "Full side name for shared/non-sided layer"),
        }
    }
}

/// Human-readable layer type label derived from `LayerDef` (REQ_UI_093, UIG-133).
pub fn layer_type_label(def: &LayerDef) -> String {
    if def.id.is_copper() {
        return match def.kind.trim().to_ascii_lowercase().as_str() {
            "signal" => tr!("layers-type-signal", context: "Copper layer type: signal"),
            "power" => tr!("layers-type-power", context: "Copper layer type: power"),
            "mixed" => tr!("layers-type-mixed", context: "Copper layer type: mixed"),
            "jumper" => tr!("layers-type-jumper", context: "Copper layer type: jumper"),
            _ => tr!("layers-type-copper", context: "Copper layer type: generic"),
        };
    }
    match def.id {
        LayerId::F_MASK | LayerId::B_MASK => {
            tr!("layers-type-mask", context: "Layer type: solder mask")
        }
        LayerId::F_SILKS | LayerId::B_SILKS => {
            tr!("layers-type-silk", context: "Layer type: silkscreen")
        }
        LayerId::F_PASTE | LayerId::B_PASTE => {
            tr!("layers-type-paste", context: "Layer type: solder paste")
        }
        LayerId::F_ADHES | LayerId::B_ADHES => {
            tr!("layers-type-adhes", context: "Layer type: adhesive")
        }
        LayerId::F_CRTYD | LayerId::B_CRTYD => {
            tr!("layers-type-courtyard", context: "Layer type: courtyard")
        }
        LayerId::F_FAB | LayerId::B_FAB => {
            tr!("layers-type-fab", context: "Layer type: fabrication")
        }
        LayerId::EDGE_CUTS => {
            tr!("layers-type-edge", context: "Layer type: board outline")
        }
        LayerId::MARGIN => {
            tr!("layers-type-margin", context: "Layer type: margin")
        }
        _ => def
            .function
            .as_deref()
            .filter(|f| !f.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| tr!("layers-type-user", context: "Layer type: user")),
    }
}

/// View-model row for one board layer in the Layers panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerRow {
    pub id: LayerId,
    pub canonical_name: String,
    pub display_name: String,
    pub type_label: String,
    pub side_short: String,
    pub side_full: String,
    pub visible: bool,
    pub active: bool,
    pub color: Color,
}

/// UI display name for a [`LayerId`] when no custom user name is set.
pub fn layer_display_name_for_id(id: LayerId) -> String {
    match id {
        LayerId::F_SILKS => "F.Silkscreen".to_owned(),
        LayerId::B_SILKS => "B.Silkscreen".to_owned(),
        LayerId::F_ADHES => "F.Adhesive".to_owned(),
        LayerId::B_ADHES => "B.Adhesive".to_owned(),
        LayerId::DWGS_USER => "User.Drawings".to_owned(),
        LayerId::CMTS_USER => "User.Comments".to_owned(),
        LayerId::ECO1_USER => "User.Eco1".to_owned(),
        LayerId::ECO2_USER => "User.Eco2".to_owned(),
        LayerId::F_CRTYD => "F.Courtyard".to_owned(),
        LayerId::B_CRTYD => "B.Courtyard".to_owned(),
        _ => id.name(),
    }
}

/// UI display name for a [`LayerDef`]: custom user name if set, else [`layer_display_name_for_id`].
pub fn layer_def_display_name(def: &ticad_model::board::LayerDef) -> String {
    def.user_name
        .as_deref()
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| layer_display_name_for_id(def.id))
}

/// UI display name for a layer on `board`, matching the Layers panel.
pub fn layer_display_name(board: &Board, id: LayerId) -> String {
    board
        .layers
        .iter()
        .find(|d| d.id == id)
        .map(layer_def_display_name)
        .unwrap_or_else(|| layer_display_name_for_id(id))
}

/// UI display name for a stack-up layer name (`"F.SilkS"` -> `"F.Silkscreen"`, `"dielectric 1"` -> `"Dielectric 1"`).
pub fn stack_layer_display_name(board: &Board, name: &str) -> String {
    if let Some(id) = LayerId::from_name(name) {
        return layer_display_name(board, id);
    }
    crate::widgets::capitalise_first(name)
}

/// Map an edited or pasted layer property value (which may use a board custom
/// user name such as `"GND"` or UI display name such as `"F.Silkscreen"`) back
/// to the canonical `LayerId::name()` expected by `object.set` / `edit.set`.
pub fn map_layer_edit_value(board: &Board, prop_name: &str, value: &str) -> String {
    let lower = prop_name.to_ascii_lowercase();
    let is_layers = lower == "layers";
    let is_single_layer = matches!(lower.as_str(), "layer" | "start_layer" | "end_layer");
    if !is_layers && !is_single_layer {
        return value.to_owned();
    }
    let resolve_one = |tok: &str| -> String {
        board
            .layer_by_name(tok)
            .map(|id| id.name())
            .unwrap_or_else(|| tok.to_owned())
    };
    if is_layers {
        value
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(resolve_one)
            .collect::<Vec<_>>()
            .join(",")
    } else {
        resolve_one(value.trim())
    }
}

/// Build the ordered list of [`LayerRow`] entries for `board` under `appearance` and `theme`.
pub fn layer_rows_from_board(
    board: &Board,
    appearance: &Appearance,
    theme: &CanvasTheme,
) -> Vec<LayerRow> {
    let active = appearance.active_layer();
    board
        .layers
        .iter()
        .map(|def| {
            let side = LayerSide::from_layer_id(def.id);
            let color = appearance
                .layer_color_override(def.id)
                .unwrap_or_else(|| theme.layer_color(def.id));
            LayerRow {
                id: def.id,
                canonical_name: def.id.name(),
                display_name: layer_def_display_name(def),
                type_label: layer_type_label(def),
                side_short: side.short_label(),
                side_full: side.full_label(),
                visible: appearance.is_layer_visible(def.id),
                active: def.id == active,
                color,
            }
        })
        .collect()
}

fn object_class_id(cls: ObjectClass) -> &'static str {
    match cls {
        ObjectClass::Track => "track",
        ObjectClass::Via => "via",
        ObjectClass::PadFront => "pad_front",
        ObjectClass::PadBack => "pad_back",
        ObjectClass::PadThru => "pad_thru",
        ObjectClass::Zone => "zone",
        ObjectClass::Graphic => "graphic",
        ObjectClass::Text => "text",
        ObjectClass::Reference => "reference",
        ObjectClass::Value => "value",
        ObjectClass::FootprintFront => "footprint_front",
        ObjectClass::FootprintBack => "footprint_back",
        ObjectClass::Ratsnest => "ratsnest",
        ObjectClass::DrcMarker => "drc_marker",
        ObjectClass::Image => "image",
        ObjectClass::WireBond => "wire_bond",
    }
}

fn object_class_label(cls: ObjectClass) -> String {
    match cls {
        ObjectClass::Track => tr!("layers-class-track", context: "Object class: tracks"),
        ObjectClass::Via => tr!("layers-class-via", context: "Object class: vias"),
        ObjectClass::PadFront => tr!("layers-class-pad-front", context: "Object class: front pads"),
        ObjectClass::PadBack => tr!("layers-class-pad-back", context: "Object class: back pads"),
        ObjectClass::PadThru => tr!("layers-class-pad-thru", context: "Object class: through-hole pads"),
        ObjectClass::Zone => tr!("layers-class-zone", context: "Object class: zones"),
        ObjectClass::Graphic => tr!("layers-class-graphic", context: "Object class: graphics"),
        ObjectClass::Text => tr!("layers-class-text", context: "Object class: text"),
        ObjectClass::Reference => tr!("layers-class-reference", context: "Object class: references"),
        ObjectClass::Value => tr!("layers-class-value", context: "Object class: values"),
        ObjectClass::FootprintFront => tr!("layers-class-footprint-front", context: "Object class: front footprints"),
        ObjectClass::FootprintBack => tr!("layers-class-footprint-back", context: "Object class: back footprints"),
        ObjectClass::Ratsnest => tr!("layers-class-ratsnest", context: "Object class: ratsnest"),
        ObjectClass::DrcMarker => tr!("layers-class-drc-marker", context: "Object class: DRC markers"),
        ObjectClass::Image => tr!("layers-class-image", context: "Object class: images"),
        ObjectClass::WireBond => tr!("layers-class-wire-bond", context: "Object class: wire bonds"),
    }
}

struct ColorEditState {
    layer_id: LayerId,
    canonical: String,
    hex_draft: String,
    pending_commit: bool,
}

#[derive(Clone, Copy, Debug)]
struct LayerColWidths {
    active: f32,
    visible: f32,
    color: f32,
    name: f32,
    layer_type: f32,
    side: f32,
}

impl LayerColWidths {
    fn total(self) -> f32 {
        self.active + self.visible + self.color + self.name + self.layer_type + self.side
    }
}

fn header_col_width(ui: &egui::Ui, tokens: &Tokens, label: &str, min_w: f32) -> f32 {
    let pad = tokens.space_s * 0.5;
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(
            label.to_owned(),
            tokens.text_small.clone(),
            tokens.fg_inactive,
        )
        .size()
        .x
    });
    (text_w + pad * 2.0).ceil().max(min_w)
}

/// Dockable Layers panel (REQ_UI_079, REQ_UI_092, REQ_UI_093).
pub struct LayersPanel {
    editing_color: Option<ColorEditState>,
    has_focus: bool,
}

impl Default for LayersPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl LayersPanel {
    /// Create a new Layers panel.
    pub fn new() -> Self {
        Self {
            editing_color: None,
            has_focus: false,
        }
    }

    /// Default placement: hidden on the trailing edge until opened via `panel.show layers`
    /// or `View > Panels > Layers`.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Layers panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn draw_header(&self, ui: &mut egui::Ui, tokens: &Tokens, cols: LayerColWidths) {
        let total_w = cols.total();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w, tokens.row), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, tokens.bg_window_alt);
        let mut x = rect.left();
        let headers = [
            (tr!("layers-col-active", context: "Layers table header: active"), cols.active),
            (tr!("layers-col-visible", context: "Layers table header: visibility"), cols.visible),
            (tr!("layers-col-color", context: "Layers table header: colour"), cols.color),
            (tr!("layers-col-name", context: "Layers table header: layer name"), cols.name),
            (tr!("layers-col-type", context: "Layers table header: layer type"), cols.layer_type),
            (tr!("layers-col-side", context: "Layers table header: layer side"), cols.side),
        ];
        for (idx, (label, w)) in headers.into_iter().enumerate() {
            if w <= 0.0 {
                continue;
            }
            let cell = egui::Rect::from_min_size(
                egui::pos2(x, rect.top()),
                egui::vec2(w, tokens.row),
            );
            let resp = ui.interact(
                cell,
                ui.make_persistent_id(("layers_hdr", idx)),
                egui::Sense::hover(),
            );
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, label.clone())
            });
            paint_truncated_text(
                ui,
                cell,
                tokens.space_s * 0.5,
                &label,
                tokens.text_small.clone(),
                tokens.fg_inactive,
            );
            x += w;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_layer_row(
        &mut self,
        ui: &mut egui::Ui,
        row: &LayerRow,
        row_idx: usize,
        cols: LayerColWidths,
        has_focus: bool,
        tokens: &Tokens,
        theme_name: &str,
        canvas_bg: ticad_edit::appearance::Color,
        state: &mut ShellState,
    ) -> bool {
        let row_h = tokens.row;
        let total_w = cols.total();
        let (rect, row_resp) = ui.allocate_exact_size(egui::vec2(total_w, row_h), egui::Sense::click());

        row_resp.widget_info(|| {
            let summary = format!("{} | {} | {}", row.display_name, row.type_label, row.side_full);
            egui::WidgetInfo::labeled(egui::Role::Button, true, summary)
        });

        let bg = if row.active {
            if has_focus {
                tokens.sel_bg
            } else {
                tokens.bg_window_alt
            }
        } else if row_idx % 2 == 1 {
            tokens.bg_view_alt
        } else {
            tokens.bg_view
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, bg);

        if row.active {
            let bar = egui::Rect::from_min_size(rect.min, egui::vec2(SELECTION_BAR_WIDTH, row_h));
            ui.painter()
                .rect_filled(bar, egui::CornerRadius::ZERO, tokens.accent);
        }

        let text_color = if row.active && has_focus {
            tokens.sel_fg
        } else {
            tokens.fg_text
        };

        let mut x = rect.left();

        // 1. Active-layer selector.
        let active_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.active, row_h));
        let active_resp = ui.interact(
            active_rect,
            ui.make_persistent_id(("layer_active", row.id.0)),
            egui::Sense::click(),
        );
        let active_a11y = tr!(
            "layers-a11y-active",
            context: "Accessible label for active-layer radio button",
            layer = row.canonical_name.clone()
        );
        active_resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, row.active, active_a11y.clone())
        });
        let radio_center = active_rect.center();
        ui.painter().circle_stroke(
            radio_center,
            5.5,
            egui::Stroke::new(1.2, if row.active { tokens.accent } else { tokens.border_control }),
        );
        if row.active {
            ui.painter().circle_filled(radio_center, 3.0, tokens.accent);
        }
        if active_resp.clicked() {
            active_resp.request_focus();
            state.send_command("layer.set", Params::new().text("name", &row.canonical_name));
        }
        x += cols.active;

        // 2. Visibility toggle.
        let vis_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.visible, row_h));
        let vis_resp = ui.interact(
            vis_rect,
            ui.make_persistent_id(("layer_visible", row.id.0)),
            egui::Sense::click(),
        );
        let vis_a11y = tr!(
            "layers-a11y-visible",
            context: "Accessible label for layer visibility checkbox",
            layer = row.canonical_name.clone()
        );
        vis_resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, row.visible, vis_a11y.clone())
        });
        let box_rect = egui::Rect::from_center_size(vis_rect.center(), egui::vec2(12.0, 12.0));
        ui.painter().rect_stroke(
            box_rect,
            tokens.radius,
            egui::Stroke::new(1.0, tokens.border_control),
            egui::StrokeKind::Inside,
        );
        if row.visible {
            ui.painter()
                .rect_filled(box_rect.shrink(2.5), tokens.radius * 0.5, tokens.accent);
        }
        if vis_resp.clicked() {
            let mut params = Params::new().text("name", &row.canonical_name);
            params.0.insert("visible".into(), Value::Bool(!row.visible));
            state.send_command("layer.show", params);
        }
        x += cols.visible;

        // 3. Colour swatch (opens theme colour picker for this layer).
        let col_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.color, row_h));
        let col_resp = ui.interact(
            col_rect,
            ui.make_persistent_id(("layer_color", row.id.0)),
            egui::Sense::click(),
        );
        let col_a11y = tr!(
            "layers-a11y-color",
            context: "Accessible label for layer colour swatch",
            layer = row.canonical_name.clone()
        );
        col_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, col_a11y.clone()));
        let swatch = egui::Rect::from_center_size(col_rect.center(), egui::vec2(14.0, 14.0));
        // Paint the canvas background behind the swatch so translucent layers (like F.Mask)
        // match the canvas colour and do not shift between dark and light UI themes.
        let canvas_bg_c32 = user_colour([canvas_bg.r, canvas_bg.g, canvas_bg.b, 255]);
        ui.painter().rect_filled(swatch, tokens.radius, canvas_bg_c32);
        let c32 = user_colour([row.color.r, row.color.g, row.color.b, row.color.a]);
        ui.painter().rect_filled(swatch, tokens.radius, c32);
        ui.painter().rect_stroke(
            swatch,
            tokens.radius,
            egui::Stroke::new(1.0, tokens.border_control),
            egui::StrokeKind::Inside,
        );
        if col_resp.clicked() {
            if self
                .editing_color
                .as_ref()
                .is_some_and(|e| e.layer_id == row.id)
            {
                self.editing_color = None;
            } else {
                self.editing_color = Some(ColorEditState {
                    layer_id: row.id,
                    canonical: row.canonical_name.clone(),
                    hex_draft: row.color.to_hex(),
                    pending_commit: false,
                });
            }
        }
        x += cols.color;

        // 4. User-defined (or canonical) layer name.
        let name_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.name, row_h));
        paint_truncated_text(
            ui,
            name_rect,
            tokens.space_s * 0.5,
            &row.display_name,
            tokens.text_body.clone(),
            text_color,
        );
        x += cols.name;

        // 5. Layer type text (UIG-133).
        if cols.layer_type > 0.0 {
            let type_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.layer_type, row_h));
            paint_truncated_text(
                ui,
                type_rect,
                tokens.space_s * 0.5,
                &row.type_label,
                tokens.text_small.clone(),
                tokens.fg_inactive,
            );
            x += cols.layer_type;
        }

        // 6. Layer side marker (UIG-133).
        if cols.side > 0.0 {
            let side_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cols.side, row_h));
            paint_truncated_text(
                ui,
                side_rect,
                tokens.space_s * 0.5,
                &row.side_short,
                tokens.text_small.clone(),
                text_color,
            );
        }

        // Clicking anywhere else on the row selects it as the active layer.
        if row_resp.clicked() && !active_resp.clicked() && !vis_resp.clicked() && !col_resp.clicked() {
            row_resp.request_focus();
            state.send_command("layer.set", Params::new().text("name", &row.canonical_name));
        }

        let mut row_has_focus = row_resp.has_focus()
            || active_resp.has_focus()
            || vis_resp.has_focus()
            || col_resp.has_focus();

        // Theme colour editor popup for this layer when active.
        if let Some(edit) = &mut self.editing_color
            && edit.layer_id == row.id
        {
            let mut close = false;
            let mut apply_hex: Option<String> = None;
            let popup_pos = egui::pos2(swatch.left(), swatch.bottom() + 4.0);
            egui::Area::new(ui.make_persistent_id(("layer_color_popup", row.id.0)))
                .order(egui::Order::Foreground)
                .fixed_pos(popup_pos)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        let mut picker_c32 = Color::from_hex(&edit.hex_draft)
                            .map(|c| user_colour([c.r, c.g, c.b, c.a]))
                            .unwrap_or(c32);
                        if egui::color_picker::color_picker_color32(
                            ui,
                            &mut picker_c32,
                            egui::color_picker::Alpha::OnlyBlend,
                        ) {
                            let [r, g, b, a] = picker_c32.to_srgba_unmultiplied();
                            let c = Color::rgba(r, g, b, a);
                            edit.hex_draft = c.to_hex();
                            edit.pending_commit = true;
                        }
                        // Defer theme.set until pointer drag ends so dragging doesn't rewrite the
                        // theme file every frame.
                        if edit.pending_commit && !ui.ctx().input(|i| i.pointer.any_down()) {
                            apply_hex = Some(edit.hex_draft.clone());
                            edit.pending_commit = false;
                        }
                        let hex_label = tr!(
                            "layers-a11y-color-hex",
                            context: "Accessible label for theme colour hex input",
                            layer = edit.canonical.clone()
                        );
                        let te_resp = ui.add(
                            egui::TextEdit::singleline(&mut edit.hex_draft)
                                .desired_width(96.0)
                                .font(tokens.text_mono.clone()),
                        );
                        if te_resp.has_focus() {
                            row_has_focus = true;
                        }
                        te_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::TextInput,
                                true,
                                hex_label.clone(),
                            )
                        });
                        if te_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Ok(parsed) = Color::from_hex(edit.hex_draft.trim()) {
                                apply_hex = Some(parsed.to_hex());
                                edit.pending_commit = false;
                                close = true;
                            }
                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            edit.pending_commit = false;
                            close = true;
                        }
                    });
                });
            if let Some(hex) = apply_hex {
                state.send_command(
                    "theme.set",
                    Params::new()
                        .text("name", theme_name)
                        .text("item", &row.canonical_name)
                        .text("colour", &hex),
                );
            }
            if close {
                self.editing_color = None;
            }
        }
        row_has_focus
    }

    fn draw_object_classes(
        &self,
        ui: &mut egui::Ui,
        appearance: &Appearance,
        state: &mut ShellState,
    ) {
        egui::CollapsingHeader::new(tr!(
            "layers-section-objects",
            context: "Section heading for object class visibility"
        ))
        .default_open(true)
        .show(ui, |ui| {
            for &cls in ObjectClass::ALL {
                let mut visible = appearance.is_class_visible(cls);
                let label = object_class_label(cls);
                let resp = ui.checkbox(&mut visible, &label);
                if resp.changed() {
                    let mut params = Params::new().text("class", object_class_id(cls));
                    params.0.insert("visible".into(), Value::Bool(visible));
                    state.send_command("view.show", params);
                }
            }
        });
    }
    fn draw_empty_placeholder(ui: &mut egui::Ui, tokens: &Tokens) {
        let msg = tr!(
            "panel-layers-empty",
            context: "Placeholder when no board is open in the Layers panel"
        );
        ui.centered_and_justified(|ui| {
            let resp = ui.add(
                egui::Label::new(
                    egui::RichText::new(&msg)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_inactive),
                )
                .wrap(),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &msg);
        });
    }
}

fn paint_truncated_text(
    ui: &egui::Ui,
    cell: egui::Rect,
    pad: f32,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
) {
    if text.is_empty() || cell.width() <= pad + 2.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        max_width: (cell.width() - pad).max(4.0),
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let pos = egui::pos2(cell.left() + pad, cell.center().y - galley.size().y * 0.5);
    ui.painter_at(cell.intersect(ui.clip_rect()))
        .galley(pos, galley, color);
}

impl Panel for LayersPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-layers-title", context: "Title of the Layers dockable panel")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snap) = state.snapshot.as_ref().map(|s| s.board.clone()) else {
            Self::draw_empty_placeholder(ui, &tokens);
            return;
        };

        if snap.layers.is_empty() {
            Self::draw_empty_placeholder(ui, &tokens);
            return;
        }

        let (appearance, theme) = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any().downcast_ref::<Registry>().map(|r| {
                    let app = r.appearance().get();
                    let theme = r
                        .theme_store()
                        .resolve(app.theme_name())
                        .unwrap_or_else(CanvasTheme::standard_dark);
                    (app, theme)
                })
            })
            .unwrap_or_else(|| (Appearance::default(), CanvasTheme::standard_dark()));

        let theme_name = appearance.theme_name().to_owned();
        let rows = layer_rows_from_board(&snap, &appearance, &theme);
        let has_focus = self.has_focus;

        let avail_w = ui.available_width();
        let active_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-active", context: "Layers table header: active"),
            COL_ACTIVE_W,
        );
        let vis_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-visible", context: "Layers table header: visibility"),
            COL_VISIBLE_W,
        );
        let color_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-color", context: "Layers table header: colour"),
            COL_COLOR_W,
        );
        let name_min_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-name", context: "Layers table header: layer name"),
            90.0,
        )
        .max(
            ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    "B.Silkscreen".to_owned(),
                    tokens.text_small.clone(),
                    tokens.fg_text,
                )
                .size()
                .x
            }) + tokens.space_s,
        );
        let type_min_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-type", context: "Layers table header: layer type"),
            COL_TYPE_W,
        );
        let side_min_w = header_col_width(
            ui,
            &tokens,
            &tr!("layers-col-side", context: "Layers table header: layer side"),
            COL_SIDE_W,
        );

        let icon_cols_w = active_w + vis_w + color_w;
        let remaining = (avail_w - icon_cols_w).max(30.0);
        let (name_w, type_w, side_w) = if remaining >= name_min_w + type_min_w + side_min_w {
            (remaining - type_min_w - side_min_w, type_min_w, side_min_w)
        } else if remaining >= name_min_w + side_min_w {
            (remaining - side_min_w, 0.0, side_min_w)
        } else {
            (remaining.max(24.0), 0.0, 0.0)
        };
        let cols = LayerColWidths {
            active: active_w,
            visible: vis_w,
            color: color_w,
            name: name_w,
            layer_type: type_w,
            side: side_w,
        };

        self.draw_header(ui, &tokens, cols);
        ui.separator();

        let mut any_focused = false;
        let layers_max_h = (ui.available_height() * 0.65).max(tokens.row * 4.0);
        egui::ScrollArea::vertical()
            .id_salt("layers_table_scroll")
            .max_height(layers_max_h)
            .show_rows(ui, tokens.row, rows.len(), |ui, range| {
                crate::a11y::record_scroll_clip(ui);
                for idx in range {
                    let row = &rows[idx];
                    if self.draw_layer_row(
                        ui,
                        row,
                        idx,
                        cols,
                        has_focus,
                        &tokens,
                        &theme_name,
                        theme.background,
                        state,
                    ) {
                        any_focused = true;
                    }
                }
            });

        if any_focused != self.has_focus {
            self.has_focus = any_focused;
            ui.ctx().request_repaint();
        }

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("layers_objects_scroll")
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                self.draw_object_classes(ui, &appearance, state);
            });
    }
}
