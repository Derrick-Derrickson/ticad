//! DRC violation record, stable identity key, sorting, and formatting (ARCH_DRC_008).

use std::fmt;

use rayon::prelude::*;
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::{fmt_mm, Board, Graphic, GraphicGeom, LayerId, Nm, Point, Shape};
use ticad_rules::profile::ASPECT_SCALE;

use crate::par_chunks;

pub use ticad_rules::model::Severity;

/// Lifecycle state of a DRC violation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ViolationState {
    #[default]
    Open,
    Waived,
}

/// Stable identity of a violation across runs and board reloads.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViolationKey {
    pub check: &'static str,
    pub item_uuids: Vec<String>,
    pub layer: Option<LayerId>,
}

impl fmt::Display for ViolationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let layer = self.layer.map_or_else(|| "-".to_owned(), |l| l.to_string());
        write!(f, "{}|{}|{}", self.check, layer, self.item_uuids.join(","))
    }
}

/// A single DRC violation with rule metadata, measured values, item references, and state.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    /// Check / violation type identifier (e.g. `"clearance"`, `"track_width"`).
    pub kind: &'static str,
    /// Name of the rule that produced this violation.
    pub rule: String,
    /// Items involved in this violation (board-revision indices).
    pub items: Vec<ItemRef>,
    /// Stable UUIDs of the involved items, in the same order as `items`.
    pub item_uuids: Vec<String>,
    /// Representative position of the violation on the board (nm).
    pub pos: Point,
    /// Layer on which the violation occurred, if layer-specific.
    pub layer: Option<LayerId>,
    /// Rule limit / required value (nm, or spoke count for `starved_thermal`), if applicable.
    pub required: Option<Nm>,
    /// Measured / actual value (nm, or spoke count for `starved_thermal`), if applicable.
    pub actual: Option<Nm>,
    /// Severity of this violation.
    pub severity: Severity,
    /// Current state (`Open` or `Waived`).
    pub state: ViolationState,
}

impl Violation {
    /// Constructs an open `Error`-severity violation, resolving `item_uuids` from `b`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        b: &Board,
        kind: &'static str,
        rule: impl Into<String>,
        items: Vec<ItemRef>,
        pos: Point,
        layer: Option<LayerId>,
        required: Option<Nm>,
        actual: Option<Nm>,
    ) -> Self {
        let item_uuids = items.iter().map(|i| item_uuid(b, *i).unwrap_or_default()).collect();
        Self {
            kind,
            rule: rule.into(),
            items,
            item_uuids,
            pos,
            layer,
            required,
            actual,
            severity: Severity::Error,
            state: ViolationState::Open,
        }
    }

    /// Sets the violation severity.
    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    /// Sets the violation state.
    pub fn with_state(mut self, state: ViolationState) -> Self {
        self.state = state;
        self
    }

    /// Returns the check / violation type identifier.
    pub fn check_id(&self) -> &'static str {
        self.kind
    }

    /// Returns the rule limit / required value, if applicable.
    pub fn rule_value(&self) -> Option<Nm> {
        self.required
    }

    /// Returns the measured / actual value, if applicable.
    pub fn measured_value(&self) -> Option<Nm> {
        self.actual
    }

    /// Returns the stable cross-run identity key `(check, sorted item UUIDs, layer)`.
    pub fn key(&self) -> ViolationKey {
        let mut item_uuids = self.item_uuids.clone();
        item_uuids.sort();
        ViolationKey {
            check: self.kind,
            item_uuids,
            layer: self.layer,
        }
    }

    /// Formats a single-line human-readable description with values and units (UIG-124, UIG-126).
    pub fn describe(&self) -> String {
        let rule_label = if self.rule.is_empty() { self.kind } else { rule_label(&self.rule) };
        let values = self.format_values();
        let layer_part = match self.layer {
            Some(l) => format!(" on {l}"),
            None => String::new(),
        };
        let state_part = match self.state {
            ViolationState::Open => "",
            ViolationState::Waived => ", waived",
        };
        let pos_part = format!(" at ({}, {})", fmt_mm_readout(self.pos.x), fmt_mm_readout(self.pos.y));
        if values.is_empty() {
            format!("[{}{state_part}] {rule_label}{layer_part}{pos_part}", self.kind)
        } else {
            format!("[{}{state_part}] {rule_label}: {values}{layer_part}{pos_part}", self.kind)
        }
    }

    fn format_values(&self) -> String {
        let text = |v| fmt_non_length(self.kind, v).unwrap_or_else(|| fmt_mm_readout(v));
        match (self.required, self.actual) {
            (Some(req), Some(act)) => format!("required {}, actual {}", text(req), text(act)),
            (Some(req), None) => format!("required {}", text(req)),
            (None, Some(act)) => format!("actual {}", text(act)),
            (None, None) => String::new(),
        }
    }
}

/// The text to show for the rule name `rule`. [`Violation::rule`] is an identifier that the check
/// settings, stored waivers, reports and scripts compare, so a built-in name keeps its first
/// spelling there and only the shown text differs.
fn rule_label(rule: &str) -> &str {
    match rule {
        "track not centered on via" => "track not centred on via",
        "Minimum solder mask web" => "minimum solder mask web",
        "Solder mask bridge" => "solder mask bridge",
        _ => rule,
    }
}

/// The text, with its unit, of a `required` or `actual` value of check `kind` that is not a length
/// in nanometres: a spoke count, an angle in millidegrees or an aspect ratio. `None` for a length.
pub fn fmt_non_length(kind: &str, v: Nm) -> Option<String> {
    match kind {
        "starved_thermal" => Some(format!("{v} spokes")),
        "track_angle" | "flex_bend_track_angle" => Some(format!("{:.1}°", v as f64 / 1000.0)),
        "aspect_ratio" => Some(format!("{:.2}:1", v as f64 / ASPECT_SCALE)),
        _ => None,
    }
}

/// Formats `nm` in millimetres per UIG-124 (space before unit) and UIG-126 (4 decimals for mm).
pub fn fmt_mm_readout(nm: Nm) -> String {
    let s = format_length(nm, LengthUnit::Mm, 4);
    match s.strip_suffix("mm") {
        Some(num) => format!("{num} mm"),
        None => s,
    }
}

/// Key of a violation for the stable order of the list: check, layer, position, item UUIDs and
/// the values. Items without a UUID (or with a repeated one) are told apart by their reference,
/// so two different violations never tie and the order does not depend on the merge order.
type SortKey = (&'static str, i32, Nm, Nm, Vec<String>, Option<Nm>, Option<Nm>, Vec<ItemRef>);

fn sort_key(b: &Board, v: &Violation) -> SortKey {
    let uuids = if v.item_uuids.len() == v.items.len() {
        v.item_uuids.clone()
    } else {
        v.items.iter().map(|i| item_uuid(b, *i).unwrap_or_default()).collect()
    };
    (v.kind, v.layer.map_or(-1, |l| l.0 as i32), v.pos.x, v.pos.y, uuids, v.required, v.actual, v.items.clone())
}

/// Sorts violations by the stable sort key. Equal keys keep their merge order.
pub(crate) fn sort_violations_in(b: &Board, v: &mut Vec<Violation>, ctx: &dyn TaskCtx) -> Result<(), Cancelled> {
    if v.len() <= 1 {
        return Ok(());
    }
    let keys: Vec<SortKey> = par_chunks(v.len(), 512, ctx, |r| v[r].iter().map(|x| sort_key(b, x)).collect())?;
    let mut order: Vec<usize> = (0..v.len()).collect();
    if ctx.scheduled() {
        order.sort_by(|&i, &j| keys[i].cmp(&keys[j]));
    } else {
        order.par_sort_by(|&i, &j| keys[i].cmp(&keys[j]));
    }
    let mut taken: Vec<Option<Violation>> = std::mem::take(v).into_iter().map(Some).collect();
    *v = order.into_iter().map(|i| taken[i].take().expect("each index once")).collect();
    Ok(())
}

/// Human-readable description of an item for reports and tool results.
pub fn describe(b: &Board, it: ItemRef) -> String {
    match it {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            let (a, e) = t.endpoints();
            format!("track [{}] {} {}->{} w{}", b.net_name(t.net), t.layer, a, e, fmt_mm(t.width))
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            format!("via [{}] at {} d{}", b.net_name(v.net), v.pos, fmt_mm(v.size))
        }
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            let p = &f.pads[pad as usize];
            format!("pad {}.{} [{}] at {}", f.reference, p.number, b.net_name(p.net), p.pos)
        }
        ItemRef::ZoneFill { zone, .. } => {
            let z = &b.zones[zone as usize];
            format!("zone [{}] {}", b.net_name(z.net), z.name)
        }
        ItemRef::Graphic(i) => format!("{} on {}", graphic_kind(&b.graphics[i as usize]), b.graphics[i as usize].layer),
        ItemRef::Text(i) => {
            let t = &b.texts[i as usize];
            format!("text \"{}\" on {}", t.text.chars().take(24).collect::<String>(), t.layer)
        }
        ItemRef::FpGraphic { fp, idx } => {
            let f = &b.footprints[fp as usize];
            let g = &f.graphics[idx as usize];
            format!("{} of {} on {}", graphic_kind(g), f.reference, g.layer)
        }
        ItemRef::Barcode(i) => {
            let c = &b.barcodes[i as usize];
            format!("{} barcode on {}", c.kind.name(), c.layer)
        }
        ItemRef::FpBarcode { fp, idx } => {
            let f = &b.footprints[fp as usize];
            let c = &f.barcodes[idx as usize];
            format!("{} barcode of {} on {}", c.kind.name(), f.reference, c.layer)
        }
        ItemRef::Footprint(fp) => {
            let f = &b.footprints[fp as usize];
            format!("footprint {} on {}", f.reference, f.layer)
        }
    }
}

fn graphic_kind(g: &Graphic) -> String {
    match &g.geom {
        GraphicGeom::Text { item, .. } => format!("text \"{}\"", item.text.chars().take(24).collect::<String>()),
        GraphicGeom::Simple(Shape::Segment { .. }) => "line".into(),
        GraphicGeom::Simple(Shape::Arc { .. }) => "arc".into(),
        GraphicGeom::Simple(Shape::Circle { .. }) => "circle".into(),
        GraphicGeom::Simple(Shape::Rect { .. }) => "rectangle".into(),
        GraphicGeom::Poly(_) => "polygon".into(),
    }
}

/// Stable KiCad uuid for an item (for cross-checking with KiCad).
pub fn item_uuid(b: &Board, it: ItemRef) -> Option<String> {
    Some(match it {
        ItemRef::Track(i) => b.tracks.nth(i as usize)?.uuid.clone(),
        ItemRef::Via(i) => b.vias.nth(i as usize)?.uuid.clone(),
        ItemRef::Pad { fp, pad } => b.footprints.nth(fp as usize)?.pads.get(pad as usize)?.uuid.clone(),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize)?.uuid.clone(),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize)?.uuid.clone(),
        ItemRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?.uuid.clone(),
        ItemRef::Text(t) => b.texts.nth(t as usize)?.uuid.clone(),
        ItemRef::Barcode(i) => b.barcodes.nth(i as usize)?.uuid.clone(),
        ItemRef::FpBarcode { fp, idx } => b.footprints.nth(fp as usize)?.barcodes.get(idx as usize)?.uuid.clone(),
        ItemRef::Footprint(fp) => b.footprints.nth(fp as usize)?.uuid.clone(),
    })
}
