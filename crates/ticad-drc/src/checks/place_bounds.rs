//! Placement against the board outline, its cut-outs and the rule areas (REQ_BRD_207,
//! REQ_BRD_208, REQ_BRD_209, ARCH_DRC_005, ARCH_MODEL_004).
//!
//! Four checks on the footprint of each component, all on the same shape: its courtyard on its own
//! side, or when it has no closed courtyard its closed outline on the fabrication layer, or when
//! it has neither the polygons of its pads (a bare point at its position when it has no pads).
//! Every test is exact on the polygon vertices (integer nanometres), not on a bounding box.
//!
//! * `component_outside_board` (REQ_BRD_207): the shape is not wholly inside one board body's
//!   outer contour. Touching the outline is inside. A component with the user property
//!   `Allow_Overhang` set to `yes`, `true` or `1` (an edge connector) is exempt from this check
//!   only; the other three still apply to it.
//! * `component_over_cutout` (REQ_BRD_208): the shape overlaps the interior of an internal
//!   cut-out of a board body. Touching the cut-out's edge is not overlapping.
//! * `component_in_keepout` (REQ_BRD_209): the shape overlaps the interior of a rule area that
//!   forbids footprints and covers the component's side (stage 1 rule-area semantics: a rule area
//!   applies to the layers it lists, and the component's side is its own copper layer).
//! * `component_outside_keepin` (REQ_BRD_209): some placement keep-in area covers the component's
//!   side, and the shape is not wholly inside any one of them.
//!
//! The rule areas are the board's and those of the other footprints; a footprint's own areas
//! never apply to it, and neither do the keep-outs of its alternates (REQ_BRD_200). A component whose shape does not meet the scope is not examined.

use ticad_geom::par::{one_task, Cancelled};
use ticad_geom::prim::P;
use ticad_geom::ItemRef;
use ticad_model::area::{interior_overlaps, within, KeepIn, RuleArea};
use ticad_model::geom::pad_polygon;
use ticad_model::{Board, Footprint, LayerId, Nm, Point, Rect};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::variant_filter::alternates;
use crate::{fan_vecs, Violation};

/// Arc flattening error of pad shapes, nm.
const ARC_ERR: f64 = 10_000.0;

/// The user property that exempts a component from the outline check.
pub const OVERHANG_PROPERTY: &str = "Allow_Overhang";

/// Whether footprint `f` is flagged as allowed to overhang the board outline.
pub fn overhang_allowed(f: &Footprint) -> bool {
    f.prop(OVERHANG_PROPERTY).is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "1"))
}

/// A component's shape: the rings tested, and their box.
pub(crate) struct Shape {
    pub(crate) rings: Vec<Vec<Point>>,
    pub(crate) rect: Rect,
    /// What the rings are, for the message: `courtyard`, `fabrication outline` or `pads' bounds`.
    pub(crate) basis: &'static str,
}

pub(crate) fn shape_of(f: &Footprint) -> Option<Shape> {
    let (crtyd, fab) = if f.layer == LayerId::B_CU { (LayerId::B_CRTYD, LayerId::B_FAB) } else { (LayerId::F_CRTYD, LayerId::F_FAB) };
    let closed = |side: LayerId| f.courtyard(side).map(|p| p.rings).filter(|r| !r.is_empty());
    let (rings, basis) = if let Some(r) = closed(crtyd) {
        (r, "courtyard")
    } else if let Some(r) = closed(fab) {
        (r, "fabrication outline")
    } else {
        let pads: Vec<Vec<Point>> = f.pads.iter().map(|p| pad_polygon(p, ARC_ERR)).filter(|p| !p.is_empty()).collect();
        (if pads.is_empty() { vec![vec![f.pos]] } else { pads }, "pads' bounds")
    };
    let mut rect = Rect::EMPTY;
    for p in rings.iter().flatten() {
        rect.add_point(*p);
    }
    (!rect.is_empty()).then_some(Shape { rings, rect, basis })
}

/// The shapes of the footprints that meet `scope`, by footprint index.
fn shapes(board: &Board, scope: Region) -> Vec<(usize, Shape)> {
    board
        .footprints
        .iter()
        .enumerate()
        .filter_map(|(i, f)| shape_of(f).map(|s| (i, s)))
        .filter(|(_, s)| scope.is_none_or(|r| s.rect.intersects(&r)))
        .collect()
}

pub(crate) fn violation(board: &Board, kind: &'static str, rule: String, fi: usize) -> Violation {
    let f = board.footprints.nth(fi).expect("footprint index");
    Violation::new(board, kind, rule, vec![ItemRef::Footprint(fi as u32)], f.pos, Some(f.layer), None, None)
}

fn to_point(p: &P) -> Point {
    Point::new(p.x.round() as Nm, p.y.round() as Nm)
}

/// The board bodies: each outer contour and its cut-outs, as integer rings.
fn bodies(board: &Board) -> Vec<(Vec<Point>, Vec<Vec<Point>>)> {
    ticad_geom::contour::chain(board)
        .bodies
        .iter()
        .map(|b| (b.outer.iter().map(to_point).collect(), b.holes.iter().map(|h| h.iter().map(to_point).collect()).collect()))
        .collect()
}

/// Flags components that are not wholly inside the board outline (REQ_BRD_207).
pub struct OutsideBoardCheck;

impl Check for OutsideBoardCheck {
    fn id(&self) -> &'static str {
        "component_outside_board"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || outside_board(ctx.board, scope))
    }
}

/// Flags components that overlap a cut-out (REQ_BRD_208).
pub struct OverCutoutCheck;

impl Check for OverCutoutCheck {
    fn id(&self) -> &'static str {
        "component_over_cutout"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || over_cutout(ctx.board, scope))
    }
}

/// Flags components that overlap a rule area forbidding footprints (REQ_BRD_209).
pub struct InKeepoutCheck;

impl Check for InKeepoutCheck {
    fn id(&self) -> &'static str {
        "component_in_keepout"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || in_keepout(ctx.board, scope))
    }
}

/// Flags components outside the placement keep-in areas that apply to them (REQ_BRD_209).
pub struct OutsideKeepinCheck;

impl Check for OutsideKeepinCheck {
    fn id(&self) -> &'static str {
        "component_outside_keepin"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || outside_keepin(ctx.board, scope))
    }
}

/// Registers the four placement bound checks.
pub fn register(reg: &mut Registry) {
    reg.register(OutsideBoardCheck);
    reg.register(OverCutoutCheck);
    reg.register(InKeepoutCheck);
    reg.register(OutsideKeepinCheck);
}

/// The components not wholly inside one board body's outer contour. A board with no closed
/// outline has nothing to be outside of (the `invalid_outline` check reports that).
pub fn outside_board(board: &Board, scope: Region) -> Vec<Violation> {
    let bodies = bodies(board);
    if bodies.is_empty() {
        return Vec::new();
    }
    fan_vecs(&shapes(board, scope), |(i, s)| {
        let Some(f) = board.footprints.nth(*i) else { return Vec::new() };
        if overhang_allowed(f) {
            return Vec::new();
        }
        let inside = bodies.iter().any(|(outer, _)| s.rings.iter().all(|r| within(std::slice::from_ref(outer), r)));
        if inside {
            Vec::new()
        } else {
            vec![violation(board, "component_outside_board", "component outside the board outline".into(), *i)]
        }
    })
}

/// The components that overlap the interior of an internal cut-out.
pub fn over_cutout(board: &Board, scope: Region) -> Vec<Violation> {
    let holes: Vec<Vec<Point>> = bodies(board).into_iter().flat_map(|(_, h)| h).collect();
    if holes.is_empty() {
        return Vec::new();
    }
    fan_vecs(&shapes(board, scope), |(i, s)| {
        let over = holes.iter().any(|h| s.rings.iter().any(|r| interior_overlaps(std::slice::from_ref(h), r)));
        if over {
            vec![violation(board, "component_over_cutout", "component overlaps a board cut-out".into(), *i)]
        } else {
            Vec::new()
        }
    })
}

/// A rule area and the footprint it belongs to (`None` for a board rule area).
struct Area {
    area: RuleArea,
    owner: Option<usize>,
}

fn rule_areas(board: &Board) -> Vec<Area> {
    let mut out: Vec<Area> = board.zones.iter().filter_map(RuleArea::from_zone).map(|area| Area { area, owner: None }).collect();
    for (i, f) in board.footprints.iter().enumerate() {
        out.extend(f.zones.iter().filter_map(|z| RuleArea::from_zone(&f.zone_on_board(z))).map(|area| Area { area, owner: Some(i) }));
    }
    out
}

fn label(a: &RuleArea) -> String {
    if a.name.is_empty() {
        a.uuid.clone()
    } else {
        format!("'{}'", a.name)
    }
}

/// The components that overlap the interior of a rule area that forbids footprints on their side:
/// one violation per component and area.
pub fn in_keepout(board: &Board, scope: Region) -> Vec<Violation> {
    let areas: Vec<Area> = rule_areas(board).into_iter().filter(|a| a.area.forbids.footprint).collect();
    if areas.is_empty() {
        return Vec::new();
    }
    fan_vecs(&shapes(board, scope), |(i, s)| {
        let Some(f) = board.footprints.nth(*i) else { return Vec::new() };
        areas
            .iter()
            .filter(|a| a.owner != Some(*i) && a.area.layers.contains(f.layer))
            .filter(|a| !a.owner.is_some_and(|o| alternates(board, o, *i)))
            .filter(|a| s.rings.iter().any(|r| interior_overlaps(&a.area.outline, r)))
            .map(|a| violation(board, "component_in_keepout", format!("component ({}) in keep-out {}", s.basis, label(&a.area)), *i))
            .collect()
    })
}

/// The components that are not wholly inside any one of the placement keep-in areas that cover
/// their side, when there is such an area.
pub fn outside_keepin(board: &Board, scope: Region) -> Vec<Violation> {
    let areas: Vec<Area> = rule_areas(board).into_iter().filter(|a| a.area.keep_in == Some(KeepIn::Placement)).collect();
    if areas.is_empty() {
        return Vec::new();
    }
    fan_vecs(&shapes(board, scope), |(i, s)| {
        let Some(f) = board.footprints.nth(*i) else { return Vec::new() };
        let applying: Vec<&Area> = areas.iter().filter(|a| a.owner != Some(*i) && a.area.layers.contains(f.layer)).collect();
        let Some(first) = applying.first() else { return Vec::new() };
        if applying.iter().any(|a| s.rings.iter().all(|r| within(&a.area.outline, r))) {
            Vec::new()
        } else {
            vec![violation(board, "component_outside_keepin", format!("component ({}) outside placement keep-in {}", s.basis, label(&first.area)), *i)]
        }
    })
}
