//! Subnet jumpers (REQ_RTE_036, ARCH_ROUTE_003): a connection blocked on a single-layer board is
//! completed over the obstacle by a jumper, a part whose jumper pad group (stage 1, T1.117) joins
//! its pads inside the part. The route ends on one pad and goes on from the other, on the same
//! net; connectivity joins the two subnets through the group.
//!
//! The jumper is a library footprint with a jumper pad group, or the two-pad board-only wire
//! jumper of [`wire_jumper`]: board-only (`attr board_only`), so a netlist update leaves it alone.
//! [`fit`] places a jumper with one pad on the route head, pointing at a given place;
//! [`clear`] says whether its pads keep clearance to other nets; [`plan`] finds, for the
//! autorouter, a jumper placement and the two legs around it.

use ticad_core::ops::place_footprint_in_place;
use ticad_geom::prim::P;
use ticad_geom::CopperIndex;
use ticad_model::{Board, Footprint, LayerSet, NetId, Nm, Point, Rect};

use crate::auto::{plan as plan_path, AutoOptions, Step};
use crate::Route;

/// The lib id of the board-only wire jumper.
pub const WIRE_JUMPER: &str = "ticad:Jumper_Wire";

/// Wire jumper spans the autorouter tries: 2.54 mm to 12.7 mm.
pub const SPANS: [Nm; 5] = [2_540_000, 5_080_000, 7_620_000, 10_160_000, 12_700_000];

/// The default cost of one jumper, in the planner's units (nm of track): 10 mm.
pub const JUMPER_COST: f64 = 10_000_000.0;

/// Read footprint text (a `.kicad_mod` file) against the layers and stack of board `b`, as a
/// netlist update reads a library footprint, so `*.Cu` means the board's copper layers.
pub fn read_for_board(b: &Board, src: &str) -> Result<Footprint, String> {
    let node = ticad_sexpr::parse(src).map_err(|e| format!("footprint text: {e:?}"))?;
    let mut scratch = Board::new();
    scratch.layers = b.layers.clone();
    scratch.stack = b.stack.clone();
    match ticad_model::read::item_from_node(&mut scratch, &node, &std::collections::HashMap::new()) {
        Some(ticad_model::Item::Footprint(f)) => Ok(f),
        _ => Err("not a footprint".into()),
    }
}

/// Make `f` a new footprint named `reference`: fresh ids, the reference in its Reference field
/// and that field's text, and the field ids the board writer gives a new footprint's fields, so
/// the footprint in memory is the one a reload of the saved board gives.
pub fn finish_new_footprint(f: &mut Footprint, reference: &str) {
    let old = std::mem::replace(&mut f.reference, reference.to_owned());
    f.uuid = ticad_core::new_uuid();
    for p in f.pads.iter_mut() {
        p.uuid = ticad_core::new_uuid();
    }
    for z in f.zones.iter_mut() {
        z.uuid = ticad_core::new_uuid();
    }
    if let Some(fd) = f.field_mut("Reference") {
        fd.text = reference.to_owned();
    }
    let ids: Vec<(String, ticad_model::LayerId, String)> =
        f.fields.iter().enumerate().map(|(k, fd)| (fd.name.clone(), fd.layer, ticad_core::derived_field_uuid(&f.uuid, k))).collect();
    for g in f.graphics.iter_mut() {
        if let ticad_model::GraphicGeom::Text { item, .. } = &mut g.geom {
            let is_ref = item.text == old || item.text == "REF**" || item.text == "${REFERENCE}";
            let name = if is_ref { "Reference" } else if item.text == f.value { "Value" } else { continue };
            if let Some((_, _, id)) = ids.iter().find(|(n, l, _)| n == name && *l == item.layer) {
                if is_ref && item.text != "${REFERENCE}" {
                    item.text = reference.to_owned();
                }
                item.uuid = id.clone();
                g.uuid = id.clone();
            }
        }
    }
}

/// A two-pad board-only wire jumper for board `b`: through-hole pads `1` and `2`, `span` apart,
/// of diameter `pad` and drill `drill`, joined by a jumper pad group.
pub fn wire_jumper(b: &Board, span: Nm, pad: Nm, drill: Nm) -> Footprint {
    let mm = |v: Nm| v as f64 / 1e6;
    let src = format!(
        "(footprint \"{WIRE_JUMPER}\" (layer \"F.Cu\")\n  (descr \"Wire jumper (board only), placed by route.jumper\")\n  (attr through_hole board_only exclude_from_pos_files exclude_from_bom)\n  (property \"Reference\" \"REF**\" (at {h} -2) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))))\n  (property \"Value\" \"Jumper_Wire\" (at {h} 2) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))\n  (jumper_pad_groups (\"1\" \"2\"))\n  (pad \"1\" thru_hole circle (at 0 0) (size {p} {p}) (drill {d}) (layers \"*.Cu\" \"*.Mask\"))\n  (pad \"2\" thru_hole circle (at {s} 0) (size {p} {p}) (drill {d}) (layers \"*.Cu\" \"*.Mask\"))\n)\n",
        p = mm(pad),
        d = mm(drill),
        s = mm(span),
        h = mm(span) / 2.0
    );
    read_for_board(b, &src).expect("the wire jumper footprint reads")
}

/// The two pads a jumper joins: the first two pads (by number) of its first jumper pad group that
/// has two pads present. None when the footprint has no such group.
pub fn jumper_pads(f: &Footprint) -> Option<(String, String)> {
    f.jumper_groups.iter().find_map(|g| {
        let present: Vec<&String> = g.iter().filter(|n| f.pads.iter().any(|p| &p.number == *n)).collect();
        (present.len() >= 2).then(|| (present[0].clone(), present[1].clone()))
    })
}

fn pad_pos(f: &Footprint, number: &str) -> Point {
    f.pads.iter().find(|p| p.number == number).map(|p| p.pos).expect("pad of the jumper group")
}

/// The jumper `f` placed with its pad `a` on `at` and its pad `b` towards `toward`, its pads `a`
/// and `b` on net `net`, named `reference`. Returns the placed footprint and pad `b`'s position.
pub fn fit(f: &Footprint, reference: &str, net: NetId, at: Point, toward: Point) -> Option<(Footprint, Point)> {
    let (a, b) = jumper_pads(f)?;
    let mut g = f.clone();
    place_footprint_in_place(&mut g, Point::new(0, 0), 0.0);
    let d0 = pad_pos(&g, &b) - pad_pos(&g, &a);
    let want = toward - at;
    if want.x == 0 && want.y == 0 {
        return None;
    }
    let ang = |v: Point| (v.y as f64).atan2(v.x as f64).to_degrees();
    let turn = ang(want) - ang(d0);
    // The board's angle convention decides the sign: take the rotation that points the pads at
    // `toward`.
    let mut best: Option<(f64, Footprint)> = None;
    for angle in [-turn, turn] {
        let mut h = f.clone();
        place_footprint_in_place(&mut h, Point::new(0, 0), angle);
        let d = pad_pos(&h, &b) - pad_pos(&h, &a);
        let err = (ang(d) - ang(want)).rem_euclid(360.0);
        let err = err.min(360.0 - err);
        if best.as_ref().is_none_or(|(e, _)| err < *e) {
            best = Some((err, h));
        }
    }
    let (_, mut h) = best?;
    let shift = at - pad_pos(&h, &a);
    let angle = h.angle;
    let pos = h.pos + shift;
    place_footprint_in_place(&mut h, pos, angle);
    finish_new_footprint(&mut h, reference);
    for p in h.pads.iter_mut() {
        if p.number == a || p.number == b {
            p.net = net;
        }
    }
    let pb = pad_pos(&h, &b);
    Some((h, pb))
}

/// Whether the copper of jumper `f` keeps `clearance` to every item of another net, and its pads
/// lie on the board.
pub fn clear(b: &Board, idx: &CopperIndex, f: &Footprint, clearance: Nm) -> bool {
    let bodies = crate::board_bodies(b);
    for p in &f.pads {
        if !bodies.is_empty() && !ticad_geom::contour::pt_in_bodies(P::from(p.pos), &bodies) {
            return false;
        }
        let prims = ticad_geom::index::pad_prims(p);
        let r = Rect::from_points(p.pos, p.pos).inflate(p.size.0.max(p.size.1) + clearance);
        for layer in p.layers.copper().iter() {
            for j in idx.query_items(layer, &r) {
                let it = &idx.items[j as usize];
                if it.net == p.net && !p.net.is_none() {
                    continue;
                }
                if idx.gap_prims_item(&prims, layer, j, clearance as f64 + 1.0) < clearance as f64 {
                    return false;
                }
            }
        }
    }
    true
}

/// A connection completed over a jumper: the path to the jumper's first pad, the jumper, and the
/// path from its other pad to the target.
#[derive(Clone, Debug)]
pub struct JumperPlan {
    pub jumper: Footprint,
    pub a: Point,
    pub b: Point,
    pub to_jumper: Vec<Step>,
    pub from_jumper: Vec<Step>,
    pub cost: f64,
}

fn path_cost(start: Point, steps: &[Step], o: &AutoOptions) -> f64 {
    let mut at = start;
    let mut cost = 0.0;
    for s in steps {
        match s {
            Step::To(p) => {
                cost += at.dist(*p);
                at = *p;
            }
            Step::Via(_) => cost += o.via_cost,
        }
    }
    cost
}

/// Plan the route's connection to `target` over one jumper made by `make` (given a span): the
/// first pad on a point of the straight line from the head to the target, the second towards the
/// target. Tries every such point at the planner pitch (at most `max_points`) and every span, and
/// returns the cheapest plan, its cost the two legs plus `jumper_cost`. None when no placement
/// gives two legal legs.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    b: &Board,
    idx: &CopperIndex,
    route: &Route,
    target: Point,
    target_layers: LayerSet,
    o: &AutoOptions,
    make: &dyn Fn(Nm) -> Option<Footprint>,
    spans: &[Nm],
    reference: &str,
    jumper_cost: f64,
    max_points: usize,
) -> Option<JumperPlan> {
    let total = route.head.dist(target);
    if total <= 0.0 {
        return None;
    }
    let step = (o.pitch.max(250_000) as f64 * 2.0).max(total / max_points.max(1) as f64);
    let mut best: Option<JumperPlan> = None;
    let mut t = 0.0;
    while t < total {
        let a = route.head + Point::new(((target.x - route.head.x) as f64 * t / total) as Nm, ((target.y - route.head.y) as f64 * t / total) as Nm);
        t += step;
        let mut leg1: Option<Vec<Step>> = None;
        for &span in spans {
            let Some(f) = make(span) else { continue };
            let Some((jf, pb)) = fit(&f, reference, route.net, a, target) else { continue };
            if pb.dist(target) >= a.dist(target) || !clear(b, idx, &jf, route.clearance) {
                continue;
            }
            let pa_layers = jf.pads.iter().find(|p| p.pos == a).map(|p| p.layers.copper()).unwrap_or(LayerSet::single(route.layer));
            if leg1.is_none() {
                match plan_path(b, idx, route, a, pa_layers, o) {
                    Ok(s) => leg1 = Some(s),
                    Err(_) => break,
                }
            }
            let mut r2 = route.clone();
            r2.head = pb;
            r2.start = pb;
            let Ok(leg2) = plan_path(b, idx, &r2, target, target_layers, o) else { continue };
            let s1 = leg1.clone().unwrap_or_default();
            let cost = path_cost(route.head, &s1, o) + path_cost(pb, &leg2, o) + jumper_cost;
            if best.as_ref().is_none_or(|p| cost < p.cost) {
                best = Some(JumperPlan { jumper: jf, a, b: pb, to_jumper: s1, from_jumper: leg2, cost });
            }
        }
    }
    best
}
