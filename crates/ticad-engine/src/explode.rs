//! Explode a component into free primitives and absorb free primitives into a component
//! (T2.437, REQ_BRD_121, REQ_BRD_122).

use std::collections::HashSet;
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::ops::{norm_angle, ItemRef, Op};
use ticad_core::new_uuid;
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::board::{Board, Footprint, Graphic, GraphicGeom, NetId};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights};
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

use crate::{Engine, EngineError, R};

/// Summary of `component.explode`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplodeResult {
    pub reference: String,
    pub pads: usize,
    pub graphics: usize,
    pub texts: usize,
    pub zones: usize,
    pub barcodes: usize,
    pub created_uuids: Vec<String>,
}

/// Summary of `component.absorb`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbsorbResult {
    pub reference: String,
    pub absorbed: usize,
}

fn find_footprint<'a>(b: &'a Board, key: &str) -> Option<&'a Footprint> {
    b.footprint(key)
        .or_else(|| b.footprints.by_uuid(key).and_then(|i| b.footprints.get(i)))
}

fn is_free_pad_footprint(fp: &Footprint) -> bool {
    fp.attrs.board_only
        && fp.reference.is_empty()
        && fp.pads.len() == 1
        && fp.graphics.is_empty()
        && fp.zones.is_empty()
        && fp.barcodes.is_empty()
}

fn mint_unique_uuid(preferred: &str, used: &mut HashSet<String>) -> String {
    if !preferred.is_empty() && used.insert(preferred.to_owned()) {
        return preferred.to_owned();
    }
    loop {
        let u = new_uuid();
        if used.insert(u.clone()) {
            return u;
        }
    }
}

fn pad_footprint_layer(pad: &ticad_model::board::Pad, fallback: LayerId) -> LayerId {
    if pad.layers.contains(LayerId::B_CU) && !pad.layers.contains(LayerId::F_CU) {
        LayerId::B_CU
    } else if pad.layers.contains(LayerId::F_CU) {
        LayerId::F_CU
    } else {
        fallback
    }
}

impl Engine {
    /// Replace the named footprint (`reference` or UUID) with free pads, graphics, texts, zones,
    /// and barcodes at the same board positions, preserving nets, in one commit.
    pub fn explode_component(&mut self, target: &str) -> R<ExplodeResult> {
        let b = self.board()?;
        let fp = find_footprint(b, target)
            .ok_or_else(|| EngineError(format!("no footprint '{target}'")))?
            .clone();
        if is_locked(b, &fp.uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(ItemKind::Footprint), &fp.uuid)
            )));
        }

        let mut ops = Vec::new();
        ops.push(Op::Remove(ItemRef::new(ItemKind::Footprint, fp.uuid.clone())));

        let mut used_uuids = HashSet::new();
        let mut created_uuids = Vec::new();
        let mut pads = 0usize;
        let mut graphics = 0usize;
        let mut texts = 0usize;
        let mut zones = 0usize;
        let mut barcodes = 0usize;

        for pad in &fp.pads {
            let mut pad = pad.clone();
            if pad.uuid.is_empty() {
                pad.uuid = new_uuid();
            }
            let fp_uuid = mint_unique_uuid("", &mut used_uuids);
            let layer = pad_footprint_layer(&pad, fp.layer);
            let free_fp = Footprint {
                lib_id: String::new(),
                reference: String::new(),
                value: String::new(),
                pos: pad.pos,
                angle: pad.angle,
                layer,
                locked: false,
                pads: vec![pad],
                graphics: Vec::new(),
                barcodes: Vec::new(),
                mask_paste: fp.mask_paste,
                zones: Vec::new(),
                private_layers: Vec::new(),
                net_tie_groups: Vec::new(),
                jumper_groups: Vec::new(),
                attrs: Attrs {
                    board_only: true,
                    ..Default::default()
                },
                description: String::new(),
                keywords: String::new(),
                datasheet: String::new(),
                fields: Vec::new(),
                component_class: Vec::new(),
                heights: Heights::default(),
                embed_orientation: None,
                overrides: FootprintOverrides::default(),
                sheet_path: String::new(),
                symbol_path: String::new(),
                uuid: fp_uuid.clone(),
            };
            created_uuids.push(fp_uuid);
            ops.push(Op::Add(Item::Footprint(free_fp)));
            pads += 1;
        }

        for g in &fp.graphics {
            if fp.is_private(g.layer) {
                continue;
            }
            let mut resolved = resolved_graphic(b, Some(&fp), g).into_owned();
            match &mut resolved.geom {
                GraphicGeom::Text { item, .. } => {
                    let preferred = if item.uuid.is_empty() { &g.uuid } else { &item.uuid };
                    let uuid = mint_unique_uuid(preferred, &mut used_uuids);
                    item.uuid = uuid.clone();
                    item.layer = g.layer;
                    created_uuids.push(uuid);
                    ops.push(Op::Add(Item::Text(item.clone())));
                    texts += 1;
                }
                GraphicGeom::Simple(_) | GraphicGeom::Poly(_) => {
                    let uuid = mint_unique_uuid(&g.uuid, &mut used_uuids);
                    resolved.uuid = uuid.clone();
                    created_uuids.push(uuid);
                    ops.push(Op::Add(Item::Graphic(resolved)));
                    graphics += 1;
                }
            }
        }

        for z in &fp.zones {
            let mut z_out = fp.zone_on_board(z);
            z_out.uuid = mint_unique_uuid(&z_out.uuid, &mut used_uuids);
            created_uuids.push(z_out.uuid.clone());
            ops.push(Op::Add(Item::Zone(z_out)));
            zones += 1;
        }

        for bc in &fp.barcodes {
            let mut bc_out = bc.clone();
            bc_out.at = bc.at.rotated(fp.angle) + fp.pos;
            bc_out.angle = norm_angle(bc.angle + fp.angle);
            bc_out.uuid = mint_unique_uuid(&bc_out.uuid, &mut used_uuids);
            created_uuids.push(bc_out.uuid.clone());
            ops.push(Op::Add(Item::Barcode(bc_out)));
            barcodes += 1;
        }

        let reference = if fp.reference.is_empty() { fp.uuid.clone() } else { fp.reference.clone() };
        self.apply(ops)?;
        Ok(ExplodeResult {
            reference,
            pads,
            graphics,
            texts,
            zones,
            barcodes,
            created_uuids,
        })
    }

    /// Add free primitives (free pads, board graphics, texts, zones, barcodes) identified by UUID
    /// into the named footprint (`reference` or UUID), stored in its frame, in one commit.
    pub fn absorb_primitives(&mut self, target: &str, items: &[String]) -> R<AbsorbResult> {
        if items.is_empty() {
            return Err(EngineError("give at least one object UUID".into()));
        }
        let b = self.board()?;
        let mut fp = find_footprint(b, target)
            .ok_or_else(|| EngineError(format!("no footprint '{target}'")))?
            .clone();
        if is_locked(b, &fp.uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(ItemKind::Footprint), &fp.uuid)
            )));
        }

        let mut seen = HashSet::new();
        let mut ops = Vec::new();
        let mut absorbed = 0usize;
        let to_local = |p: Point| (p - fp.pos).rotated(-fp.angle);

        for raw_uuid in items {
            let uuid = raw_uuid.trim();
            if uuid.is_empty() || !seen.insert(uuid.to_owned()) {
                continue;
            }
            if uuid == fp.uuid {
                return Err(EngineError("cannot absorb a footprint into itself".into()));
            }
            if is_locked(b, uuid) {
                return Err(EngineError(format!(
                    "{} is locked",
                    describe_item(b, None, uuid)
                )));
            }

            if let Some(i) = b.graphics.by_uuid(uuid) {
                let g = b.graphics.get(i).expect("indexed graphic").clone();
                ops.push(Op::Remove(ItemRef::new(ItemKind::Graphic, uuid.to_owned())));
                fp.graphics.push(g);
                absorbed += 1;
            } else if let Some(i) = b.texts.by_uuid(uuid) {
                let t = b.texts.get(i).expect("indexed text").clone();
                ops.push(Op::Remove(ItemRef::new(ItemKind::Text, uuid.to_owned())));
                fp.graphics.push(Graphic {
                    geom: GraphicGeom::Text { item: t.clone(), face: None },
                    layer: t.layer,
                    width: 0,
                    filled: false,
                    net: NetId::NONE,
                    uuid: t.uuid,
                });
                absorbed += 1;
            } else if let Some(i) = b.footprints.by_uuid(uuid) {
                let free_fp = b.footprints.get(i).expect("indexed footprint");
                if !is_free_pad_footprint(free_fp) {
                    return Err(EngineError(format!(
                        "footprint {} cannot be absorbed (only free pads, graphics, texts, zones, and barcodes can be absorbed)",
                        if free_fp.reference.is_empty() { uuid } else { &free_fp.reference }
                    )));
                }
                let pad = free_fp.pads[0].clone();
                ops.push(Op::Remove(ItemRef::new(ItemKind::Footprint, free_fp.uuid.clone())));
                fp.pads.push(pad);
                absorbed += 1;
            } else if let Some(free_fp) = b.footprints.iter().find(|f| f.pads.iter().any(|p| p.uuid == uuid)) {
                if !is_free_pad_footprint(free_fp) {
                    return Err(EngineError(format!(
                        "pad {uuid} belongs to footprint {} and is not a free pad",
                        free_fp.reference
                    )));
                }
                if is_locked(b, &free_fp.uuid) {
                    return Err(EngineError(format!(
                        "{} is locked",
                        describe_item(b, Some(ItemKind::Footprint), &free_fp.uuid)
                    )));
                }
                if seen.insert(free_fp.uuid.clone()) {
                    let pad = free_fp.pads[0].clone();
                    ops.push(Op::Remove(ItemRef::new(ItemKind::Footprint, free_fp.uuid.clone())));
                    fp.pads.push(pad);
                    absorbed += 1;
                }
            } else if let Some(i) = b.zones.by_uuid(uuid) {
                let mut z = b.zones.get(i).expect("indexed zone").clone();
                z.outline = z.outline.iter().map(|r| r.iter().map(|&p| to_local(p)).collect()).collect();
                z.fills = std::sync::Arc::new(
                    z.fills.iter().map(|(l, r)| (*l, r.iter().map(|&p| to_local(p)).collect())).collect(),
                );
                ops.push(Op::Remove(ItemRef::new(ItemKind::Zone, uuid.to_owned())));
                fp.zones.push(z);
                absorbed += 1;
            } else if let Some(i) = b.barcodes.by_uuid(uuid) {
                let mut bc = b.barcodes.get(i).expect("indexed barcode").clone();
                bc.at = to_local(bc.at);
                bc.angle = norm_angle(bc.angle - fp.angle);
                ops.push(Op::Remove(ItemRef::new(ItemKind::Barcode, uuid.to_owned())));
                fp.barcodes.push(bc);
                absorbed += 1;
            } else {
                return Err(EngineError(format!("no absorbable object '{uuid}'")));
            }
        }

        if absorbed == 0 {
            return Err(EngineError("give at least one object UUID".into()));
        }

        let reference = if fp.reference.is_empty() { fp.uuid.clone() } else { fp.reference.clone() };
        ops.push(Op::Replace(Item::Footprint(fp)));
        self.apply(ops)?;
        Ok(AbsorbResult { reference, absorbed })
    }
}
