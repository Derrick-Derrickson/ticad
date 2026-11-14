//! Pads.

use crate::board::{Drill, NetId, PadKind, PadShape, UnusedLayers, ZoneConnection};
use crate::layer::LayerSet;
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
    /// Pad (or footprint) override of how zones connect.
    pub zone_connect: Option<ZoneConnection>,
    pub thermal_gap: Option<Nm>,
    pub thermal_bridge_width: Option<Nm>,
    /// Spoke angle in degrees (KiCad defaults: 45 for round pads, 90 otherwise).
    pub thermal_bridge_angle: Option<f64>,
    pub uuid: String,
}
