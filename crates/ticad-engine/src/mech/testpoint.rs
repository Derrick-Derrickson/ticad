//! Test point placement and flagging (T3.031, REQ_BRD_217, REQ_BRD_218, ARCH_EDIT_003).

use std::collections::HashSet;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::board::{Footprint, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Field, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::{Padstack, TestPoint, TestPointKind};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Item, NetId, Via};

use crate::free_via::{place_free_via, FreeViaOptions};
use crate::EngineError;

/// Default diameter of a placed test-point SMD pad (1.0 mm).
pub const DEFAULT_TESTPOINT_PAD_SIZE_NM: Nm = 1_000_000;

/// Kind of item created by `place.test_point`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPointKindArg {
    Pad,
    Via,
}

/// Options for [`place_test_point`].
#[derive(Clone, Debug, PartialEq)]
pub struct TestPointOptions {
    pub pos: Point,
    pub kind: TestPointKindArg,
    pub net: Option<NetId>,
    /// Copper side for the test point (`F.Cu` or `B.Cu`); defaults to `F.Cu`.
    pub layer: Option<LayerId>,
    /// Pad diameter when `kind` is [`TestPointKindArg::Pad`]; defaults to 1.0 mm.
    pub size: Option<Nm>,
}

/// Result of [`place_test_point`].
#[derive(Clone, Debug, PartialEq)]
pub struct TestPointPlaceResult {
    pub ops: Vec<Op>,
    pub net: NetId,
    pub kind: TestPointKindArg,
    pub layer: LayerId,
}

fn default_via_tp_layer(via: &Via) -> LayerId {
    if via.layers.0 == LayerId::F_CU || via.layers.1 == LayerId::F_CU {
        LayerId::F_CU
    } else if via.layers.0 == LayerId::B_CU || via.layers.1 == LayerId::B_CU {
        LayerId::B_CU
    } else {
        LayerId::F_CU
    }
}

fn next_testpoint_reference(board: &Board) -> String {
    let used: HashSet<&str> = board
        .footprints
        .iter()
        .map(|f| f.reference.as_str())
        .collect();
    let mut n = 1usize;
    loop {
        let candidate = format!("TP{n}");
        if !used.contains(candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

/// Set or clear the stage-1 test-point fabrication property on an existing pad or via.
///
/// On a pad, the designation is `FabProperty::TestPoint` (the single source of truth read by
/// reports and checks). On a via, which has no `FabProperty`, it sets `padstack.test_point`.
pub fn testpoint_set(
    snapshot: &Snapshot,
    target_uuid: &str,
    on: bool,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;

    for fp in &b.footprints {
        if let Some(pad) = fp.pads.iter().find(|p| p.uuid == target_uuid) {
            let mut updated = pad.clone();
            if on {
                updated.fab_property = FabProperty::TestPoint;
            } else {
                if updated.fab_property == FabProperty::TestPoint {
                    updated.fab_property = FabProperty::None;
                }
                updated.padstack.test_point = None;
            }
            if &updated == pad {
                return Ok(Vec::new());
            }
            return Ok(vec![Op::Replace(Item::Pad(updated))]);
        }
    }

    if let Some(via) = b.vias.iter().find(|v| v.uuid == target_uuid) {
        let mut updated = via.clone();
        if on {
            if updated.padstack.test_point.is_none() {
                updated.padstack.test_point = Some(TestPoint {
                    kind: TestPointKind::Fabrication,
                    layer: default_via_tp_layer(via),
                });
            }
        } else {
            updated.padstack.test_point = None;
        }
        if &updated == via {
            return Ok(Vec::new());
        }
        return Ok(vec![Op::Replace(Item::Via(updated))]);
    }

    Err(EngineError(format!(
        "no pad or via with uuid '{target_uuid}'"
    )))
}

/// Place a board-only single-pad footprint or a via on `opts.net` at `opts.pos`, flagged as a
/// test point.
pub fn place_test_point(
    snapshot: &Snapshot,
    opts: &TestPointOptions,
) -> Result<TestPointPlaceResult, EngineError> {
    let b = &snapshot.board;
    let net = match opts.net {
        Some(net) => {
            if (net.0 as usize) >= b.nets.len() {
                return Err(EngineError(format!("invalid net id {}", net.0)));
            }
            net
        }
        None => NetId::NONE,
    };

    let layer = match opts.layer {
        Some(l) if l == LayerId::F_CU || l == LayerId::B_CU => l,
        Some(l) => {
            return Err(EngineError(format!(
                "test point layer must be F.Cu or B.Cu, got '{}'",
                l.name()
            )));
        }
        None => LayerId::F_CU,
    };

    match opts.kind {
        TestPointKindArg::Pad => {
            let size = opts.size.unwrap_or(DEFAULT_TESTPOINT_PAD_SIZE_NM);
            if size <= 0 {
                return Err(EngineError(
                    "test point pad size must be positive".into(),
                ));
            }
            let mask_layer = if layer == LayerId::B_CU {
                LayerId::B_MASK
            } else {
                LayerId::F_MASK
            };
            let pad = Pad {
                number: "1".into(),
                kind: PadKind::Smd,
                shape: PadShape::Circle,
                pos: opts.pos,
                angle: 0.0,
                size: (size, size),
                drill: None,
                layers: LayerSet::single(layer).union(LayerSet::single(mask_layer)),
                net,
                clearance: None,
                mask_margin: None,
                mask_paste: MaskPaste::default(),
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                zone_connect: None,
                thermal_gap: None,
                thermal_bridge_width: None,
                thermal_bridge_angle: None,
                pin_function: None,
                pin_type: None,
                pad_to_die: None,
                pad_to_die_delay: None,
                fab_property: FabProperty::TestPoint,
                uuid: new_uuid(),
            };
            let reference = next_testpoint_reference(b);
            let fp = Footprint {
                lib_id: "ticad:TestPoint_Pad".into(),
                reference: reference.clone(),
                value: "TestPoint".into(),
                pos: opts.pos,
                angle: 0.0,
                layer,
                locked: false,
                pads: vec![pad],
                graphics: Vec::new(),
                barcodes: Vec::new(),
                mask_paste: MaskPaste::default(),
                zones: Vec::new(),
                private_layers: Vec::new(),
                net_tie_groups: Vec::new(),
                jumper_groups: Vec::new(),
                attrs: Attrs {
                    mount: MountType::Smd,
                    board_only: true,
                    exclude_from_pos_files: true,
                    exclude_from_bom: true,
                    ..Attrs::default()
                },
                description: String::new(),
                keywords: String::new(),
                datasheet: String::new(),
                fields: vec![
                    Field::user("Reference", &reference),
                    Field::user("Value", "TestPoint"),
                ],
                component_class: Vec::new(),
                heights: Heights::default(),
                embed_orientation: None,
                overrides: FootprintOverrides::default(),
                sheet_path: String::new(),
                symbol_path: String::new(),
                uuid: new_uuid(),
            };
            Ok(TestPointPlaceResult {
                ops: vec![Op::Add(Item::Footprint(fp))],
                net,
                kind: TestPointKindArg::Pad,
                layer,
            })
        }
        TestPointKindArg::Via => {
            let free_res = place_free_via(
                snapshot,
                &FreeViaOptions {
                    pos: opts.pos,
                    layers: None,
                    net: Some(net),
                },
            )?;
            let mut via = free_res.via;
            via.padstack.test_point = Some(TestPoint {
                kind: TestPointKind::Fabrication,
                layer,
            });
            Ok(TestPointPlaceResult {
                ops: vec![Op::AddVia(via)],
                net,
                kind: TestPointKindArg::Via,
                layer,
            })
        }
    }
}
