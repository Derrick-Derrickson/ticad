//! Routing heads-up status stored in editor state (REQ_RTE_043, ARCH_ROUTE_001).
//!
//! The interactive router of stage 2 part B populates [`RouteStatus`]; stage 2 part A defines it
//! here so the canvas overlay (`RouteHudProvider`) can render it from editor state.

use ticad_model::units::{Nm, Point};

/// Active via style/dimensions shown in the routing heads-up readout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteViaStatus {
    /// Via kind or style label (e.g. `"Thru"`, `"Blind"`, `"Micro"`).
    pub kind: String,
    /// Outer pad diameter in nanometres.
    pub diameter_nm: Nm,
    /// Drill hole diameter in nanometres.
    pub drill_nm: Nm,
}

/// Live routing heads-up readout data held in [`crate::EditorState`] (REQ_RTE_043).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteStatus {
    /// Current route head position in board coordinates (nanometres).
    pub head: Point,
    /// Name of the net being routed.
    pub net: String,
    /// Active copper layer name (e.g. `"F.Cu"`).
    pub layer: String,
    /// Active track width in nanometres.
    pub width_nm: Nm,
    /// Active via style and dimensions, or `None` when automatic/unset.
    pub via: Option<RouteViaStatus>,
    /// Active routing mode label (e.g. `"Shove"`, `"Walkaround"`).
    pub mode: String,
    /// Routed trace length so far in nanometres.
    pub routed_length_nm: Nm,
    /// Optional target trace length in nanometres (for length-matched nets).
    pub target_length_nm: Option<Nm>,
}
