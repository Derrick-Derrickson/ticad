//! Unused-layer pad removal (`REQ_RTE_105`, `REQ_LIB_030`).
//!
//! Single source of truth for whether a via or through-hole pad has copper on a given layer:
//! [`copper_on`] is called by the renderer, the DRC clearance check, zone fill, and the Gerber
//! writer.

use std::collections::HashMap;
use ticad_geom::index::{pad_prims, via_layers};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::board::{NetId, PadKind, UnusedLayers, Via};
use ticad_model::{Board, LayerId, LayerSet, Point, Rect};

use crate::{Connectivity, CONNECTIVITY_EPS_NM};

/// Unused-layer pad removal mode for a via or through-hole pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnusedLayerMode {
    /// Keep the copper annulus on every layer in the span.
    KeepAll,
    /// Remove the copper annulus on every layer where the item has no connection.
    RemoveAll,
    /// Keep the copper annulus on the start and end layers, and remove unconnected inner layers.
    KeepStartAndEnd,
}

impl UnusedLayerMode {
    /// Parse a mode name (`keep_all`, `remove_all`, `keep_end_layers` / `keep_start_end`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "keep_all" | "keep" => Some(Self::KeepAll),
            "remove_all" | "remove" => Some(Self::RemoveAll),
            "keep_end_layers" | "keep_start_end" | "keep_start_and_end" => Some(Self::KeepStartAndEnd),
            _ => None,
        }
    }

    /// Canonical string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeepAll => "keep_all",
            Self::RemoveAll => "remove_all",
            Self::KeepStartAndEnd => "keep_end_layers",
        }
    }

    /// Convert from [`UnusedLayers`].
    pub fn from_unused_layers(u: &UnusedLayers) -> Self {
        if !u.remove {
            Self::KeepAll
        } else if u.keep_end_layers {
            Self::KeepStartAndEnd
        } else {
            Self::RemoveAll
        }
    }

    /// Apply this mode to an [`UnusedLayers`], preserving `zone_connections`.
    pub fn apply(self, u: &mut UnusedLayers) {
        match self {
            Self::KeepAll => {
                u.remove = false;
                u.keep_end_layers = false;
            }
            Self::RemoveAll => {
                u.remove = true;
                u.keep_end_layers = false;
            }
            Self::KeepStartAndEnd => {
                u.remove = true;
                u.keep_end_layers = true;
            }
        }
    }
}

/// Returns `true` if any via or through-hole pad on `b` has unused-layer removal enabled.
pub fn any_unused_pad_removal(b: &Board) -> bool {
    b.vias.iter().any(|v| v.unused.remove)
        || b.footprints.iter().any(|f| f.pads.iter().any(|p| p.kind == PadKind::ThruHole && p.unused.remove))
}

fn via_span_contains(b: &Board, v: &Via, layer: LayerId) -> bool {
    let stack = b.copper_stack();
    via_layers(&stack, v).contains(layer)
}

/// Returns `true` if `item` has a copper annulus (pad/via copper) on `layer` after applying
/// unused-layer pad removal against `connectivity`.
///
/// For a via or through-hole pad with unused-layer removal enabled, returns `false` on layers
/// where it has no connection (unless the layer is a start/end layer in `KeepStartAndEnd` mode).
/// Returns `false` for non-copper layers, layers outside the item's span, and non-plated or
/// aperture-only pads.
pub fn copper_on(b: &Board, item: ItemRef, layer: LayerId, connectivity: Option<&Connectivity>) -> bool {
    if !layer.is_copper() {
        return false;
    }
    match item {
        ItemRef::Via(i) => {
            let Some(v) = b.vias.nth(i as usize) else {
                return false;
            };
            if !via_span_contains(b, v, layer) {
                return false;
            }
            if !v.unused.remove {
                return true;
            }
            if v.unused.keep_end_layers && (layer == v.layers.0 || layer == v.layers.1) {
                return true;
            }
            if v.unused.zone_connections.contains(layer) {
                return true;
            }
            connectivity.is_some_and(|c| c.is_connected_on(item, layer))
        }
        ItemRef::Pad { fp, pad } => {
            let Some(p) = b.footprints.nth(fp as usize).and_then(|f| f.pads.get(pad as usize)) else {
                return false;
            };
            if p.kind == PadKind::NpThruHole || p.kind.is_aperture_only() || !p.layers.contains(layer) {
                return false;
            }
            if p.kind != PadKind::ThruHole || !p.unused.remove {
                return true;
            }
            if p.unused.keep_end_layers {
                let stack = b.copper_stack();
                let first = stack.iter().copied().find(|l| p.layers.contains(*l));
                let last = stack.iter().rev().copied().find(|l| p.layers.contains(*l));
                if Some(layer) == first || Some(layer) == last {
                    return true;
                }
            }
            if p.unused.zone_connections.contains(layer) {
                return true;
            }
            connectivity.is_some_and(|c| c.is_connected_on(item, layer))
        }
        _ => false,
    }
}

fn prims_bbox(prims: &[Prim]) -> Rect {
    let mut r = Rect::EMPTY;
    for p in prims {
        r = r.union(&p.bbox());
    }
    r
}

fn is_layer_connected(
    idx: &CopperIndex,
    item: ItemRef,
    net: NetId,
    anchor: Point,
    layer: LayerId,
    prims: &[Prim],
    cand: &mut Vec<(u32, u32)>,
) -> bool {
    let r = prims_bbox(prims).inflate(1);
    cand.clear();
    idx.query_nonfill(layer, &r, cand);
    for &(j, _) in cand.iter() {
        let jt = &idx.items[j as usize];
        if jt.hole_only || jt.item == item || !(jt.net == net || jt.has_net(net)) || !jt.bbox.intersects(&r) {
            continue;
        }
        if idx.gap_prims_item(prims, layer, j, 1.0) <= CONNECTIVITY_EPS_NM {
            return true;
        }
    }
    idx.net_fills_containing(layer, net, anchor.into()).next().is_some()
}

/// Compute the set of copper layers on which each via or through-hole pad (with unused-layer
/// removal enabled) has a copper connection in `idx`.
pub(crate) fn compute_item_layers(b: &Board, idx: &CopperIndex) -> HashMap<ItemRef, LayerSet> {
    let mut out = HashMap::new();
    if !any_unused_pad_removal(b) {
        return out;
    }
    let stack = b.copper_stack();
    let mut copper_mask = LayerSet::EMPTY;
    for &l in &stack {
        copper_mask.insert(l);
    }
    let mut cand = Vec::new();

    for (vi, v) in b.vias.iter().enumerate() {
        if !v.unused.remove || v.net.is_none() {
            continue;
        }
        let item = ItemRef::Via(vi as u32);
        let span = via_layers(&stack, v);
        let mut connected = LayerSet::EMPTY;
        for l in span.iter() {
            if v.unused.zone_connections.contains(l) {
                connected.insert(l);
                continue;
            }
            let prims = [Prim::cap(v.pos, v.pos, v.size_on(l) / 2)];
            if is_layer_connected(idx, item, v.net, v.pos, l, &prims, &mut cand) {
                connected.insert(l);
            }
        }
        if !connected.is_empty() {
            out.insert(item, connected);
        }
    }

    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if p.kind != PadKind::ThruHole || !p.unused.remove || p.net.is_none() {
                continue;
            }
            let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            let span = p.layers.intersect(copper_mask);
            let mut connected = LayerSet::EMPTY;
            for l in span.iter() {
                if p.unused.zone_connections.contains(l) {
                    connected.insert(l);
                    continue;
                }
                let prims = if p.padstack.is_per_layer() {
                    pad_prims(&p.on_layer(l))
                } else {
                    pad_prims(p)
                };
                if is_layer_connected(idx, item, p.net, p.pos, l, &prims, &mut cand) {
                    connected.insert(l);
                }
            }
            if !connected.is_empty() {
                out.insert(item, connected);
            }
        }
    }

    out
}
