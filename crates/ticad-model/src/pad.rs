//! Pads.

use crate::board::{Drill, NetId, PadKind, PadShape, UnusedLayers, ZoneConnection};
use crate::layer::{LayerId, LayerSet};
use crate::padstack::Padstack;
use crate::units::{Nm, Point};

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
    pub uuid: String,
}

/// Extension-property key holding a pad's `pad_to_die` length on its footprint node.
pub fn pad_to_die_key(uuid: &str) -> String {
    format!("pad_to_die.{uuid}")
}

impl Pad {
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

    /// The pad as it appears on `layer`: the shape and size of that layer.
    pub fn on_layer(&self, layer: LayerId) -> Pad {
        Pad { shape: self.shape_on(layer).clone(), size: self.size_on(layer), padstack: Padstack::default(), ..self.clone() }
    }
}
