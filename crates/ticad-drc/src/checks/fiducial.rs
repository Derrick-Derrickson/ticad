//! Fiducial presence and clearance checks (T3.034, REQ_RUL_093, REQ_RUL_094, ARCH_DRC_005).
//!
//! Fiducials and tooling holes are found by their attributes, never by footprint name:
//!
//! - a fiducial is a pad whose fabrication property is `GlobalFiducial` or `LocalFiducial`
//!   (KiCad's `pad_prop_fiducial_glob` / `pad_prop_fiducial_loc`), on the side of its copper;
//! - a tooling hole is a non-plated hole of a footprint whose [`MECH_FIELD`] field is `tooling`
//!   (the field `place.tooling_hole` sets).
//!
//! The assembly rules are custom rules of three kinds:
//!
//! - `fiducial_count` (`min`, a count). A rule with no scope condition is the global
//!   requirement: each assembled side needs at least `min` global fiducials (a `(layer)` clause
//!   limits it to one side). A rule whose scope selects components asks for at least `min` local
//!   fiducials for each of them: local fiducial pads on the component's side within
//!   [`LOCAL_REACH`] of its body box (its own pads included). A side is assembled when a
//!   component on it is not `board_only` and has a pad that is neither a fiducial nor a tooling
//!   hole.
//! - `fiducial_clearance` (`min`, a length): copper, mask openings and silkscreen on the
//!   fiducial's side must keep this distance from the fiducial pad.
//! - `tooling_hole_clearance` (`min`, a length): any object (copper on any layer, a component
//!   body, silkscreen) must keep this distance from the tooling hole.
//!
//! Clearance rules are looked up for each fiducial or tooling hole (the last matching rule), so a
//! scope can set a larger value for some of them. Severity `ignore` lifts a rule.

use ticad_geom::index::{graphic_prims, pad_prims, text_prims};
use ticad_geom::par::Cancelled;
use ticad_geom::prim::{gap, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::pad::FabProperty;
use ticad_model::{Board, Footprint, LayerId, Nm, Pad, PadKind, Point, Rect};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;
use ticad_rules::{courtyard_prims, Rule, RuleKind, Severity, Side};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::checks::mask::polys_to_prims;
use crate::{Violation, DRC_EPSILON};

/// The footprint field that marks a mechanical part; `tooling` marks a tooling hole.
pub const MECH_FIELD: &str = "ticad_mech";
/// How far from a component's body box its local fiducials may be.
pub const LOCAL_REACH: Nm = 10_000_000;

const COUNT: &str = "fiducial_count";
const FID_CLEARANCE: &str = "fiducial_clearance";
const TOOL_CLEARANCE: &str = "tooling_hole_clearance";

/// Flags assembled sides with too few global fiducials, and components with too few local ones.
pub struct FiducialCountCheck;
/// Flags copper, mask openings and silkscreen too close to a fiducial.
pub struct FiducialClearanceCheck;
/// Flags any object too close to a tooling hole.
pub struct ToolingHoleClearanceCheck;

macro_rules! board_check {
    ($t:ty, $id:literal, $f:ident) => {
        impl Check for $t {
            fn id(&self) -> &'static str {
                $id
            }

            fn unit(&self) -> Unit {
                Unit::Board
            }

            fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
                self.run_in(ctx, scope).expect("no cancellation")
            }

            fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
                Ok($f(ctx, scope))
            }
        }
    };
}

board_check!(FiducialCountCheck, "fiducial_count", count_in);
board_check!(FiducialClearanceCheck, "fiducial_clearance", fiducial_clearance_in);
board_check!(ToolingHoleClearanceCheck, "tooling_hole_clearance", tooling_clearance_in);

/// Registers the fiducial checks.
pub fn register(reg: &mut Registry) {
    reg.register(FiducialCountCheck);
    reg.register(FiducialClearanceCheck);
    reg.register(ToolingHoleClearanceCheck);
}

const SIDES: [(Side, LayerId, &str); 2] = [(Side::Top, LayerId::F_CU, "top"), (Side::Bottom, LayerId::B_CU, "bottom")];

fn is_fiducial(p: &Pad) -> bool {
    matches!(p.fab_property, FabProperty::GlobalFiducial | FabProperty::LocalFiducial)
}

fn is_tooling(f: &Footprint) -> bool {
    f.prop(MECH_FIELD).is_some_and(|v| v.trim().eq_ignore_ascii_case("tooling"))
}

fn on_side(p: &Pad, cu: LayerId) -> bool {
    p.layers.contains(cu)
}

fn side_of(f: &Footprint) -> (Side, LayerId, &'static str) {
    if f.layer == LayerId::B_CU { SIDES[1] } else { SIDES[0] }
}

fn kind(k: &str) -> RuleKind {
    RuleKind::Other(k.to_owned())
}

/// The resolver, when the board's rule text holds a rule of one of `kinds` (the rules are the
/// board's custom rules, see `Resolver::new`).
fn resolver(b: &Board, kinds: &[&str]) -> Option<Resolver> {
    if !kinds.iter().any(|k| b.custom_rules.contains(k)) {
        return None;
    }
    let r = Resolver::new(b);
    r.custom.iter().any(|x| x.enabled && kinds.iter().any(|k| x.kind == kind(k))).then_some(r)
}

/// Whether a side is assembled: a component on it is not `board_only` and has a pad that is
/// neither a fiducial nor a tooling hole.
fn assembled(b: &Board, side: Side) -> bool {
    b.footprints.iter().any(|f| {
        side_of(f).0 == side && !f.attrs.board_only && !is_tooling(f) && f.pads.iter().any(|p| !is_fiducial(p))
    })
}

/// The last matching rule of `k` for `it` that sets a minimum, with that minimum
/// (`Resolver::item_limits_rule` names the rule; its condition is read from the rule itself).
fn winner<'a>(res: &'a Resolver, b: &Board, k: &RuleKind, it: Subject, layer: Option<LayerId>) -> Option<(&'a Rule, Nm)> {
    let (min, _, name, _) = res.item_limits_rule(b, k, it, layer);
    let name = name?;
    let rule = res.custom.iter().rev().find(|r| &r.kind == k && r.name == name)?;
    Some((rule, min?))
}

fn pad_subject<'a>(fi: usize, pi: usize, p: &Pad, prims: &'a [Prim]) -> Subject<'a> {
    Subject { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, net: p.net, prims }
}

fn body(f: &Footprint, crtyd: LayerId) -> Vec<Prim> {
    let c = courtyard_prims(f, crtyd);
    if !c.is_empty() {
        return c;
    }
    let pads: Vec<Prim> = f.pads.iter().flat_map(pad_prims).collect();
    match prims_box(&pads) {
        Some(r) => vec![rect_prim(r)],
        None => {
            let o = P::from(f.pos);
            vec![Prim::Cap { a: o, b: o, r: 0.0 }]
        }
    }
}

fn rect_prim(r: Rect) -> Prim {
    Prim::Poly {
        pts: [(r.min.x, r.min.y), (r.max.x, r.min.y), (r.max.x, r.max.y), (r.min.x, r.max.y)]
            .into_iter()
            .map(|(x, y)| P::from(Point::new(x, y)))
            .collect(),
    }
}

fn prims_box(prims: &[Prim]) -> Option<Rect> {
    prims.iter().map(Prim::bbox).reduce(|a, b| a.union(&b))
}

fn min_gap(a: &[Prim], b: &[Prim]) -> f64 {
    let mut d = f64::INFINITY;
    for p in a {
        for q in b {
            d = d.min(gap(p, q));
        }
    }
    d
}

fn mm(n: Nm) -> String {
    let t = format!("{:.3}", n as f64 / 1e6);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

// ---------------------------------------------------------------- count

fn count_in(ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
    let b = ctx.board;
    let Some(res) = resolver(b, &[COUNT]) else { return Vec::new() };
    let k = kind(COUNT);
    let mut out = Vec::new();
    // Global: the last enabled unscoped rule for each assembled side.
    if scope.is_none() {
        for (side, cu, word) in SIDES {
            let rule = res.custom.iter().rev().find_map(|r| {
                let v = r.value_on(&k, Some(cu), b)?;
                (r.enabled && r.condition.is_none()).then_some((r, v.min?))
            });
            let Some((rule, need)) = rule else { continue };
            if rule.severity == Severity::Ignore || need <= 0 || !assembled(b, side) {
                continue;
            }
            let fids: Vec<(usize, usize)> = b
                .footprints
                .iter()
                .enumerate()
                .flat_map(|(fi, f)| f.pads.iter().enumerate().map(move |(pi, p)| (fi, pi, p)))
                .filter(|(_, _, p)| p.fab_property == FabProperty::GlobalFiducial && on_side(p, cu))
                .map(|(fi, pi, _)| (fi, pi))
                .collect();
            if (fids.len() as Nm) < need {
                let text = format!("The {word} side has {} global fiducials; rule '{}' requires at least {need}", fids.len(), rule.name);
                let items = fids.iter().map(|&(fp, pad)| ItemRef::Pad { fp: fp as u32, pad: pad as u32 }).collect();
                out.push(Violation::new(b, "fiducial_count", text, items, Point::ZERO, Some(cu), Some(need), Some(fids.len() as Nm)).with_severity(rule.severity));
            }
        }
    }
    // Local: the components a scoped rule selects.
    let locals: Vec<(Side, Point, &Pad)> = b
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().map(move |p| (f, p)))
        .filter(|(_, p)| p.fab_property == FabProperty::LocalFiducial)
        .flat_map(|(_, p)| SIDES.iter().filter(move |(_, cu, _)| on_side(p, *cu)).map(move |(s, _, _)| (*s, p.pos, p)))
        .collect();
    for (fi, f) in b.footprints.iter().enumerate() {
        if f.reference.is_empty() || f.pads.is_empty() || f.pads.iter().all(is_fiducial) {
            continue;
        }
        let (side, cu, _) = side_of(f);
        let crtyd = if side == Side::Bottom { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
        let prims = body(f, crtyd);
        let Some(bx) = prims_box(&prims) else { continue };
        if scope.is_some_and(|r| !r.intersects(&bx)) {
            continue;
        }
        let subject = Subject { item: ItemRef::Pad { fp: fi as u32, pad: 0 }, net: f.pads[0].net, prims: &prims };
        let Some((rule, need)) = winner(&res, b, &k, subject, Some(cu)) else { continue };
        if rule.condition.is_none() || rule.severity == Severity::Ignore || need <= 0 {
            continue;
        }
        let reach = bx.inflate(LOCAL_REACH);
        let have = locals.iter().filter(|(s, at, _)| *s == side && reach.contains(*at)).count();
        if (have as Nm) < need {
            let text = format!("{} has {have} local fiducials; rule '{}' requires at least {need}", f.reference, rule.name);
            let mut v = Violation::new(b, "fiducial_count", text, Vec::new(), f.pos, Some(cu), Some(need), Some(have as Nm)).with_severity(rule.severity);
            v.item_uuids = vec![f.uuid.clone()];
            out.push(v);
        }
    }
    out
}

// ---------------------------------------------------------------- clearance

/// An object near a fiducial or tooling hole: what it is, its item (or uuid), and its shapes or
/// its distance when the copper index measured it.
struct Other {
    what: &'static str,
    item: Option<ItemRef>,
    uuid: String,
    prims: Vec<Prim>,
    dist: Option<f64>,
}

/// The fiducial or tooling hole a clearance is checked around, and the rule that sets it.
struct Around<'a> {
    kind: &'static str,
    subject: String,
    own: ItemRef,
    at: Point,
    layer: Option<LayerId>,
    rule: &'a str,
    need: Nm,
    severity: Severity,
}

fn report(b: &Board, a: &Around, o: &Other, d: f64) -> Violation {
    let text = format!("{} is {} mm from {}; rule '{}' requires {} mm", o.what, mm(d.round() as Nm), a.subject, a.rule, mm(a.need));
    let mut items = vec![a.own];
    items.extend(o.item);
    let mut v = Violation::new(b, a.kind, text, items, a.at, a.layer, Some(a.need), Some(d.round() as Nm)).with_severity(a.severity);
    if o.item.is_none() {
        v.item_uuids.push(o.uuid.clone());
    }
    v
}

/// Copper items within `reach` of `prims` on `layer`, except `skip`.
fn copper_near(ctx: &Ctx<'_>, prims: &[Prim], layer: LayerId, reach: &Rect, skip: impl Fn(ItemRef) -> bool) -> Vec<Other> {
    let mut out = Vec::new();
    for j in ctx.index.query_items(layer, reach) {
        let it = &ctx.index.items[j as usize];
        if skip(it.item) {
            continue;
        }
        let d = ctx.index.gap_prims_item(prims, layer, j, reach.width() as f64);
        if d.is_finite() {
            let what = match it.item {
                ItemRef::Track(_) => "track",
                ItemRef::Via(_) => "via",
                ItemRef::Pad { .. } => "pad",
                ItemRef::ZoneFill { .. } => "zone",
                _ => "copper",
            };
            out.push(Other { what, item: Some(it.item), uuid: String::new(), prims: Vec::new(), dist: Some(d) });
        }
    }
    out
}

fn distance_to(own: &[Prim], o: &Other) -> f64 {
    o.dist.unwrap_or_else(|| min_gap(own, &o.prims))
}

/// Silkscreen on `silk` near `reach`: board graphics and texts, footprint graphics.
fn silk_near(b: &Board, silk: LayerId, reach: &Rect) -> Vec<Other> {
    let mut out = Vec::new();
    for g in b.graphics.iter().filter(|g| g.layer == silk) {
        let prims = graphic_prims(&resolved_graphic(b, None, g));
        if prims_box(&prims).is_some_and(|r| r.intersects(reach)) {
            out.push(Other { what: "silkscreen", item: None, uuid: g.uuid.clone(), prims, dist: None });
        }
    }
    for t in b.texts.iter().filter(|t| t.layer == silk) {
        let prims = text_prims(&resolved_text(b, None, t));
        if prims_box(&prims).is_some_and(|r| r.intersects(reach)) {
            out.push(Other { what: "silkscreen", item: None, uuid: t.uuid.clone(), prims, dist: None });
        }
    }
    for f in b.footprints.iter() {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == silk) {
            let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
            if prims_box(&prims).is_some_and(|r| r.intersects(reach)) {
                out.push(Other { what: "silkscreen", item: None, uuid: g.uuid.clone(), prims, dist: None });
            }
        }
    }
    out
}

fn fiducial_clearance_in(ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
    let b = ctx.board;
    let Some(res) = resolver(b, &[FID_CLEARANCE]) else { return Vec::new() };
    let k = kind(FID_CLEARANCE);
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate().filter(|(_, p)| is_fiducial(p)) {
            let own = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            let prims = pad_prims(p);
            let Some(bx) = prims_box(&prims) else { continue };
            for (side, cu, _) in SIDES.into_iter().filter(|(_, cu, _)| on_side(p, *cu)) {
                let Some((rule, need)) = winner(&res, b, &k, pad_subject(fi, pi, p, &prims), Some(cu)) else { continue };
                if need <= 0 || rule.severity == Severity::Ignore {
                    continue;
                }
                let reach = bx.inflate(need);
                if scope.is_some_and(|r| !r.intersects(&reach)) {
                    continue;
                }
                let around = Around {
                    kind: "fiducial_clearance",
                    subject: format!("fiducial {}", f.reference),
                    own,
                    at: p.pos,
                    layer: Some(cu),
                    rule: &rule.name,
                    need,
                    severity: rule.severity,
                };
                let mut near = copper_near(ctx, &prims, cu, &reach, |it| it == own);
                // Mask openings of the other pads on this side.
                for (fj, g) in b.footprints.iter().enumerate() {
                    for (pj, q) in g.pads.iter().enumerate() {
                        let item = ItemRef::Pad { fp: fj as u32, pad: pj as u32 };
                        if item == own || !prims_box(&pad_prims(q)).is_some_and(|r| r.intersects(&reach.inflate(1_000_000))) {
                            continue;
                        }
                        let op = polys_to_prims(&res.mask_opening(b, item, side));
                        if !op.is_empty() {
                            near.push(Other { what: "mask opening", item: Some(item), uuid: String::new(), prims: op, dist: None });
                        }
                    }
                }
                let silk = if side == Side::Bottom { LayerId::B_SILKS } else { LayerId::F_SILKS };
                near.extend(silk_near(b, silk, &reach));
                for o in &near {
                    let d = distance_to(&prims, o);
                    if d + DRC_EPSILON < need as f64 {
                        out.push(report(b, &around, o, d));
                    }
                }
            }
        }
    }
    out
}

fn tooling_clearance_in(ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
    let b = ctx.board;
    let Some(res) = resolver(b, &[TOOL_CLEARANCE]) else { return Vec::new() };
    let k = kind(TOOL_CLEARANCE);
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate().filter(|(_, f)| is_tooling(f)) {
        for (pi, p) in f.pads.iter().enumerate().filter(|(_, p)| p.kind == PadKind::NpThruHole) {
            let own = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            let prims = pad_prims(p);
            let Some(bx) = prims_box(&prims) else { continue };
            let Some((rule, need)) = winner(&res, b, &k, pad_subject(fi, pi, p, &prims), None) else { continue };
            if need <= 0 || rule.severity == Severity::Ignore {
                continue;
            }
            let reach = bx.inflate(need);
            if scope.is_some_and(|r| !r.intersects(&reach)) {
                continue;
            }
            let around = Around {
                kind: "tooling_hole_clearance",
                subject: format!("tooling hole {}", f.reference),
                own,
                at: p.pos,
                layer: None,
                rule: &rule.name,
                need,
                severity: rule.severity,
            };
            let mut near = Vec::new();
            for cu in b.copper_layers().iter() {
                near.extend(copper_near(ctx, &prims, cu, &reach, |it| matches!(it, ItemRef::Pad { fp, .. } if fp == fi as u32)));
            }
            // Component bodies.
            for (fj, g) in b.footprints.iter().enumerate() {
                if fj == fi || is_tooling(g) {
                    continue;
                }
                let crtyd = if side_of(g).0 == Side::Bottom { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
                let body = body(g, crtyd);
                if prims_box(&body).is_some_and(|r| r.intersects(&reach)) {
                    near.push(Other { what: "component", item: None, uuid: g.uuid.clone(), prims: body, dist: None });
                }
            }
            for silk in [LayerId::F_SILKS, LayerId::B_SILKS] {
                near.extend(silk_near(b, silk, &reach).into_iter().filter(|o| !f.graphics.iter().any(|g| g.uuid == o.uuid)));
            }
            for o in &near {
                let d = distance_to(&prims, o);
                if d + DRC_EPSILON < need as f64 {
                    let mut v = report(b, &around, o, d);
                    if o.what == "component" {
                        let r = b.footprints.iter().find(|g| g.uuid == o.uuid).map_or("", |g| g.reference.as_str());
                        v.rule = v.rule.replacen("component", &format!("component {r}"), 1);
                    }
                    out.push(v);
                }
            }
        }
    }
    out
}
