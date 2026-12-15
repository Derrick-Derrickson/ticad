//! Component height check (T3.033, REQ_RUL_090, ARCH_DRC_005, ARCH_MODEL_004).
//!
//! `component_height` flags a component whose height attribute (`Footprint::heights.footprint`,
//! its `max`) is outside the minimum and maximum of:
//!
//! - a height area (stage 1, `RuleArea::height`) it stands in, read for the board side the
//!   component is on. The component stands in the area when its body outline overlaps the
//!   area's outline: the body is the courtyard on its side, or the box around its pads when it
//!   has none, so a component whose anchor is outside but whose body reaches in is limited too.
//! - a `height` rule whose scope matches it (`Resolver::limit_rule`, the last matching rule;
//!   severity `ignore` lifts it). The rule sees the component's body as its shape and the
//!   copper layer of its side as its layer, so a rule may be limited to one side with `(layer)`.
//!
//! The height comes from the attribute only; a height measured from the 3D model is stage 4. A
//! component with no height attribute that stands in a restricted area or matches a height rule
//! is reported once, as "height unknown", whatever the number of limits. A run limited to a
//! region checks the components whose body box meets it: the moved component.

use ticad_geom::index::pad_prims;
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::area::{overlaps, BoardSide, HeightRange, RuleArea};
use ticad_model::{Board, Footprint, LayerId, NetId, Nm, Point, Rect};
use ticad_rules::areas::courtyard_prims;
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;
use ticad_rules::{RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

const FOOTPRINT_CHUNK: usize = 200;

/// Flags components taller or lower than the height limits of their areas and rules.
pub struct ComponentHeightCheck;

impl Check for ComponentHeightCheck {
    fn id(&self) -> &'static str {
        "component_height"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        height_in(ctx.board, scope, ctx.task)
    }
}

/// Registers the component height check.
pub fn register(reg: &mut Registry) {
    reg.register(ComponentHeightCheck);
}

/// One height limit on a component: where it comes from, the range and the severity.
struct Limit {
    source: String,
    range: HeightRange,
    severity: Severity,
}

fn side_of(f: &Footprint) -> (BoardSide, LayerId, LayerId) {
    if f.layer == LayerId::B_CU {
        (BoardSide::Bottom, LayerId::B_CU, LayerId::B_CRTYD)
    } else {
        (BoardSide::Top, LayerId::F_CU, LayerId::F_CRTYD)
    }
}

/// The component's body: its courtyard on its side, else the box around its pads, else its
/// anchor.
fn body(f: &Footprint, crtyd: LayerId) -> Vec<Prim> {
    let c = courtyard_prims(f, crtyd);
    if !c.is_empty() {
        return c;
    }
    let pads: Vec<Prim> = f.pads.iter().flat_map(pad_prims).collect();
    match pads.iter().map(Prim::bbox).reduce(|a, b| a.union(&b)) {
        Some(r) => vec![Prim::Poly {
            pts: [(r.min.x, r.min.y), (r.max.x, r.min.y), (r.max.x, r.max.y), (r.min.x, r.max.y)]
                .into_iter()
                .map(|(x, y)| P::from(Point::new(x, y)))
                .collect(),
        }],
        None => {
            let o = P::from(f.pos);
            vec![Prim::Cap { a: o, b: o, r: 0.0 }]
        }
    }
}

/// The outline points of the body, for the area overlap test.
fn body_points(prims: &[Prim]) -> Vec<Vec<Point>> {
    prims
        .iter()
        .map(|p| match p {
            Prim::Poly { pts } => pts.iter().map(|q| Point::new(q.x.round() as i64, q.y.round() as i64)).collect(),
            other => {
                let r = other.bbox();
                vec![r.min, Point::new(r.max.x, r.min.y), r.max, Point::new(r.min.x, r.max.y)]
            }
        })
        .collect()
}

fn mm(n: Nm) -> String {
    let t = format!("{:.3}", n as f64 / 1e6);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn range_text(r: &HeightRange) -> String {
    match (r.min, r.max) {
        (Some(a), Some(b)) => format!("{} to {} mm", mm(a), mm(b)),
        (Some(a), None) => format!("at least {} mm", mm(a)),
        (None, Some(b)) => format!("at most {} mm", mm(b)),
        (None, None) => "any height".into(),
    }
}

fn side_word(s: BoardSide) -> &'static str {
    match s {
        BoardSide::Top => "top",
        BoardSide::Bottom => "bottom",
    }
}

/// The height limits on footprint `i`: one per height area it stands in (on its side), and the
/// height rule that matches it.
fn limits(b: &Board, res: Option<&Resolver>, areas: &[RuleArea], i: usize, f: &Footprint) -> Vec<Limit> {
    let (side, cu, crtyd) = side_of(f);
    let prims = body(f, crtyd);
    let rings = body_points(&prims);
    let mut out = Vec::new();
    for a in areas {
        let Some(h) = a.height else { continue };
        let range = match side {
            BoardSide::Top => h.top,
            BoardSide::Bottom => h.bottom,
        };
        if range.min.is_none() && range.max.is_none() {
            continue;
        }
        if rings.iter().any(|r| overlaps(&a.outline, r)) {
            let name = if a.name.is_empty() { a.uuid.clone() } else { a.name.clone() };
            out.push(Limit { source: format!("height area '{name}' ({} side)", side_word(side)), range, severity: Severity::Error });
        }
    }
    if let Some(res) = res {
        let item = if f.pads.is_empty() { ItemRef::FpGraphic { fp: i as u32, idx: 0 } } else { ItemRef::Pad { fp: i as u32, pad: 0 } };
        let net = f.pads.first().map_or(NetId::NONE, |p| p.net);
        let subject = Subject { item, net, prims: &prims };
        if let Some((rule, v)) = res.limit_rule(b, &RuleKind::Height, subject, Some(cu))
            && rule.severity != Severity::Ignore
        {
            out.push(Limit { source: format!("rule '{}'", rule.name), range: HeightRange { min: v.min, max: v.max }, severity: rule.severity });
        }
    }
    out
}

fn violation(b: &Board, f: &Footprint, text: String, severity: Severity) -> Violation {
    let mut v = Violation::new(b, "component_height", text, Vec::new(), f.pos, Some(f.layer), None, None).with_severity(severity);
    v.item_uuids = vec![f.uuid.clone()];
    v
}

fn check_footprint(b: &Board, f: &Footprint, limits: Vec<Limit>, out: &mut Vec<Violation>) {
    if limits.is_empty() {
        return;
    }
    let Some(h) = f.heights.footprint.map(|h| h.max) else {
        let worst = limits.iter().map(|l| l.severity).max_by_key(|s| severity_rank(*s)).unwrap_or(Severity::Error);
        let sources: Vec<&str> = limits.iter().map(|l| l.source.as_str()).collect();
        out.push(violation(b, f, format!("{}: height unknown; limited by {}", f.reference, sources.join(", ")), worst));
        return;
    };
    for l in limits {
        let low = l.range.min.is_some_and(|m| h < m);
        let high = l.range.max.is_some_and(|m| h > m);
        if low || high {
            let what = if high { "too tall" } else { "too low" };
            let text = format!("{} is {what}: {} mm; {} allows {}", f.reference, mm(h), l.source, range_text(&l.range));
            let mut v = violation(b, f, text, l.severity);
            v.actual = Some(h);
            v.required = if high { l.range.max } else { l.range.min };
            out.push(v);
        }
    }
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Error => 2,
        Severity::Warning => 1,
        Severity::Ignore => 0,
    }
}

fn body_box(f: &Footprint) -> Rect {
    let (_, _, crtyd) = side_of(f);
    body(f, crtyd).iter().map(Prim::bbox).reduce(|a, b| a.union(&b)).unwrap_or_else(|| Rect::from_points(f.pos, f.pos))
}

fn height_in(b: &Board, scope: Region, task: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let areas: Vec<RuleArea> = b.areas().into_iter().filter(|a| a.height.is_some()).collect();
    // The rules are the board's custom rules (see `Resolver::new`): a height rule names its kind
    // in their text, so a board without the word needs no resolver.
    let res = b.custom_rules.contains("height").then(|| Resolver::new(b));
    let res = res.filter(|r| r.custom.iter().any(|r| r.enabled && r.kind == RuleKind::Height));
    if b.footprints.is_empty() || (areas.is_empty() && res.is_none()) {
        return Ok(Vec::new());
    }
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, task, |range| {
        let mut out = Vec::new();
        for i in range {
            let Some(f) = b.footprints.nth(i) else { continue };
            if f.reference.is_empty() || scope.is_some_and(|r| !r.intersects(&body_box(f))) {
                continue;
            }
            check_footprint(b, f, limits(b, res.as_ref(), &areas, i, f), &mut out);
        }
        out
    })
}
