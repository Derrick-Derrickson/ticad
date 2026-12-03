//! Move and swap layer content (T2.421, REQ_BRD_057, REQ_BRD_058).

use crate::{Engine, EngineError, R};
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::Op;
use ticad_model::annot::barcode::allowed_layer as is_barcode_layer;
use ticad_model::annot::table::is_table_layer;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::{Board, Item, ItemKind};

fn resolve_layer(b: &Board, name: &str) -> R<LayerId> {
    b.layer_by_name(name)
        .ok_or_else(|| EngineError(format!("unknown layer '{name}'")))
}

#[derive(Default)]
pub(super) struct RemapResult {
    pub(super) ops: Vec<Op>,
    pub(super) locked: Vec<String>,
    pub(super) disallowed: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
fn try_remap_single<T: Clone>(
    b: &Board,
    item: &T,
    uuid: &str,
    kind: ItemKind,
    layer: LayerId,
    map_layer: &impl Fn(LayerId) -> Option<LayerId>,
    is_allowed: impl FnOnce(LayerId) -> bool,
    wrap: impl FnOnce(T, LayerId) -> Item,
    out: &mut RemapResult,
) {
    let Some(next) = map_layer(layer) else {
        return;
    };
    if is_locked(b, uuid) {
        out.locked.push(describe_item(b, Some(kind), uuid));
    } else if !is_allowed(next) {
        out.disallowed.push(describe_item(b, Some(kind), uuid));
    } else {
        out.ops.push(Op::Replace(wrap(item.clone(), next)));
    }
}

pub(super) fn collect_remap(
    b: &Board,
    map_layer: impl Fn(LayerId) -> Option<LayerId>,
    map_zones: impl Fn(&mut LayerSet) -> bool,
) -> RemapResult {
    let mut out = RemapResult::default();

    for t in b.tracks.iter() {
        try_remap_single(b, t, &t.uuid, ItemKind::Track, t.layer, &map_layer, |_| true, |mut v, l| { v.layer = l; Item::Track(v) }, &mut out);
    }

    for z in b.zones.iter() {
        let mut layers = z.layers;
        if map_zones(&mut layers) {
            if is_locked(b, &z.uuid) {
                out.locked.push(describe_item(b, Some(ItemKind::Zone), &z.uuid));
            } else {
                let mut updated = z.clone();
                updated.layers = layers;
                out.ops.push(Op::Replace(Item::Zone(updated)));
            }
        }
    }

    for g in b.graphics.iter() {
        try_remap_single(b, g, &g.uuid, ItemKind::Graphic, g.layer, &map_layer, |_| true, |mut v, l| { v.layer = l; Item::Graphic(v) }, &mut out);
    }

    for txt in b.texts.iter() {
        try_remap_single(b, txt, &txt.uuid, ItemKind::Text, txt.layer, &map_layer, |_| true, |mut v, l| { v.layer = l; Item::Text(v) }, &mut out);
    }

    for d in b.dimensions.iter() {
        try_remap_single(b, d, &d.uuid, ItemKind::Dimension, d.layer, &map_layer, |_| true, |mut v, l| { v.layer = l; Item::Dimension(v) }, &mut out);
    }

    for bc in b.barcodes.iter() {
        try_remap_single(b, bc, &bc.uuid, ItemKind::Barcode, bc.layer, &map_layer, is_barcode_layer, |mut v, l| { v.layer = l; Item::Barcode(v) }, &mut out);
    }

    for tbl in b.tables.iter() {
        try_remap_single(b, tbl, &tbl.uuid, ItemKind::Table, tbl.layer, &map_layer, is_table_layer, |mut v, l| { v.layer = l; Item::Table(v) }, &mut out);
    }

    for ldr in b.leaders.iter() {
        try_remap_single(b, ldr, &ldr.uuid, ItemKind::Leader, ldr.callout.layer, &map_layer, |_| true, |mut v, l| { v.callout.layer = l; Item::Leader(v) }, &mut out);
    }

    out
}

fn format_summary(mut base: String, res: &RemapResult) -> String {
    if !res.locked.is_empty() {
        base.push_str(&format!(
            "; skipped {} locked item(s): {}",
            res.locked.len(),
            res.locked.join(", ")
        ));
    }
    if !res.disallowed.is_empty() {
        base.push_str(&format!(
            "; skipped {} item(s) not allowed on target layer: {}",
            res.disallowed.len(),
            res.disallowed.join(", ")
        ));
    }
    base
}

impl Engine {
    /// Move every unlocked item on `from` to `to` in one commit.
    pub fn layer_move_content(&mut self, from: &str, to: &str) -> R<String> {
        let b = self.board()?;
        let from_id = resolve_layer(b, from)?;
        let to_id = resolve_layer(b, to)?;
        if from_id == to_id {
            return Ok(format!("moved 0 item(s) ({from} and {to} are the same layer)"));
        }
        let res = collect_remap(
            b,
            |l| (l == from_id).then_some(to_id),
            |ls| {
                if ls.contains(from_id) {
                    ls.remove(from_id);
                    ls.insert(to_id);
                    true
                } else {
                    false
                }
            },
        );
        let count = res.ops.len();
        if !res.ops.is_empty() {
            self.apply(res.ops.clone())?;
        }
        Ok(format_summary(format!("moved {count} item(s) from {from} to {to}"), &res))
    }

    /// Swap every unlocked item between `a` and `b_name` in one commit.
    pub fn layer_swap_content(&mut self, a: &str, b_name: &str) -> R<String> {
        let b = self.board()?;
        let a_id = resolve_layer(b, a)?;
        let b_id = resolve_layer(b, b_name)?;
        if a_id == b_id {
            return Ok(format!("swapped 0 item(s) ({a} and {b_name} are the same layer)"));
        }
        let res = collect_remap(
            b,
            |l| {
                if l == a_id {
                    Some(b_id)
                } else if l == b_id {
                    Some(a_id)
                } else {
                    None
                }
            },
            |ls| {
                let has_a = ls.contains(a_id);
                let has_b = ls.contains(b_id);
                if has_a != has_b {
                    if has_a {
                        ls.remove(a_id);
                        ls.insert(b_id);
                    } else {
                        ls.remove(b_id);
                        ls.insert(a_id);
                    }
                    true
                } else {
                    false
                }
            },
        );
        let count = res.ops.len();
        if !res.ops.is_empty() {
            self.apply(res.ops.clone())?;
        }
        Ok(format_summary(format!("swapped {count} item(s) between {a} and {b_name}"), &res))
    }
}
