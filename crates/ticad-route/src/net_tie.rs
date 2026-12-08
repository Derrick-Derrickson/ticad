//! Net-tie awareness for routing checks (REQ_RTE_034).
//!
//! Re-exports the shared `ticad_geom::net_tie` helpers so router and DRC agree
//! on which net-tie pads may be connected to from another tied net.

pub use ticad_geom::net_tie::{copper_item_connectable_from, pad_connectable_from};
