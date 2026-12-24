//! Bonding tool (`WireBondTool`, REQ_RUL_220, ARCH_UI_006): click a die pad, then a bond-finger
//! pad of the same net, repeating until Escape.
//!
//! The only command it issues is `place.wire_bond`. Pads of the same net are highlighted as
//! targets once the die pad is chosen; any other pad is refused with the reason (UIG-059).

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::pick::{pick, Filter};
use crate::tool::{
    Input, Key, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool, ToolCommand,
    ToolStep,
};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_model::geom::pad_bbox;
use ticad_model::item::ItemKind;
use ticad_model::units::{fmt_mm, Nm, Point, Rect};
use ticad_model::wire_bond::{locate_pad, LoopProfile, DEFAULT_DIAMETER_NM};
use ticad_model::{Board, NetId, Pad};

/// Stable tool identifier for the bonding tool.
pub const WIRE_BOND_TOOL_ID: &str = "wire_bond";

/// How far from a pad a click may fall and still take it.
const PICK_RADIUS_NM: Nm = 100_000;
/// Most target pads highlighted at once, to stay within the overlay budget.
const MAX_TARGETS: usize = 1024;
const TARGET_COLOR: OverlayColor = OverlayColor::rgba(80, 220, 160, 235);
const DIE_COLOR: OverlayColor = OverlayColor::rgba(255, 210, 90, 235);

/// The die pad chosen by the first click.
#[derive(Clone, Debug)]
struct DiePad {
    uuid: String,
    pos: Point,
    bbox: Rect,
    /// Bounding boxes of the pads a bond from this one may end on.
    targets: Vec<Rect>,
}

/// Why the last click was refused.
#[derive(Clone, Debug)]
struct Refusal {
    reason: String,
    /// The refused pad, if the refusal is about one.
    pad: Option<Rect>,
}

/// Interactive bonding tool (`"wire_bond"`).
pub struct WireBondTool {
    appearance: AppearanceHandle,
    diameter: Nm,
    material: String,
    loop_profile: LoopProfile,
    die: Option<DiePad>,
    cursor: Option<Point>,
    refusal: Option<Refusal>,
}

impl Default for WireBondTool {
    fn default() -> Self {
        Self::new(AppearanceHandle::default())
    }
}

impl WireBondTool {
    /// A bonding tool that picks the pads visible in `appearance`.
    pub fn new(appearance: AppearanceHandle) -> Self {
        Self {
            appearance,
            diameter: DEFAULT_DIAMETER_NM,
            material: "gold".to_owned(),
            loop_profile: LoopProfile::default(),
            die: None,
            cursor: None,
            refusal: None,
        }
    }

    /// The UUID of the pad under `point`: the one whose centre is nearest.
    fn pad_at(&self, point: Point, snapshot: &Snapshot) -> Option<String> {
        let filter = Filter {
            tracks: false,
            vias: false,
            footprints: false,
            zones: false,
            rule_areas: false,
            text: false,
            graphics: false,
            dimensions: false,
            points: false,
            other: false,
            barcodes: false,
            ..Filter::all()
        };
        let app = self.appearance.get();
        [0, PICK_RADIUS_NM].into_iter().find_map(|radius| {
            pick(point, radius, &filter, &app, snapshot)
                .into_iter()
                .filter(|c| c.kind == ItemKind::Pad && !c.uuid.is_empty())
                .filter_map(|c| {
                    let pad = pad_by_uuid(&snapshot.board, &c.uuid)?;
                    let dx = (pad.pos.x - point.x) as i128;
                    let dy = (pad.pos.y - point.y) as i128;
                    Some((dx * dx + dy * dy, c.uuid))
                })
                .min()
                .map(|(_, uuid)| uuid)
        })
    }

    fn click(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        self.cursor = Some(point);
        self.refusal = None;
        let board = &snapshot.board;
        // The die pad may have gone since it was clicked (an undo, another user).
        if self.die.as_ref().is_some_and(|d| pad_by_uuid(board, &d.uuid).is_none()) {
            self.die = None;
        }
        let Some(uuid) = self.pad_at(point, snapshot) else {
            return ToolStep::cont();
        };
        let Some(pad) = pad_by_uuid(board, &uuid) else {
            return ToolStep::cont();
        };
        let Some(die) = &self.die else {
            if pad.net == NetId::NONE {
                self.refuse("Die pad has no net".to_owned(), Some(pad_bbox(pad)));
            } else {
                self.die = Some(DiePad {
                    uuid: uuid.clone(),
                    pos: pad.pos,
                    bbox: pad_bbox(pad),
                    targets: targets_of(board, &uuid, pad.net),
                });
            }
            return ToolStep::cont();
        };
        match check_finger(board, &die.uuid, &uuid) {
            Err(reason) => {
                self.refuse(reason, Some(pad_bbox(pad)));
                ToolStep::cont()
            }
            Ok(()) => {
                let params = Params::new()
                    .text("die_pad", &die.uuid)
                    .text("finger_pad", &uuid)
                    .text("diameter", &format!("{}mm", fmt_mm(self.diameter)))
                    .text("material", &self.material)
                    .text("loop", &self.loop_profile.format());
                self.die = None;
                ToolStep::emit(ToolCommand::new("place.wire_bond", params))
            }
        }
    }

    fn refuse(&mut self, reason: String, pad: Option<Rect>) {
        self.refusal = Some(Refusal { reason, pad });
    }

    fn set_option(&mut self, name: &str, value: &Value) {
        self.refusal = None;
        match (name, value) {
            ("diameter", Value::Length(nm)) if *nm > 0 => self.diameter = *nm,
            ("diameter", _) => self.refuse("Wire diameter must be positive".to_owned(), None),
            ("material", Value::Text(text)) if !text.trim().is_empty() => {
                self.material = text.trim().to_owned();
            }
            ("loop", Value::Text(text)) => match LoopProfile::parse(text) {
                Some(profile) => self.loop_profile = profile,
                None => self.refuse("Invalid loop profile".to_owned(), None),
            },
            _ => {}
        }
    }
}

fn pad_by_uuid<'a>(board: &'a Board, uuid: &str) -> Option<&'a Pad> {
    let (fp, pad) = locate_pad(board, uuid)?;
    Some(&board.footprints[fp].pads[pad])
}

fn bonded(board: &Board, a: &str, b: &str) -> bool {
    board
        .wire_bonds
        .iter()
        .any(|w| (w.die_pad == a && w.finger_pad == b) || (w.die_pad == b && w.finger_pad == a))
}

/// Whether a bond from the die pad `die` may end on the pad `finger`, or the reason it may not.
fn check_finger(board: &Board, die: &str, finger: &str) -> Result<(), String> {
    let (Some(a), Some(b)) = (pad_by_uuid(board, die), pad_by_uuid(board, finger)) else {
        return Err("Pick a bond-finger pad".to_owned());
    };
    if die == finger {
        return Err("Pick a pad other than the die pad".to_owned());
    }
    if a.net != b.net {
        let need = board.net_name(a.net);
        return Err(if b.net == NetId::NONE {
            format!("Wire bond needs net {need}, pad has no net")
        } else {
            format!("Wire bond needs net {need}, pad is on {}", board.net_name(b.net))
        });
    }
    if bonded(board, die, finger) {
        return Err("These pads are already bonded".to_owned());
    }
    Ok(())
}

/// The pads of `net` a bond from the pad `die` may end on.
fn targets_of(board: &Board, die: &str, net: NetId) -> Vec<Rect> {
    let taken: std::collections::HashSet<&str> = board
        .wire_bonds
        .iter()
        .filter_map(|w| {
            if w.die_pad == die {
                Some(w.finger_pad.as_str())
            } else if w.finger_pad == die {
                Some(w.die_pad.as_str())
            } else {
                None
            }
        })
        .collect();
    board
        .footprints
        .iter()
        .flat_map(|f| &f.pads)
        .filter(|p| {
            p.net == net && p.uuid != die && !p.uuid.is_empty() && !taken.contains(p.uuid.as_str())
        })
        .take(MAX_TARGETS)
        .map(pad_bbox)
        .collect()
}

/// Cross-hatch `rect` in the canvas error colour.
fn hatch(overlay: &mut Overlay, rect: Rect) {
    let color = OverlayColor::CANVAS_ERROR;
    overlay.push(OverlayPrimitive::Rect { a: rect.min, b: rect.max, filled: false, color });
    let (w, h) = (rect.max.x - rect.min.x, rect.max.y - rect.min.y);
    const LINES: i64 = 4;
    // Diagonals x/w + y/h = k/LINES*2, clipped to the rectangle.
    for k in 1..LINES * 2 {
        let lead = k.min(LINES);
        let trail = (k - LINES).max(0);
        let a = Point::new(rect.min.x + w * lead / LINES, rect.min.y + h * trail / LINES);
        let b = Point::new(rect.min.x + w * trail / LINES, rect.min.y + h * lead / LINES);
        overlay.push(OverlayPrimitive::Line { a, b, width_nm: 0, color });
    }
}

impl Tool for WireBondTool {
    fn id(&self) -> &str {
        WIRE_BOND_TOOL_ID
    }

    fn title(&self) -> &str {
        "Wire Bond"
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Value { name, value } => {
                self.set_option(name, value);
                ToolStep::cont()
            }
            Input::Key { key: Key::Escape, .. } => self.cancel(),
            Input::PointerMove { point, .. } => {
                self.cursor = Some(*point);
                // The reason stays while the pointer is on the refused pad.
                if let Some(pad) = self.refusal.as_ref().and_then(|r| r.pad)
                    && !pad.inflate(PICK_RADIUS_NM).contains(*point)
                {
                    self.refusal = None;
                }
                ToolStep::cont()
            }
            Input::PointerDown { point, button: MouseButton::Left, .. } | Input::Point(point) => {
                self.click(*point, snapshot)
            }
            _ => ToolStep::cont(),
        }
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        if let Some(die) = &self.die {
            ov.push(OverlayPrimitive::Circle {
                center: die.pos,
                radius: (die.bbox.max.x - die.bbox.min.x).max(die.bbox.max.y - die.bbox.min.y),
                filled: false,
                color: DIE_COLOR,
            });
            for t in &die.targets {
                ov.push(OverlayPrimitive::DashedRect { a: t.min, b: t.max, color: TARGET_COLOR });
            }
            if let Some(cursor) = self.cursor {
                ov.push(OverlayPrimitive::Line {
                    a: die.pos,
                    b: cursor,
                    width_nm: self.diameter,
                    color: DIE_COLOR,
                });
            }
        }
        if let Some(refusal) = &self.refusal {
            if let Some(pad) = refusal.pad {
                hatch(&mut ov, pad);
            }
            if let Some(at) = self.cursor {
                ov.push(OverlayPrimitive::Text {
                    at,
                    text: refusal.reason.clone(),
                    color: OverlayColor::CANVAS_ERROR,
                    cursor_anchored: true,
                });
            }
        }
        ov
    }

    fn options(&self) -> Schema {
        Schema::new()
            .with(
                ParamSpec::optional("diameter", ParamType::Length, Value::Length(self.diameter))
                    .unit("mm"),
            )
            .with(ParamSpec::optional(
                "material",
                ParamType::Text,
                Value::Text(self.material.clone()),
            ))
            .with(ParamSpec::optional(
                "loop",
                ParamType::Text,
                Value::Text(self.loop_profile.format()),
            ))
    }

    fn status_hint(&self) -> Option<String> {
        let next = if self.die.is_some() {
            "Click a bond-finger pad · Backspace undo · Esc cancel"
        } else {
            "Click a die pad · Esc exit"
        };
        Some(match &self.refusal {
            Some(r) => format!("{} · {next}", r.reason),
            None => next.to_owned(),
        })
    }

    fn step_back(&mut self) -> bool {
        self.refusal = None;
        self.die.take().is_some()
    }

    fn can_step_back(&self) -> bool {
        self.die.is_some()
    }

    fn last_point(&self) -> Option<Point> {
        self.die.as_ref().map(|d| d.pos)
    }

    fn cancel(&mut self) -> ToolStep {
        self.refusal = None;
        if self.die.take().is_some() {
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.die.is_some()
    }
}
