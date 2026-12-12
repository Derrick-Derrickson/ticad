//! Graduated canvas-edge rulers overlay (REQ_UI_146, ARCH_REND_004, UIG-034, UIG-124, UIG-125).
//!
//! Draws rulers along the top and leading canvas edges inside the canvas rect (so they do not
//! reduce canvas area), graduated in the current display units relative to the active origin
//! using 1-2-5 steps (`nice_step`), with a cursor tick.

use crate::tokens::Tokens;
use egui::{Align2, Pos2, Rect, Stroke};
use ticad_edit::origin::{ReadoutOrigin, YAxisDirection, readout_origin_point};
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_model::layerdefs::Origins;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_render::overlay::nice_step;

/// Thickness of the top and leading ruler strips in logical pixels.
pub const RULER_THICKNESS: f32 = 22.0;

const TARGET_DIV_PX: f64 = 80.0;
const MIN_MAJOR_FOR_MINOR_PX: f64 = 24.0;
const MAJOR_TICK_LEN: f32 = 6.0;
const MINOR_TICK_LEN: f32 = 3.0;
const MAX_TICKS_PER_AXIS: i64 = 256;

/// A single major graduation tick on a ruler axis.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerTick {
    /// Position along the ruler axis in egui logical screen coordinates.
    pub pos_px: f32,
    /// Numeric value in the current display unit relative to the active origin.
    pub value: f64,
    /// Formatted tick label (tabular ASCII, UIG-124 / UIG-125).
    pub label: String,
}

/// Computed graduation and cursor tick for one ruler edge (top or leading).
#[derive(Clone, Debug, PartialEq)]
pub struct RulerAxis {
    pub rect: Rect,
    pub step_units: f64,
    pub major_ticks: Vec<RulerTick>,
    pub minor_positions_px: Vec<f32>,
    pub cursor_px: Option<f32>,
}

/// Computed layout for the top and leading canvas rulers and corner unit badge.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerLayout {
    pub corner_rect: Rect,
    pub unit_label: &'static str,
    pub top: RulerAxis,
    pub leading: RulerAxis,
}

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

/// Format a ruler tick value with `.` decimal mark, ASCII `-`, no `-0`, and optional unit
/// separated by a space (UIG-124, UIG-125).
fn format_tick_value(value: f64, step_units: f64, unit: Option<LengthUnit>) -> String {
    let decimals = if !step_units.is_finite() || step_units <= 0.0 || step_units >= 1.0 {
        0
    } else {
        ((-step_units.log10().floor()).max(0.0) as usize).min(6)
    };
    let clean = if value.abs() < 0.5 * 10f64.powi(-(decimals as i32 + 1)) {
        0.0
    } else {
        value
    };
    let num = format!("{clean:.decimals$}");
    match unit {
        Some(u) => format!("{num} {}", unit_label(u)),
        None => num,
    }
}

fn minor_subdivisions(step_units: f64) -> usize {
    if !step_units.is_finite() || step_units <= 0.0 {
        return 0;
    }
    let exp = step_units.log10().floor();
    let mantissa = step_units / 10f64.powf(exp);
    if (mantissa - 2.0).abs() < 0.1 { 4 } else { 5 }
}

struct AxisContext<'a> {
    canvas_rect: Rect,
    view: &'a ViewState,
    base_nm: Point,
    y_axis: YAxisDirection,
    unit: LengthUnit,
    cursor_screen: Option<Pos2>,
}

fn build_axis(axis_rect: Rect, horizontal: bool, ctx: &AxisContext<'_>) -> RulerAxis {
    let AxisContext {
        canvas_rect,
        view,
        base_nm,
        y_axis,
        unit,
        cursor_screen,
    } = *ctx;
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let unit_nm = unit.nm() as f64;
    let length_px = if horizontal {
        axis_rect.width() as f64
    } else {
        axis_rect.height() as f64
    };

    if length_px <= 1.0 || !view.nm_per_px.is_finite() || view.nm_per_px <= 0.0 {
        return RulerAxis {
            rect: axis_rect,
            step_units: 1.0,
            major_ticks: Vec::new(),
            minor_positions_px: Vec::new(),
            cursor_px: None,
        };
    }

    let (start_rel, end_rel) = if horizontal {
        (
            ScreenPoint::new((axis_rect.min.x - canvas_rect.min.x) as f64, 0.0),
            ScreenPoint::new((axis_rect.max.x - canvas_rect.min.x) as f64, 0.0),
        )
    } else {
        (
            ScreenPoint::new(0.0, (axis_rect.min.y - canvas_rect.min.y) as f64),
            ScreenPoint::new(0.0, (axis_rect.max.y - canvas_rect.min.y) as f64),
        )
    };

    let board_a = view.screen_to_board(start_rel, viewport);
    let board_b = view.screen_to_board(end_rel, viewport);

    let to_disp_units = |pt: Point| -> f64 {
        let nm = if horizontal {
            pt.x as i128 - base_nm.x as i128
        } else {
            let dy = pt.y as i128 - base_nm.y as i128;
            match y_axis {
                YAxisDirection::Down => dy,
                YAxisDirection::Up => -dy,
            }
        };
        nm as f64 / unit_nm
    };

    let ua = to_disp_units(board_a);
    let ub = to_disp_units(board_b);
    let u_min = ua.min(ub);
    let u_max = ua.max(ub);
    let span_units = (u_max - u_min).abs();

    if span_units <= 0.0 || !span_units.is_finite() {
        return RulerAxis {
            rect: axis_rect,
            step_units: 1.0,
            major_ticks: Vec::new(),
            minor_positions_px: Vec::new(),
            cursor_px: None,
        };
    }

    let target = (length_px / TARGET_DIV_PX).max(1.0);
    let step_units = nice_step(span_units, target);
    let step_px = step_units * unit_nm / view.nm_per_px;

    let k_start = (u_min / step_units).ceil() as i64;
    let k_end = (u_max / step_units).floor() as i64;
    let count = (k_end - k_start + 1).clamp(0, MAX_TICKS_PER_AXIS);

    let to_screen_px = |value_units: f64| -> f32 {
        let delta_nm = (value_units * unit_nm).round() as i64;
        let pt = if horizontal {
            Point::new(base_nm.x.saturating_add(delta_nm), view.center.y)
        } else {
            let y_nm = match y_axis {
                YAxisDirection::Down => base_nm.y.saturating_add(delta_nm),
                YAxisDirection::Up => base_nm.y.saturating_sub(delta_nm),
            };
            Point::new(view.center.x, y_nm)
        };
        let sp = view.board_to_screen(pt, viewport);
        if horizontal {
            canvas_rect.min.x + sp.x as f32
        } else {
            canvas_rect.min.y + sp.y as f32
        }
    };

    let mut major_ticks = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let k = k_start + idx;
        let value = k as f64 * step_units;
        let pos_px = to_screen_px(value);
        let in_bounds = if horizontal {
            pos_px >= axis_rect.min.x - 1.0 && pos_px <= axis_rect.max.x + 1.0
        } else {
            pos_px >= axis_rect.min.y - 1.0 && pos_px <= axis_rect.max.y + 1.0
        };
        if in_bounds {
            let tick_unit = if k == 0 { Some(unit) } else { None };
            major_ticks.push(RulerTick {
                pos_px,
                value,
                label: format_tick_value(value, step_units, tick_unit),
            });
        }
    }

    // Order ticks visually along the ruler (left-to-right or top-to-bottom).
    major_ticks.sort_by(|a, b| a.pos_px.total_cmp(&b.pos_px));

    let mut minor_positions_px = Vec::new();
    if step_px >= MIN_MAJOR_FOR_MINOR_PX {
        let sub = minor_subdivisions(step_units);
        if sub > 1 {
            let minor_step = step_units / sub as f64;
            let mk_start = (u_min / minor_step).ceil() as i64;
            let mk_end = (u_max / minor_step).floor() as i64;
            let mcount = (mk_end - mk_start + 1).clamp(0, MAX_TICKS_PER_AXIS * 5);
            for idx in 0..mcount {
                let mk = mk_start + idx;
                if mk.rem_euclid(sub as i64) == 0 {
                    continue;
                }
                let pos_px = to_screen_px(mk as f64 * minor_step);
                let in_bounds = if horizontal {
                    pos_px >= axis_rect.min.x && pos_px <= axis_rect.max.x
                } else {
                    pos_px >= axis_rect.min.y && pos_px <= axis_rect.max.y
                };
                if in_bounds {
                    minor_positions_px.push(pos_px);
                }
            }
        }
    }

    let cursor_px = cursor_screen.and_then(|p| {
        if horizontal && p.x >= axis_rect.min.x && p.x <= axis_rect.max.x {
            Some(p.x)
        } else if !horizontal && p.y >= axis_rect.min.y && p.y <= axis_rect.max.y {
            Some(p.y)
        } else {
            None
        }
    });

    RulerAxis {
        rect: axis_rect,
        step_units,
        major_ticks,
        minor_positions_px,
        cursor_px,
    }
}

/// Compute top and leading canvas ruler geometry and graduation ticks.
pub fn compute_rulers(
    canvas_rect: Rect,
    view: &ViewState,
    origins: &Origins,
    readout_origin: ReadoutOrigin,
    y_axis: YAxisDirection,
    unit: LengthUnit,
    cursor: Option<Point>,
) -> RulerLayout {
    let t = RULER_THICKNESS
        .min(canvas_rect.width() * 0.25)
        .min(canvas_rect.height() * 0.25)
        .max(0.0);
    let corner_rect = Rect::from_min_max(
        canvas_rect.min,
        egui::pos2(canvas_rect.min.x + t, canvas_rect.min.y + t),
    );
    let top_rect = Rect::from_min_max(
        egui::pos2(canvas_rect.min.x + t, canvas_rect.min.y),
        egui::pos2(canvas_rect.max.x, canvas_rect.min.y + t),
    );
    let leading_rect = Rect::from_min_max(
        egui::pos2(canvas_rect.min.x, canvas_rect.min.y + t),
        egui::pos2(canvas_rect.min.x + t, canvas_rect.max.y),
    );

    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let cursor_screen = cursor.map(|pt| {
        let sp = view.board_to_screen(pt, viewport);
        egui::pos2(canvas_rect.min.x + sp.x as f32, canvas_rect.min.y + sp.y as f32)
    });

    let base_nm = readout_origin_point(origins, readout_origin);
    let ctx = AxisContext {
        canvas_rect,
        view,
        base_nm,
        y_axis,
        unit,
        cursor_screen,
    };
    let top = build_axis(top_rect, true, &ctx);
    let leading = build_axis(leading_rect, false, &ctx);

    RulerLayout {
        corner_rect,
        unit_label: unit_label(unit),
        top,
        leading,
    }
}

/// Paint the computed top and leading rulers onto the canvas using theme `tokens`.
pub fn draw_rulers(painter: &egui::Painter, layout: &RulerLayout, tokens: &Tokens) {
    let bg = tokens.bg_window_alt;
    let border = Stroke::new(1.0, tokens.border_subtle);
    let tick_stroke = Stroke::new(1.0, tokens.fg_inactive);
    let cursor_stroke = Stroke::new(1.5, tokens.accent);

    // Corner unit badge.
    painter.rect_filled(layout.corner_rect, 0.0, bg);
    painter.line_segment(
        [
            egui::pos2(layout.corner_rect.min.x, layout.corner_rect.max.y),
            layout.corner_rect.max,
        ],
        border,
    );
    painter.line_segment(
        [
            egui::pos2(layout.corner_rect.max.x, layout.corner_rect.min.y),
            layout.corner_rect.max,
        ],
        border,
    );
    painter.text(
        layout.corner_rect.center(),
        Align2::CENTER_CENTER,
        layout.unit_label,
        tokens.text_mono.clone(),
        tokens.fg_inactive,
    );

    // Top ruler.
    let top_painter = painter.with_clip_rect(layout.top.rect);
    top_painter.rect_filled(layout.top.rect, 0.0, bg);
    top_painter.line_segment(
        [
            egui::pos2(layout.top.rect.min.x, layout.top.rect.max.y),
            layout.top.rect.max,
        ],
        border,
    );
    for &x in &layout.top.minor_positions_px {
        top_painter.line_segment(
            [
                egui::pos2(x, layout.top.rect.max.y - MINOR_TICK_LEN),
                egui::pos2(x, layout.top.rect.max.y),
            ],
            tick_stroke,
        );
    }
    for tick in &layout.top.major_ticks {
        top_painter.line_segment(
            [
                egui::pos2(tick.pos_px, layout.top.rect.max.y - MAJOR_TICK_LEN),
                egui::pos2(tick.pos_px, layout.top.rect.max.y),
            ],
            tick_stroke,
        );
        top_painter.text(
            egui::pos2(tick.pos_px + 3.0, layout.top.rect.min.y + 2.0),
            Align2::LEFT_TOP,
            &tick.label,
            tokens.text_mono.clone(),
            tokens.fg_text,
        );
    }
    if let Some(cx) = layout.top.cursor_px {
        top_painter.line_segment(
            [
                egui::pos2(cx, layout.top.rect.min.y),
                egui::pos2(cx, layout.top.rect.max.y),
            ],
            cursor_stroke,
        );
    }

    // Leading ruler.
    let lead_painter = painter.with_clip_rect(layout.leading.rect);
    lead_painter.rect_filled(layout.leading.rect, 0.0, bg);
    lead_painter.line_segment(
        [
            egui::pos2(layout.leading.rect.max.x, layout.leading.rect.min.y),
            layout.leading.rect.max,
        ],
        border,
    );
    for &y in &layout.leading.minor_positions_px {
        lead_painter.line_segment(
            [
                egui::pos2(layout.leading.rect.max.x - MINOR_TICK_LEN, y),
                egui::pos2(layout.leading.rect.max.x, y),
            ],
            tick_stroke,
        );
    }
    for tick in &layout.leading.major_ticks {
        lead_painter.line_segment(
            [
                egui::pos2(layout.leading.rect.max.x - MAJOR_TICK_LEN, tick.pos_px),
                egui::pos2(layout.leading.rect.max.x, tick.pos_px),
            ],
            tick_stroke,
        );
        let galley = lead_painter.fonts_mut(|f| {
            f.layout_no_wrap(
                tick.label.clone(),
                tokens.text_mono.clone(),
                tokens.fg_text,
            )
        });
        let text_pos = egui::pos2(layout.leading.rect.min.x + 2.0, tick.pos_px - 3.0);
        let shape = egui::epaint::TextShape::new(text_pos, galley, tokens.fg_text)
            .with_angle(-std::f32::consts::FRAC_PI_2);
        lead_painter.add(shape);
    }
    if let Some(cy) = layout.leading.cursor_px {
        lead_painter.line_segment(
            [
                egui::pos2(layout.leading.rect.min.x, cy),
                egui::pos2(layout.leading.rect.max.x, cy),
            ],
            cursor_stroke,
        );
    }
}
