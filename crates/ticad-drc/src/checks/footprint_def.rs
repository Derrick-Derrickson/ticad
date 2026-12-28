//! Footprint definition checks (`footprint_definition`, REQ_LIB_056, REQ_RUL_111,
//! ARCH_LIB_008): defects in a footprint's own geometry, whatever board it is on. A footprint
//! document is a board, so the same check serves the footprint checker and board DRC.
//!
//! Each distinct footprint definition on the board is checked once, on one instance, and every
//! instance of it is flagged at the defect's place on that instance. Instances are the same
//! definition when their pads, graphics and attributes agree in the footprint's own frame
//! (position, angle and side taken out).
//!
//! Board DRC ([`RunAs::BoardDrc`]) gives each defect one marker: what a board check already
//! reports is left to that check and its settings. That is shorting pads (`shorting_items`,
//! `clearance` and `overlapping_pads`, which know that pads of one net are meant to touch), missing
//! mask and paste (`missing_mask_opening`, `missing_paste_opening`), silkscreen over a pad
//! (`silk_over_copper`), the attribute (`footprint_type_mismatch`) and the pads `padstack` flags.
//! The footprint checker ([`RunAs::FootprintChecker`]) runs alone and reports every defect.
//!
//! A severity is chosen per defect: `rules.rule_severities` under [`FootprintDefect::id`], else
//! under KiCad's name for the same defect (so a project's settings apply), else the default for
//! whoever asks. A severity set for `footprint_definition` overrides them all, and `check.enable`
//! takes either name. A missing courtyard is off in board DRC by default, as in KiCad; the
//! footprint checker reports it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use ticad_geom::index::{graphic_prims, pad_prims};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::{gap, strictly_overlap};
use ticad_geom::{ItemRef, Prim};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::footprint::MountType;
use ticad_model::pad::{FabProperty, SideSetting};
use ticad_model::{
    Board, Footprint, Graphic, GraphicGeom, LayerId, LayerSet, Nm, Pad, PadKind, PadShape, Point, Rect, Shape,
};

use super::footprint::{expected_mount_type, first_overlapping_copper_layer, is_net_tie_pair};
use super::validity::padstack_defect;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::config::{parse_severity, DrcConfig, DrcMode};
use crate::{par_chunks, Severity, Violation};

/// The violation type of every footprint definition defect.
pub const FOOTPRINT_DEFINITION: &str = "footprint_definition";

const FOOTPRINT_CHUNK: usize = 100;
const DEFINITION_CHUNK: usize = 4;
/// How far two instances of one definition may differ after rounding of their transforms.
const SAME_NM: i64 = 10;
/// How far a drill may reach past its pad before it counts.
const DRILL_SLACK: Nm = 1_000;
/// Courtyard line ends this close are joined, as KiCad chains them (0.02 mm).
const COURTYARD_CHAIN_NM: i64 = 20_000;

/// Who asks for a definition check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAs {
    /// Board DRC, beside the board checks: defects they report are left to them.
    BoardDrc,
    /// The footprint checker, on its own.
    FootprintChecker,
}

/// One kind of footprint definition defect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FootprintDefect {
    MissingCourtyard,
    MalformedCourtyard,
    ShortingPads,
    DrillLargerThanPad,
    PadWithoutHole,
    MissingMask,
    MissingPaste,
    SmdOnInnerLayer,
    SilkOverPad,
    InvalidNetTie,
    AttributeMismatch,
}

impl FootprintDefect {
    pub const ALL: [FootprintDefect; 11] = [
        Self::MissingCourtyard,
        Self::MalformedCourtyard,
        Self::ShortingPads,
        Self::DrillLargerThanPad,
        Self::PadWithoutHole,
        Self::MissingMask,
        Self::MissingPaste,
        Self::SmdOnInnerLayer,
        Self::SilkOverPad,
        Self::InvalidNetTie,
        Self::AttributeMismatch,
    ];

    /// Stable name for severity and enable settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::MissingCourtyard => "footprint_missing_courtyard",
            Self::MalformedCourtyard => "footprint_malformed_courtyard",
            Self::ShortingPads => "footprint_shorting_pads",
            Self::DrillLargerThanPad => "footprint_drill_larger_than_pad",
            Self::PadWithoutHole => "footprint_pad_without_hole",
            Self::MissingMask => "footprint_missing_mask",
            Self::MissingPaste => "footprint_missing_paste",
            Self::SmdOnInnerLayer => "footprint_smd_on_inner_layer",
            Self::SilkOverPad => "footprint_silk_over_pad",
            Self::InvalidNetTie => "footprint_invalid_net_tie",
            Self::AttributeMismatch => "footprint_attribute_mismatch",
        }
    }

    /// The violation's rule text.
    pub fn message(self) -> &'static str {
        match self {
            Self::MissingCourtyard => "footprint has no courtyard",
            Self::MalformedCourtyard => "footprint courtyard is not a simple closed outline",
            Self::ShortingPads => "footprint shorts pads with different numbers",
            Self::DrillLargerThanPad => "drill is larger than its pad",
            Self::PadWithoutHole => "through-hole pad has no hole",
            Self::MissingMask => "footprint SMD pad has no mask opening",
            Self::MissingPaste => "footprint SMD pad has no paste",
            Self::SmdOnInnerLayer => "SMD pad on an inner layer",
            Self::SilkOverPad => "silkscreen over a pad or mask opening",
            Self::InvalidNetTie => "invalid net-tie pad group",
            Self::AttributeMismatch => "footprint attribute does not match its pads",
        }
    }

    /// The default in board DRC: as [`Self::default_severity`], but KiCad projects leave a
    /// missing courtyard out unless they ask for it.
    pub fn board_severity(self) -> Severity {
        match self {
            Self::MissingCourtyard => Severity::Ignore,
            _ => self.default_severity(),
        }
    }

    /// The default in the footprint checker.
    pub fn default_severity(self) -> Severity {
        match self {
            Self::MissingCourtyard | Self::MissingMask | Self::MissingPaste | Self::SilkOverPad | Self::AttributeMismatch => {
                Severity::Warning
            }
            _ => Severity::Error,
        }
    }

    /// KiCad's `rule_severities` key for the same defect, where it has one and board DRC reports
    /// the defect here.
    fn kicad_key(self) -> Option<&'static str> {
        Some(match self {
            Self::MissingCourtyard => "missing_courtyard",
            Self::MalformedCourtyard => "malformed_courtyard",
            _ => return None,
        })
    }

    /// The defect a `footprint_definition` violation reports.
    pub fn of(v: &Violation) -> Option<FootprintDefect> {
        (v.kind == FOOTPRINT_DEFINITION).then(|| Self::ALL.into_iter().find(|d| d.message() == v.rule)).flatten()
    }
}

/// The result of checking a board's footprint definitions.
#[derive(Debug, Default)]
pub struct DefinitionRun {
    /// One violation per defect per instance, in footprint order.
    pub violations: Vec<Violation>,
    /// How many distinct definitions were checked.
    pub checked: usize,
}

/// Flags every instance of a footprint whose definition fails a footprint check.
pub struct FootprintDefinitionCheck;

impl Check for FootprintDefinitionCheck {
    fn id(&self) -> &'static str {
        FOOTPRINT_DEFINITION
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let mode = ctx.options.mode;
        let mut v = run_definitions(ctx.board, mode, RunAs::BoardDrc, ctx.task)?.violations;
        if let Some(r) = scope {
            v.retain(|v| r.contains(v.pos));
        }
        Ok(v)
    }
}

/// Registers the footprint definition check.
pub fn register(reg: &mut Registry) {
    reg.register(FootprintDefinitionCheck);
}

/// Checks every distinct footprint definition of `b` once and flags all its instances, as board
/// DRC does.
pub fn check_definitions(b: &Board, ctx: &dyn TaskCtx) -> Result<DefinitionRun, Cancelled> {
    run_definitions(b, DrcMode::Batch, RunAs::BoardDrc, ctx)
}

/// A footprint in its own frame: what makes two instances the same definition.
struct Definition {
    /// Everything compared exactly.
    key: String,
    points: Vec<Point>,
    angles: Vec<f64>,
    /// Indices of the compared graphics in `Footprint::graphics`, in order.
    graphics: Vec<usize>,
}

impl Definition {
    fn same(&self, o: &Definition) -> bool {
        self.key == o.key
            && self.points.len() == o.points.len()
            && self.points.iter().zip(&o.points).all(|(a, b)| (a.x - b.x).abs() <= SAME_NM && (a.y - b.y).abs() <= SAME_NM)
            && self.angles.iter().zip(&o.angles).all(|(a, b)| {
                let d = (a - b).rem_euclid(360.0);
                !(0.01..=359.99).contains(&d)
            })
    }
}

/// A defect found on a definition's representative instance, in that instance's frame of the
/// board; pads and graphics are indices into its lists.
struct Finding {
    defect: FootprintDefect,
    pos: Point,
    layer: Option<LayerId>,
    pads: Vec<usize>,
    graphics: Vec<usize>,
    required: Option<Nm>,
    actual: Option<Nm>,
}

impl Finding {
    fn new(defect: FootprintDefect, pos: Point, layer: Option<LayerId>) -> Self {
        Self { defect, pos, layer, pads: Vec::new(), graphics: Vec::new(), required: None, actual: None }
    }

    fn pads(mut self, pads: impl IntoIterator<Item = usize>) -> Self {
        self.pads.extend(pads);
        self
    }

    fn graphics(mut self, graphics: impl IntoIterator<Item = usize>) -> Self {
        self.graphics.extend(graphics);
        self
    }
}

fn is_back(f: &Footprint) -> bool {
    f.layer == LayerId::B_CU
}

/// A board point in the frame of `f`, as if `f` were on the front.
fn to_local(f: &Footprint, p: Point) -> Point {
    let q = (p - f.pos).rotated(-f.angle);
    if is_back(f) { Point::new(q.x, -q.y) } else { q }
}

fn from_local(f: &Footprint, p: Point) -> Point {
    let q = if is_back(f) { Point::new(p.x, -p.y) } else { p };
    q.rotated(f.angle) + f.pos
}

/// Whether a footprint text graphic is one of the fields (Reference, Value, user fields), which
/// are annotation of the instance, not part of the definition (KiCad checks them separately).
fn is_field_text(f: &Footprint, g: &Graphic) -> bool {
    let GraphicGeom::Text { item, .. } = &g.geom else { return false };
    item.text == f.reference || item.text == f.value || f.fields.iter().any(|x| x.layer == g.layer && x.text == item.text)
}

/// The graphics of `f` that belong to its definition.
fn definition_graphics(f: &Footprint) -> impl Iterator<Item = (usize, &Graphic)> {
    f.board_graphics().filter(move |(_, g)| !is_field_text(f, g))
}

fn definition_of(b: &Board, f: &Footprint) -> Definition {
    let back = is_back(f);
    let layer = |l: LayerId| if back { b.flipped(l) } else { l };
    let layers = |s: LayerSet| {
        let mut out: Vec<u8> = s.iter().map(|l| layer(l).0).collect();
        out.sort_unstable();
        out
    };
    let sides = |s: SideSetting| if back { (s.back, s.front) } else { (s.front, s.back) };
    let angle = |a: f64| if back { f.angle - a } else { a - f.angle };
    let local_delta = |p: Point| if back { Point::new(p.x, -p.y) } else { p };

    let mut s = Definition { key: String::new(), points: Vec::new(), angles: Vec::new(), graphics: Vec::new() };
    let a = &f.attrs;
    let _ = write!(
        s.key,
        "{:?}{}{}{:?}{:?}{:?}{:?};",
        a.mount,
        a.allow_missing_courtyard,
        a.exclude_from_bom,
        f.net_tie_groups,
        f.jumper_groups,
        sides(f.mask_paste.mask_on),
        sides(f.mask_paste.paste_on),
    );
    let graphic = |s: &mut Definition, g: &Graphic| {
        let _ = write!(s.key, "g{}w{}f{}", layer(g.layer).0, g.width, g.filled);
        let start = s.points.len();
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                s.key.push('s');
                s.points.extend([to_local(f, *a), to_local(f, *b)]);
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                s.key.push('a');
                s.points.extend([to_local(f, *start), to_local(f, *mid), to_local(f, *end)]);
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                s.key.push('c');
                s.points.extend([to_local(f, *center), Point::new(*radius, 0)]);
            }
            // A rectangle of a turned footprint is read as a polygon, so both compare by corners.
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                s.key.push('p');
                s.points.extend([*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)].map(|p| to_local(f, p)));
                s.points[start..].sort_by_key(|p| ((p.x + 500).div_euclid(1000), (p.y + 500).div_euclid(1000)));
            }
            GraphicGeom::Poly(pts) => {
                s.key.push('p');
                s.points.extend(pts.iter().map(|p| to_local(f, *p)));
                s.points[start..].sort_by_key(|p| ((p.x + 500).div_euclid(1000), (p.y + 500).div_euclid(1000)));
            }
            GraphicGeom::Text { item, .. } => {
                let _ = write!(s.key, "t{:?}{:?}{}{:?}{:?}", item.text, item.size, item.thickness, item.h, item.v);
                s.points.push(to_local(f, item.at));
                s.angles.push(angle(item.angle).rem_euclid(180.0) * 2.0);
            }
        }
        let _ = write!(s.key, "{};", s.points.len() - start);
    };
    for p in &f.pads {
        let (mask, paste) = (sides(p.mask_paste.mask_on), sides(p.mask_paste.paste_on));
        let _ = write!(
            s.key,
            "d{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
            p.number,
            p.kind,
            p.size,
            p.fab_property,
            layers(p.layers),
            mask,
            paste
        );
        if let Some(d) = &p.drill {
            let _ = write!(s.key, "h{:?}{:?}", d.size, local_delta(d.offset));
        }
        for (l, shape) in &p.padstack.layers {
            let _ = write!(s.key, "l{}{:?}{:?}", layer(*l).0, shape.size, std::mem::discriminant(&shape.shape));
        }
        s.points.push(to_local(f, p.pos));
        s.angles.push(angle(p.angle));
        match &p.shape {
            PadShape::Custom { anchor_circle, prims } => {
                let _ = write!(s.key, "custom{anchor_circle}{};", prims.len());
                for g in prims {
                    graphic(&mut s, g);
                }
            }
            PadShape::Trapezoid { delta } => {
                let _ = write!(s.key, "trap{}{};", delta.x.abs(), delta.y.abs());
            }
            PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
                // The flip swaps top and bottom corners (bits 1, 2 with 4, 8).
                let c = if back { ((corners & 3) << 2) | ((corners & 12) >> 2) } else { *corners };
                let _ = write!(s.key, "chamfer{rratio}{chamfer_ratio}{c};");
            }
            other => {
                let _ = write!(s.key, "{other:?};");
            }
        }
    }
    for (i, g) in definition_graphics(f) {
        s.graphics.push(i);
        graphic(&mut s, g);
    }
    s
}

/// [`check_definitions`] for either audience and in either DRC mode.
pub fn run_definitions(
    b: &Board,
    mode: DrcMode,
    run_as: RunAs,
    ctx: &dyn TaskCtx,
) -> Result<DefinitionRun, Cancelled> {
    let definitions: Vec<Definition> = par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |r| {
        r.map(|i| definition_of(b, &b.footprints[i])).collect()
    })?;
    // Group in footprint order, so the representative of a definition is its first instance.
    let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut reps: Vec<usize> = Vec::new();
    let mut group = Vec::with_capacity(definitions.len());
    for (i, s) in definitions.iter().enumerate() {
        let same_key = by_key.entry(s.key.as_str()).or_default();
        let g = same_key.iter().copied().find(|&g| definitions[reps[g]].same(s)).unwrap_or_else(|| {
            reps.push(i);
            same_key.push(reps.len() - 1);
            reps.len() - 1
        });
        group.push(g);
    }
    let findings: Vec<Vec<Finding>> = par_chunks(reps.len(), DEFINITION_CHUNK, ctx, |r| {
        r.map(|g| check_one(b, &b.footprints[reps[g]], run_as)).collect()
    })?;

    let cfg = DrcConfig::from_board(b);
    let severity = |d: FootprintDefect| -> Option<Severity> {
        if !cfg.is_enabled(d.id(), mode) || b.rules.ignored.iter().any(|k| k == d.id()) {
            return None;
        }
        let set = b.rules.rule_severities.get(d.id()).or_else(|| d.kicad_key().and_then(|k| b.rules.rule_severities.get(k)));
        let s = set.and_then(|s| parse_severity(s)).unwrap_or_else(|| match run_as {
            RunAs::BoardDrc => d.board_severity(),
            RunAs::FootprintChecker => d.default_severity(),
        });
        (s != Severity::Ignore).then_some(s)
    };
    let violations = par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let f = &b.footprints[i];
            let rep = reps[group[i]];
            let flipped = is_back(f) != is_back(&b.footprints[rep]);
            for x in &findings[group[i]] {
                let Some(severity) = severity(x.defect) else { continue };
                let fp = i as u32;
                let mut items: Vec<ItemRef> = x.pads.iter().map(|&p| ItemRef::Pad { fp, pad: p as u32 }).collect();
                items.extend(x.graphics.iter().filter_map(|g| {
                    let n = definitions[rep].graphics.iter().position(|r| r == g)?;
                    Some(ItemRef::FpGraphic { fp, idx: definitions[i].graphics[n] as u32 })
                }));
                if items.is_empty() {
                    items.push(ItemRef::Footprint(fp));
                }
                let pos = from_local(f, to_local(&b.footprints[rep], x.pos));
                let layer = x.layer.map(|l| if flipped { b.flipped(l) } else { l });
                out.push(
                    Violation::new(b, FOOTPRINT_DEFINITION, x.defect.message(), items, pos, layer, x.required, x.actual)
                        .with_severity(severity),
                );
            }
        }
        out
    })?;
    Ok(DefinitionRun { violations, checked: reps.len() })
}

/// The defects of one footprint that `run_as` reports.
fn check_one(b: &Board, f: &Footprint, run_as: RunAs) -> Vec<Finding> {
    let mut out = Vec::new();
    courtyard(f, &mut out);
    holes(f, run_as, &mut out);
    net_ties(f, &mut out);
    // Each of these has a board check of its own (see the module documentation).
    if run_as == RunAs::FootprintChecker {
        let pads: Vec<PadGeom> = f.pads.iter().map(PadGeom::new).collect();
        shorting_pads(b, f, &pads, &mut out);
        let drawn = outlines(b, f);
        shorting_graphics(f, &pads, &drawn, &mut out);
        openings(f, &pads, &drawn, &mut out);
        silk(f, &pads, &drawn, &mut out);
        attributes(b, f, &mut out);
    }
    out
}

/// A pad's outline on its first copper layer (or as drawn, when it has none) and its bounds.
struct PadGeom {
    prims: Vec<Prim>,
    bbox: Rect,
}

impl PadGeom {
    fn new(p: &Pad) -> Self {
        let prims = match p.layers.iter().find(|l| l.is_copper()) {
            Some(l) => pad_prims(&p.on_layer(l)),
            None => pad_prims(p),
        };
        Self { bbox: bounds(&prims), prims }
    }
}

/// A graphic's index, outline and bounds.
type Drawn = (usize, Vec<Prim>, Rect);

/// The definition's graphics by layer, outlined once: a footprint can hold thousands.
fn outlines(b: &Board, f: &Footprint) -> BTreeMap<LayerId, Vec<Drawn>> {
    let mut out: BTreeMap<LayerId, Vec<Drawn>> = BTreeMap::new();
    let wanted = |l: LayerId| {
        l.is_copper()
            || [LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_MASK, LayerId::B_MASK, LayerId::F_PASTE, LayerId::B_PASTE]
                .contains(&l)
    };
    for (i, g) in definition_graphics(f).filter(|(_, g)| wanted(g.layer)) {
        // Copper text is lettering, not a connection.
        if g.layer.is_copper() && matches!(g.geom, GraphicGeom::Text { .. }) {
            continue;
        }
        let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
        let bbox = bounds(&prims);
        out.entry(g.layer).or_default().push((i, prims, bbox));
    }
    out
}

fn bounds(prims: &[Prim]) -> Rect {
    prims.iter().fold(Rect::EMPTY, |r, p| r.union(&p.bbox()))
}

fn touches(a: &[Prim], a_box: &Rect, b: &[Prim], b_box: &Rect) -> bool {
    a_box.intersects(b_box) && a.iter().any(|p| b.iter().any(|q| gap(p, q) <= 0.0))
}

/// Whether two outlines overlap; silkscreen that only touches an opening is not clipped.
fn clips(a: &[Prim], a_box: &Rect, b: &[Prim], b_box: &Rect) -> bool {
    a_box.intersects(b_box) && a.iter().any(|p| b.iter().any(|q| strictly_overlap(p, q)))
}

fn courtyard(f: &Footprint, out: &mut Vec<Finding>) {
    let drawn = |side: LayerId| {
        f.board_graphics().any(|(_, g)| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }))
    };
    let sides: Vec<LayerId> = [LayerId::F_CRTYD, LayerId::B_CRTYD].into_iter().filter(|&s| drawn(s)).collect();
    if sides.is_empty() {
        if !f.pads.is_empty() && !f.attrs.allow_missing_courtyard {
            let side = if is_back(f) { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
            out.push(Finding::new(FootprintDefect::MissingCourtyard, f.pos, Some(side)));
        }
        return;
    }
    for side in sides {
        let graphics = f.board_graphics().filter(|(_, g)| g.layer == side).map(|(i, _)| i);
        let at = match outline(f, side) {
            Err(open_end) => Some(open_end),
            Ok(rings) => rings.iter().find_map(|r| self_crossing(r)),
        };
        if let Some(pos) = at {
            out.push(
                Finding::new(FootprintDefect::MalformedCourtyard, pos, Some(side)).graphics(graphics),
            );
        }
    }
}

fn meets(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= COURTYARD_CHAIN_NM && (a.y - b.y).abs() <= COURTYARD_CHAIN_NM
}

/// The closed rings of the courtyard on `side`, or the end of a line or arc where one stays open.
fn outline(f: &Footprint, side: LayerId) -> Result<Vec<Vec<Point>>, Point> {
    let mut rings = Vec::new();
    let mut pieces: Vec<Vec<Point>> = Vec::new();
    for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == side) {
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => pieces.push(vec![*a, *b]),
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                pieces.push(ticad_model::geom::arc_points(*start, *mid, *end, COURTYARD_CHAIN_NM as f64 / 4.0));
            }
            // Rectangles and circles are closed and cannot cross themselves.
            GraphicGeom::Simple(Shape::Rect { .. } | Shape::Circle { .. }) => {}
            GraphicGeom::Poly(pts) => rings.push(pts.clone()),
            GraphicGeom::Text { .. } => {}
        }
    }
    // A stray piece shorter than the tolerance joins nothing and bounds nothing.
    pieces.retain(|p| p.len() > 2 || !meets(p[0], p[p.len() - 1]));
    // The first end that meets no other marks an open outline.
    let ends: Vec<Point> = pieces
        .iter()
        .filter(|p| !meets(p[0], p[p.len() - 1]))
        .flat_map(|p| [p[0], p[p.len() - 1]])
        .collect();
    let lone = |&(i, e): &(usize, &Point)| !ends.iter().enumerate().any(|(j, &o)| i != j && meets(*e, o));
    let free = ends.iter().enumerate().filter(lone).map(|(_, &e)| e).min();
    while let Some(mut ring) = pieces.pop() {
        loop {
            let (start, end) = (ring[0], ring[ring.len() - 1]);
            if ring.len() > 2 && meets(start, end) {
                ring.pop();
                rings.push(ring);
                break;
            }
            // The nearest free end continues the outline.
            let next = pieces
                .iter()
                .enumerate()
                .flat_map(|(i, p)| [(i, false, p[0]), (i, true, p[p.len() - 1])])
                .filter(|&(_, _, q)| meets(end, q))
                .min_by_key(|&(i, _, q)| ((q.x - end.x).pow(2) + (q.y - end.y).pow(2), i));
            let Some((i, reverse, _)) = next else { return Err(free.unwrap_or(end)) };
            let mut p = pieces.swap_remove(i);
            if reverse {
                p.reverse();
            }
            ring.extend(p.into_iter().skip(1));
        }
    }
    Ok(rings)
}

/// Where two edges of a ring properly cross, away from their ends (overshoot at a joint within
/// the chaining tolerance is not a crossing).
fn self_crossing(ring: &[Point]) -> Option<Point> {
    let n = ring.len();
    let side = |a: Point, b: Point, c: Point| {
        ((b.x - a.x) as i128 * (c.y - a.y) as i128 - (b.y - a.y) as i128 * (c.x - a.x) as i128).signum()
    };
    let edge = |i: usize| (ring[i], ring[(i + 1) % n]);
    let mut order: Vec<usize> = (0..n).collect();
    let min_x = |i: usize| edge(i).0.x.min(edge(i).1.x);
    order.sort_by_key(|&i| (min_x(i), i));
    for (k, &i) in order.iter().enumerate() {
        let (a, b) = edge(i);
        for &j in &order[k + 1..] {
            if min_x(j) > a.x.max(b.x) {
                break;
            }
            let (c, d) = edge(j);
            if side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0 {
                let (r, s) = ((b.x - a.x, b.y - a.y), (d.x - c.x, d.y - c.y));
                let cross = |u: (i64, i64), v: (i64, i64)| u.0 as f64 * v.1 as f64 - u.1 as f64 * v.0 as f64;
                let t = cross((c.x - a.x, c.y - a.y), s) / cross(r, s);
                let at = Point::new(a.x + (r.0 as f64 * t).round() as i64, a.y + (r.1 as f64 * t).round() as i64);
                if !(meets(at, a) || meets(at, b) || meets(at, c) || meets(at, d)) {
                    return Some(at);
                }
            }
        }
    }
    None
}

fn shorting_pads(b: &Board, f: &Footprint, pads: &[PadGeom], out: &mut Vec<Finding>) {
    // Sweep by left edge, so only pads whose bounds meet are compared.
    // Aperture pads and non-plated holes are not copper of a pin.
    let mut order: Vec<usize> =
        (0..pads.len()).filter(|&i| !matches!(f.pads[i].kind, PadKind::Aperture | PadKind::NpThruHole)).collect();
    order.sort_by_key(|&i| (pads[i].bbox.min.x, i));
    let mut pairs = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if pads[j].bbox.min.x > pads[i].bbox.max.x {
                break;
            }
            let (i, j) = (i.min(j), i.max(j));
            let (p, q) = (&f.pads[i], &f.pads[j]);
            // Pads of one number are one pin, and unnumbered pads are no pin at all.
            if !pads[i].bbox.intersects(&pads[j].bbox)
                || p.number == q.number
                || is_net_tie_pair(f, &p.number, &q.number)
                || joined_inside(f, &p.number, &q.number)
            {
                continue;
            }
            if let Some(layer) = first_overlapping_copper_layer(b, p, q) {
                pairs.push((i, j, layer));
            }
        }
    }
    pairs.sort_unstable();
    for (i, j, layer) in pairs {
        let (p, q) = (&f.pads[i], &f.pads[j]);
        let pos = Point::new((p.pos.x + q.pos.x) / 2, (p.pos.y + q.pos.y) / 2);
        out.push(Finding::new(FootprintDefect::ShortingPads, pos, Some(layer)).pads([i, j]));
    }
}

/// Whether a jumper group joins the two pads inside the part.
fn joined_inside(f: &Footprint, a: &str, b: &str) -> bool {
    f.jumper_groups.iter().any(|g| g.iter().any(|n| n == a) && g.iter().any(|n| n == b))
}

/// Copper drawn in the footprint that joins pads of different numbers outside a net tie.
fn shorting_graphics(f: &Footprint, pads: &[PadGeom], drawn: &BTreeMap<LayerId, Vec<Drawn>>, out: &mut Vec<Finding>) {
    for (&layer, graphics) in drawn.iter().filter(|(l, _)| l.is_copper()) {
        // Connected pieces of copper, each then tested against the pads.
        let mut piece: Vec<usize> = (0..graphics.len()).collect();
        for i in 0..graphics.len() {
            for j in (i + 1)..graphics.len() {
                if piece[i] != piece[j] && touches(&graphics[i].1, &graphics[i].2, &graphics[j].1, &graphics[j].2) {
                    let (from, to) = (piece[j], piece[i]);
                    piece.iter_mut().filter(|p| **p == from).for_each(|p| *p = to);
                }
            }
        }
        for id in piece.iter().copied().collect::<BTreeSet<_>>() {
            let members: Vec<&Drawn> =
                graphics.iter().zip(&piece).filter(|(_, p)| **p == id).map(|(g, _)| g).collect();
            let joined: Vec<usize> = (0..f.pads.len())
                .filter(|&i| {
                    let p = &f.pads[i];
                    p.kind != PadKind::Aperture
                        && !p.number.is_empty()
                        && p.layers.contains(layer)
                        && members.iter().any(|(_, prims, bbox)| touches(prims, bbox, &pads[i].prims, &pads[i].bbox))
                })
                .collect();
            let numbers: BTreeSet<&str> = joined.iter().map(|&i| f.pads[i].number.as_str()).collect();
            let tied = f.net_tie_groups.iter().any(|g| numbers.iter().all(|n| g.iter().any(|m| m == n)));
            if numbers.len() > 1 && !tied {
                let pos = f.pads[joined[0]].pos;
                out.push(
                    Finding::new(FootprintDefect::ShortingPads, pos, Some(layer))
                        .pads(joined)
                        .graphics(members.iter().map(|m| m.0)),
                );
            }
        }
    }
}

/// Drill size, missing holes and SMD pads on inner layers.
fn holes(f: &Footprint, run_as: RunAs, out: &mut Vec<Finding>) {
    for (i, p) in f.pads.iter().enumerate() {
        if run_as == RunAs::BoardDrc && padstack_defect(p).is_some() {
            continue;
        }
        let drilled = p.drill.as_ref().filter(|d| d.size.0 > 0 && d.size.1 > 0);
        if matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole) && drilled.is_none() {
            out.push(Finding::new(FootprintDefect::PadWithoutHole, p.pos, None).pads([i]));
        }
        // A non-plated hole may be as large as, or larger than, its pad.
        if let Some(d) = drilled.filter(|_| p.kind != PadKind::NpThruHole) {
            let bad = p.layers.iter().filter(|l| l.is_copper()).find_map(|l| {
                let (w, h, off) = match p.shape_on(l) {
                    PadShape::Custom { .. } => {
                        let r = bounds(&pad_prims(&p.on_layer(l)));
                        let side = r.width().max(r.height());
                        (side, side, Point::ZERO)
                    }
                    _ => (p.size_on(l).0, p.size_on(l).1, d.offset),
                };
                let over = 2 * off.x.abs() + d.size.0 > w + DRILL_SLACK || 2 * off.y.abs() + d.size.1 > h + DRILL_SLACK;
                over.then(|| (l, w.min(h)))
            });
            if let Some((layer, size)) = bad {
                let mut x = Finding::new(FootprintDefect::DrillLargerThanPad, p.pos, Some(layer)).pads([i]);
                x.required = Some(size);
                x.actual = Some(d.size.0.max(d.size.1));
                out.push(x);
            }
        }
        if matches!(p.kind, PadKind::Smd | PadKind::Connect) {
            let inner = p.layers.iter().find(|&l| l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU);
            if let Some(layer) = inner {
                out.push(Finding::new(FootprintDefect::SmdOnInnerLayer, p.pos, Some(layer)).pads([i]));
            }
        }
    }
}

/// SMD pads without a mask opening or paste. Either may come from another pad or a drawing on
/// that layer over the pad (paste windows of an exposed pad).
fn openings(f: &Footprint, pads: &[PadGeom], drawn: &BTreeMap<LayerId, Vec<Drawn>>, out: &mut Vec<Finding>) {
    let sides = [
        (LayerId::F_CU, LayerId::F_MASK, LayerId::F_PASTE),
        (LayerId::B_CU, LayerId::B_MASK, LayerId::B_PASTE),
    ];
    let on = |own: SideSetting, from_fp: SideSetting, front: bool| {
        let pick = |s: SideSetting| if front { s.front } else { s.back };
        pick(own).or(pick(from_fp)).unwrap_or(true)
    };
    for (i, p) in f.pads.iter().enumerate() {
        if p.kind != PadKind::Smd || f.net_tie_groups.iter().flatten().any(|n| *n == p.number && !n.is_empty()) {
            continue;
        }
        for (copper, mask, paste) in sides {
            if !p.layers.contains(copper) {
                continue;
            }
            let own_side = copper == f.layer;
            // A thermal land on the far side of the board is left covered and unpasted.
            let drilled = || f.pads.iter().any(|q| q.drill.is_some() && !p.number.is_empty() && q.number == p.number);
            if !own_side && (p.fab_property == FabProperty::Heatsink || drilled()) {
                continue;
            }
            let covered = |layer: LayerId| {
                f.pads.iter().enumerate().any(|(j, q)| {
                    j != i && q.layers.contains(layer) && touches(&pads[i].prims, &pads[i].bbox, &pads[j].prims, &pads[j].bbox)
                }) || drawn
                    .get(&layer)
                    .is_some_and(|d| d.iter().any(|(_, prims, bbox)| touches(&pads[i].prims, &pads[i].bbox, prims, bbox)))
            };
            let front = copper == LayerId::F_CU;
            if !(p.layers.contains(mask) && on(p.mask_paste.mask_on, f.mask_paste.mask_on, front) || covered(mask)) {
                out.push(Finding::new(FootprintDefect::MissingMask, p.pos, Some(mask)).pads([i]));
            }
            // Parts that are not on the bill of materials, fiducials and test points are not
            // soldered.
            let soldered = own_side
                && !f.attrs.exclude_from_bom
                && !matches!(
                    p.fab_property,
                    FabProperty::GlobalFiducial | FabProperty::LocalFiducial | FabProperty::TestPoint
                );
            if soldered && !(p.layers.contains(paste) && on(p.mask_paste.paste_on, f.mask_paste.paste_on, front) || covered(paste))
            {
                out.push(Finding::new(FootprintDefect::MissingPaste, p.pos, Some(paste)).pads([i]));
            }
        }
    }
}

/// Silkscreen that the solder mask would clip: over a pad's opening or a drawn opening.
fn silk(f: &Footprint, pads: &[PadGeom], by_layer: &BTreeMap<LayerId, Vec<Drawn>>, out: &mut Vec<Finding>) {
    for (silk, mask) in [(LayerId::F_SILKS, LayerId::F_MASK), (LayerId::B_SILKS, LayerId::B_MASK)] {
        let of = |l: LayerId| by_layer.get(&l).map_or(&[][..], Vec::as_slice);
        let (lines, drawn) = (of(silk), of(mask));
        for (i, prims, bbox) in lines {
            // One marker per drawing: the first opening it crosses.
            let pad = (0..f.pads.len())
                .find(|&j| f.pads[j].layers.contains(mask) && clips(prims, bbox, &pads[j].prims, &pads[j].bbox));
            if let Some(j) = pad {
                out.push(Finding::new(FootprintDefect::SilkOverPad, f.pads[j].pos, Some(silk)).pads([j]).graphics([*i]));
            } else if let Some((k, _, r)) = drawn.iter().find(|(_, q, r)| clips(prims, bbox, q, r)) {
                let pos = Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2);
                out.push(Finding::new(FootprintDefect::SilkOverPad, pos, Some(silk)).graphics([*i, *k]));
            }
        }
    }
}

/// Net-tie groups that name a missing pad, hold fewer than two pads or share a pad.
fn net_ties(f: &Footprint, out: &mut Vec<Finding>) {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for group in &f.net_tie_groups {
        let names: BTreeSet<&str> = group.iter().map(String::as_str).filter(|n| !n.is_empty()).collect();
        if names.is_empty() {
            continue;
        }
        let members: Vec<usize> = (0..f.pads.len()).filter(|&i| names.contains(f.pads[i].number.as_str())).collect();
        let unknown = names.iter().any(|n| !f.pads.iter().any(|p| p.number == *n));
        let shared = names.iter().any(|n| seen.contains(n));
        if unknown || shared || names.len() < 2 {
            let pos = members.first().map_or(f.pos, |&i| f.pads[i].pos);
            out.push(Finding::new(FootprintDefect::InvalidNetTie, pos, Some(f.layer)).pads(members));
        }
        seen.extend(names);
    }
}

fn attributes(b: &Board, f: &Footprint, out: &mut Vec<Finding>) {
    if f.attrs.mount != MountType::Other && expected_mount_type(b, f).is_some_and(|m| m != f.attrs.mount) {
        out.push(Finding::new(FootprintDefect::AttributeMismatch, f.pos, None));
    }
}
