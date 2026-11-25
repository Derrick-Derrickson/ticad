//! Pads.

use crate::board::{Drill, NetId, PadKind, PadShape, UnusedLayers, ZoneConnection};
use crate::footprint::Footprint;
use crate::layer::{LayerId, LayerSet};
use crate::padstack::{Padstack, TestPoint, TestPointKind};
use crate::units::{Nm, Point};

/// The fabrication property of a pad (KiCad `PAD_PROP`); one per pad, `None` by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FabProperty {
    #[default]
    None,
    Bga,
    GlobalFiducial,
    LocalFiducial,
    TestPoint,
    Heatsink,
    Castellated,
    Mechanical,
    PressFit,
}

impl FabProperty {
    pub const ALL: [FabProperty; 9] = [
        FabProperty::None,
        FabProperty::Bga,
        FabProperty::GlobalFiducial,
        FabProperty::LocalFiducial,
        FabProperty::TestPoint,
        FabProperty::Heatsink,
        FabProperty::Castellated,
        FabProperty::Mechanical,
        FabProperty::PressFit,
    ];

    /// The name used in the board file (KiCad's `pad_prop_*` token; `none` is the absence of one).
    pub fn label(self) -> &'static str {
        match self {
            FabProperty::None => "none",
            FabProperty::Bga => "bga",
            FabProperty::GlobalFiducial => "global_fiducial",
            FabProperty::LocalFiducial => "local_fiducial",
            FabProperty::TestPoint => "test_point",
            FabProperty::Heatsink => "heatsink",
            FabProperty::Castellated => "castellated",
            FabProperty::Mechanical => "mechanical",
            FabProperty::PressFit => "press_fit",
        }
    }

    pub fn from_label(s: &str) -> Option<FabProperty> {
        FabProperty::ALL.into_iter().find(|p| p.label() == s)
    }

    /// KiCad's `pad_prop_*` token for this property; `None` for `none`, which has no property.
    pub fn kicad_token(self) -> Option<&'static str> {
        Some(match self {
            FabProperty::None => return None,
            FabProperty::Bga => "pad_prop_bga",
            FabProperty::GlobalFiducial => "pad_prop_fiducial_glob",
            FabProperty::LocalFiducial => "pad_prop_fiducial_loc",
            FabProperty::TestPoint => "pad_prop_testpoint",
            FabProperty::Heatsink => "pad_prop_heatsink",
            FabProperty::Castellated => "pad_prop_castellated",
            FabProperty::Mechanical => "pad_prop_mechanical",
            FabProperty::PressFit => "pad_prop_pressfit",
        })
    }

    /// Reads KiCad's `(property pad_prop_*)` token.
    pub fn from_kicad(token: &str) -> Option<FabProperty> {
        Some(match token {
            "pad_prop_bga" => FabProperty::Bga,
            "pad_prop_fiducial_glob" => FabProperty::GlobalFiducial,
            "pad_prop_fiducial_loc" => FabProperty::LocalFiducial,
            "pad_prop_testpoint" => FabProperty::TestPoint,
            "pad_prop_heatsink" => FabProperty::Heatsink,
            "pad_prop_castellated" => FabProperty::Castellated,
            "pad_prop_mechanical" => FabProperty::Mechanical,
            "pad_prop_pressfit" => FabProperty::PressFit,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    /// Absolute centre of the copper shape.
    pub pos: Point,
    /// Absolute orientation in degrees.
    pub angle: f64,
    pub size: (Nm, Nm),
    pub drill: Option<Drill>,
    pub layers: LayerSet,
    pub net: NetId,
    pub clearance: Option<Nm>,
    /// Solder mask expansion of this pad (`solder_mask_margin`), overriding the board's.
    pub mask_margin: Option<Nm>,
    /// Unflashed-layer removal (KiCad "remove unused layers").
    pub unused: UnusedLayers,
    /// Per-layer shape and size (normal mode: the `shape` and `size` above on every layer).
    pub padstack: Padstack,
    /// Pad (or footprint) override of how zones connect.
    pub zone_connect: Option<ZoneConnection>,
    pub thermal_gap: Option<Nm>,
    pub thermal_bridge_width: Option<Nm>,
    /// Spoke angle in degrees (KiCad defaults: 45 for round pads, 90 otherwise).
    pub thermal_bridge_angle: Option<f64>,
    /// Pin function name from the netlist (`pinfunction`, KiCad's pad field); the pad number
    /// itself is `number` and may repeat within the footprint.
    pub pin_function: Option<String>,
    /// Electrical pin type from the netlist (`pintype`, e.g. `passive`, `power_in`).
    pub pin_type: Option<String>,
    /// Length of the pad-to-die bond path (chip-on-board); added to the net length by
    /// `Board::net_pad_to_die`. Persisted as a footprint extension property, not a KiCad field.
    pub pad_to_die: Option<Nm>,
    /// Fabrication property (one per pad); checks and the Gerber output honour it.
    pub fab_property: FabProperty,
    pub uuid: String,
}

/// Extension-property key holding a pad's `pad_to_die` length on its footprint node.
pub fn pad_to_die_key(uuid: &str) -> String {
    format!("pad_to_die.{uuid}")
}

/// The clearance, mask, paste and zone connection a pad resolves to on its footprint (REQ_LIB_053).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectiveOverrides {
    pub clearance: Option<Nm>,
    pub mask_margin: Option<Nm>,
    pub paste_margin: Option<Nm>,
    pub zone_connect: Option<ZoneConnection>,
}

impl Pad {
    /// The overrides this pad resolves to on `fp`: its own value where it sets one, else the
    /// footprint's. Paste margin is footprint-level until pads carry their own (T1.114).
    pub fn effective(&self, fp: &Footprint) -> EffectiveOverrides {
        let o = &fp.overrides;
        EffectiveOverrides {
            clearance: self.clearance.or(o.clearance),
            mask_margin: self.mask_margin.or(o.mask_margin),
            paste_margin: o.paste_margin,
            zone_connect: self.zone_connect.or(o.zone_connect),
        }
    }

    /// Is the hole plated? A pad's plating is its kind: every kind but `np_thru_hole` is plated.
    pub fn is_plated(&self) -> bool {
        self.kind != PadKind::NpThruHole
    }

    /// Size on the common case (the owner's own size).
    pub fn size(&self) -> (Nm, Nm) {
        self.size
    }

    /// Copper size on `layer`.
    pub fn size_on(&self, layer: LayerId) -> (Nm, Nm) {
        match self.padstack.layer_shape(layer).map(|s| s.size) {
            Some(sz) if sz.0 > 0 && sz.1 > 0 => sz,
            _ => self.size,
        }
    }

    /// Copper shape on `layer`.
    pub fn shape_on(&self, layer: LayerId) -> &PadShape {
        self.padstack.layer_shape(layer).map_or(&self.shape, |s| &s.shape)
    }

    /// The fabrication or assembly test point mark of this pad. The mark is the pad's
    /// `FabProperty::TestPoint` (KiCad's `pad_prop_testpoint`); its kind and side come from the
    /// padstack when stored there, else a fabrication mark on the pad's copper side.
    pub fn test_point(&self) -> Option<TestPoint> {
        (self.fab_property == FabProperty::TestPoint).then(|| {
            self.padstack.test_point.unwrap_or_else(|| {
                let layer = if self.layers.contains(LayerId::F_CU) || !self.layers.contains(LayerId::B_CU) { LayerId::F_CU } else { LayerId::B_CU };
                TestPoint { kind: TestPointKind::Fabrication, layer }
            })
        })
    }

    /// The test point details that have to be stored as an extension: the padstack's, when the
    /// pad is a test point (KiCad has no node for the kind or the side).
    pub fn stored_test_point(&self) -> Option<TestPoint> {
        if self.fab_property == FabProperty::TestPoint {
            self.padstack.test_point
        } else {
            None
        }
    }

    /// The pad as it appears on `layer`: the shape and size of that layer.
    pub fn on_layer(&self, layer: LayerId) -> Pad {
        Pad { shape: self.shape_on(layer).clone(), size: self.size_on(layer), padstack: Padstack::default(), ..self.clone() }
    }
}
