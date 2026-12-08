//! Free-standing via placement with zone-net inheritance and step checking
//! (T2.489, REQ_RTE_114, ARCH_ROUTE_007, ARCH_CONN_001).

use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_drc::{describe, holes, DRC_EPSILON};
use ticad_geom::poly::{self, Polys};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{Board, LayerId, NetId, Via};
use ticad_route::via::{span_layers_of, via_for};
use ticad_route::{Route, RouteSettings, Start};

use crate::EngineError;

/// Options for [`place_free_via`].
#[derive(Clone, Debug, PartialEq)]
pub struct FreeViaOptions {
    pub pos: Point,
    /// Optional `(from_layer, to_layer)` span; `None` selects the outermost copper layers.
    pub layers: Option<(LayerId, LayerId)>,
    /// Optional explicit net; `None` takes the net of the highest-priority enclosing zone on the via's layers.
    pub net: Option<NetId>,
}

/// Result of [`place_free_via`].
#[derive(Clone, Debug, PartialEq)]
pub struct FreeViaResult {
    pub ops: Vec<Op>,
    pub net: NetId,
    pub layers: (LayerId, LayerId),
    pub via: Via,
}

/// Return the net of the highest-priority copper zone whose outline contains `pos` on any of
/// `layers`, or [`NetId::NONE`] if no zone qualifies.
pub fn zone_net_at(board: &Board, pos: Point, layers: &[LayerId]) -> NetId {
    let pt = P::from(pos);
    let mut best: Option<(u32, NetId)> = None;
    for z in &board.zones {
        if z.keepout.is_some() || z.net.is_none() || z.outline.is_empty() {
            continue;
        }
        if !layers.iter().any(|&l| z.layers.contains(l)) {
            continue;
        }
        let rings: Vec<Vec<P>> = z
            .outline
            .iter()
            .filter(|r| r.len() >= 3)
            .map(|r| r.iter().map(|p| P::from(*p)).collect())
            .collect();
        if rings.is_empty() {
            continue;
        }
        let polys = Polys::from(rings);
        if poly::contains(&polys, pt) && best.is_none_or(|(pri, _)| z.priority > pri) {
            best = Some((z.priority, z.net));
        }
    }
    best.map_or(NetId::NONE, |(_, net)| net)
}

/// Place a single free-standing via at `opts.pos`, inheriting the highest-priority enclosing
/// zone's net when `opts.net` is `None`, and validating clearances with the route step check.
pub fn place_free_via(
    snapshot: &Snapshot,
    opts: &FreeViaOptions,
) -> Result<FreeViaResult, EngineError> {
    let b = &snapshot.board;
    if let Some(net) = opts.net
        && (net.0 as usize) >= b.nets.len()
    {
        return Err(EngineError(format!("invalid net id {}", net.0)));
    }

    let stack = b.copper_stack();
    let (from_layer, to_layer) = match opts.layers {
        Some(layers) => layers,
        None => {
            if stack.len() < 2 {
                return Err(EngineError(
                    "board needs at least two copper layers to place vias".into(),
                ));
            }
            (stack[0], stack[stack.len() - 1])
        }
    };

    let span_layers = span_layers_of(&stack, (from_layer, to_layer));
    let net = opts
        .net
        .unwrap_or_else(|| zone_net_at(b, opts.pos, &span_layers));

    let pad = via_for(snapshot, net, from_layer, to_layer, opts.pos)
        .map_err(|e| EngineError(e.0))?;
    let via_layers = pad.span_layers(&stack);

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
            at: opts.pos,
            layer: from_layer,
            net: Some(b.net_name(net)),
        },
        Some(from_layer),
        None,
        RouteSettings::default(),
    )
    .map_err(|e| EngineError(e.0))?;

    let prim = Prim::cap(opts.pos, opts.pos, pad.size / 2);
    if let Some(blocker) = route.check_item(b, idx, &prim, &via_layers, true) {
        if blocker.required > 0 {
            return Err(EngineError(format!(
                "via at ({}, {}) blocked: {} (required {}, actual {})",
                fmt_mm(opts.pos.x),
                fmt_mm(opts.pos.y),
                blocker.what,
                fmt_mm(blocker.required),
                fmt_mm(blocker.actual)
            )));
        }
        return Err(EngineError(format!(
            "via at ({}, {}) blocked: {}",
            fmt_mm(opts.pos.x),
            fmt_mm(opts.pos.y),
            blocker.what
        )));
    }

    let min_h2h = b.rules.min_hole_to_hole as f64;
    let hp = P::from(opts.pos);
    let half_drill = pad.drill as f64 / 2.0;
    for (it, a, c, r) in holes(b) {
        let ci = P::new((a.x + c.x) * 0.5, (a.y + c.y) * 0.5);
        if hp.sub(ci).len() <= 1.0 {
            return Err(EngineError(format!(
                "via at ({}, {}) co-located with hole of {}",
                fmt_mm(opts.pos.x),
                fmt_mm(opts.pos.y),
                describe(b, it)
            )));
        }
        let d = ticad_geom::prim::pt_seg(hp, a, c) - r - half_drill;
        if (min_h2h > 0.0 && d < min_h2h - DRC_EPSILON) || d < 0.0 {
            return Err(EngineError(format!(
                "via at ({}, {}) violates hole-to-hole clearance to {} (required {}, actual {})",
                fmt_mm(opts.pos.x),
                fmt_mm(opts.pos.y),
                describe(b, it),
                fmt_mm(min_h2h as Nm),
                fmt_mm(d.max(0.0) as Nm)
            )));
        }
    }

    let via = pad.to_via(opts.pos, net, new_uuid());
    let layers = via.layers;
    let ops = vec![Op::AddVia(via.clone())];
    Ok(FreeViaResult {
        ops,
        net,
        layers,
        via,
    })
}
