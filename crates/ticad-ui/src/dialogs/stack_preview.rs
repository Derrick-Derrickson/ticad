//! 2D layer stack cross-section preview for Board Setup (T2.157, ARCH_UI_019).
//!
//! Renders a strictly 2D cross-section of `Board::stack` drawn to scale (with a
//! minimum drawn thickness per layer so thin/zero layers stay legible from 2 to
//! 50 layers), showing each layer's name, material, and thickness (UIG-124),
//! coloured from [`CanvasTheme`], plus one column per via span in use.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align2, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::stack::{StackKind, StackLayer, ViaKind};
use ticad_model::units::Nm;
use ticad_model::Board;

use crate::tokens::{self, Tokens};
use crate::widgets::format_length_readout;

/// Minimum drawn height (in logical pixels) for any layer band in the 2D cross-section.
pub const MIN_BAND_PX: f32 = 14.0;

/// Proportional thickness budget (in logical pixels) distributed across physical layer thicknesses.
const TARGET_PROPORTIONAL_PX: f32 = 160.0;

/// Maximum height (in logical pixels) of the scrollable cross-section viewport.
const MAX_VIEWPORT_HEIGHT_PX: f32 = 280.0;

/// Classification of a via span shown in the cross-section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViaSpanKind {
    Through,
    Blind,
    Buried,
    Micro,
}

impl ViaSpanKind {
    pub fn label(self) -> String {
        match self {
            Self::Through => crate::tr!(
                "board-setup-stack-via-through",
                context: "Through via span kind"
            ),
            Self::Blind => crate::tr!(
                "board-setup-stack-via-blind",
                context: "Blind via span kind"
            ),
            Self::Buried => crate::tr!(
                "board-setup-stack-via-buried",
                context: "Buried via span kind"
            ),
            Self::Micro => crate::tr!(
                "board-setup-stack-via-micro",
                context: "Microvia span kind"
            ),
        }
    }
}

/// One layer row in the computed 2D cross-section layout.
#[derive(Clone, Debug, PartialEq)]
pub struct StackLayerRow {
    pub index: usize,
    pub name: String,
    pub kind: StackKind,
    pub material: String,
    pub thickness_nm: Nm,
    pub thickness_label: String,
    pub y_top: f32,
    pub y_bot: f32,
    pub height: f32,
    pub color: [u8; 4],
}

/// One via span column in the computed 2D cross-section layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViaSpanColumn {
    pub name: String,
    pub kind: ViaSpanKind,
    pub from_layer: String,
    pub to_layer: String,
    pub top_index: usize,
    pub bottom_index: usize,
}

/// Complete 2D cross-section geometry and labels computed from [`Board`], [`CanvasTheme`], and [`LengthUnit`].
#[derive(Clone, Debug, PartialEq)]
pub struct StackCrossSectionLayout {
    pub layers: Vec<StackLayerRow>,
    pub via_spans: Vec<ViaSpanColumn>,
    pub total_thickness_nm: Nm,
    pub total_thickness_label: String,
    pub total_height: f32,
    pub via_barrel_color: [u8; 4],
    pub background_color: [u8; 4],
}

fn blend_color(a: Color, b: Color, t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let mix = |ca: u8, cb: u8| -> u8 {
        ((ca as f32) * (1.0 - t) + (cb as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), 255]
}

fn layer_color_rgba(layer: &StackLayer, theme: &CanvasTheme) -> [u8; 4] {
    if matches!(
        layer.kind,
        StackKind::Copper | StackKind::SolderMask | StackKind::Silkscreen | StackKind::Paste
    ) && let Some(id) = LayerId::from_name(&layer.name)
    {
        let c = theme.layer_color(id);
        return [c.r, c.g, c.b, c.a];
    }

    match layer.kind {
        StackKind::Dielectric => {
            let t = if layer.sub_type == "core" { 0.36 } else { 0.22 };
            blend_color(theme.background, theme.default_layer, t)
        }
        _ => blend_color(theme.background, theme.default_layer, 0.45),
    }
}

fn map_via_kind(kind: ViaKind) -> ViaSpanKind {
    match kind {
        ViaKind::Through => ViaSpanKind::Through,
        ViaKind::Blind => ViaSpanKind::Blind,
        ViaKind::Buried => ViaSpanKind::Buried,
        ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro => ViaSpanKind::Micro,
    }
}

fn classify_span(
    top_idx: usize,
    bot_idx: usize,
    outer_top_idx: Option<usize>,
    outer_bot_idx: Option<usize>,
) -> ViaSpanKind {
    match (outer_top_idx, outer_bot_idx) {
        (Some(ot), Some(ob)) if top_idx == ot && bot_idx == ob => ViaSpanKind::Through,
        (Some(ot), Some(ob)) if top_idx == ot || bot_idx == ob => ViaSpanKind::Blind,
        _ => ViaSpanKind::Buried,
    }
}

fn collect_via_spans(board: &Board) -> Vec<ViaSpanColumn> {
    let mut copper_by_id: BTreeMap<LayerId, usize> = BTreeMap::new();
    let mut index_by_uid = BTreeMap::new();
    let mut outer_top: Option<usize> = None;
    let mut outer_bot: Option<usize> = None;

    for (idx, layer) in board.stack.layers.iter().enumerate() {
        index_by_uid.insert(layer.uid, idx);
        if layer.kind == StackKind::Copper {
            if outer_top.is_none() {
                outer_top = Some(idx);
            }
            outer_bot = Some(idx);
            if let Some(id) = LayerId::from_name(&layer.name) {
                copper_by_id.insert(id, idx);
            }
        }
    }

    // Index any stack-defined spans by (top_idx, bot_idx) so we can reuse their name/kind.
    let mut defined_spans: BTreeMap<(usize, usize), (String, ViaSpanKind)> = BTreeMap::new();
    for sp in &board.stack.spans {
        if let (Some(&a), Some(&b)) = (index_by_uid.get(&sp.from), index_by_uid.get(&sp.to))
            && a != b
        {
            let pair = if a < b { (a, b) } else { (b, a) };
            defined_spans
                .entry(pair)
                .or_insert_with(|| (sp.name.clone(), map_via_kind(sp.kind)));
        }
    }

    let mut used_pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for via in board.vias.iter() {
        if let (Some(&a), Some(&b)) = (
            copper_by_id.get(&via.layers.0),
            copper_by_id.get(&via.layers.1),
        ) && a != b
        {
            let pair = if a < b { (a, b) } else { (b, a) };
            used_pairs.insert(pair);
        }
    }

    let pairs: Vec<(usize, usize)> = if !used_pairs.is_empty() {
        used_pairs.into_iter().collect()
    } else {
        defined_spans.keys().copied().collect()
    };

    pairs
        .into_iter()
        .map(|(top_idx, bot_idx)| {
            let from_layer = board.stack.layers[top_idx].name.clone();
            let to_layer = board.stack.layers[bot_idx].name.clone();
            let (name, kind) = if let Some((n, k)) = defined_spans.get(&(top_idx, bot_idx)) {
                (n.clone(), *k)
            } else {
                let k = classify_span(top_idx, bot_idx, outer_top, outer_bot);
                (format!("{from_layer}–{to_layer}"), k)
            };
            ViaSpanColumn {
                name,
                kind,
                from_layer,
                to_layer,
                top_index: top_idx,
                bottom_index: bot_idx,
            }
        })
        .collect()
}

/// Compute the 2D cross-section geometry and labels for `board` using `theme` and `unit`.
pub fn build_stack_cross_section_layout(
    board: &Board,
    theme: &CanvasTheme,
    unit: LengthUnit,
) -> StackCrossSectionLayout {
    let total_physical_nm: i64 = board
        .stack
        .layers
        .iter()
        .map(|l| l.thickness().max(0))
        .sum();
    let scale = if total_physical_nm > 0 {
        TARGET_PROPORTIONAL_PX / (total_physical_nm as f32)
    } else {
        0.0
    };

    let mut layers = Vec::with_capacity(board.stack.layers.len());
    let mut y = 0.0_f32;
    for (idx, layer) in board.stack.layers.iter().enumerate() {
        let t_nm = layer.thickness();
        let height = (scale * t_nm.max(0) as f32).max(MIN_BAND_PX);
        let y_top = y;
        let y_bot = y + height;
        y = y_bot;

        layers.push(StackLayerRow {
            index: idx,
            name: crate::panels::layers::stack_layer_display_name(board, &layer.name),
            kind: layer.kind,
            material: layer.slab.material.clone(),
            thickness_nm: t_nm,
            thickness_label: format_length_readout(t_nm, unit),
            y_top,
            y_bot,
            height,
            color: layer_color_rgba(layer, theme),
        });
    }

    let total_thickness_nm = board.stack.total_thickness();
    let plated = theme.system.plated_holes;
    let bg = theme.background;

    StackCrossSectionLayout {
        layers,
        via_spans: collect_via_spans(board),
        total_thickness_nm,
        total_thickness_label: format_length_readout(total_thickness_nm, unit),
        total_height: y,
        via_barrel_color: [plated.r, plated.g, plated.b, plated.a],
        background_color: [bg.r, bg.g, bg.b, bg.a],
    }
}

/// Draw the 2D layer stack cross-section on the Board Setup Layer Stack page.
pub fn draw_stack_cross_section(
    ui: &mut egui::Ui,
    board: &Board,
    tokens: &Tokens,
    theme: &CanvasTheme,
    unit: LengthUnit,
) {
    if board.stack.layers.is_empty() {
        return;
    }

    let layout = build_stack_cross_section_layout(board, theme, unit);

    ui.horizontal(|ui| {
        let heading = crate::tr!(
            "board-setup-stack-preview",
            context: "Heading for stackup cross-section preview"
        );
        let resp = ui.label(
            RichText::new(&heading)
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
        );
        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &heading);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let total_text = crate::tr!(
                "board-setup-stack-total",
                thickness = layout.total_thickness_label.as_str()
            );
            let total_resp = ui.label(
                RichText::new(&total_text)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_text),
            );
            crate::a11y::label_response(&total_resp, egui::accesskit::Role::Label, &total_text);
        });
    });

    let avail_w = ui.available_width().max(320.0);
    let viewport_h = layout.total_height.clamp(48.0, MAX_VIEWPORT_HEIGHT_PX);

    egui::Frame::NONE
        .fill(tokens.bg_view)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(tokens.radius)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("board_setup_stack_cross_section_scroll")
                .max_height(viewport_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let content_w = (avail_w - 14.0).max(300.0);
                    let (rect, canvas_resp) = ui.allocate_exact_size(
                        Vec2::new(content_w, layout.total_height),
                        egui::Sense::hover(),
                    );
                    crate::a11y::label_response(
                        &canvas_resp,
                        egui::accesskit::Role::Image,
                        &layout.total_thickness_label,
                    );
                    let painter = ui.painter_at(rect);

                    // Allocate left label columns and right 2D cross-section diagram.
                    let name_w = (content_w * 0.19).clamp(72.0, 120.0);
                    let mat_w = (content_w * 0.19).clamp(64.0, 130.0);
                    let thick_w = (content_w * 0.16).clamp(64.0, 96.0);
                    let label_w = name_w + mat_w + thick_w + 12.0;
                    let diagram_left = rect.left() + label_w;
                    let diagram_right = rect.right();
                    let diagram_w = (diagram_right - diagram_left).max(80.0);

                    let diagram_bg = tokens::overlay_colour(layout.background_color);
                    let diagram_rect = Rect::from_min_max(
                        Pos2::new(diagram_left, rect.top()),
                        Pos2::new(diagram_right, rect.bottom()),
                    );
                    painter.rect_filled(diagram_rect, 0.0, diagram_bg);

                    // Draw each layer band and its aligned name, material, and thickness labels.
                    for row in &layout.layers {
                        let y0 = rect.top() + row.y_top;
                        let y1 = rect.top() + row.y_bot;
                        let cy = 0.5 * (y0 + y1);

                        let fill = tokens::overlay_colour(row.color);
                        let band_rect = Rect::from_min_max(
                            Pos2::new(diagram_left, y0),
                            Pos2::new(diagram_right, y1),
                        );
                        painter.rect_filled(band_rect, 0.0, fill);
                        painter.line_segment(
                            [Pos2::new(diagram_left, y1), Pos2::new(diagram_right, y1)],
                            Stroke::new(0.5, tokens.border_subtle),
                        );

                        painter.text(
                            Pos2::new(rect.left() + 2.0, cy),
                            Align2::LEFT_CENTER,
                            &row.name,
                            tokens.text_small.clone(),
                            tokens.fg_text,
                        );
                        if !row.material.is_empty() {
                            painter.text(
                                Pos2::new(rect.left() + name_w + 4.0, cy),
                                Align2::LEFT_CENTER,
                                &row.material,
                                tokens.text_small.clone(),
                                tokens.fg_inactive,
                            );
                        }
                        painter.text(
                            Pos2::new(diagram_left - 8.0, cy),
                            Align2::RIGHT_CENTER,
                            &row.thickness_label,
                            tokens.text_small.clone(),
                            tokens.fg_text,
                        );
                    }

                    // Draw one vertical column per via span in use.
                    if !layout.via_spans.is_empty() {
                        let n_spans = layout.via_spans.len();
                        let col_step = diagram_w / (n_spans as f32 + 1.0);
                        let barrel_w = (col_step * 0.36).clamp(6.0, 14.0);
                        let hole_w = (barrel_w * 0.45).max(2.0);
                        let pad_w = (barrel_w * 1.7).min(col_step * 0.78);
                        let barrel_color = tokens::overlay_colour(layout.via_barrel_color);

                        for (k, span) in layout.via_spans.iter().enumerate() {
                            let top_row = &layout.layers[span.top_index];
                            let bot_row = &layout.layers[span.bottom_index];
                            let cx = diagram_left + col_step * (k as f32 + 1.0);
                            let y_top = rect.top() + top_row.y_top;
                            let y_bot = rect.top() + bot_row.y_bot;

                            // Plated barrel between top_index and bottom_index.
                            let barrel_rect = Rect::from_min_max(
                                Pos2::new(cx - barrel_w * 0.5, y_top),
                                Pos2::new(cx + barrel_w * 0.5, y_bot),
                            );
                            painter.rect_filled(barrel_rect, 0.0, barrel_color);

                            // Inner drill void in 2D cross-section.
                            let hole_rect = Rect::from_min_max(
                                Pos2::new(cx - hole_w * 0.5, y_top),
                                Pos2::new(cx + hole_w * 0.5, y_bot),
                            );
                            painter.rect_filled(hole_rect, 0.0, diagram_bg);

                            // Annular pads on the start and end copper layers.
                            for end_row in [top_row, bot_row] {
                                let py0 = rect.top() + end_row.y_top;
                                let py1 = rect.top() + end_row.y_bot;
                                let left_pad = Rect::from_min_max(
                                    Pos2::new(cx - pad_w * 0.5, py0),
                                    Pos2::new(cx - hole_w * 0.5, py1),
                                );
                                let right_pad = Rect::from_min_max(
                                    Pos2::new(cx + hole_w * 0.5, py0),
                                    Pos2::new(cx + pad_w * 0.5, py1),
                                );
                                painter.rect_filled(left_pad, 0.0, barrel_color);
                                painter.rect_filled(right_pad, 0.0, barrel_color);
                            }

                            let col_rect = Rect::from_min_max(
                                Pos2::new(cx - pad_w * 0.5, y_top),
                                Pos2::new(cx + pad_w * 0.5, y_bot),
                            );
                            let tip = crate::tr!(
                                "board-setup-stack-via-col",
                                kind = span.kind.label(),
                                from = span.from_layer.as_str(),
                                to = span.to_layer.as_str()
                            );
                            ui.interact(
                                col_rect,
                                ui.scope_id().with(("stack_via_span", k)),
                                egui::Sense::hover(),
                            )
                            .on_hover_text(tip);
                        }
                    }
                });
        });

    ui.add_space(tokens.space_s);
}
