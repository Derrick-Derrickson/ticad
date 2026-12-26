//! Copper layer count and layer type operations (T2.417, REQ_BRD_029, REQ_BRD_030).

use super::layer_content::collect_remap;
use crate::{Engine, EngineError, R};
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::board::LayerDef;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{Board, Item, ItemKind, Pad, PadKind};

const DEFAULT_COPPER_NM: i64 = 35_000;
const DEFAULT_DIELECTRIC_NM: i64 = 200_000;

pub(super) fn target_copper_ids(count: usize) -> Vec<LayerId> {
    let mut ids = Vec::with_capacity(count);
    ids.push(LayerId::F_CU);
    for i in 1..count.saturating_sub(1) {
        ids.push(LayerId::inner(i as u8));
    }
    if count >= 2 {
        ids.push(LayerId::B_CU);
    }
    ids
}

fn next_dielectric_name(stack: &LayerStack, counter: &mut usize) -> String {
    loop {
        *counter += 1;
        let name = format!("dielectric {}", *counter);
        if !stack.layers.iter().any(|l| l.name == name) {
            return name;
        }
    }
}

fn make_dielectric(name: &str, core: bool) -> StackLayer {
    let mut d = StackLayer::new(name, StackKind::Dielectric, DEFAULT_DIELECTRIC_NM);
    d.sub_type = if core { "core" } else { "prepreg" }.to_owned();
    d.slab.material = "FR4".into();
    d.slab.epsilon_r = Some(4.5);
    d.slab.loss_tangent = Some(0.02);
    d
}

fn is_through_hole_pad(p: &Pad) -> bool {
    matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole)
}

fn count_items_on_layer(b: &Board, id: LayerId) -> usize {
    let tracks = b.tracks.iter().filter(|t| t.layer == id).count();
    let vias = b
        .vias
        .iter()
        .filter(|v| v.layers.0 == id || v.layers.1 == id)
        .count();
    let zones = b.zones.iter().filter(|z| z.layers.contains(id)).count();
    let graphics = b.graphics.iter().filter(|g| g.layer == id).count();
    let texts = b.texts.iter().filter(|t| t.layer == id).count();
    let dims = b.dimensions.iter().filter(|d| d.layer == id).count();
    let leaders = b.leaders.iter().filter(|l| l.callout.layer == id).count();
    let tables = b.tables.iter().filter(|t| t.layer == id).count();
    let barcodes = b.barcodes.iter().filter(|bc| bc.layer == id).count();
    let fp_items: usize = b
        .footprints
        .iter()
        .map(|f| {
            let pads = f
                .pads
                .iter()
                .filter(|p| p.layers.contains(id) && !is_through_hole_pad(p))
                .count();
            let gs = f.graphics.iter().filter(|g| g.layer == id).count();
            pads + gs
        })
        .sum();
    tracks + vias + zones + graphics + texts + dims + leaders + tables + barcodes + fp_items
}

fn find_stack_copper_idx(stack: &LayerStack, b: &Board, id: LayerId) -> Option<usize> {
    let canon = id.name();
    let user = b.layer_name(id);
    stack
        .layers
        .iter()
        .position(|l| l.kind == StackKind::Copper && (l.name == canon || l.name == user))
}

fn remove_copper_from_stack(stack: &mut LayerStack, b: &Board, id: LayerId) {
    let Some(idx) = find_stack_copper_idx(stack, b, id) else {
        return;
    };
    stack.layers.remove(idx);
    if id != LayerId::B_CU {
        if idx < stack.layers.len() && stack.layers[idx].kind == StackKind::Dielectric {
            stack.layers.remove(idx);
        } else if idx > 0 && stack.layers[idx - 1].kind == StackKind::Dielectric {
            stack.layers.remove(idx - 1);
        }
    }
}

fn add_copper_to_stack(stack: &mut LayerStack, b: &Board, added: &[LayerId]) {
    let mut counter = stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Dielectric)
        .count();

    if let Some(b_idx) = find_stack_copper_idx(stack, b, LayerId::B_CU) {
        let mut insert_at = b_idx;
        let mut core = false;
        for &id in added {
            let cu = StackLayer::new(&id.name(), StackKind::Copper, DEFAULT_COPPER_NM);
            stack.insert_layer(insert_at, cu);
            insert_at += 1;
            let d_name = next_dielectric_name(stack, &mut counter);
            stack.insert_layer(insert_at, make_dielectric(&d_name, core));
            insert_at += 1;
            core = !core;
        }
    } else if let Some(f_idx) = find_stack_copper_idx(stack, b, LayerId::F_CU) {
        let mut insert_at = f_idx + 1;
        if insert_at < stack.layers.len() && stack.layers[insert_at].kind == StackKind::Dielectric {
            insert_at += 1;
        } else {
            let d_name = next_dielectric_name(stack, &mut counter);
            stack.insert_layer(insert_at, make_dielectric(&d_name, true));
            insert_at += 1;
        }
        let mut core = false;
        for (i, &id) in added.iter().enumerate() {
            let cu = StackLayer::new(&id.name(), StackKind::Copper, DEFAULT_COPPER_NM);
            stack.insert_layer(insert_at, cu);
            insert_at += 1;
            if i + 1 < added.len() {
                let d_name = next_dielectric_name(stack, &mut counter);
                stack.insert_layer(insert_at, make_dielectric(&d_name, core));
                insert_at += 1;
                core = !core;
            }
        }
    }
}

fn remap_removed_items(
    b: &Board,
    removed: &[LayerId],
    target_id: LayerId,
) -> R<Vec<Op>> {
    let is_removed = |l: LayerId| removed.contains(&l);
    let mut res = collect_remap(
        b,
        |l| is_removed(l).then_some(target_id),
        |ls| {
            let mut changed = false;
            for &r in removed {
                if ls.contains(r) {
                    ls.remove(r);
                    ls.insert(target_id);
                    changed = true;
                }
            }
            changed
        },
    );

    for v in b.vias.iter() {
        if is_removed(v.layers.0) || is_removed(v.layers.1) {
            if is_locked(b, &v.uuid) {
                res.locked
                    .push(describe_item(b, Some(ItemKind::Via), &v.uuid));
                continue;
            }
            let mut updated = v.clone();
            if is_removed(updated.layers.0) {
                updated.layers.0 = target_id;
            }
            if is_removed(updated.layers.1) {
                updated.layers.1 = target_id;
            }
            if updated.layers.0 == updated.layers.1 {
                return Err(EngineError(format!(
                    "cannot move via {} to {}: both endpoints would collapse onto {}",
                    v.uuid,
                    b.layer_name(target_id),
                    b.layer_name(target_id)
                )));
            }
            res.ops.push(Op::Replace(Item::Via(updated)));
        }
    }

    for f in &b.footprints {
        let has_pad = f
            .pads
            .iter()
            .any(|p| !is_through_hole_pad(p) && removed.iter().any(|&r| p.layers.contains(r)));
        let has_graphic = f.graphics.iter().any(|g| is_removed(g.layer));
        if has_pad || has_graphic {
            return Err(EngineError(format!(
                "footprint {} has pad(s) or graphic(s) on a removed layer; remove or edit the footprint first",
                f.reference
            )));
        }
    }

    if !res.locked.is_empty() {
        return Err(EngineError(format!(
            "cannot move locked item(s) from removed layer(s): {}",
            res.locked.join(", ")
        )));
    }
    if !res.disallowed.is_empty() {
        return Err(EngineError(format!(
            "cannot move item(s) not allowed on {}: {}",
            b.layer_name(target_id),
            res.disallowed.join(", ")
        )));
    }

    Ok(res.ops)
}

/// The board-side changes of a change of copper layers, around the new stack.
pub(super) struct CopperChange {
    /// Changes that come before the stack: moved items and through-hole pad layers.
    pub ops: Vec<Op>,
    /// Changes that come after it: the layer table and layer pairs.
    pub after_stack: Vec<Op>,
    /// A locked footprint's through-hole pads change, so the commit overrides the lock.
    pub locked_tht: bool,
    pub removed_pairs: Vec<String>,
}

/// Plan the change of the board's copper layers from `current` to `target_ids`. Items on a
/// removed layer move to `move_to`; without it they refuse the change with `refusal`, and `hint`
/// ends the message with what the caller's command offers instead.
pub(super) fn copper_change(b: &Board, current: &[LayerId], target_ids: &[LayerId], move_to: Option<&str>, refusal: &str, hint: &str) -> R<CopperChange> {
    let removed: Vec<LayerId> = current.iter().copied().filter(|id| !target_ids.contains(id)).collect();
    let added: Vec<LayerId> = target_ids.iter().copied().filter(|id| !current.contains(id)).collect();

    let mut ops = Vec::new();

    if !removed.is_empty() {
        let mut per_layer = Vec::new();
        let mut total_items = 0usize;
        for &id in &removed {
            let n = count_items_on_layer(b, id);
            if n > 0 {
                total_items += n;
                per_layer.push(format!("{}: {n}", b.layer_name(id)));
            }
        }
        if total_items > 0 {
            let target_name = move_to.map(str::trim).filter(|s| !s.is_empty());
            let Some(target_name) = target_name else {
                return Err(EngineError(format!(
                    "{refusal}: {total_items} item(s) remain on removed layer(s) ({}); remove or move them, or {hint}",
                    per_layer.join(", ")
                )));
            };
            let target_id = b
                .layer_by_name(target_name)
                .ok_or_else(|| EngineError(format!("unknown target layer '{target_name}'")))?;
            if !target_id.is_copper() || !target_ids.contains(&target_id) {
                let kept: Vec<String> = target_ids.iter().map(|&id| b.layer_name(id)).collect();
                return Err(EngineError(format!(
                    "cannot move items to '{target_name}'; choose a remaining copper layer ({})",
                    kept.join(", ")
                )));
            }
            ops.extend(remap_removed_items(b, &removed, target_id)?);
        }
    }

    let mut next_layers = b.layers.clone();
    next_layers.retain(|d| !d.id.is_copper() || target_ids.contains(&d.id));
    for &id in &added {
        if !next_layers.iter().any(|d| d.id == id) {
            next_layers.push(LayerDef {
                id,
                kind: "signal".into(),
                user_name: None,
                function: None,
            });
        }
    }

    let mut next_pairs = b.layer_pairs.clone();
    let removed_pairs: Vec<String> = next_pairs
        .0
        .iter()
        .filter(|&&(a, c)| {
            !(next_layers.iter().any(|d| d.id == a) && next_layers.iter().any(|d| d.id == c))
        })
        .map(|&(a, c)| format!("{}-{}", b.layer_name(a), b.layer_name(c)))
        .collect();
    next_pairs
        .0
        .retain(|&(a, c)| next_layers.iter().any(|d| d.id == a) && next_layers.iter().any(|d| d.id == c));
    if target_ids.contains(&LayerId::F_CU)
        && target_ids.contains(&LayerId::B_CU)
        && !next_pairs
            .0
            .iter()
            .any(|&(a, c)| a == LayerId::F_CU || c == LayerId::F_CU || a == LayerId::B_CU || c == LayerId::B_CU)
    {
        next_pairs.0.insert(0, (LayerId::F_CU, LayerId::B_CU));
    }

    let mut next_cu = LayerSet::EMPTY;
    for &id in target_ids {
        next_cu.insert(id);
    }
    let mut has_locked_tht = false;
    for f in &b.footprints {
        let mut updated = f.clone();
        let mut changed = false;
        for p in &mut updated.pads {
            if is_through_hole_pad(p) && !p.layers.copper().is_empty() && p.layers.copper() != next_cu {
                let non_cu = LayerSet(p.layers.0 & !p.layers.copper().0);
                p.layers = non_cu.union(next_cu);
                changed = true;
            }
        }
        if changed {
            if is_locked(b, &f.uuid) {
                has_locked_tht = true;
            }
            ops.push(Op::Replace(Item::Footprint(updated)));
        }
    }

    let mut after_stack = vec![Op::SetBoardPart(BoardPart::Layers(next_layers))];
    if next_pairs != b.layer_pairs {
        after_stack.push(Op::SetBoardPart(BoardPart::LayerPairs(next_pairs)));
    }
    Ok(CopperChange { ops, after_stack, locked_tht: has_locked_tht, removed_pairs })
}

fn parse_copper_layer_type(kind: &str) -> Result<&'static str, EngineError> {
    match kind {
        "signal" => Ok("signal"),
        "plane" | "power" => Ok("power"),
        "mixed" => Ok("mixed"),
        "jumper" => Ok("jumper"),
        _ => Err(EngineError(format!(
            "unknown copper layer type '{kind}'; use signal, plane, mixed or jumper"
        ))),
    }
}

impl Engine {
    /// Set the number of copper layers of the board from 1 to 32 (`stack.set_copper_count`).
    pub fn stack_set_copper_count(&mut self, count: usize, move_to: Option<&str>) -> R<String> {
        if !(1..=32).contains(&count) {
            return Err(EngineError(format!(
                "copper layer count {count} is out of range; specify a count from 1 to 32"
            )));
        }

        let b = self.board()?;
        let current = b.copper_stack();
        let target_ids = target_copper_ids(count);

        let stack_cu_count = b
            .stack
            .layers
            .iter()
            .filter(|l| l.kind == StackKind::Copper)
            .count();
        if current == target_ids && stack_cu_count == count {
            return Ok(format!("board already has {count} copper layer(s)"));
        }

        let removed: Vec<LayerId> = current
            .iter()
            .copied()
            .filter(|id| !target_ids.contains(id))
            .collect();
        let added: Vec<LayerId> = target_ids
            .iter()
            .copied()
            .filter(|id| !current.contains(id))
            .collect();

        let CopperChange { mut ops, after_stack, locked_tht: has_locked_tht, removed_pairs } =
            copper_change(b, &current, &target_ids, move_to, &format!("cannot reduce copper count to {count}"), "pass move_to=<layer>")?;

        let mut next_stack = b.stack.clone();
        for &id in &removed {
            remove_copper_from_stack(&mut next_stack, b, id);
        }
        if !added.is_empty() {
            add_copper_to_stack(&mut next_stack, b, &added);
        }

        let invalid: Vec<String> = next_stack
            .invalid_spans()
            .into_iter()
            .map(|(s, _)| s.name.clone())
            .collect();
        if !invalid.is_empty() {
            next_stack.spans.retain(|s| !invalid.contains(&s.name));
        }

        ops.push(Op::SetBoardPart(BoardPart::Stack(Box::new(next_stack))));
        ops.extend(after_stack);

        if has_locked_tht {
            self.apply_with_lock_override(ops)?;
        } else {
            self.apply(ops)?;
        }
        let mut notes = Vec::new();
        if !invalid.is_empty() {
            notes.push(format!("removed invalid via span(s): {}", invalid.join(", ")));
        }
        if !removed_pairs.is_empty() {
            notes.push(format!("removed layer pair(s): {}", removed_pairs.join(", ")));
        }
        if notes.is_empty() {
            Ok(format!("set copper layer count to {count}"))
        } else {
            Ok(format!("set copper layer count to {count} ({})", notes.join("; ")))
        }
    }

    /// Set a copper layer's type to `signal`, `plane`, `mixed`, or `jumper` (`stack.set_layer_type`).
    pub fn stack_set_layer_type(&mut self, layer: &str, kind: &str) -> R<String> {
        let kicad_kind = parse_copper_layer_type(kind)?;
        let b = self.board()?;
        let id = b
            .layer_by_name(layer)
            .ok_or_else(|| EngineError(format!("unknown layer '{layer}'")))?;
        if !id.is_copper() {
            return Err(EngineError(format!(
                "layer '{layer}' is not a copper layer; only copper layers have a signal, plane, mixed or jumper type"
            )));
        }
        let mut next_layers = b.layers.clone();
        let def = next_layers
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| EngineError(format!("layer '{layer}' is not defined on this board")))?;
        def.kind = kicad_kind.to_owned();
        self.apply(vec![Op::SetBoardPart(BoardPart::Layers(next_layers))])?;
        Ok(format!("set {layer} type to {kind}"))
    }
}
