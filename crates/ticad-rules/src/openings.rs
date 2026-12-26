//! Solder mask and solder paste opening geometry from the rule resolver (REQ_RUL_077,
//! REQ_RUL_085, ARCH_RULE_002, ARCH_OUT_002).
//!
//! Precedence follows the resolver's documented order:
//! 1. Per-object override (pad override, else footprint override for pads).
//! 2. Custom rules in priority order (last enabled matching rule wins).
//! 3. Board default (`Rules::pad_to_mask`, `pad_to_paste`, `pad_to_paste_ratio`).
//!
//! A negative margin that shrinks an opening to zero or negative size returns an empty [`Polys`]
//! without panicking.

use std::borrow::Cow;

use crate::compclass::Side;
use crate::model::{MinOptMax, RuleKind};
use crate::resolver::Resolver;
use crate::scope::{Ctx, Subject};
use crate::stored::{stored_rules, StoredRule};
use ticad_geom::index::{graphic_prims, pad_prims};
use ticad_geom::poly::{intersection, offset_ring, ring_area, stroke, End, Join, Polys, Rule};
use ticad_geom::prim::{Prim, P};
use ticad_geom::ItemRef;
use ticad_model::geom::pad_polygon;
use ticad_model::pad::resolve_mask_paste;
use ticad_model::*;

const ARC_ERR: f64 = 1000.0;

fn mask_layer(side: Side) -> LayerId {
    match side {
        Side::Top => LayerId::F_MASK,
        Side::Bottom => LayerId::B_MASK,
    }
}

fn paste_layer(side: Side) -> LayerId {
    match side {
        Side::Top => LayerId::F_PASTE,
        Side::Bottom => LayerId::B_PASTE,
    }
}

fn cu_layer(side: Side) -> LayerId {
    match side {
        Side::Top => LayerId::F_CU,
        Side::Bottom => LayerId::B_CU,
    }
}

fn pick_val(m: MinOptMax) -> Option<Nm> {
    m.opt.or(m.min).or(m.max)
}

fn ring_from_points(pts: &[Point]) -> Vec<P> {
    pts.iter().copied().map(P::from).collect()
}

fn circle_poly(center: Point, dia: Nm) -> Polys {
    if dia <= 0 {
        return Polys::new();
    }
    let r = dia as f64 / 2.0;
    let step = if r > ARC_ERR { 2.0 * (1.0 - ARC_ERR / r).acos() } else { 1.0 };
    let n = ((std::f64::consts::TAU / step).ceil() as usize).clamp(8, 360);
    let ring: Vec<P> = (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            P::new(center.x as f64 + r * t.cos(), center.y as f64 + r * t.sin())
        })
        .collect();
    Polys::ring(&ring)
}

/// Custom pad primitive grown by `d`, as the outline it covers after the expansion. An outline
/// grows by `d` on each side (its width by `2d`). A filled circle's radius grows by `d`. A filled
/// rectangle or polygon is offset as a polygon (a filled polygon also covers half its outline
/// width, so its offset includes that half). Text is not copper and is kept.
pub fn grow_prim(g: &Graphic, d: Nm) -> Vec<Graphic> {
    let half = g.width.max(1) as f64 / 2.0;
    let poly = |rings: Vec<Vec<P>>| {
        rings
            .into_iter()
            .filter(|r| r.len() >= 3)
            .map(|r| {
                let pts = r.into_iter().map(|q| Point::new(q.x.round() as Nm, q.y.round() as Nm)).collect();
                Graphic { geom: GraphicGeom::Poly(pts), filled: true, width: 0, ..g.clone() }
            })
            .collect()
    };
    let stroke = |w: Nm| if w > 0 { vec![Graphic { width: w, ..g.clone() }] } else { vec![] };
    let width2d = g.width.max(1) + 2 * d;
    match &g.geom {
        GraphicGeom::Text { .. } => vec![g.clone()],
        GraphicGeom::Simple(Shape::Circle { center, radius }) if g.filled => {
            let r = radius + d;
            if r > 0 {
                vec![Graphic { geom: GraphicGeom::Simple(Shape::Circle { center: *center, radius: r }), ..g.clone() }]
            } else {
                vec![]
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) if g.filled => {
            let c: Vec<P> = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)].into_iter().map(P::from).collect();
            let reach = d as f64 + if g.width > 0 { half } else { 0.0 };
            poly(offset_ring(&c, reach).rings())
        }
        GraphicGeom::Poly(pts) => {
            let c = ring_from_points(pts);
            let reach = d as f64 + if g.width > 0 { half } else { 0.0 };
            poly(offset_ring(&c, reach).rings())
        }
        _ => stroke(width2d),
    }
}

/// A pad outline grown by `d`, as KiCad grows a pad for a mask or paste expansion. The size grows
/// by `2d`. A corner radius that is set grows with it (radius + `d`), so rounded corners keep
/// their round rather than scaling with the size. A chamfer leg grows by `d * (2 - sqrt 2)`, the
/// exact offset of its 45-degree cut. Sharp corners stay sharp. Custom primitives grow too.
pub fn grow_shape(shape: &PadShape, size: (Nm, Nm), d: Nm) -> (PadShape, (Nm, Nm)) {
    if d == 0 {
        return (shape.clone(), size);
    }
    let grown = ((size.0 + 2 * d).max(0), (size.1 + 2 * d).max(0));
    let short = size.0.min(size.1) as f64;
    let short2 = grown.0.min(grown.1) as f64;
    let df = d as f64;
    let ratio = |len: f64| if short2 > 0.0 { (len.max(0.0) / short2).min(0.5) } else { 0.0 };
    let radius = |r: f64| if r > 0.0 { (r + df).max(0.0) } else { 0.0 };
    let shape = match shape {
        PadShape::RoundRect { rratio } => PadShape::RoundRect { rratio: ratio(radius(rratio.clamp(0.0, 0.5) * short)) },
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            let leg = chamfer_ratio * short;
            let leg = if leg > 0.0 { (leg + df * (2.0 - std::f64::consts::SQRT_2)).max(0.0) } else { 0.0 };
            PadShape::ChamferedRect { rratio: ratio(radius(rratio * short)), chamfer_ratio: ratio(leg), corners: *corners }
        }
        PadShape::RoundRectAbs { radius: r } => PadShape::RoundRectAbs { radius: (radius(*r as f64).round() as Nm).max(0) },
        PadShape::Custom { anchor_circle, prims } => {
            PadShape::Custom { anchor_circle: *anchor_circle, prims: prims.iter().flat_map(|g| grow_prim(g, d)).collect() }
        }
        other => other.clone(),
    };
    (shape, grown)
}

/// The pad on copper layer `layer` (its padstack's shape and size there), grown by `d` on every
/// side (a negative `d` shrinks it). Returns `None` when a negative margin removes the opening
/// completely.
pub fn grow_pad_checked(p: &Pad, layer: LayerId, d: Nm) -> Option<Cow<'_, Pad>> {
    if d == 0 && p.padstack.layer_shape(layer).is_none() {
        return Some(Cow::Borrowed(p));
    }
    let base = p.on_layer(layer);
    let (shape, size) = grow_shape(&base.shape, base.size, d);
    if d < 0 {
        let empty = match &shape {
            PadShape::Custom { prims, .. } => (size.0 <= 0 || size.1 <= 0) && prims.is_empty(),
            _ => size.0 <= 0 || size.1 <= 0,
        };
        if empty {
            return None;
        }
    }
    Some(Cow::Owned(Pad { shape, size, ..base }))
}

/// Append the area a geometry primitive covers to `out`. Every outline is added with positive
/// area, so overlapping ones merge under the non-zero rule however the file winds them.
pub fn prim_to_polys(prim: &Prim, out: &mut Polys) {
    match prim {
        Prim::Poly { pts } if pts.len() >= 3 => {
            if ring_area(pts) < 0.0 {
                out.push_ring(&pts.iter().rev().copied().collect::<Vec<_>>());
            } else {
                out.push_ring(pts);
            }
        }
        Prim::Cap { a, b, r } if *r > 0.0 => {
            if (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() < 1.0 {
                out.extend(circle_poly(Point::new(a.x.round() as Nm, a.y.round() as Nm), (2.0 * *r).round() as Nm));
            } else {
                out.extend(stroke(&[*a, *b], *r, Join::Round, End::Round));
            }
        }
        Prim::Arc { w, .. } if *w > 0.0 => {
            if let Some(a) = prim.arc_c() {
                let n = ((a.sweep.abs() / (2.0 * (1.0 - ARC_ERR / a.r.max(ARC_ERR * 2.0)).acos())).ceil() as usize)
                    .clamp(2, 720);
                let pts: Vec<P> = (0..=n).map(|i| a.point(i as f64 / n as f64)).collect();
                out.extend(stroke(&pts, *w, Join::Round, End::Round));
            }
        }
        _ => {}
    }
}

fn pad_to_polys(p: &Pad) -> Polys {
    let mut out = Polys::new();
    if p.size.0 > 0 && p.size.1 > 0 {
        let pts = pad_polygon(p, ARC_ERR);
        if pts.len() >= 3 {
            out.push_ring(&ring_from_points(&pts));
        }
    }
    if let PadShape::Custom { prims, .. } = &p.shape {
        for g in prims {
            let prims_vec = if matches!(g.geom, GraphicGeom::Poly(_)) && !g.filled {
                let mut gf = g.clone();
                gf.filled = true;
                graphic_prims(&gf)
            } else {
                graphic_prims(g)
            };
            for prim in &prims_vec {
                prim_to_polys(prim, &mut out);
            }
        }
    }
    out
}

impl Resolver {
    fn resolve_custom_value(
        &self,
        b: &Board,
        kind: &RuleKind,
        a: Subject<'_>,
        tech: LayerId,
        cu: LayerId,
    ) -> Option<Nm> {
        if !self.custom.iter().any(|r| r.enabled && &r.kind == kind) {
            return None;
        }
        let ctx = Ctx { b, a, bb: None, layer: Some(cu), cache: Some(&self.areas), maybe: None };
        let mut out = None;
        for r in self.custom.iter() {
            if !r.enabled || &r.kind != kind {
                continue;
            }
            let Some(v) = r.value_on(kind, Some(tech), b).or_else(|| r.value_on(kind, Some(cu), b)).and_then(pick_val) else {
                continue;
            };
            if r.condition.as_ref().is_none_or(|e| ctx.matches(e)) {
                out = Some(v);
            }
        }
        out
    }

    /// Resolved solder mask expansion (in nm) for `item` on `side`, or `None` if no mask opening
    /// should be emitted on `side` (disabled, wrong layer, or tented via).
    pub fn mask_expansion_for(&self, b: &Board, item: ItemRef, side: Side, stored: &[StoredRule]) -> Option<Nm> {
        let tech = mask_layer(side);
        let cu = cu_layer(side);
        let back = matches!(side, Side::Bottom) as usize;
        match item {
            ItemRef::Pad { fp, pad } => {
                let f = b.footprints.nth(fp as usize)?;
                let p = f.pads.get(pad as usize)?;
                if !p.layers.contains(tech) {
                    return None;
                }
                let mp = resolve_mask_paste(b, f, p);
                if !mp.mask_on[back] {
                    return None;
                }
                if let Some(ov) = p.mask_margin.or(f.overrides.mask_margin) {
                    return Some(ov);
                }
                let prims = if self.custom.iter().any(|r| r.enabled && r.kind == RuleKind::SolderMaskExpansion && r.condition.is_some()) {
                    pad_prims(p)
                } else {
                    Vec::new()
                };
                Some(
                    self.resolve_custom_value(
                        b,
                        &RuleKind::SolderMaskExpansion,
                        Subject { item, net: p.net, prims: &prims },
                        tech,
                        cu,
                    )
                    .unwrap_or(b.rules.pad_to_mask),
                )
            }
            ItemRef::Via(via) => {
                let v = b.vias.nth(via as usize)?;
                let reaches = if side == Side::Top { v.layers.0 == LayerId::F_CU } else { v.layers.1 == LayerId::B_CU };
                if !reaches || !Resolver::via_mask_open(b, stored, via, tech) {
                    return None;
                }
                let prims = if self.custom.iter().any(|r| r.enabled && r.kind == RuleKind::SolderMaskExpansion && r.condition.is_some()) {
                    vec![Prim::cap(v.pos, v.pos, v.size / 2)]
                } else {
                    Vec::new()
                };
                Some(
                    self.resolve_custom_value(
                        b,
                        &RuleKind::SolderMaskExpansion,
                        Subject { item, net: v.net, prims: &prims },
                        tech,
                        cu,
                    )
                    .unwrap_or(b.rules.pad_to_mask),
                )
            }
            _ => None,
        }
    }

    /// Resolved solder paste expansion (in nm, combining absolute margin and ratio) for `pad` on
    /// `side`, or `None` if no paste opening should be emitted on `side`.
    pub fn paste_expansion_for(&self, b: &Board, item: ItemRef, side: Side) -> Option<Nm> {
        let ItemRef::Pad { fp, pad } = item else { return None };
        let tech = paste_layer(side);
        let cu = cu_layer(side);
        let back = matches!(side, Side::Bottom) as usize;
        let f = b.footprints.nth(fp as usize)?;
        let p = f.pads.get(pad as usize)?;
        if !p.layers.contains(tech) {
            return None;
        }
        let mp = resolve_mask_paste(b, f, p);
        if !mp.paste_on[back] {
            return None;
        }
        let need_prims = self.custom.iter().any(|r| {
            r.enabled
                && matches!(r.kind, RuleKind::SolderPasteAbsMargin | RuleKind::SolderPasteRelMargin)
                && r.condition.is_some()
        });
        let prims = if need_prims { pad_prims(p) } else { Vec::new() };

        let abs_margin = p
            .mask_paste
            .paste_margin
            .or(f.overrides.paste_margin)
            .or_else(|| {
                self.resolve_custom_value(
                    b,
                    &RuleKind::SolderPasteAbsMargin,
                    Subject { item, net: p.net, prims: &prims },
                    tech,
                    cu,
                )
            })
            .unwrap_or(b.rules.pad_to_paste);

        let ratio = p
            .mask_paste
            .paste_ratio
            .or(f.mask_paste.paste_ratio)
            .or_else(|| {
                self.resolve_custom_value(
                    b,
                    &RuleKind::SolderPasteRelMargin,
                    Subject { item, net: p.net, prims: &prims },
                    tech,
                    cu,
                )
                .map(|ppm| ppm as f64 / 1_000_000.0)
            })
            .unwrap_or(b.rules.pad_to_paste_ratio);

        let (w, h) = p.size_on(cu);
        let short = w.min(h) as f64;
        Some(abs_margin + (ratio * short).round() as Nm)
    }

    /// Solder mask opening polygons of `item` (pad or via) on `side`, after applying the resolved
    /// expansion. Returns an empty [`Polys`] when the opening is suppressed or shrunk to nothing.
    pub fn mask_opening(&self, b: &Board, item: ItemRef, side: Side) -> Polys {
        let stored = stored_rules(b);
        let Some(exp) = self.mask_expansion_for(b, item, side, &stored) else {
            return Polys::new();
        };
        match item {
            ItemRef::Pad { fp, pad } => {
                let Some(p) = b.footprints.nth(fp as usize).and_then(|f| f.pads.get(pad as usize)) else {
                    return Polys::new();
                };
                let Some(grown) = grow_pad_checked(p, cu_layer(side), exp) else {
                    return Polys::new();
                };
                pad_to_polys(&grown)
            }
            ItemRef::Via(via) => {
                let Some(v) = b.vias.nth(via as usize) else {
                    return Polys::new();
                };
                circle_poly(v.pos, v.size() + 2 * exp)
            }
            _ => Polys::new(),
        }
    }

    /// Solder paste opening polygons of `pad` on `side`, after applying the resolved absolute
    /// margin and ratio. Returns an empty [`Polys`] when the opening is suppressed or shrunk to
    /// nothing.
    pub fn paste_opening(&self, b: &Board, pad: ItemRef, side: Side) -> Polys {
        let Some(exp) = self.paste_expansion_for(b, pad, side) else {
            return Polys::new();
        };
        let ItemRef::Pad { fp, pad: pi } = pad else {
            return Polys::new();
        };
        let Some(p) = b.footprints.nth(fp as usize).and_then(|f| f.pads.get(pi as usize)) else {
            return Polys::new();
        };
        let Some(grown) = grow_pad_checked(p, cu_layer(side), exp) else {
            return Polys::new();
        };
        pad_to_polys(&grown)
    }

    /// Window-pane paste for an SMD pad that omits the paste layer itself: the paste openings of
    /// `PadKind::Aperture` pads in the same footprint on `side` that overlap its copper
    /// (REQ_LIB_017). These openings belong to the aperture pads, so outputs must not plot them
    /// again for `pad`; checks use this to tell "paste supplied by apertures" from "no paste".
    pub fn window_pane_paste_opening(&self, b: &Board, pad: ItemRef, side: Side) -> Polys {
        let ItemRef::Pad { fp, pad: pi } = pad else {
            return Polys::new();
        };
        let Some(f) = b.footprints.nth(fp as usize) else {
            return Polys::new();
        };
        let Some(p) = f.pads.get(pi as usize) else {
            return Polys::new();
        };
        let cu = cu_layer(side);
        let tech = paste_layer(side);
        if p.kind != PadKind::Smd || !p.layers.contains(cu) || p.layers.contains(tech) {
            return Polys::new();
        }
        let back = matches!(side, Side::Bottom) as usize;
        if !resolve_mask_paste(b, f, p).paste_on[back] {
            return Polys::new();
        }
        let cu_polys = pad_to_polys(&p.on_layer(cu));
        if cu_polys.is_empty() {
            return Polys::new();
        }
        let mut out = Polys::new();
        for (ap_idx, ap) in f.pads.iter().enumerate() {
            if ap.kind != PadKind::Aperture || !ap.layers.contains(tech) {
                continue;
            }
            let ap_item = ItemRef::Pad { fp, pad: ap_idx as u32 };
            let ap_polys = self.paste_opening(b, ap_item, side);
            if !ap_polys.is_empty()
                && !intersection(cu_polys.clone(), ap_polys.clone(), Rule::NonZero).is_empty()
            {
                out.extend(ap_polys);
            }
        }
        out
    }

    /// Board-level minimum solder mask web width (in nm).
    pub fn min_mask_web(&self, b: &Board) -> Nm {
        b.rules.min_mask_web
    }

    /// Board-level solder mask-to-copper clearance (in nm).
    pub fn mask_to_copper_clearance(&self, b: &Board) -> Nm {
        b.rules.mask_to_copper_clearance
    }
}

/// Solder mask opening polygons of `item` (pad or via) on `side`.
pub fn mask_opening(board: &Board, item: ItemRef, side: Side) -> Polys {
    Resolver::new(board).mask_opening(board, item, side)
}

/// Solder paste opening polygons of `pad` on `side`.
pub fn paste_opening(board: &Board, pad: ItemRef, side: Side) -> Polys {
    Resolver::new(board).paste_opening(board, pad, side)
}

/// Board-level minimum solder mask web width (in nm).
pub fn min_mask_web(board: &Board) -> Nm {
    Resolver::new(board).min_mask_web(board)
}

/// Board-level solder mask-to-copper clearance (in nm).
pub fn mask_to_copper_clearance(board: &Board) -> Nm {
    Resolver::new(board).mask_to_copper_clearance(board)
}
