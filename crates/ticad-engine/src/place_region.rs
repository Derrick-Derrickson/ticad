//! Region-aware placement (REQ_BRD_028) and embedded cavity placement (REQ_BRD_046).

use crate::{Engine, EngineError};
use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_core::Op;
use ticad_model::board::{Board, PadKind};
use ticad_model::footprint::{EmbedOrientation, Footprint};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::{Dependent, PadstackMode};
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::units::Point;
use ticad_model::Item;

fn stack_copper_layers(board: &Board, stack: &LayerStack) -> Vec<LayerId> {
    stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .filter_map(|l| board.layer_by_name(&l.name).or_else(|| LayerId::from_name(&l.name)))
        .collect()
}

fn outer_copper_pair(board: &Board, stack: &LayerStack) -> (Option<LayerId>, Option<LayerId>, LayerSet) {
    let copper = stack_copper_layers(board, stack);
    let mut set = LayerSet::EMPTY;
    for &id in &copper {
        set.insert(id);
    }
    (copper.first().copied(), copper.last().copied(), set)
}

/// Remap `updated` from the stack at `src_pos` to the stack at `updated.pos` when moving between
/// regions with different stacks (for example rigid to flex). Embedded components keep their
/// internal layer.
pub(crate) fn remap_footprint_to_region_stack(board: &Board, updated: &mut Footprint, src_pos: Point) {
    let src_stack = board.stack_at(src_pos);
    let dst_stack = board.stack_at(updated.pos);

    if src_stack == dst_stack || updated.embed_orientation().is_some() {
        return;
    }

    let (src_top, src_bot, _) = outer_copper_pair(board, src_stack);
    let (dst_top, dst_bot, dst_cu_set) = outer_copper_pair(board, dst_stack);

    let is_bottom = if src_top == src_bot {
        updated.layer == LayerId::B_CU || updated.pads.iter().any(|p| p.layers.iter().any(|l| l.is_back()))
    } else {
        updated.layer == src_bot.unwrap_or(LayerId::B_CU)
    };

    let target_layer = if is_bottom {
        dst_bot.unwrap_or(updated.layer)
    } else {
        dst_top.unwrap_or(updated.layer)
    };

    let old_layer = updated.layer;
    updated.layer = target_layer;

    for pad in &mut updated.pads {
        let non_copper = LayerSet(pad.layers.0 & !LayerSet::all_copper().0);
        if matches!(pad.kind, PadKind::ThruHole | PadKind::NpThruHole) {
            pad.layers = non_copper.union(dst_cu_set);
        } else {
            let mut cu = LayerSet::EMPTY;
            for l in pad.layers.copper().iter() {
                if l == old_layer {
                    cu.insert(target_layer);
                } else if Some(l) == src_top {
                    if let Some(dt) = dst_top {
                        cu.insert(dt);
                    }
                } else if Some(l) == src_bot {
                    if let Some(db) = dst_bot {
                        cu.insert(db);
                    }
                } else if dst_cu_set.contains(l) {
                    cu.insert(l);
                }
            }
            if cu.is_empty() && pad.layers.copper().0 != 0 {
                cu.insert(target_layer);
            }
            pad.layers = non_copper.union(cu);
        }
        if pad.padstack.mode == PadstackMode::Custom {
            for (l, _) in &mut pad.padstack.layers {
                if *l == old_layer {
                    *l = target_layer;
                }
            }
            pad.padstack.map_sizing_layers(|d| match d {
                Dependent::LayerSize(l) if l == old_layer => Dependent::LayerSize(target_layer),
                _ => d,
            });
        }
    }

    for g in &mut updated.graphics {
        if g.layer == old_layer {
            g.layer = target_layer;
        }
    }
}

/// Build the placement operation for moving/rotating `reference` to `(pos, angle)`.
///
/// When moving between regions with different stacks (for example rigid to flex), a surface
/// component is mapped to the outer copper layer of the destination region on its side and pad
/// layer sets are kept consistent with the destination stack.
pub(crate) fn region_place_op(board: &Board, reference: &str, pos: Point, angle: f64) -> Result<Op, EngineError> {
    let f = board
        .footprint(reference)
        .ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
    let src_stack = board.stack_at(f.pos);
    let dst_stack = board.stack_at(pos);

    if src_stack == dst_stack || f.embed_orientation().is_some() {
        return Ok(Op::PlaceFootprint {
            reference: reference.to_owned(),
            pos,
            angle,
        });
    }

    let mut updated = f.clone();
    place_footprint_in_place(&mut updated, pos, angle);
    remap_footprint_to_region_stack(board, &mut updated, f.pos);

    Ok(Op::Replace(Item::Footprint(updated)))
}

/// Place a component on an internal copper layer inside a cavity of sufficient height with `up` or
/// `down` orientation (REQ_BRD_046).
pub(crate) fn embed_component(
    engine: &mut Engine,
    target: &str,
    layer_name: &str,
    orientation: &str,
) -> Result<String, EngineError> {
    let orient = EmbedOrientation::parse(orientation).ok_or_else(|| {
        EngineError(format!("orientation must be 'up' or 'down', not '{orientation}'"))
    })?;

    let b = engine.board()?;
    let f = b
        .footprints
        .iter()
        .find(|fp| fp.reference == target || fp.uuid == target)
        .ok_or_else(|| EngineError(format!("no footprint {target}")))?;
    if f.locked {
        return Err(EngineError(format!("{} is locked", f.reference)));
    }

    let layer_id = b
        .layer_by_name(layer_name)
        .or_else(|| LayerId::from_name(layer_name))
        .ok_or_else(|| EngineError(format!("unknown layer {layer_name}")))?;

    let stack = b.stack_at(f.pos);
    let copper: Vec<&str> = stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .map(|l| l.name.as_str())
        .collect();
    let canonical = layer_id.name();
    let is_internal = copper.contains(&canonical.as_str())
        && copper.first().copied() != Some(canonical.as_str())
        && copper.last().copied() != Some(canonical.as_str())
        && layer_id != LayerId::F_CU
        && layer_id != LayerId::B_CU;
    if !is_internal {
        return Err(EngineError(format!(
            "{canonical} is not an internal copper layer in the stack"
        )));
    }

    let stack_layer = stack
        .layer(&canonical)
        .ok_or_else(|| EngineError(format!("no stack layer named {canonical}")))?;
    let cavity_h = stack_layer
        .cavity_height
        .filter(|&h| h > 0)
        .ok_or_else(|| EngineError(format!("no cavity defined on layer {canonical}")))?;

    let comp_h = f.heights.footprint.map(|h| h.max).unwrap_or(0);
    if comp_h > cavity_h {
        return Err(EngineError(format!(
            "component {} height ({comp_h} nm) exceeds cavity height ({cavity_h} nm) on {canonical}",
            f.reference
        )));
    }

    let (_, src_bot, _) = outer_copper_pair(b, stack);
    let old_is_bottom = match f.embed_orientation() {
        Some(EmbedOrientation::Down) => true,
        Some(EmbedOrientation::Up) => false,
        None => f.layer == src_bot.unwrap_or(LayerId::B_CU),
    };
    let new_is_bottom = orient == EmbedOrientation::Down;

    let mut updated = f.clone();
    if old_is_bottom != new_is_bottom {
        flip_footprint_in_place(&mut updated, FlipAxis::TopBottom, &b.layer_pairs);
    }
    let source_cu = updated.layer;
    updated.layer = layer_id;
    updated.set_embed_orientation(Some(orient));

    for pad in &mut updated.pads {
        if pad.layers.contains(source_cu) {
            pad.layers.remove(source_cu);
            pad.layers.insert(layer_id);
        }
        if pad.padstack.mode == PadstackMode::Custom {
            for (l, _) in &mut pad.padstack.layers {
                if *l == source_cu {
                    *l = layer_id;
                }
            }
            pad.padstack.map_sizing_layers(|d| match d {
                Dependent::LayerSize(l) if l == source_cu => Dependent::LayerSize(layer_id),
                _ => d,
            });
        }
    }

    for g in &mut updated.graphics {
        if g.layer == source_cu {
            g.layer = layer_id;
        }
    }

    let ref_name = updated.reference.clone();
    engine.apply(vec![Op::Replace(Item::Footprint(updated))])?;
    Ok(format!("embedded {ref_name} on {canonical} ({})", orient.as_str()))
}
