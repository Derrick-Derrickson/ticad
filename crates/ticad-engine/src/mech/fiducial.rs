//! Global and local fiducial placement (T3.030, REQ_BRD_214, ARCH_EDIT_003).
//!
//! A fiducial is a board-only footprint containing:
//! - One circular SMD copper pad with `FabProperty::GlobalFiducial` or `FabProperty::LocalFiducial`,
//!   on the copper and solder-mask layers (no solder paste) with a positive `mask_margin` opening.
//! - One copper keep-out rule area (`Zone` with `Keepout { tracks: true, vias: true, copperpour: true, .. }`)
//!   in `Footprint::zones`, so moving, rotating, flipping, or deleting the fiducial keeps its
//!   rule area attached.
//! - For local fiducials bound to a component (`for=REF`), the hidden `ticad:fiducial_for` property
//!   records the owning component reference.

use crate::EngineError;
use std::sync::Arc;
use ticad_core::Op;
use ticad_model::board::{Keepout, PadKind, PadShape, UnusedLayers, Zone, ZoneConnection};
use ticad_model::footprint::{Attrs, Field, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste, Pad, SideSetting};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint, Item, NetId};

/// Hidden footprint property recording the target component reference for a local fiducial.
pub const FIDUCIAL_FOR_PROP: &str = "ticad:fiducial_for";

/// Default fiducial copper dot diameter (1.0 mm).
pub const DEFAULT_COPPER_DIAMETER_NM: Nm = 1_000_000;
/// Default fiducial solder mask opening diameter (2.0 mm).
pub const DEFAULT_MASK_DIAMETER_NM: Nm = 2_000_000;
/// Default fiducial copper keep-out rule area diameter (3.0 mm).
pub const DEFAULT_KEEPOUT_DIAMETER_NM: Nm = 3_000_000;

/// Fiducial scope: global (board-level) or local (associated with a component).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FiducialKind {
    #[default]
    Global,
    Local,
}

impl FiducialKind {
    /// Parse `"global"` or `"local"`.
    pub fn parse(s: &str) -> Result<Self, EngineError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "global" | "glbl" => Ok(Self::Global),
            "local" | "loc" => Ok(Self::Local),
            other => Err(EngineError(format!(
                "fiducial kind must be 'global' or 'local', not '{other}'"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Local => "local",
        }
    }
}

/// Parameters for placing a fiducial.
#[derive(Clone, Debug, Default)]
pub struct FiducialSpec {
    pub kind: FiducialKind,
    /// Target component reference when `kind == FiducialKind::Local`.
    pub for_ref: Option<String>,
    /// Board position; defaults to the target component's position (if `for_ref` is given) or `(0, 0)`.
    pub pos: Option<Point>,
    /// Copper side (`F.Cu` or `B.Cu`); defaults to the target component's layer or `F.Cu`.
    pub side: Option<LayerId>,
    /// Copper dot diameter in nm (default 1.0 mm).
    pub copper_diameter: Option<Nm>,
    /// Solder mask opening diameter in nm (default 2.0 mm).
    pub mask_diameter: Option<Nm>,
    /// Copper keep-out rule area diameter in nm (default 3.0 mm).
    pub keepout_diameter: Option<Nm>,
    /// Explicit reference designator (default: next `FID<n>`).
    pub reference: Option<String>,
}

/// Return the fiducial kind of `fp` if any of its pads carries a fiducial fabrication property.
pub fn fiducial_kind(fp: &Footprint) -> Option<FiducialKind> {
    for p in &fp.pads {
        match p.fab_property {
            FabProperty::GlobalFiducial => return Some(FiducialKind::Global),
            FabProperty::LocalFiducial => return Some(FiducialKind::Local),
            _ => {}
        }
    }
    None
}

/// Return the bound target component reference of a local fiducial, if set.
pub fn fiducial_target(fp: &Footprint) -> Option<&str> {
    fp.prop(FIDUCIAL_FOR_PROP).filter(|s| !s.is_empty())
}

fn next_fid_reference(board: &Board) -> String {
    let mut n = 1usize;
    loop {
        let candidate = format!("FID{n}");
        if !board.footprints.iter().any(|f| f.reference == candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn circle_polygon(radius: Nm, segments: usize) -> Vec<Point> {
    (0..segments)
        .map(|i| {
            let theta = std::f64::consts::TAU * (i as f64) / (segments as f64);
            Point::new(
                (radius as f64 * theta.cos()).round() as Nm,
                (radius as f64 * theta.sin()).round() as Nm,
            )
        })
        .collect()
}

/// Build the `Op` that adds a fiducial footprint (with copper pad, solder mask opening,
/// and copper keep-out rule area) to `board`, returning `(op, footprint_uuid)`.
pub fn place_fiducial(board: &Board, spec: FiducialSpec) -> Result<(Op, String), EngineError> {
    let target_fp = match spec.for_ref.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => {
            if spec.kind != FiducialKind::Local {
                return Err(EngineError(
                    "for=REF is only valid for local fiducials (kind=local)".into(),
                ));
            }
            let fp = board
                .footprints
                .iter()
                .find(|f| f.reference == r)
                .ok_or_else(|| EngineError(format!("target component '{r}' not found on board")))?;
            Some(fp)
        }
        None => None,
    };

    let side = match spec.side {
        Some(LayerId::F_CU) => LayerId::F_CU,
        Some(LayerId::B_CU) => LayerId::B_CU,
        Some(other) => {
            return Err(EngineError(format!(
                "fiducial side must be F.Cu or B.Cu, not {}",
                other.name()
            )));
        }
        None => target_fp.map_or(LayerId::F_CU, |f| {
            if f.layer == LayerId::B_CU {
                LayerId::B_CU
            } else {
                LayerId::F_CU
            }
        }),
    };
    let mask_layer = if side == LayerId::B_CU {
        LayerId::B_MASK
    } else {
        LayerId::F_MASK
    };

    let copper_d = spec.copper_diameter.unwrap_or(DEFAULT_COPPER_DIAMETER_NM);
    let mask_d = spec.mask_diameter.unwrap_or(DEFAULT_MASK_DIAMETER_NM);
    let keepout_d = spec.keepout_diameter.unwrap_or(DEFAULT_KEEPOUT_DIAMETER_NM);
    if copper_d <= 0 || mask_d <= 0 || keepout_d <= 0 {
        return Err(EngineError(
            "fiducial diameters must be positive".into(),
        ));
    }
    if mask_d < copper_d {
        return Err(EngineError(
            "fiducial mask_diameter must be at least copper diameter".into(),
        ));
    }

    let mask_margin = (mask_d - copper_d) / 2;
    let pos = spec
        .pos
        .or_else(|| target_fp.map(|f| f.pos))
        .unwrap_or(Point::ZERO);

    let reference = match spec.reference.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => r.to_owned(),
        None => next_fid_reference(board),
    };

    let (fab_property, lib_id, value) = match spec.kind {
        FiducialKind::Global => (
            FabProperty::GlobalFiducial,
            "ticad:Fiducial_Global",
            "Fiducial_Global",
        ),
        FiducialKind::Local => (
            FabProperty::LocalFiducial,
            "ticad:Fiducial_Local",
            "Fiducial_Local",
        ),
    };

    let is_bottom = side == LayerId::B_CU;
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos: Point::ZERO,
        angle: 0.0,
        size: (copper_d, copper_d),
        drill: None,
        layers: LayerSet::single(side).union(LayerSet::single(mask_layer)),
        net: NetId::NONE,
        clearance: None,
        mask_margin: Some(mask_margin),
        mask_paste: MaskPaste {
            mask_on: SideSetting {
                front: (!is_bottom).then_some(true),
                back: is_bottom.then_some(true),
            },
            paste_on: SideSetting {
                front: Some(false),
                back: Some(false),
            },
            ..MaskPaste::default()
        },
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
        fab_property,
        uuid: ticad_core::new_uuid(),
    };

    let keepout_zone = Zone {
        net: NetId::NONE,
        layers: LayerSet::single(side),
        name: String::new(),
        priority: 0,
        outline: vec![circle_polygon(keepout_d / 2, 32)],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: Some(Keepout {
            tracks: true,
            vias: true,
            pads: false,
            copperpour: true,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: ticad_core::new_uuid(),
    };

    let mut fields = Vec::new();
    if let Some(target) = target_fp {
        fields.push(Field::user(FIDUCIAL_FOR_PROP, &target.reference));
    }

    let uuid = ticad_core::new_uuid();
    let fp = Footprint {
        lib_id: lib_id.to_owned(),
        reference,
        value: value.to_owned(),
        pos,
        angle: 0.0,
        layer: side,
        locked: false,
        pads: vec![pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: vec![keepout_zone],
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            board_only: true,
            exclude_from_pos_files: false,
            exclude_from_bom: true,
            allow_missing_courtyard: true,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields,
        component_class: Vec::new(),
        overrides: Default::default(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.clone(),
    };

    Ok((Op::Add(Item::Footprint(fp)), uuid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fiducial_auto_reference_skips_existing() {
        let mut board = Board::default();
        let (op1, _) = place_fiducial(&board, FiducialSpec::default()).unwrap();
        if let Op::Add(Item::Footprint(fp)) = op1 {
            assert_eq!(fp.reference, "FID1");
            board.footprints.push(fp);
        } else {
            panic!("expected Add(Footprint)");
        }

        let (op2, _) = place_fiducial(&board, FiducialSpec::default()).unwrap();
        match op2 {
            Op::Add(Item::Footprint(fp)) => assert_eq!(fp.reference, "FID2"),
            other => panic!("expected Add(Footprint), got {other:?}"),
        }
    }

    #[test]
    fn fiducial_rejects_nonpositive_and_undersized_mask() {
        let board = Board::default();
        assert!(place_fiducial(
            &board,
            FiducialSpec {
                copper_diameter: Some(0),
                ..Default::default()
            }
        )
        .is_err());
        assert!(place_fiducial(
            &board,
            FiducialSpec {
                copper_diameter: Some(2_000_000),
                mask_diameter: Some(1_000_000),
                ..Default::default()
            }
        )
        .is_err());
    }
}
