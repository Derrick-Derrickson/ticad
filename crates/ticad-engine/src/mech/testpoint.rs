//! Test points (T3.031, REQ_BRD_217, REQ_BRD_218, ARCH_EDIT_003, ARCH_MODEL_003).
//!
//! A pad is a test point when its fabrication property is `TestPoint`, and a via when its
//! padstack holds a test point mark. Nothing else designates one, so reports and checks have one
//! source.

use std::collections::HashSet;

use ticad_core::ops::{find_item, ItemRef};
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::board::{Board, NetId, Pad, PadKind, PadShape, UnusedLayers, Via};
use ticad_model::footprint::{Attrs, Field, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::{Padstack, SideProtection, TestPoint, TestPointKind};
use ticad_model::units::{Nm, Point, NM_PER_MM};
use ticad_model::Item;

use crate::free_via::{place_free_via, FreeViaOptions};
use crate::EngineError;

/// Diameter of a pad test point when none is given: 1 mm, a common probe target.
pub const DEFAULT_PAD_SIZE: Nm = NM_PER_MM;

/// What a new test point is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPointForm {
    /// A board-only footprint with one SMD pad.
    Pad,
    /// A via through the board.
    Via,
}

/// Options for [`place_test_point`].
#[derive(Clone, Debug, PartialEq)]
pub struct TestPointOptions {
    pub net: NetId,
    pub form: TestPointForm,
    pub pos: Point,
    /// The side that is probed: `F.Cu` or `B.Cu`.
    pub side: LayerId,
    /// Pad diameter (`None` = [`DEFAULT_PAD_SIZE`]). A via takes its size from the rules.
    pub size: Option<Nm>,
}

/// Result of [`place_test_point`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTestPoint {
    pub ops: Vec<Op>,
    /// UUID of the new pad or via.
    pub uuid: String,
    /// Reference of the new footprint (pad test points only).
    pub reference: Option<String>,
}

/// Add a test point on `opts.net` at `opts.pos`, flagged as one. A via is checked against the
/// clearance rules as a free via is; a pad is placed as any footprint is and left to the DRC.
pub fn place_test_point(snapshot: &Snapshot, opts: &TestPointOptions) -> Result<PlacedTestPoint, EngineError> {
    let b = &snapshot.board;
    if opts.net.is_none() || opts.net.0 as usize >= b.nets.len() {
        return Err(EngineError("a test point needs a net".into()));
    }
    if opts.side != LayerId::F_CU && opts.side != LayerId::B_CU {
        return Err(EngineError(format!("a test point is probed from F.Cu or B.Cu, not {}", opts.side.name())));
    }
    match opts.form {
        TestPointForm::Pad => {
            let size = opts.size.unwrap_or(DEFAULT_PAD_SIZE);
            if size <= 0 {
                return Err(EngineError("test point size must be positive".into()));
            }
            let fp = pad_footprint(next_reference(b), opts, size);
            let uuid = fp.pads[0].uuid.clone();
            let reference = Some(fp.reference.clone());
            Ok(PlacedTestPoint { ops: vec![Op::Add(Item::Footprint(fp))], uuid, reference })
        }
        TestPointForm::Via => {
            if opts.size.is_some() {
                return Err(EngineError("a via test point takes its size from the rules; give size only for a pad".into()));
            }
            let placed = place_free_via(snapshot, &FreeViaOptions { pos: opts.pos, layers: None, net: Some(opts.net) })?;
            let mut via = placed.via;
            via.padstack.test_point = Some(TestPoint { kind: TestPointKind::Fabrication, layer: opts.side });
            // A probe cannot reach a tented via, so the mask is opened on the probed side. The
            // other side is left to the via rule.
            let open = Some(SideProtection { open: true, ..SideProtection::default() });
            if opts.side == LayerId::F_CU {
                via.padstack.protection.top = open;
            } else {
                via.padstack.protection.bottom = open;
            }
            let uuid = via.uuid.clone();
            Ok(PlacedTestPoint { ops: vec![Op::AddVia(via)], uuid, reference: None })
        }
    }
}

/// Flag (`on`) or unflag a pad or via as a test point. Returns no ops when it already is as asked.
/// An existing mark keeps its kind and side. Flagging a pad replaces any other fabrication
/// property, as a pad has one.
pub fn testpoint_set(board: &Board, item: &ItemRef, on: bool) -> Result<Vec<Op>, EngineError> {
    let found = find_item(board, item).ok_or_else(|| EngineError(format!("no object '{}'", item.uuid)))?;
    let changed = match found {
        Item::Pad(pad) => set_pad(pad, on)?.map(Item::Pad),
        Item::Via(via) => set_via(via, on)?.map(Item::Via),
        other => return Err(EngineError(format!("a test point is a pad or a via, not a {}", other.kind().name()))),
    };
    Ok(changed.map(Op::Replace).into_iter().collect())
}

fn set_pad(mut pad: Pad, on: bool) -> Result<Option<Pad>, EngineError> {
    if (pad.fab_property == FabProperty::TestPoint) == on {
        return Ok(None);
    }
    if on {
        let outer = pad.layers.contains(LayerId::F_CU) || pad.layers.contains(LayerId::B_CU);
        if matches!(pad.kind, PadKind::NpThruHole | PadKind::Aperture) || !outer {
            return Err(EngineError("this pad has no outer copper to probe".into()));
        }
        pad.fab_property = FabProperty::TestPoint;
    } else {
        pad.fab_property = FabProperty::None;
        pad.padstack.test_point = None;
    }
    Ok(Some(pad))
}

fn set_via(mut via: Via, on: bool) -> Result<Option<Via>, EngineError> {
    if via.padstack.test_point.is_some() == on {
        return Ok(None);
    }
    via.padstack.test_point = if on {
        let layer = if via.layers.0 == LayerId::F_CU {
            LayerId::F_CU
        } else if via.layers.1 == LayerId::B_CU {
            LayerId::B_CU
        } else {
            return Err(EngineError("this via reaches no outer layer, so it cannot be probed".into()));
        };
        Some(TestPoint { kind: TestPointKind::Fabrication, layer })
    } else {
        None
    };
    Ok(Some(via))
}

/// The lowest `TPn` no footprint uses.
fn next_reference(b: &Board) -> String {
    let used: HashSet<&str> = b.footprints.iter().map(|f| f.reference.as_str()).collect();
    let mut n = 1usize;
    loop {
        let reference = format!("TP{n}");
        if !used.contains(reference.as_str()) {
            return reference;
        }
        n += 1;
    }
}

fn pad_footprint(reference: String, opts: &TestPointOptions, size: Nm) -> Footprint {
    let mut layers = LayerSet::single(opts.side);
    layers.insert(if opts.side == LayerId::F_CU { LayerId::F_MASK } else { LayerId::B_MASK });
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos: opts.pos,
        angle: 0.0,
        size: (size, size),
        drill: None,
        layers,
        net: opts.net,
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
    // The file holds a reference and value only as field properties, so both are given one.
    let field = |name: &str| {
        let mut field = Field::user(name, "");
        if opts.side == LayerId::B_CU {
            field.layer = LayerId::B_FAB;
            field.style.mirror = true;
        }
        field
    };
    Footprint {
        lib_id: String::new(),
        reference,
        value: "TestPoint".into(),
        pos: opts.pos,
        angle: 0.0,
        layer: opts.side,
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
            mount: MountType::Other,
            board_only: true,
            exclude_from_pos_files: true,
            exclude_from_bom: true,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![field("Reference"), field("Value")],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}
