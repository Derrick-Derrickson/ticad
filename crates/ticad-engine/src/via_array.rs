//! Rectangular and circular via arrays placed in one commit with step checking
//! (T2.493, REQ_RTE_120, ARCH_ROUTE_007).

use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_drc::{describe, holes, DRC_EPSILON};
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{LayerId, NetId};
use ticad_route::via::via_for;
use ticad_route::{Route, RouteSettings, Start};
use ticad_rules::{Resolver, Subject};

use crate::array::MAX_ARRAY_CELLS;
use crate::EngineError;

/// Geometry of a via array.
#[derive(Clone, Debug, PartialEq)]
pub enum ViaArrayShape {
    /// Rectangular grid of `rows x cols` vias spaced by `(dx, dy)` from `origin`.
    Rect {
        rows: usize,
        cols: usize,
        dx: Nm,
        dy: Nm,
    },
    /// Circular (polar) ring of `count` vias at `radius` around `origin`, starting at `start_deg`.
    Polar {
        count: usize,
        radius: Nm,
        start_deg: f64,
    },
}

/// Parameters for [`place_via_array`].
#[derive(Clone, Debug, PartialEq)]
pub struct ViaArrayOptions {
    pub shape: ViaArrayShape,
    pub origin: Point,
    pub net: NetId,
    /// Optional `(from_layer, to_layer)` span; `None` selects the outermost copper layers.
    pub layers: Option<(LayerId, LayerId)>,
    /// Optional explicit `(size, drill)` in nm; `None` uses rule-driven [`via_for`].
    pub style: Option<(Nm, Nm)>,
    /// When true, any rejected position causes the entire array to be refused.
    pub strict: bool,
}

/// A candidate position rejected by the step check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedPosition {
    pub index: usize,
    pub pos: Point,
    pub reason: String,
}

/// Result of [`place_via_array`].
#[derive(Clone, Debug, PartialEq)]
pub struct ViaArrayResult {
    pub ops: Vec<Op>,
    pub placed: usize,
    pub skipped: usize,
    pub rejected: Vec<RejectedPosition>,
}

fn validate_options(snapshot: &Snapshot, opts: &ViaArrayOptions) -> Result<(LayerId, LayerId), EngineError> {
    let b = &snapshot.board;
    if (opts.net.0 as usize) >= b.nets.len() {
        return Err(EngineError(format!("invalid net id {}", opts.net.0)));
    }
    if let Some((size, drill)) = opts.style
        && (drill <= 0 || size <= drill)
    {
        return Err(EngineError(format!(
            "via style must have size > drill > 0 (got {}/{})",
            fmt_mm(size),
            fmt_mm(drill)
        )));
    }
    match &opts.shape {
        ViaArrayShape::Rect { rows, cols, .. } => {
            if *rows == 0 || *cols == 0 {
                return Err(EngineError("rows and cols must be at least 1".into()));
            }
            if rows.saturating_mul(*cols) > MAX_ARRAY_CELLS {
                return Err(EngineError(format!(
                    "via array size {rows}x{cols} exceeds maximum of {MAX_ARRAY_CELLS}"
                )));
            }
        }
        ViaArrayShape::Polar {
            count,
            radius,
            start_deg,
        } => {
            if *count == 0 {
                return Err(EngineError("count must be at least 1".into()));
            }
            if *count > MAX_ARRAY_CELLS {
                return Err(EngineError(format!(
                    "via array count {count} exceeds maximum of {MAX_ARRAY_CELLS}"
                )));
            }
            if *radius < 0 {
                return Err(EngineError("radius must be >= 0".into()));
            }
            if !start_deg.is_finite() {
                return Err(EngineError("start angle must be finite".into()));
            }
        }
    }
    if let Some(layers) = opts.layers {
        Ok(layers)
    } else {
        let stack = b.copper_stack();
        if stack.len() < 2 {
            return Err(EngineError(
                "board needs at least two copper layers to place vias".into(),
            ));
        }
        Ok((stack[0], stack[stack.len() - 1]))
    }
}

fn candidate_positions(opts: &ViaArrayOptions) -> Result<Vec<Point>, EngineError> {
    match &opts.shape {
        ViaArrayShape::Rect { rows, cols, dx, dy } => {
            let mut pts = Vec::with_capacity(rows * cols);
            for r in 0..*rows {
                let y = opts
                    .origin
                    .y
                    .checked_add((r as i64).checked_mul(*dy).ok_or_else(|| {
                        EngineError("via array Y coordinate overflow".into())
                    })?)
                    .ok_or_else(|| EngineError("via array Y coordinate overflow".into()))?;
                for c in 0..*cols {
                    let x = opts
                        .origin
                        .x
                        .checked_add((c as i64).checked_mul(*dx).ok_or_else(|| {
                            EngineError("via array X coordinate overflow".into())
                        })?)
                        .ok_or_else(|| EngineError("via array X coordinate overflow".into()))?;
                    pts.push(Point::new(x, y));
                }
            }
            Ok(pts)
        }
        ViaArrayShape::Polar {
            count,
            radius,
            start_deg,
        } => {
            let mut pts = Vec::with_capacity(*count);
            let step = 360.0 / (*count as f64);
            let r = *radius as f64;
            for i in 0..*count {
                let ang = (start_deg + (i as f64) * step).to_radians();
                let x = opts.origin.x + (r * ang.cos()).round() as i64;
                let y = opts.origin.y + (r * ang.sin()).round() as i64;
                pts.push(Point::new(x, y));
            }
            Ok(pts)
        }
    }
}

struct CheckCtx<'a> {
    snapshot: &'a Snapshot,
    route: &'a Route,
    idx: &'a CopperIndex,
    res: &'a Resolver,
    net: NetId,
    stack: &'a [LayerId],
    existing_holes: &'a [(ItemRef, P, P, f64)],
}

struct AcceptedVia {
    pos: P,
    half_drill: f64,
    prim: Prim,
    hole_prim: Prim,
    layers: Vec<LayerId>,
}

fn check_position(
    ctx: &CheckCtx<'_>,
    accepted: &[AcceptedVia],
    pos: Point,
    pad: &ticad_route::via::Padstack,
) -> Option<String> {
    let b = &ctx.snapshot.board;
    let via_layers = pad.span_layers(ctx.stack);
    let prim = Prim::cap(pos, pos, pad.size / 2);
    if let Some(blocker) = ctx.route.check_item(b, ctx.idx, &prim, &via_layers, true) {
        if blocker.required > 0 {
            return Some(format!(
                "{} (required {}, actual {})",
                blocker.what,
                fmt_mm(blocker.required),
                fmt_mm(blocker.actual)
            ));
        }
        return Some(blocker.what);
    }

    let min_h2h = b.rules.min_hole_to_hole as f64;
    let hp = P::from(pos);
    let half_drill = pad.drill as f64 / 2.0;

    for &(it, a, c, r) in ctx.existing_holes {
        let ci = P::new((a.x + c.x) * 0.5, (a.y + c.y) * 0.5);
        if hp.sub(ci).len() <= 1.0 {
            return Some(format!("co-located with hole of {}", describe(b, it)));
        }
        let d = ticad_geom::prim::pt_seg(hp, a, c) - r - half_drill;
        if (min_h2h > 0.0 && d < min_h2h - DRC_EPSILON) || d < 0.0 {
            return Some(format!(
                "hole-to-hole clearance to {} (required {}, actual {})",
                describe(b, it),
                fmt_mm(min_h2h as Nm),
                fmt_mm(d.max(0.0) as Nm)
            ));
        }
    }

    for prev in accepted {
        let dist = hp.sub(prev.pos).len();
        if dist <= 1.0 {
            return Some("co-located with another via in array".into());
        }
        let d = dist - prev.half_drill - half_drill;
        if (min_h2h > 0.0 && d < min_h2h - DRC_EPSILON) || d < 0.0 {
            return Some(format!(
                "hole-to-hole clearance to another via in array (required {}, actual {})",
                fmt_mm(min_h2h as Nm),
                fmt_mm(d.max(0.0) as Nm)
            ));
        }
    }

    // Two no-net vias are not exempt in DRC, so check copper-to-copper and hole-to-copper
    // clearances against vias already accepted in this array.
    if ctx.net.is_none() {
        let hole_prim = Prim::cap(pos, pos, pad.drill / 2);
        let me = Subject {
            item: ItemRef::Via(u32::MAX),
            net: ctx.net,
            prims: std::slice::from_ref(&prim),
        };
        let h_me = Subject {
            item: ItemRef::Via(u32::MAX),
            net: ctx.net,
            prims: std::slice::from_ref(&hole_prim),
        };
        for prev in accepted {
            let them = Subject {
                item: ItemRef::Via(u32::MAX),
                net: ctx.net,
                prims: std::slice::from_ref(&prev.prim),
            };
            let h_them = Subject {
                item: ItemRef::Via(u32::MAX),
                net: ctx.net,
                prims: std::slice::from_ref(&prev.hole_prim),
            };
            for &l in &via_layers {
                if !prev.layers.contains(&l) {
                    continue;
                }
                let req = ctx.res.clearance(b, me, them, Some(l));
                let g = gap(&prim, &prev.prim);
                if g < req as f64 - DRC_EPSILON {
                    return Some(format!(
                        "clearance to another via in array on {l} (required {}, actual {})",
                        fmt_mm(req),
                        fmt_mm(g.max(0.0) as Nm)
                    ));
                }
                let h_req = ctx.res.hole_clearance(b, h_me, true, them, false, Some(l));
                let h_g = gap(&hole_prim, &prev.prim);
                if h_g < h_req as f64 - DRC_EPSILON {
                    return Some(format!(
                        "hole clearance to another via in array on {l} (required {}, actual {})",
                        fmt_mm(h_req),
                        fmt_mm(h_g.max(0.0) as Nm)
                    ));
                }
                let h_req_rev = ctx.res.hole_clearance(b, h_them, true, me, false, Some(l));
                let h_g_rev = gap(&prev.hole_prim, &prim);
                if h_g_rev < h_req_rev as f64 - DRC_EPSILON {
                    return Some(format!(
                        "hole clearance to another via in array on {l} (required {}, actual {})",
                        fmt_mm(h_req_rev),
                        fmt_mm(h_g_rev.max(0.0) as Nm)
                    ));
                }
            }
        }
    }

    None
}

/// Plan a rectangular or circular array of vias in one commit.
///
/// Each candidate position is checked against clearances, keepouts, board outline/edges, and
/// hole-to-hole rules using the route step check. Rejected positions are skipped and counted,
/// or if `opts.strict` is true the entire array is refused.
pub fn place_via_array(
    snapshot: &Snapshot,
    opts: &ViaArrayOptions,
) -> Result<ViaArrayResult, EngineError> {
    let (from_layer, to_layer) = validate_options(snapshot, opts)?;
    let positions = candidate_positions(opts)?;
    let b = &snapshot.board;
    let net_name = b.net_name(opts.net);

    let owned_idx;
    let idx = if let Some(idx) = snapshot.index() {
        idx.as_ref()
    } else {
        owned_idx = CopperIndex::build(b);
        &owned_idx
    };

    let route = Route::begin_on(
        Arc::new(snapshot.clone()),
        Start::Point {
            at: opts.origin,
            layer: from_layer,
            net: Some(net_name),
        },
        Some(from_layer),
        None,
        RouteSettings::default(),
    )
    .map_err(|e| EngineError(e.0))?;

    let stack = b.copper_stack();
    let existing_holes = holes(b);
    let res = Resolver::new(b);
    let ctx = CheckCtx {
        snapshot,
        route: &route,
        idx,
        res: &res,
        net: opts.net,
        stack: &stack,
        existing_holes: &existing_holes,
    };
    let mut accepted: Vec<AcceptedVia> = Vec::with_capacity(positions.len());
    let mut ops = Vec::with_capacity(positions.len());
    let mut rejected = Vec::new();
    let mut placed = 0usize;
    let needs_chain = b.stack.spans_between(
        b.stack.layer(&from_layer.name()).map_or(ticad_model::stack::LayerUid(0), |l| l.uid),
        b.stack.layer(&to_layer.name()).map_or(ticad_model::stack::LayerUid(0), |l| l.uid),
    )
    .iter()
    .find_map(|s| match s.kind {
        ticad_model::stack::ViaKind::StackedMicro => Some(ticad_route::MicroviaStyle::Stacked),
        ticad_model::stack::ViaKind::StaggeredMicro => Some(ticad_route::MicroviaStyle::Staggered),
        _ => None,
    });

    for (index, pos) in positions.into_iter().enumerate() {
        if let Some(style) = needs_chain {
            let offset = match style {
                ticad_route::MicroviaStyle::Stacked => Point::ZERO,
                ticad_route::MicroviaStyle::Staggered => {
                    let probe = [Prim::cap(pos, pos, 1)];
                    let subj = Subject { item: ItemRef::Via(u32::MAX), net: opts.net, prims: &probe };
                    let vs = res.via_style(b, subj);
                    let step = vs.size.max(b.rules.min_hole_to_hole + vs.drill).max(1);
                    Point::new(step, 0)
                }
            };
            let mut chain = ticad_route::microvia_chain(snapshot, opts.net, from_layer, to_layer, pos, style, offset)
                .map_err(|e| EngineError(e.0))?;
            if let Some((size, drill)) = opts.style {
                for v in &mut chain.vias {
                    v.size = size;
                    v.drill = drill;
                }
            }
            let mut bad_reason = None;
            for v in &chain.vias {
                let pad = ticad_route::Padstack {
                    kind: ticad_model::stack::ViaKind::Micro,
                    span_name: String::new(),
                    layers: v.layers,
                    size: v.size,
                    drill: v.drill,
                    padstack: v.padstack.clone(),
                };
                if let Some(reason) = check_position(&ctx, &accepted, v.pos, &pad) {
                    bad_reason = Some(reason);
                    break;
                }
            }
            if let Some(reason) = bad_reason {
                if opts.strict {
                    return Err(EngineError(format!(
                        "strict mode: position #{} at ({}, {}) rejected: {reason}",
                        index + 1,
                        fmt_mm(pos.x),
                        fmt_mm(pos.y),
                    )));
                }
                rejected.push(RejectedPosition { index, pos, reason });
            } else {
                for v in &chain.vias {
                    accepted.push(AcceptedVia {
                        pos: P::from(v.pos),
                        half_drill: v.drill as f64 / 2.0,
                        prim: Prim::cap(v.pos, v.pos, v.size / 2),
                        hole_prim: Prim::cap(v.pos, v.pos, v.drill / 2),
                        layers: ticad_route::via::span_layers_of(&stack, v.layers),
                    });
                }
                ops.extend(chain.to_ops());
                placed += 1;
            }
            continue;
        }
        let mut pad = via_for(snapshot, opts.net, from_layer, to_layer, pos)
            .map_err(|e| EngineError(e.0))?;
        if let Some((size, drill)) = opts.style {
            pad.size = size;
            pad.drill = drill;
        }
        if let Some(reason) = check_position(&ctx, &accepted, pos, &pad) {
            if opts.strict {
                return Err(EngineError(format!(
                    "strict mode: position #{} at ({}, {}) rejected: {reason}",
                    index + 1,
                    fmt_mm(pos.x),
                    fmt_mm(pos.y),
                )));
            }
            rejected.push(RejectedPosition { index, pos, reason });
        } else {
            accepted.push(AcceptedVia {
                pos: P::from(pos),
                half_drill: pad.drill as f64 / 2.0,
                prim: Prim::cap(pos, pos, pad.size / 2),
                hole_prim: Prim::cap(pos, pos, pad.drill / 2),
                layers: pad.span_layers(&stack),
            });
            ops.push(Op::AddVia(pad.to_via(pos, opts.net, new_uuid())));
            placed += 1;
        }
    }

    Ok(ViaArrayResult {
        placed,
        skipped: rejected.len(),
        ops,
        rejected,
    })
}
