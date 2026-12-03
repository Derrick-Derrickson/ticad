//! Unused-layer pad removal (`REQ_RTE_105`, `REQ_LIB_030`).
//!
//! Single source of truth for whether a via or through-hole pad has copper on a given layer:
//! [`copper_on`] is called by the renderer, the DRC clearance check, zone fill, and the Gerber
//! writer.

use std::collections::HashMap;
use ticad_geom::index::via_layers;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{PadKind, UnusedLayers, Via};
use ticad_model::{Board, LayerId, LayerSet};

use crate::Connectivity;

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

/// Record the copper layers on which each via or through-hole pad (with unused-layer removal
/// enabled) has a flashed copper item in `idx`.
///
/// `CopperIndex::build` runs `split_flash` with the full copper-connectivity predicate, so reading
/// `!it.hole_only` from `idx` guarantees `copper_on` and `CopperIndex` never disagree.
pub(crate) fn compute_item_layers(b: &Board, idx: &CopperIndex) -> HashMap<ItemRef, LayerSet> {
    let mut out = HashMap::new();
    if !any_unused_pad_removal(b) {
        return out;
    }
    for it in &idx.items {
        if it.hole_only || it.layers.is_empty() {
            continue;
        }
        let has_remove = match it.item {
            ItemRef::Via(vi) => b.vias.nth(vi as usize).is_some_and(|v| v.unused.remove),
            ItemRef::Pad { fp, pad } => b
                .footprints
                .nth(fp as usize)
                .and_then(|f| f.pads.get(pad as usize))
                .is_some_and(|p| p.kind == PadKind::ThruHole && p.unused.remove),
            _ => false,
        };
        if has_remove {
            let entry = out.entry(it.item).or_insert(LayerSet::EMPTY);
            *entry = entry.union(it.layers);
        }
    }
    out
}
