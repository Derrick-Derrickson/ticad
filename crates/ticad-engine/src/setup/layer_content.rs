//! Move and swap layer content (T2.421, REQ_BRD_057, REQ_BRD_058).

use crate::{Engine, EngineError, R};
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::Op;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::{Board, Item, ItemKind};

fn resolve_layer(b: &Board, name: &str) -> R<LayerId> {
    b.layer_by_name(name)
        .ok_or_else(|| EngineError(format!("unknown layer '{name}'")))
}

fn collect_remap(
    b: &Board,
    map_layer: impl Fn(LayerId) -> Option<LayerId>,
    map_zones: impl Fn(&mut LayerSet) -> bool,
) -> (Vec<Op>, Vec<String>) {
    let mut ops = Vec::new();
    let mut skipped = Vec::new();

    for t in b.tracks.iter() {
        if let Some(next) = map_layer(t.layer) {
            if is_locked(b, &t.uuid) {
                skipped.push(describe_item(b, Some(ItemKind::Track), &t.uuid));
            } else {
                let mut updated = t.clone();
                updated.layer = next;
                ops.push(Op::Replace(Item::Track(updated)));
            }
        }
    }

    for z in b.zones.iter() {
        let mut layers = z.layers;
        if map_zones(&mut layers) {
            if is_locked(b, &z.uuid) {
                skipped.push(describe_item(b, Some(ItemKind::Zone), &z.uuid));
            } else {
                let mut updated = z.clone();
                updated.layers = layers;
                ops.push(Op::Replace(Item::Zone(updated)));
            }
        }
    }

    for g in b.graphics.iter() {
        if let Some(next) = map_layer(g.layer) {
            if is_locked(b, &g.uuid) {
                skipped.push(describe_item(b, Some(ItemKind::Graphic), &g.uuid));
            } else {
                let mut updated = g.clone();
                updated.layer = next;
                ops.push(Op::Replace(Item::Graphic(updated)));
            }
        }
    }

    for txt in b.texts.iter() {
        if let Some(next) = map_layer(txt.layer) {
            if is_locked(b, &txt.uuid) {
                skipped.push(describe_item(b, Some(ItemKind::Text), &txt.uuid));
            } else {
                let mut updated = txt.clone();
                updated.layer = next;
                ops.push(Op::Replace(Item::Text(updated)));
            }
        }
    }

    (ops, skipped)
}

fn format_summary(base: String, skipped: &[String]) -> String {
    if skipped.is_empty() {
        base
    } else {
        format!("{base}; skipped {} locked item(s): {}", skipped.len(), skipped.join(", "))
    }
}

impl Engine {
    /// Move every unlocked track, zone, graphic and text from `from` to `to` in one commit.
    pub fn layer_move_content(&mut self, from: &str, to: &str) -> R<String> {
        let b = self.board()?;
        let from_id = resolve_layer(b, from)?;
        let to_id = resolve_layer(b, to)?;
        if from_id == to_id {
            return Ok(format!("moved 0 item(s) ({from} and {to} are the same layer)"));
        }
        let (ops, skipped) = collect_remap(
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
        let count = ops.len();
        if !ops.is_empty() {
            self.apply(ops)?;
        }
        Ok(format_summary(format!("moved {count} item(s) from {from} to {to}"), &skipped))
    }

    /// Swap every unlocked track, zone, graphic and text between `a` and `b` in one commit.
    pub fn layer_swap_content(&mut self, a: &str, b_name: &str) -> R<String> {
        let b = self.board()?;
        let a_id = resolve_layer(b, a)?;
        let b_id = resolve_layer(b, b_name)?;
        if a_id == b_id {
            return Ok(format!("swapped 0 item(s) ({a} and {b_name} are the same layer)"));
        }
        let (ops, skipped) = collect_remap(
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
        let count = ops.len();
        if !ops.is_empty() {
            self.apply(ops)?;
        }
        Ok(format_summary(format!("swapped {count} item(s) between {a} and {b_name}"), &skipped))
    }
}
