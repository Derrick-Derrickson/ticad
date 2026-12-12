//! Gerber mask, legend, via and hole plot options (REQ_OUT_012, REQ_OUT_013, REQ_OUT_014,
//! ARCH_OUT_002).

use super::settings::GerberSettings;
use super::writer::{MacroPrim, Op};
use ticad_geom::poly::{difference, fracture, intersection, stroke, union_all, End, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, Nm, PadKind, Point, Rect};
use ticad_rules::{Resolver, Side};

const ARC_ERR: f64 = 1000.0;

/// Whether vias are included when plotting `layer`.
pub fn include_vias_on(settings: &GerberSettings, layer: LayerId) -> bool {
    settings
        .include_vias_layers
        .get(&layer)
        .copied()
        .unwrap_or(settings.include_vias)
}

/// Whether non-plated through-holes (NPTH) are included when plotting `layer`.
pub fn include_npth_on(settings: &GerberSettings, layer: LayerId) -> bool {
    settings
        .include_npth_layers
        .get(&layer)
        .copied()
        .unwrap_or(settings.include_npth)
}

/// Solder mask opening diameter of each via of `b` on mask layer `l`, indexed as `Board::vias`.
///
/// Respects per-layer via inclusion (`include_vias_on`), the optional `tent_vias` plot override,
/// per-via protection settings, stored via tenting rules, and board-level tenting defaults.
pub(crate) fn via_mask_openings(
    b: &Board,
    l: LayerId,
    settings: &GerberSettings,
) -> Vec<Option<Nm>> {
    if !include_vias_on(settings, l) || settings.tent_vias == Some(true) {
        return Vec::new();
    }
    let res = Resolver::new(b);
    let stored = ticad_rules::stored::stored_rules(b);
    let side = if l == LayerId::F_MASK {
        Side::Top
    } else {
        Side::Bottom
    };
    b.vias
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let reaches = if side == Side::Top {
                v.layers.0 == LayerId::F_CU
            } else {
                v.layers.1 == LayerId::B_CU
            };
            if !reaches {
                return None;
            }
            let exp = match settings.tent_vias {
                Some(true) => return None,
                Some(false) => res
                    .mask_expansion_for(b, ItemRef::Via(i as u32), side, &stored)
                    .unwrap_or(b.rules.pad_to_mask),
                None => res.mask_expansion_for(b, ItemRef::Via(i as u32), side, &stored)?,
            };
            let dia = v.size() + 2 * exp;
            (dia > 0).then_some(dia)
        })
        .collect()
}

/// Combined solder mask opening polygons on the side corresponding to `legend_layer`
/// (`F.SilkS` -> `F.Mask`, `B.SilkS` -> `B.Mask`), using `ticad_rules::openings`.
pub(crate) fn legend_mask_openings(
    b: &Board,
    legend_layer: LayerId,
    settings: &GerberSettings,
) -> Polys {
    let (side, mask_layer) = match legend_layer {
        LayerId::F_SILKS => (Side::Top, LayerId::F_MASK),
        LayerId::B_SILKS => (Side::Bottom, LayerId::B_MASK),
        _ => return Polys::new(),
    };
    let res = Resolver::new(b);
    let mut all = Polys::new();

    let include_npth = include_npth_on(settings, mask_layer);
    for (fi, fp) in b.footprints.iter().enumerate() {
        for (pi, pad) in fp.pads.iter().enumerate() {
            if pad.kind == PadKind::NpThruHole && !include_npth {
                continue;
            }
            let poly = res.mask_opening(
                b,
                ItemRef::Pad {
                    fp: fi as u32,
                    pad: pi as u32,
                },
                side,
            );
            if !poly.is_empty() {
                all.extend(poly);
            }
        }
    }

    if include_vias_on(settings, mask_layer) && settings.tent_vias != Some(true) {
        if settings.tent_vias.is_none() {
            for i in 0..b.vias.len() {
                let poly = res.mask_opening(b, ItemRef::Via(i as u32), side);
                if !poly.is_empty() {
                    all.extend(poly);
                }
            }
        } else {
            let via_openings = via_mask_openings(b, mask_layer, settings);
            for (v, dia_opt) in b.vias.iter().zip(via_openings) {
                if let Some(dia) = dia_opt {
                    let poly = circle_poly(v.pos, dia);
                    if !poly.is_empty() {
                        all.extend(poly);
                    }
                }
            }
        }
    }

    if all.is_empty() {
        all
    } else {
        union_all(all)
    }
}

/// Subtract `mask` openings from drawing operations on a legend layer. Operations that do not
/// intersect `mask` are preserved unchanged; intersecting operations are clipped and fractured into
/// `Op::Region` polygons.
pub(crate) fn subtract_mask_from_ops(ops: Vec<Op>, mask: &Polys) -> Vec<Op> {
    if mask.is_empty() {
        return ops;
    }
    let mask_bbox = polys_bbox(mask);
    let mut out = Vec::with_capacity(ops.len());
    for op in ops {
        match &op {
            Op::Function(_) | Op::ObjectAttrsStart(_) | Op::ObjectAttrsEnd(_) => {
                out.push(op);
                continue;
            }
            _ => {}
        }
        if let Some(bb) = op_bbox(&op)
            && !bb.intersects(&mask_bbox)
        {
            out.push(op);
            continue;
        }
        let item = op_to_polys(&op);
        if item.is_empty()
            || intersection(item.clone(), mask.clone(), Rule::NonZero).is_empty()
        {
            out.push(op);
            continue;
        }
        let diff = difference(item, mask.clone(), Rule::NonZero);
        for ring in fracture(&diff) {
            let pts: Vec<Point> = ring
                .into_iter()
                .map(|q| Point::new(q.x.round() as Nm, q.y.round() as Nm))
                .collect();
            if pts.len() >= 3 {
                out.push(Op::Region { pts });
            }
        }
    }
    out
}

fn circle_poly(center: Point, dia: Nm) -> Polys {
    if dia <= 0 {
        return Polys::new();
    }
    let r = dia as f64 / 2.0;
    let step = if r > ARC_ERR {
        2.0 * (1.0 - ARC_ERR / r).acos()
    } else {
        1.0
    };
    let n = ((std::f64::consts::TAU / step).ceil() as usize).clamp(8, 360);
    let ring: Vec<P> = (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            P::new(
                center.x as f64 + r * t.cos(),
                center.y as f64 + r * t.sin(),
            )
        })
        .collect();
    Polys::ring(&ring)
}

fn op_to_polys(op: &Op) -> Polys {
    match op {
        Op::Line { a, b, w } => stroke(
            &[P::from(*a), P::from(*b)],
            (*w).max(1) as f64 / 2.0,
            Join::Round,
            End::Round,
        ),
        Op::Polyline { pts, w } => {
            if pts.len() < 2 {
                return Polys::new();
            }
            let p: Vec<P> = pts.iter().copied().map(P::from).collect();
            stroke(&p, (*w).max(1) as f64 / 2.0, Join::Round, End::Round)
        }
        Op::Flash { c, dia } => circle_poly(*c, (*dia).max(1)),
        Op::Region { pts } => {
            if pts.len() < 3 {
                return Polys::new();
            }
            let p: Vec<P> = pts.iter().copied().map(P::from).collect();
            Polys::ring(&p)
        }
        Op::MacroFlash { c, macro_def } => {
            let mut all = Polys::new();
            for prim in &macro_def.prims {
                match prim {
                    MacroPrim::Circle { center, dia } => {
                        all.extend(circle_poly(
                            Point::new(c.x + center.x, c.y + center.y),
                            (*dia).max(1),
                        ));
                    }
                    MacroPrim::Outline { pts } => {
                        if pts.len() >= 3 {
                            let p: Vec<P> = pts
                                .iter()
                                .map(|q| P::new((c.x + q.x) as f64, (c.y + q.y) as f64))
                                .collect();
                            all.extend(Polys::ring(&p));
                        }
                    }
                    MacroPrim::Line { a, b, width } => {
                        let pa = P::new((c.x + a.x) as f64, (c.y + a.y) as f64);
                        let pb = P::new((c.x + b.x) as f64, (c.y + b.y) as f64);
                        all.extend(stroke(
                            &[pa, pb],
                            (*width).max(1) as f64 / 2.0,
                            Join::Round,
                            End::Round,
                        ));
                    }
                }
            }
            if all.is_empty() {
                all
            } else {
                union_all(all)
            }
        }
        Op::Function(_) | Op::ObjectAttrsStart(_) | Op::ObjectAttrsEnd(_) => Polys::new(),
    }
}

fn op_bbox(op: &Op) -> Option<Rect> {
    match op {
        Op::Line { a, b, w } => {
            let r = (*w).max(1) / 2 + 1;
            Some(Rect::from_points(*a, *b).inflate(r))
        }
        Op::Polyline { pts, w } => {
            let r = (*w).max(1) / 2 + 1;
            let bb = pts
                .iter()
                .fold(Rect::EMPTY, |acc, p| acc.union(&Rect::from_points(*p, *p)));
            (!bb.is_empty()).then(|| bb.inflate(r))
        }
        Op::Flash { c, dia } => {
            let r = (*dia).max(1) / 2 + 1;
            Some(Rect::from_points(*c, *c).inflate(r))
        }
        Op::Region { pts } => {
            let bb = pts
                .iter()
                .fold(Rect::EMPTY, |acc, p| acc.union(&Rect::from_points(*p, *p)));
            (!bb.is_empty()).then(|| bb.inflate(1))
        }
        Op::MacroFlash { c, macro_def } => {
            let mut bb = Rect::EMPTY;
            for prim in &macro_def.prims {
                match prim {
                    MacroPrim::Circle { center, dia } => {
                        let p = Point::new(c.x + center.x, c.y + center.y);
                        let r = (*dia).max(1) / 2 + 1;
                        bb = bb.union(&Rect::from_points(p, p).inflate(r));
                    }
                    MacroPrim::Outline { pts } => {
                        for q in pts {
                            let p = Point::new(c.x + q.x, c.y + q.y);
                            bb = bb.union(&Rect::from_points(p, p).inflate(1));
                        }
                    }
                    MacroPrim::Line { a, b, width } => {
                        let pa = Point::new(c.x + a.x, c.y + a.y);
                        let pb = Point::new(c.x + b.x, c.y + b.y);
                        let r = (*width).max(1) / 2 + 1;
                        bb = bb.union(&Rect::from_points(pa, pb).inflate(r));
                    }
                }
            }
            (!bb.is_empty()).then_some(bb)
        }
        Op::Function(_) | Op::ObjectAttrsStart(_) | Op::ObjectAttrsEnd(_) => None,
    }
}

fn polys_bbox(polys: &Polys) -> Rect {
    let mut bb = Rect::EMPTY;
    for ring in polys.rings() {
        for q in ring {
            let p = Point::new(q.x.round() as Nm, q.y.round() as Nm);
            bb = bb.union(&Rect::from_points(p, p));
        }
    }
    bb.inflate(2)
}
