//! Wire bond board object (REQ_RUL_220, ARCH_MODEL_003): joins a die pad to a substrate
//! bond-finger pad by pad UUID, carrying diameter, material, loop profile and net.

use std::collections::{BTreeMap, HashMap};

use ticad_sexpr::Sexpr;

use crate::board::{Board, NetId};
use crate::ext::{self, ExtError, Value};
use crate::layer::LayerId;
use crate::numeric::{parse_length, LengthUnit};
use crate::store::HasUuid;
use crate::units::{fmt_mm, Nm, Point};

/// Extension property key on the board node.
const KEY: &str = "wire_bonds";

/// Default wire diameter: 25 µm (25,000 nm).
pub const DEFAULT_DIAMETER_NM: Nm = 25_000;

/// Default loop height: 150 µm (150,000 nm).
pub const DEFAULT_LOOP_HEIGHT_NM: Nm = 150_000;

/// Loop profile of a wire bond: a profile kind, loop height, and optional intermediate points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopProfile {
    pub kind: String,
    pub height: Nm,
    pub points: Vec<Point>,
}

impl Default for LoopProfile {
    fn default() -> Self {
        Self {
            kind: "standard".to_owned(),
            height: DEFAULT_LOOP_HEIGHT_NM,
            points: Vec::new(),
        }
    }
}

impl LoopProfile {
    /// Format as `"<kind>:<height>mm"` or `"<kind>:<height>mm:(x1,y1);(x2,y2)"`.
    pub fn format(&self) -> String {
        let mut s = format!("{}:{}mm", self.kind, fmt_mm(self.height));
        if !self.points.is_empty() {
            s.push(':');
            for (i, p) in self.points.iter().enumerate() {
                if i > 0 {
                    s.push(';');
                }
                s.push_str(&format!("({},{})", fmt_mm(p.x), fmt_mm(p.y)));
            }
        }
        s
    }

    /// Parse `"<kind>"`, `"<kind>:<height>"`, or `"<kind>:<height>:(x1,y1);(x2,y2)"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut parts = trimmed.splitn(3, ':');
        let kind = parts.next()?.trim();
        if kind.is_empty() {
            return None;
        }
        let height = match parts.next() {
            Some(h) if !h.trim().is_empty() => parse_length(h.trim(), LengthUnit::Mm).ok()?,
            Some(_) => return None,
            None => DEFAULT_LOOP_HEIGHT_NM,
        };
        let points = match parts.next() {
            Some(pts) if !pts.trim().is_empty() => parse_points(pts.trim())?,
            Some(_) => return None,
            None => Vec::new(),
        };
        Some(Self { kind: kind.to_owned(), height, points })
    }
}

pub(crate) fn format_points(points: &[Point]) -> String {
    let mut s = String::new();
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            s.push(';');
        }
        s.push_str(&format!("({},{})", fmt_mm(p.x), fmt_mm(p.y)));
    }
    s
}

pub(crate) fn parse_points(raw: &str) -> Option<Vec<Point>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "none" {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for seg in trimmed.split(';') {
        let inner = seg.trim().strip_prefix('(')?.strip_suffix(')')?;
        let (xs, ys) = inner.split_once(',')?;
        let x = parse_length(xs.trim(), LengthUnit::Mm).ok()?;
        let y = parse_length(ys.trim(), LengthUnit::Mm).ok()?;
        out.push(Point::new(x, y));
    }
    Some(out)
}

/// A wire bond joining a die pad to a substrate bond-finger pad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireBond {
    pub uuid: String,
    pub die_pad: String,
    pub finger_pad: String,
    pub diameter: Nm,
    pub material: String,
    pub loop_profile: LoopProfile,
    pub net: NetId,
}

impl Default for WireBond {
    fn default() -> Self {
        Self {
            uuid: String::new(),
            die_pad: String::new(),
            finger_pad: String::new(),
            diameter: DEFAULT_DIAMETER_NM,
            material: "gold".to_owned(),
            loop_profile: LoopProfile::default(),
            net: NetId::NONE,
        }
    }
}

impl HasUuid for WireBond {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl WireBond {
    /// Current board coordinates of `(die_pad, finger_pad)`, resolved by pad UUID.
    pub fn endpoints(&self, board: &Board) -> Option<(Point, Point)> {
        let (fi_a, pi_a) = locate_pad(board, &self.die_pad)?;
        let (fi_b, pi_b) = locate_pad(board, &self.finger_pad)?;
        Some((board.footprints[fi_a].pads[pi_a].pos, board.footprints[fi_b].pads[pi_b].pos))
    }
}

/// Where a wire bond runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BondEnds {
    pub die: Point,
    pub finger: Point,
    /// The outer copper side of the die pad.
    pub die_layer: LayerId,
}

/// The ends of every wire bond, in store order; `None` where a pad is missing. It reads the pads
/// once, so it stays linear for a board with many bonds, and does nothing for a board with none.
pub fn bond_ends(board: &Board) -> Vec<Option<BondEnds>> {
    if board.wire_bonds.is_empty() {
        return Vec::new();
    }
    let mut pads: HashMap<&str, Option<(Point, LayerId)>> = board
        .wire_bonds
        .iter()
        .flat_map(|w| [(w.die_pad.as_str(), None), (w.finger_pad.as_str(), None)])
        .collect();
    for pad in board.footprints.iter().flat_map(|f| &f.pads) {
        if let Some(slot) = pads.get_mut(pad.uuid.as_str()) {
            let layer = if !pad.layers.contains(LayerId::F_CU) && pad.layers.contains(LayerId::B_CU) {
                LayerId::B_CU
            } else {
                LayerId::F_CU
            };
            *slot = Some((pad.pos, layer));
        }
    }
    board
        .wire_bonds
        .iter()
        .map(|w| {
            let (die, die_layer) = pads.get(w.die_pad.as_str()).copied().flatten()?;
            let (finger, _) = pads.get(w.finger_pad.as_str()).copied().flatten()?;
            Some(BondEnds { die, finger, die_layer })
        })
        .collect()
}

/// Locate a pad on `board` by its UUID, returning `(footprint_index, pad_index)`.
pub fn locate_pad(board: &Board, uuid: &str) -> Option<(usize, usize)> {
    if uuid.is_empty() {
        return None;
    }
    board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(fi, f)| f.pads.iter().position(|p| p.uuid == uuid).map(|pi| (fi, pi)))
}

/// Whether the wire bonds on two boards differ.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.wire_bonds != b.wire_bonds
}

/// Write `b.wire_bonds` into `root` (`kicad_pcb`) as `ticad:wire_bonds`; removes the property
/// when there are no wire bonds so boards without bonds remain byte-identical.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.wire_bonds.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    let items = b
        .wire_bonds
        .iter()
        .map(|w| {
            let pts = w
                .loop_profile
                .points
                .iter()
                .map(|p| Value::List(vec![Value::Length(p.x), Value::Length(p.y)]))
                .collect();
            Value::Map(BTreeMap::from([
                ("uuid".to_owned(), Value::Str(w.uuid.clone())),
                ("die_pad".to_owned(), Value::Str(w.die_pad.clone())),
                ("finger_pad".to_owned(), Value::Str(w.finger_pad.clone())),
                ("diameter".to_owned(), Value::Length(w.diameter)),
                ("material".to_owned(), Value::Str(w.material.clone())),
                ("loop_kind".to_owned(), Value::Str(w.loop_profile.kind.clone())),
                ("loop_height".to_owned(), Value::Length(w.loop_profile.height)),
                ("loop_points".to_owned(), Value::List(pts)),
                ("net".to_owned(), Value::Str(b.net_name(w.net).to_owned())),
            ]))
        })
        .collect();
    ext::set_value(root, KEY, &Value::List(items))
}

/// Read `ticad:wire_bonds` from `root` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::List(items)) = ext::get_value(root, KEY) else { return };
    for item in items {
        let Value::Map(m) = item else { continue };
        let (
            Some(Value::Str(uuid)),
            Some(Value::Str(die_pad)),
            Some(Value::Str(finger_pad)),
            Some(Value::Length(diameter)),
            Some(Value::Str(material)),
            Some(Value::Str(loop_kind)),
            Some(Value::Length(loop_height)),
        ) = (
            m.get("uuid"),
            m.get("die_pad"),
            m.get("finger_pad"),
            m.get("diameter"),
            m.get("material"),
            m.get("loop_kind"),
            m.get("loop_height"),
        )
        else {
            continue;
        };
        if uuid.is_empty() || die_pad.is_empty() || finger_pad.is_empty() {
            continue;
        }
        let mut points = Vec::new();
        if let Some(Value::List(pts)) = m.get("loop_points") {
            for pt in pts {
                if let Value::List(coords) = pt
                    && let [Value::Length(x), Value::Length(y)] = coords.as_slice()
                {
                    points.push(Point::new(*x, *y));
                }
            }
        }
        let net = match m.get("net") {
            Some(Value::Str(name)) => b.net(name).unwrap_or(NetId::NONE),
            _ => NetId::NONE,
        };
        b.wire_bonds.push(WireBond {
            uuid: uuid.clone(),
            die_pad: die_pad.clone(),
            finger_pad: finger_pad.clone(),
            diameter: *diameter,
            material: material.clone(),
            loop_profile: LoopProfile {
                kind: loop_kind.clone(),
                height: *loop_height,
                points,
            },
            net,
        });
    }
}
