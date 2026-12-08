//! Distance measurement between two selected objects (`inspect.distance`) for REQ_UI_141
//! and REQ_BRD_229 (ARCH_UI_009, ARCH_GEOM_001).

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::tool::{Overlay, OverlayColor, OverlayPrimitive};
use std::collections::HashSet;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::{graphic_prims, pad_prims, text_prims, track_prims, via_layers};
use ticad_geom::prim::{closest_t, gap, pt_in_poly, seg_intersect, ArcC, Prim, P};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::board::{Board, TrackGeom};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{Point, Rect};

const OVERLAY_COLOR: OverlayColor = OverlayColor::rgba(80, 220, 160, 230);

/// Measured distance between two board objects.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectDistance {
    pub uuid_a: String,
    pub uuid_b: String,
    /// Minimum edge-to-edge gap in nm from the geometry kernel (`<= 0` when touching/overlapping).
    pub edge_to_edge_nm: f64,
    /// Centre-to-centre distance in nm.
    pub centre_to_centre_nm: f64,
    pub centre_a: Point,
    pub centre_b: Point,
    /// Closest point on object A's boundary to object B (for overlay rendering).
    pub closest_a: Point,
    /// Closest point on object B's boundary to object A (for overlay rendering).
    pub closest_b: Point,
    /// Layers shared by both objects.
    pub shared_layers: LayerSet,
    /// Whether the two objects share at least one layer.
    pub shares_layer: bool,
}

impl ObjectDistance {
    /// Build an overlay showing the closest-point segment and endpoint markers.
    pub fn overlay(&self) -> Overlay {
        let mut ov = Overlay::new();
        ov.push(OverlayPrimitive::Line {
            a: self.closest_a,
            b: self.closest_b,
            width_nm: 50_000,
            color: OVERLAY_COLOR,
        });
        ov.push(OverlayPrimitive::Marker {
            at: self.closest_a,
            label: None,
            color: OVERLAY_COLOR,
        });
        ov.push(OverlayPrimitive::Marker {
            at: self.closest_b,
            label: None,
            color: OVERLAY_COLOR,
        });
        ov
    }
}

pub(crate) struct ObjectShape {
    pub(crate) centre: Point,
    pub(crate) layers: LayerSet,
    pub(crate) prims: Vec<(LayerSet, Prim)>,
}

fn copper_stack(board: &Board) -> Vec<LayerId> {
    let mut stack: Vec<LayerId> = board
        .layers
        .iter()
        .filter(|l| l.id.is_copper())
        .map(|l| l.id)
        .collect();
    if stack.is_empty() {
        stack.push(LayerId::F_CU);
        stack.push(LayerId::B_CU);
    }
    stack
}

fn bbox_centre(prims: &[(LayerSet, Prim)]) -> Point {
    let mut r = Rect::EMPTY;
    for (_, p) in prims {
        r = r.union(&p.bbox());
    }
    if r.is_empty() {
        Point::ZERO
    } else {
        Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2)
    }
}

pub(crate) fn resolve_object(board: &Board, uuid: &str) -> Option<ObjectShape> {
    if let Some(t) = board.tracks.iter().find(|t| t.uuid == uuid) {
        let layers = LayerSet::single(t.layer);
        let prims: Vec<(LayerSet, Prim)> =
            track_prims(t).into_iter().map(|p| (layers, p)).collect();
        let centre = match t.geom {
            TrackGeom::Segment { a, b } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
            TrackGeom::Arc { start, mid, end } => {
                if let Some(arc) = ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                    let m = arc.point(0.5);
                    Point::new(m.x.round() as i64, m.y.round() as i64)
                } else {
                    mid
                }
            }
        };
        return Some(ObjectShape { centre, layers, prims });
    }

    if let Some(v) = board.vias.iter().find(|v| v.uuid == uuid) {
        let stack = copper_stack(board);
        let layers = via_layers(&stack, v);
        let prims = if v.padstack.is_per_layer() {
            layers
                .iter()
                .map(|l| {
                    (
                        LayerSet::single(l),
                        Prim::cap(v.pos, v.pos, v.size_on(l) / 2),
                    )
                })
                .collect()
        } else {
            vec![(layers, Prim::cap(v.pos, v.pos, v.size / 2))]
        };
        return Some(ObjectShape {
            centre: v.pos,
            layers,
            prims,
        });
    }

    if let Some(z) = board.zones.iter().find(|z| z.uuid == uuid) {
        let mut layers = z.layers;
        let mut prims = Vec::new();
        if !z.fills.is_empty() {
            for (layer, poly) in z.fills.iter() {
                if poly.len() >= 3 {
                    layers = layers.union(LayerSet::single(*layer));
                    prims.push((
                        LayerSet::single(*layer),
                        Prim::Poly {
                            pts: poly.iter().map(|p| P::from(*p)).collect(),
                        },
                    ));
                }
            }
        } else {
            for ring in &z.outline {
                if ring.len() >= 3 {
                    prims.push((
                        z.layers,
                        Prim::Poly {
                            pts: ring.iter().map(|p| P::from(*p)).collect(),
                        },
                    ));
                }
            }
        }
        let centre = bbox_centre(&prims);
        return Some(ObjectShape {
            centre,
            layers,
            prims,
        });
    }

    for fp in &board.footprints {
        if fp.uuid == uuid {
            let mut layers = LayerSet::EMPTY;
            let mut prims = Vec::new();
            for p in &fp.pads {
                layers = layers.union(p.layers);
                for gp in pad_prims(p) {
                    prims.push((p.layers, gp));
                }
            }
            for g in &fp.graphics {
                let rg = resolved_graphic(board, Some(fp), g);
                let gl = LayerSet::single(g.layer);
                layers = layers.union(gl);
                for gp in graphic_prims(&rg) {
                    prims.push((gl, gp));
                }
            }
            if layers.is_empty() {
                layers = LayerSet::single(fp.layer);
            }
            return Some(ObjectShape {
                centre: fp.pos,
                layers,
                prims,
            });
        }
        if let Some(p) = fp.pads.iter().find(|p| p.uuid == uuid) {
            let prims = if p.padstack.is_per_layer() {
                p.layers
                    .iter()
                    .flat_map(|l| {
                        let ls = LayerSet::single(l);
                        pad_prims(&p.on_layer(l))
                            .into_iter()
                            .map(move |gp| (ls, gp))
                    })
                    .collect()
            } else {
                pad_prims(p).into_iter().map(|gp| (p.layers, gp)).collect()
            };
            return Some(ObjectShape {
                centre: p.pos,
                layers: p.layers,
                prims,
            });
        }
        if let Some(g) = fp.graphics.iter().find(|g| g.uuid == uuid) {
            let rg = resolved_graphic(board, Some(fp), g);
            let layers = LayerSet::single(g.layer);
            let prims: Vec<(LayerSet, Prim)> =
                graphic_prims(&rg).into_iter().map(|gp| (layers, gp)).collect();
            let centre = bbox_centre(&prims);
            return Some(ObjectShape {
                centre,
                layers,
                prims,
            });
        }
    }

    if let Some(g) = board.graphics.iter().find(|g| g.uuid == uuid) {
        let rg = resolved_graphic(board, None, g);
        let layers = LayerSet::single(g.layer);
        let prims: Vec<(LayerSet, Prim)> =
            graphic_prims(&rg).into_iter().map(|gp| (layers, gp)).collect();
        let centre = bbox_centre(&prims);
        return Some(ObjectShape {
            centre,
            layers,
            prims,
        });
    }

    if let Some(t) = board.texts.iter().find(|t| t.uuid == uuid) {
        let rt = resolved_text(board, None, t);
        let layers = LayerSet::single(t.layer);
        let prims: Vec<(LayerSet, Prim)> =
            text_prims(&rt).into_iter().map(|tp| (layers, tp)).collect();
        return Some(ObjectShape {
            centre: t.at,
            layers,
            prims,
        });
    }

    if let Some(a) = board.areas().into_iter().find(|a| a.uuid == uuid) {
        let prims: Vec<(LayerSet, Prim)> = a
            .outline
            .iter()
            .filter(|ring| ring.len() >= 3)
            .map(|ring| {
                (
                    a.layers,
                    Prim::Poly {
                        pts: ring.iter().map(|p| P::from(*p)).collect(),
                    },
                )
            })
            .collect();
        let centre = bbox_centre(&prims);
        return Some(ObjectShape {
            centre,
            layers: a.layers,
            prims,
        });
    }

    None
}

/// Measure the minimum edge-to-edge distance (via `ticad_geom::prim::gap`) and
/// centre-to-centre distance between two objects identified by UUID.
pub fn measure_selected_distance(
    board: &Board,
    uuid_a: &str,
    uuid_b: &str,
) -> Result<ObjectDistance, String> {
    let obj_a =
        resolve_object(board, uuid_a).ok_or_else(|| format!("object '{uuid_a}' not found"))?;
    let obj_b =
        resolve_object(board, uuid_b).ok_or_else(|| format!("object '{uuid_b}' not found"))?;

    let shared_layers = obj_a.layers.intersect(obj_b.layers);
    let shares_layer = !shared_layers.is_empty();

    let fallback_a = [(obj_a.layers, Prim::cap(obj_a.centre, obj_a.centre, 0))];
    let fallback_b = [(obj_b.layers, Prim::cap(obj_b.centre, obj_b.centre, 0))];
    let prims_a = if obj_a.prims.is_empty() {
        &fallback_a[..]
    } else {
        &obj_a.prims[..]
    };
    let prims_b = if obj_b.prims.is_empty() {
        &fallback_b[..]
    } else {
        &obj_b.prims[..]
    };

    let mut best_gap = f64::INFINITY;
    let mut best_pair: Option<(&Prim, &Prim)> = None;

    for (la, pa) in prims_a {
        for (lb, pb) in prims_b {
            if shares_layer && la.intersect(*lb).is_empty() {
                continue;
            }
            let g = gap(pa, pb);
            if g < best_gap {
                best_gap = g;
                best_pair = Some((pa, pb));
            }
        }
    }

    // If objects shared a layer overall (e.g. footprint) but no individual primitive pair shared
    // a layer, fall back to comparing all primitives in 2D XY.
    if best_pair.is_none() {
        for (_, pa) in prims_a {
            for (_, pb) in prims_b {
                let g = gap(pa, pb);
                if g < best_gap {
                    best_gap = g;
                    best_pair = Some((pa, pb));
                }
            }
        }
    }

    let (pa, pb) = best_pair.expect("non-empty primitives");
    let (ca, cb) = closest_points(pa, pb);

    let dx = (obj_b.centre.x - obj_a.centre.x) as f64;
    let dy = (obj_b.centre.y - obj_a.centre.y) as f64;
    let centre_to_centre_nm = dx.hypot(dy);

    Ok(ObjectDistance {
        uuid_a: uuid_a.to_string(),
        uuid_b: uuid_b.to_string(),
        edge_to_edge_nm: best_gap,
        centre_to_centre_nm,
        centre_a: obj_a.centre,
        centre_b: obj_b.centre,
        closest_a: to_point(ca),
        closest_b: to_point(cb),
        shared_layers,
        shares_layer,
    })
}

fn to_point(p: P) -> Point {
    Point::new(p.x.round() as i64, p.y.round() as i64)
}

fn proj_seg(p: P, a: P, b: P) -> P {
    let t = closest_t(p, a, b);
    a.add(b.sub(a).mul(t))
}

fn seg_intersection_point(a: P, b: P, c: P, d: P) -> Option<P> {
    if !seg_intersect(a, b, c, d) {
        return None;
    }
    let ab = b.sub(a);
    let cd = d.sub(c);
    let denom = ab.cross(cd);
    if denom.abs() > 1e-12 {
        let t = c.sub(a).cross(cd) / denom;
        Some(a.add(ab.mul(t.clamp(0.0, 1.0))))
    } else {
        // Collinear overlap: return any shared endpoint projection.
        Some(proj_seg(a, c, d))
    }
}

fn seg_seg_closest(a: P, b: P, c: P, d: P) -> (P, P) {
    if let Some(ip) = seg_intersection_point(a, b, c, d) {
        return (ip, ip);
    }
    let candidates = [
        (a, proj_seg(a, c, d)),
        (b, proj_seg(b, c, d)),
        (proj_seg(c, a, b), c),
        (proj_seg(d, a, b), d),
    ];
    candidates
        .into_iter()
        .min_by(|(p1, q1), (p2, q2)| {
            p1.sub(*q1)
                .len()
                .partial_cmp(&p2.sub(*q2).len())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap()
}

fn pt_arc_closest(p: P, a: &ArcC) -> P {
    let d = p.sub(a.c).len();
    if d > 0.0 {
        let ang = (p.y - a.c.y).atan2(p.x - a.c.x);
        if a.contains_angle(ang) {
            return a.c.add(p.sub(a.c).mul(a.r / d));
        }
    }
    let s = a.start();
    let e = a.end();
    if p.sub(s).len() <= p.sub(e).len() {
        s
    } else {
        e
    }
}

fn seg_arc_closest(p: P, q: P, a: &ArcC) -> (P, P) {
    let mut cands = vec![
        (p, pt_arc_closest(p, a)),
        (q, pt_arc_closest(q, a)),
        (proj_seg(a.start(), p, q), a.start()),
        (proj_seg(a.end(), p, q), a.end()),
    ];
    let t = closest_t(a.c, p, q);
    let f = p.add(q.sub(p).mul(t));
    let df = f.sub(a.c).len();
    if df >= a.r {
        if df > 0.0 && a.contains_angle((f.y - a.c.y).atan2(f.x - a.c.x)) {
            cands.push((f, a.c.add(f.sub(a.c).mul(a.r / df))));
        }
    } else {
        let dir = q.sub(p);
        let l = dir.len();
        if l > 0.0 {
            let u = dir.mul(1.0 / l);
            let h = (a.r * a.r - df * df).max(0.0).sqrt();
            let tf = t * l;
            for s in [tf - h, tf + h] {
                if (0.0..=l).contains(&s) {
                    let x = p.add(u.mul(s));
                    if a.contains_angle((x.y - a.c.y).atan2(x.x - a.c.x)) {
                        return (x, x);
                    }
                }
            }
        }
    }
    cands
        .into_iter()
        .min_by(|(p1, q1), (p2, q2)| {
            p1.sub(*q1)
                .len()
                .partial_cmp(&p2.sub(*q2).len())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap()
}

fn arc_arc_closest(a: &ArcC, b: &ArcC) -> (P, P) {
    let mut cands = vec![
        (a.start(), pt_arc_closest(a.start(), b)),
        (a.end(), pt_arc_closest(a.end(), b)),
        (pt_arc_closest(b.start(), a), b.start()),
        (pt_arc_closest(b.end(), a), b.end()),
    ];
    let d = b.c.sub(a.c);
    let dl = d.len();
    if dl > 0.0 {
        let u = d.mul(1.0 / dl);
        for sa in [1.0, -1.0] {
            let pa = a.c.add(u.mul(a.r * sa));
            if !a.contains_angle((pa.y - a.c.y).atan2(pa.x - a.c.x)) {
                continue;
            }
            for sb in [1.0, -1.0] {
                let pb = b.c.add(u.mul(b.r * sb));
                if b.contains_angle((pb.y - b.c.y).atan2(pb.x - b.c.x)) {
                    cands.push((pa, pb));
                }
            }
        }
        if dl <= a.r + b.r && dl >= (a.r - b.r).abs() {
            let x = (dl * dl + a.r * a.r - b.r * b.r) / (2.0 * dl);
            let h = (a.r * a.r - x * x).max(0.0).sqrt();
            let base = a.c.add(u.mul(x));
            let n = P::new(-u.y, u.x);
            for s in [h, -h] {
                let ip = base.add(n.mul(s));
                if a.contains_angle((ip.y - a.c.y).atan2(ip.x - a.c.x))
                    && b.contains_angle((ip.y - b.c.y).atan2(ip.x - b.c.x))
                {
                    return (ip, ip);
                }
            }
        }
    }
    cands
        .into_iter()
        .min_by(|(p1, q1), (p2, q2)| {
            p1.sub(*q1)
                .len()
                .partial_cmp(&p2.sub(*q2).len())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap()
}

fn offset_along(from: P, toward: P, r: f64) -> P {
    let d = toward.sub(from);
    let l = d.len();
    if l > 1e-12 {
        from.add(d.mul(r / l))
    } else {
        from
    }
}

fn poly_edges(pts: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    let n = pts.len();
    (0..n).map(move |i| (pts[i], pts[(i + 1) % n]))
}

fn seg_poly_closest(a: P, b: P, pts: &[P]) -> (P, P) {
    if pts.is_empty() {
        return (a, a);
    }
    let mut best = (a, pts[0]);
    let mut best_d = f64::INFINITY;
    for (c, d) in poly_edges(pts) {
        let (pa, pb) = seg_seg_closest(a, b, c, d);
        let dist = pa.sub(pb).len();
        if dist < best_d {
            best_d = dist;
            best = (pa, pb);
        }
    }
    if pt_in_poly(a, pts) {
        return (a, best.1);
    }
    if pt_in_poly(b, pts) {
        return (b, best.1);
    }
    best
}

fn poly_poly_closest(p: &[P], q: &[P]) -> (P, P) {
    if p.is_empty() || q.is_empty() {
        return (P::new(0.0, 0.0), P::new(0.0, 0.0));
    }
    if pt_in_poly(p[0], q) {
        return (p[0], p[0]);
    }
    if pt_in_poly(q[0], p) {
        return (q[0], q[0]);
    }
    let mut best = (p[0], q[0]);
    let mut best_d = f64::INFINITY;
    for (a, b) in poly_edges(p) {
        for (c, d) in poly_edges(q) {
            let (pa, pb) = seg_seg_closest(a, b, c, d);
            let dist = pa.sub(pb).len();
            if dist < best_d {
                best_d = dist;
                best = (pa, pb);
                if best_d == 0.0 {
                    return best;
                }
            }
        }
    }
    best
}

fn poly_arc_closest(pts: &[P], a: &ArcC) -> (P, P) {
    if pts.is_empty() {
        return (a.start(), a.start());
    }
    if pt_in_poly(a.start(), pts) {
        return (a.start(), a.start());
    }
    let mut best = (pts[0], a.start());
    let mut best_d = f64::INFINITY;
    for (c, d) in poly_edges(pts) {
        let (pe, pa) = seg_arc_closest(c, d, a);
        let dist = pe.sub(pa).len();
        if dist < best_d {
            best_d = dist;
            best = (pe, pa);
        }
    }
    best
}

/// Closest boundary points `(on_x, on_y)` between two primitives.
pub fn closest_points(x: &Prim, y: &Prim) -> (P, P) {
    match (x, y) {
        (Prim::Cap { a, b, r }, Prim::Cap { a: c, b: d, r: s }) => {
            let (p1, p2) = seg_seg_closest(*a, *b, *c, *d);
            (offset_along(p1, p2, *r), offset_along(p2, p1, *s))
        }
        (Prim::Cap { a, b, r }, Prim::Poly { pts }) => {
            let (p1, p2) = seg_poly_closest(*a, *b, pts);
            (offset_along(p1, p2, *r), p2)
        }
        (Prim::Poly { pts }, Prim::Cap { a, b, r }) => {
            let (p1, p2) = seg_poly_closest(*a, *b, pts);
            (p2, offset_along(p1, p2, *r))
        }
        (Prim::Poly { pts: p }, Prim::Poly { pts: q }) => poly_poly_closest(p, q),
        (Prim::Cap { a, b, r }, arc @ Prim::Arc { w, .. }) => {
            let (p1, p2) = seg_arc_closest(*a, *b, &arc.arc_c().unwrap());
            (offset_along(p1, p2, *r), offset_along(p2, p1, *w))
        }
        (arc @ Prim::Arc { w, .. }, Prim::Cap { a, b, r }) => {
            let (p1, p2) = seg_arc_closest(*a, *b, &arc.arc_c().unwrap());
            (offset_along(p2, p1, *w), offset_along(p1, p2, *r))
        }
        (Prim::Poly { pts }, arc @ Prim::Arc { w, .. }) => {
            let (pe, pa) = poly_arc_closest(pts, &arc.arc_c().unwrap());
            (pe, offset_along(pa, pe, *w))
        }
        (arc @ Prim::Arc { w, .. }, Prim::Poly { pts }) => {
            let (pe, pa) = poly_arc_closest(pts, &arc.arc_c().unwrap());
            (offset_along(pa, pe, *w), pe)
        }
        (x @ Prim::Arc { w: w1, .. }, y @ Prim::Arc { w: w2, .. }) => {
            let (p1, p2) = arc_arc_closest(&x.arc_c().unwrap(), &y.arc_c().unwrap());
            (offset_along(p1, p2, *w1), offset_along(p2, p1, *w2))
        }
    }
}

/// Register `inspect.distance`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let units = r.units();
    let mut spec = CommandSpec::new("inspect.distance", "Distance between selected objects");
    spec.description =
        "Measure the minimum edge-to-edge and centre-to-centre distance between two selected objects."
            .into();
    spec.keywords = vec![
        "measure".into(),
        "distance".into(),
        "inspect".into(),
        "clearance".into(),
        "gap".into(),
    ];
    spec.menu = Some("Tools/Inspect".into());
    spec.example = Some("inspect.distance".into());
    spec.read_only = true;
    spec.params = vec![
        ParamSpec::optional_keep("a", ParamType::Text)
            .doc("First object UUID; defaults to the first selected object."),
        ParamSpec::optional_keep("b", ParamType::Text)
            .doc("Second object UUID; defaults to the second selected object."),
    ];

    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| {
            let arg_a = p.str("a").filter(|s| !s.is_empty()).map(str::to_string);
            let arg_b = p.str("b").filter(|s| !s.is_empty()).map(str::to_string);
            let (uuid_a, uuid_b) = match (arg_a, arg_b) {
                (Some(a), Some(b)) => (a, b),
                (None, None) => {
                    let items = selection.items();
                    let unique: Vec<&String> = {
                        let mut seen = HashSet::new();
                        items.iter().filter(|u| seen.insert(*u)).collect()
                    };
                    if unique.len() != 2 {
                        return Reply::error(format!(
                            "inspect.distance: select exactly 2 objects (currently {})",
                            unique.len()
                        ));
                    }
                    (unique[0].clone(), unique[1].clone())
                }
                _ => {
                    return Reply::error(
                        "inspect.distance: provide both 'a' and 'b' or omit both to use selection",
                    )
                }
            };

            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("inspect.distance: {}", err.0)),
            };
            let dist = match measure_selected_distance(&snap.board, &uuid_a, &uuid_b) {
                Ok(d) => d,
                Err(err) => return Reply::error(format!("inspect.distance: {err}")),
            };
            let u = units.get();
            let mut out = format!(
                "edge_to_edge: {}\ncentre_to_centre: {}\nclosest_a: {}\nclosest_b: {}",
                u.format(dist.edge_to_edge_nm.round() as i64),
                u.format(dist.centre_to_centre_nm.round() as i64),
                u.format_xy(dist.closest_a.x, dist.closest_a.y),
                u.format_xy(dist.closest_b.x, dist.closest_b.y),
            );
            if !dist.shares_layer {
                out.push_str("\nnote: objects share no layer (measured in 2D XY)");
            }
            Reply::text(out)
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_points_on_capsules() {
        let a = Prim::Cap {
            a: P::new(0.0, 0.0),
            b: P::new(0.0, 0.0),
            r: 100.0,
        };
        let b = Prim::Cap {
            a: P::new(500.0, 0.0),
            b: P::new(500.0, 200.0),
            r: 50.0,
        };
        let (pa, pb) = closest_points(&a, &b);
        assert!((pa.x - 100.0).abs() < 1e-9 && pa.y.abs() < 1e-9);
        assert!((pb.x - 450.0).abs() < 1e-9 && pb.y.abs() < 1e-9);
        assert!((pb.sub(pa).len() - gap(&a, &b)).abs() < 1e-9);
    }
}
