//! Interactive canvas drawing tool for graphics, board outlines, zones, and rule areas
//! (`DrawTool`, REQ_BRD_001, REQ_RTE_122, ARCH_EDIT_002, ARCH_ZONE_002, ARCH_UI_006).

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::snap::{SnapContext, Snapper};
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolStep,
};
use crate::units::UnitsHandle;
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::units::{Nm, Point};
use ticad_model::LayerId;

/// Stable tool identifier for the interactive drawing tool.
pub const DRAW_TOOL_ID: &str = "draw";

const DEFAULT_PREVIEW_WIDTH_NM: Nm = 150_000;
const BEZIER_PREVIEW_STEPS: usize = 24;
const CIRCLE_ZONE_SEGMENTS: usize = 32;

const PREVIEW_GRAPHIC_COLOR: OverlayColor = OverlayColor::rgba(90, 200, 255, 225);
const PREVIEW_OUTLINE_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 90, 235);
const PREVIEW_ZONE_COLOR: OverlayColor = OverlayColor::rgba(95, 220, 140, 225);
const PREVIEW_RULE_AREA_COLOR: OverlayColor = OverlayColor::rgba(240, 120, 95, 225);
const PREVIEW_GUIDE_COLOR: OverlayColor = OverlayColor::rgba(190, 195, 210, 170);

/// Shape mode supported by [`DrawTool`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawShape {
    #[default]
    Line,
    Arc,
    Circle,
    Rect,
    Polygon,
    Bezier,
}

impl DrawShape {
    /// Parse a shape mode name from tool options.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "line" | "segment" => Some(Self::Line),
            "arc" => Some(Self::Arc),
            "circle" => Some(Self::Circle),
            "rect" | "rectangle" => Some(Self::Rect),
            "poly" | "polygon" => Some(Self::Polygon),
            "bezier" | "curve" => Some(Self::Bezier),
            _ => None,
        }
    }

    /// Canonical option string for this shape mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Arc => "arc",
            Self::Circle => "circle",
            Self::Rect => "rect",
            Self::Polygon => "polygon",
            Self::Bezier => "bezier",
        }
    }
}

/// Target object kind created by [`DrawTool`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawTarget {
    #[default]
    Graphic,
    Zone,
    RuleArea,
}

impl DrawTarget {
    /// Parse a target kind from tool options.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "graphic" | "graphics" | "outline" => Some(Self::Graphic),
            "zone" => Some(Self::Zone),
            "rule_area" | "rulearea" | "rule-area" | "keepout" => Some(Self::RuleArea),
            _ => None,
        }
    }

    /// Canonical option string for this target kind.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Graphic => "graphic",
            Self::Zone => "zone",
            Self::RuleArea => "rule_area",
        }
    }
}

/// Interactive canvas drawing tool for graphics, board outlines, zones, and rule areas (`"draw"`).
pub struct DrawTool {
    appearance: AppearanceHandle,
    units: UnitsHandle,
    snapper: Option<Arc<Snapper>>,
    shape: DrawShape,
    target: DrawTarget,
    layer_override: Option<LayerId>,
    width_nm: Option<Nm>,
    zone_net: String,
    zone_layers: Vec<LayerId>,
    zone_settings: String,
    points: Vec<Point>,
    cursor: Option<Point>,
    status_override: Option<String>,
}

impl Default for DrawTool {
    fn default() -> Self {
        Self::new(AppearanceHandle::default())
    }
}

impl DrawTool {
    /// Create a drawing tool bound to the shared `appearance` state (used for active layer).
    pub fn new(appearance: AppearanceHandle) -> Self {
        Self {
            appearance,
            units: UnitsHandle::default(),
            snapper: None,
            shape: DrawShape::default(),
            target: DrawTarget::default(),
            layer_override: None,
            width_nm: None,
            zone_net: String::new(),
            zone_layers: Vec::new(),
            zone_settings: String::new(),
            points: Vec::new(),
            cursor: None,
            status_override: None,
        }
    }

    pub fn with_units(mut self, units: UnitsHandle) -> Self {
        self.units = units;
        self
    }

    pub fn with_snapper(mut self, snapper: Arc<Snapper>) -> Self {
        self.snapper = Some(snapper);
        self
    }

    fn snap_point(&self, point: Point, modifiers: Modifiers, snapshot: &Snapshot) -> Point {
        match &self.snapper {
            Some(snapper) => snapper.snap(point, &SnapContext::cursor(modifiers), snapshot).point,
            None => point,
        }
    }

    pub fn with_shape(mut self, shape: DrawShape) -> Self {
        self.shape = shape;
        self
    }

    pub fn with_target(mut self, target: DrawTarget) -> Self {
        self.target = target;
        self
    }

    pub fn with_width(mut self, width_nm: Option<Nm>) -> Self {
        self.width_nm = width_nm.filter(|&w| w > 0);
        self
    }

    pub fn with_zone_net(mut self, net: impl Into<String>) -> Self {
        self.zone_net = net.into().trim().to_string();
        self
    }

    pub fn with_zone_layers(mut self, layers: Vec<LayerId>) -> Self {
        self.zone_layers = layers;
        self
    }

    pub fn with_zone_settings(mut self, settings: impl Into<String>) -> Self {
        self.zone_settings = settings.into().trim().to_string();
        self
    }

    pub fn shape(&self) -> DrawShape {
        self.shape
    }

    pub fn target(&self) -> DrawTarget {
        self.target
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    fn effective_layer(&self) -> LayerId {
        self.layer_override
            .unwrap_or_else(|| self.appearance.active_layer())
    }

    fn effective_zone_layers(&self) -> String {
        if self.zone_layers.is_empty() {
            self.effective_layer().name()
        } else {
            self.zone_layers
                .iter()
                .map(|l| l.name())
                .collect::<Vec<_>>()
                .join(",")
        }
    }

    fn preview_color(&self) -> OverlayColor {
        match self.target {
            DrawTarget::Graphic if self.effective_layer() == LayerId::EDGE_CUTS => {
                PREVIEW_OUTLINE_COLOR
            }
            DrawTarget::Graphic => PREVIEW_GRAPHIC_COLOR,
            DrawTarget::Zone => PREVIEW_ZONE_COLOR,
            DrawTarget::RuleArea => PREVIEW_RULE_AREA_COLOR,
        }
    }

    fn add_point(&mut self, point: Point) -> ToolStep {
        if self.target != DrawTarget::Graphic
            && matches!(
                self.shape,
                DrawShape::Line | DrawShape::Arc | DrawShape::Bezier
            )
        {
            self.status_override =
                Some("Zones and rule areas require rectangle, polygon, or circle".into());
            return ToolStep::cont();
        }

        match self.shape {
            DrawShape::Line => {
                if self.points.is_empty() {
                    self.points.push(point);
                    return ToolStep::cont();
                }
                let start = self.points[0];
                if point == start {
                    return ToolStep::cont();
                }
                self.points.clear();
                self.emit_line(start, point)
            }
            DrawShape::Rect => {
                if self.points.is_empty() {
                    self.points.push(point);
                    return ToolStep::cont();
                }
                let start = self.points[0];
                if point.x == start.x || point.y == start.y {
                    return ToolStep::cont();
                }
                self.points.clear();
                self.emit_rect(start, point)
            }
            DrawShape::Circle => {
                if self.points.is_empty() {
                    self.points.push(point);
                    return ToolStep::cont();
                }
                let center = self.points[0];
                let radius_nm = hypot_nm(center, point);
                if radius_nm <= 0 {
                    return ToolStep::cont();
                }
                self.points.clear();
                self.emit_circle(center, radius_nm)
            }
            DrawShape::Arc => {
                if self.points.len() < 2 {
                    if self.points.last().copied() != Some(point) {
                        self.points.push(point);
                    }
                    return ToolStep::cont();
                }
                let start = self.points[0];
                let mid = self.points[1];
                if point == start || point == mid {
                    return ToolStep::cont();
                }
                self.points.clear();
                self.emit_arc(start, mid, point)
            }
            DrawShape::Bezier => {
                if self.points.len() < 3 {
                    self.points.push(point);
                    return ToolStep::cont();
                }
                let p0 = self.points[0];
                let p1 = self.points[1];
                let p2 = self.points[2];
                self.points.clear();
                self.emit_bezier(p0, p1, p2, point)
            }
            DrawShape::Polygon => {
                if self.points.len() >= 3 && point == self.points[0] {
                    let pts = std::mem::take(&mut self.points);
                    return self.emit_polygon(&pts);
                }
                if self.points.last().copied() != Some(point) {
                    self.points.push(point);
                }
                ToolStep::cont()
            }
        }
    }

    fn base_draw_params(&self) -> Params {
        let mut params = Params::new().text("layer", &self.effective_layer().name());
        if let Some(w) = self.width_nm {
            params = params.with("width", Value::Length(w));
        }
        params
    }

    fn emit_line(&self, start: Point, end: Point) -> ToolStep {
        let params = self
            .base_draw_params()
            .text("start", &format_point_mm(start))
            .text("end", &format_point_mm(end));
        ToolStep::emit(ToolCommand::new("draw.line", params))
    }

    fn emit_arc(&self, start: Point, mid: Point, end: Point) -> ToolStep {
        let params = self
            .base_draw_params()
            .text("start", &format_point_mm(start))
            .text("mid", &format_point_mm(mid))
            .text("end", &format_point_mm(end));
        ToolStep::emit(ToolCommand::new("draw.arc", params))
    }

    fn emit_circle(&self, center: Point, radius_nm: Nm) -> ToolStep {
        match self.target {
            DrawTarget::Graphic => {
                let params = self
                    .base_draw_params()
                    .text("center", &format_point_mm(center))
                    .with("radius", Value::Length(radius_nm));
                ToolStep::emit(ToolCommand::new("draw.circle", params))
            }
            DrawTarget::Zone | DrawTarget::RuleArea => {
                let pts = approximate_circle_polygon(center, radius_nm, CIRCLE_ZONE_SEGMENTS);
                self.emit_polygon(&pts)
            }
        }
    }

    fn emit_rect(&self, start: Point, end: Point) -> ToolStep {
        match self.target {
            DrawTarget::Graphic => {
                let params = self
                    .base_draw_params()
                    .text("start", &format_point_mm(start))
                    .text("end", &format_point_mm(end));
                ToolStep::emit(ToolCommand::new("draw.rect", params))
            }
            DrawTarget::Zone | DrawTarget::RuleArea => {
                let rect = format!("{},{}", format_point_mm(start), format_point_mm(end));
                self.emit_zone_or_rule_area(Some(&rect), None)
            }
        }
    }

    fn emit_polygon(&self, pts: &[Point]) -> ToolStep {
        let joined = pts
            .iter()
            .map(|p| format_point_mm(*p))
            .collect::<Vec<_>>()
            .join(" ");
        match self.target {
            DrawTarget::Graphic => {
                let params = self.base_draw_params().text("points", &joined);
                ToolStep::emit(ToolCommand::new("draw.polygon", params))
            }
            DrawTarget::Zone | DrawTarget::RuleArea => {
                self.emit_zone_or_rule_area(None, Some(&joined))
            }
        }
    }

    fn emit_bezier(&self, p0: Point, p1: Point, p2: Point, p3: Point) -> ToolStep {
        let params = self
            .base_draw_params()
            .text("start", &format_point_mm(p0))
            .text("ctrl1", &format_point_mm(p1))
            .text("ctrl2", &format_point_mm(p2))
            .text("end", &format_point_mm(p3));
        ToolStep::emit(ToolCommand::new("draw.bezier", params))
    }

    fn emit_zone_or_rule_area(&self, rect: Option<&str>, points: Option<&str>) -> ToolStep {
        let mut params = Params::new().text("layers", &self.effective_zone_layers());
        if !self.zone_settings.is_empty() {
            params = params.text("settings", &self.zone_settings);
        }
        if let Some(r) = rect {
            params = params.text("rect", r);
        }
        if let Some(p) = points {
            params = params.text("points", p);
        }
        match self.target {
            DrawTarget::Zone => {
                if !self.zone_net.is_empty() {
                    params = params.text("net", &self.zone_net);
                }
                ToolStep::emit(ToolCommand::new("zone.add", params))
            }
            DrawTarget::RuleArea => ToolStep::emit(ToolCommand::new("zone.keepout", params)),
            DrawTarget::Graphic => ToolStep::cont(),
        }
    }

    fn handle_value(&mut self, name: &str, value: &Value) -> ToolStep {
        self.status_override = None;
        match name {
            "shape" => {
                if let Value::Text(s) = value
                    && let Some(next) = DrawShape::parse(s)
                    && next != self.shape
                {
                    self.shape = next;
                    self.points.clear();
                }
            }
            "target" => {
                if let Value::Text(s) = value
                    && let Some(next) = DrawTarget::parse(s)
                    && next != self.target
                {
                    self.target = next;
                    self.points.clear();
                }
            }
            "layer" => {
                if let Value::Text(s) = value {
                    let trimmed = s.trim();
                    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("active") {
                        self.layer_override = None;
                    } else if let Some(layer) = LayerId::from_name(trimmed) {
                        self.layer_override = Some(layer);
                    }
                }
            }
            "width" => match value {
                Value::Length(w) => self.width_nm = (*w > 0).then_some(*w),
                Value::Text(s) if s.trim().is_empty() => self.width_nm = None,
                _ => {}
            },
            "net" => {
                if let Value::Text(s) = value {
                    self.zone_net = s.trim().to_string();
                }
            }
            "layers" => {
                if let Value::Text(s) = value {
                    self.zone_layers = s
                        .split(',')
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .filter_map(LayerId::from_name)
                        .collect();
                }
            }
            "settings" => {
                if let Value::Text(s) = value {
                    self.zone_settings = s.trim().to_string();
                }
            }
            _ => {}
        }
        ToolStep::cont()
    }
}

impl Tool for DrawTool {
    fn id(&self) -> &str {
        DRAW_TOOL_ID
    }

    fn title(&self) -> &str {
        "Draw"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerMove { point, modifiers } => {
                let pt = self.snap_point(*point, *modifiers, snapshot);
                self.cursor = Some(pt);
                self.status_override = None;
                ToolStep::cont()
            }
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => {
                let pt = self.snap_point(*point, *modifiers, snapshot);
                self.cursor = Some(pt);
                self.status_override = None;
                self.add_point(pt)
            }
            Input::Point(point) => {
                let pt = self.snap_point(*point, Modifiers::default(), snapshot);
                self.cursor = Some(pt);
                self.status_override = None;
                self.add_point(pt)
            }
            Input::Key {
                key: Key::Enter,
                modifiers,
            } if !modifiers.any() => {
                if self.shape == DrawShape::Polygon {
                    if self.points.len() >= 3 {
                        let pts = std::mem::take(&mut self.points);
                        return self.emit_polygon(&pts);
                    }
                    self.status_override = Some("Need at least 3 points to finish polygon".into());
                }
                ToolStep::cont()
            }
            Input::Key {
                key: Key::Backspace,
                modifiers,
            } if !modifiers.any() => {
                let _ = self.step_back();
                ToolStep::cont()
            }
            Input::Key {
                key: Key::Escape, ..
            } => self.cancel(),
            Input::Layer(layer) => {
                self.layer_override = Some(*layer);
                ToolStep::cont()
            }
            Input::Value { name, value } => self.handle_value(name, value),
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if self.points.is_empty() {
            return ov;
        }
        let color = self.preview_color();
        let width_nm = self.width_nm.unwrap_or(DEFAULT_PREVIEW_WIDTH_NM);
        let cursor = self.cursor.unwrap_or(*self.points.last().unwrap());

        for &pt in &self.points {
            ov.push(OverlayPrimitive::Marker {
                at: pt,
                label: None,
                color,
            });
        }

        match self.shape {
            DrawShape::Line => {
                ov.push(OverlayPrimitive::Line {
                    a: self.points[0],
                    b: cursor,
                    width_nm,
                    color,
                });
            }
            DrawShape::Rect => {
                ov.push(OverlayPrimitive::Rect {
                    a: self.points[0],
                    b: cursor,
                    filled: false,
                    color,
                });
            }
            DrawShape::Circle => {
                let center = self.points[0];
                let radius = hypot_nm(center, cursor);
                if radius > 0 {
                    ov.push(OverlayPrimitive::Circle {
                        center,
                        radius,
                        filled: false,
                        color,
                    });
                }
                ov.push(OverlayPrimitive::Line {
                    a: center,
                    b: cursor,
                    width_nm: 0,
                    color: PREVIEW_GUIDE_COLOR,
                });
            }
            DrawShape::Arc => {
                if self.points.len() == 1 {
                    ov.push(OverlayPrimitive::Line {
                        a: self.points[0],
                        b: cursor,
                        width_nm,
                        color,
                    });
                } else {
                    ov.push(OverlayPrimitive::Arc {
                        start: self.points[0],
                        mid: self.points[1],
                        end: cursor,
                        width_nm,
                        color,
                    });
                }
            }
            DrawShape::Polygon => {
                let mut pts = self.points.clone();
                if pts.last().copied() != Some(cursor) {
                    pts.push(cursor);
                }
                ov.push(OverlayPrimitive::Polyline {
                    closed: self.points.len() >= 2,
                    points: pts,
                    width_nm,
                    color,
                });
            }
            DrawShape::Bezier => {
                let mut ctrl = self.points.clone();
                ctrl.push(cursor);
                for win in ctrl.windows(2) {
                    ov.push(OverlayPrimitive::Line {
                        a: win[0],
                        b: win[1],
                        width_nm: 0,
                        color: PREVIEW_GUIDE_COLOR,
                    });
                }
                if self.points.len() == 3 {
                    let sampled = sample_cubic_bezier(
                        self.points[0],
                        self.points[1],
                        self.points[2],
                        cursor,
                        BEZIER_PREVIEW_STEPS,
                    );
                    ov.push(OverlayPrimitive::Polyline {
                        points: sampled,
                        closed: false,
                        width_nm,
                        color,
                    });
                }
            }
        }

        ov
    }

    fn options(&self) -> Schema {
        let mut schema = Schema::new()
            .with(
                ParamSpec::optional("shape", ParamType::Text, Value::Text(self.shape.as_str().into()))
                    .choices(["line", "arc", "circle", "rect", "polygon", "bezier"])
                    .doc("Shape mode: line, arc, circle, rect, polygon, or bezier."),
            )
            .with(
                ParamSpec::optional(
                    "target",
                    ParamType::Text,
                    Value::Text(self.target.as_str().into()),
                )
                .choices(["graphic", "zone", "rule_area"])
                .doc("Target object: graphic, zone, or rule_area."),
            );
        match self.target {
            DrawTarget::Graphic => {
                schema = schema
                    .with(
                        ParamSpec::optional(
                            "layer",
                            ParamType::Text,
                            Value::Text(self.effective_layer().name()),
                        )
                        .doc("Drawing layer name (defaults to the active layer)."),
                    )
                    .with(
                        ParamSpec::optional_keep("width", ParamType::Length)
                            .unit("mm")
                            .doc("Optional stroke width in mm for graphics."),
                    );
            }
            DrawTarget::Zone => {
                schema = schema
                    .with(
                        ParamSpec::optional("net", ParamType::Text, Value::Text(self.zone_net.clone()))
                            .doc("Net name when drawing a copper zone."),
                    )
                    .with(
                        ParamSpec::optional(
                            "layers",
                            ParamType::Text,
                            Value::Text(self.effective_zone_layers()),
                        )
                        .doc("Comma-separated layers for a zone or rule area."),
                    )
                    .with(
                        ParamSpec::optional(
                            "settings",
                            ParamType::Text,
                            Value::Text(self.zone_settings.clone()),
                        )
                        .doc("Extra key=value settings for a zone or rule area."),
                    );
            }
            DrawTarget::RuleArea => {
                schema = schema
                    .with(
                        ParamSpec::optional(
                            "layers",
                            ParamType::Text,
                            Value::Text(self.effective_zone_layers()),
                        )
                        .doc("Comma-separated layers for a zone or rule area."),
                    )
                    .with(
                        ParamSpec::optional(
                            "settings",
                            ParamType::Text,
                            Value::Text(self.zone_settings.clone()),
                        )
                        .doc("Extra key=value settings for a zone or rule area."),
                    );
            }
        }
        schema
    }

    fn step_back(&mut self) -> bool {
        self.points.pop().is_some()
    }

    fn can_step_back(&self) -> bool {
        !self.points.is_empty()
    }

    fn last_point(&self) -> Option<Point> {
        self.points.last().copied()
    }

    fn status_hint(&self) -> Option<String> {
        if let Some(msg) = &self.status_override {
            return Some(msg.clone());
        }
        let n = self.points.len();
        let hint = match self.shape {
            DrawShape::Line => match n {
                0 => "Click start point · Esc exit",
                _ => "Click end point · Backspace undo · Esc cancel",
            },
            DrawShape::Arc => match n {
                0 => "Click arc start point · Esc exit",
                1 => "Click point on arc · Backspace undo · Esc cancel",
                _ => "Click arc end point · Backspace undo · Esc cancel",
            },
            DrawShape::Circle => match n {
                0 => "Click circle center · Esc exit",
                _ => "Click circle radius point · Backspace undo · Esc cancel",
            },
            DrawShape::Rect => match n {
                0 => "Click first corner · Esc exit",
                _ => "Click opposite corner · Backspace undo · Esc cancel",
            },
            DrawShape::Polygon => match n {
                0 => "Click first vertex · Esc exit",
                1 | 2 => "Click next vertex · Backspace undo · Esc cancel",
                _ => "Click next vertex · Enter finish · Backspace undo · Esc cancel",
            },
            DrawShape::Bezier => match n {
                0 => "Click start point · Esc exit",
                1 => "Click first control point · Backspace undo · Esc cancel",
                2 => "Click second control point · Backspace undo · Esc cancel",
                _ => "Click end point · Backspace undo · Esc cancel",
            },
        };
        Some(hint.to_string())
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.points.is_empty() {
            self.points.clear();
            self.cursor = None;
            self.status_override = None;
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        if self.shape == DrawShape::Polygon && self.points.len() >= 3 {
            let pts = std::mem::take(&mut self.points);
            self.cursor = None;
            let step = self.emit_polygon(&pts);
            ToolStep::finish(step.commands)
        } else {
            self.points.clear();
            self.cursor = None;
            ToolStep::finish(Vec::new())
        }
    }

    fn operation_in_progress(&self) -> bool {
        !self.points.is_empty()
    }

    fn persist(&self) -> Option<crate::tool_state::ToolState> {
        if self.points.is_empty() {
            return None;
        }
        Some(crate::tool_state::ToolState::Draw(
            crate::tool_state::DrawToolState {
                shape: self.shape.as_str().to_owned(),
                target: self.target.as_str().to_owned(),
                layer_override: self.layer_override.map(|l| l.name().to_owned()),
                width_nm: self.width_nm,
                zone_net: self.zone_net.clone(),
                zone_layers: self
                    .zone_layers
                    .iter()
                    .map(|l| l.name().to_owned())
                    .collect(),
                zone_settings: self.zone_settings.clone(),
                points: self.points.iter().map(|p| [p.x, p.y]).collect(),
            },
        ))
    }

    fn resume(
        &mut self,
        state: crate::tool_state::ToolState,
        _snapshot: &Snapshot,
    ) -> Result<(), String> {
        let crate::tool_state::ToolState::Draw(d) = state else {
            return Err("expected Draw tool state".into());
        };
        if let Some(s) = DrawShape::parse(&d.shape) {
            self.shape = s;
        }
        if let Some(t) = DrawTarget::parse(&d.target) {
            self.target = t;
        }
        self.layer_override = d
            .layer_override
            .as_deref()
            .and_then(LayerId::from_name);
        self.width_nm = d.width_nm;
        self.zone_net = d.zone_net;
        self.zone_layers = d
            .zone_layers
            .iter()
            .filter_map(|s| LayerId::from_name(s))
            .collect();
        self.zone_settings = d.zone_settings;
        self.points = d.points.into_iter().map(|[x, y]| Point::new(x, y)).collect();
        self.cursor = self.points.last().copied();
        self.status_override = None;
        Ok(())
    }
}

fn format_nm_mm(nm: Nm) -> String {
    if nm % 1_000_000 == 0 {
        return format!("{}", nm / 1_000_000);
    }
    let s = format!("{:.6}", nm as f64 / 1_000_000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn format_point_mm(p: Point) -> String {
    format!("{},{}", format_nm_mm(p.x), format_nm_mm(p.y))
}

fn hypot_nm(a: Point, b: Point) -> Nm {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    dx.hypot(dy).round() as Nm
}

fn sample_cubic_bezier(p0: Point, p1: Point, p2: Point, p3: Point, steps: usize) -> Vec<Point> {
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let u = 1.0 - t;
            let w0 = u * u * u;
            let w1 = 3.0 * u * u * t;
            let w2 = 3.0 * u * t * t;
            let w3 = t * t * t;
            Point::new(
                (w0 * p0.x as f64 + w1 * p1.x as f64 + w2 * p2.x as f64 + w3 * p3.x as f64).round()
                    as Nm,
                (w0 * p0.y as f64 + w1 * p1.y as f64 + w2 * p2.y as f64 + w3 * p3.y as f64).round()
                    as Nm,
            )
        })
        .collect()
}

fn approximate_circle_polygon(center: Point, radius_nm: Nm, segments: usize) -> Vec<Point> {
    (0..segments)
        .map(|i| {
            let angle = std::f64::consts::TAU * (i as f64) / (segments as f64);
            Point::new(
                center.x + (radius_nm as f64 * angle.cos()).round() as Nm,
                center.y + (radius_nm as f64 * angle.sin()).round() as Nm,
            )
        })
        .collect()
}
