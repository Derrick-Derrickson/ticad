//! Route mode: an interactive, rule-checked pen.
//!
//! A model proposes one segment (or via) at a time; each proposal is accepted or rejected
//! against the board's clearance rules. Rejections carry the blocking item, required vs actual
//! clearance and the furthest legal point along the attempted segment, so the caller can
//! correct in one step.

pub mod arc_corner;
pub mod auto;
pub mod bundle;
pub mod bus;
pub mod contour;
pub mod corner;
pub mod drag;
pub mod drag_component;
pub mod drag_multi;
pub mod edit;
pub mod endpoints;
pub mod fence;
pub mod finish;
pub mod gpu_stage;
pub mod hug;
pub mod layer_change;
pub mod limits_net;
pub mod limits_region;
pub mod line;
pub mod live_optimise;
pub mod locked;
pub mod loops;
pub mod microvia;
pub mod modes;
pub mod multi;
pub mod neck;
pub mod net_tie;
pub mod optimise;
pub mod pad_entry;
pub mod pair;
pub mod pair_drag;
pub mod pair_leg;
pub mod pair_override;
pub mod posture;
pub mod return_via;
pub mod scope;
pub mod session;
pub mod session_state;
pub mod settings;
pub mod shove;
pub mod sizes;
pub mod sketch;
pub mod stitch;
pub mod via;
pub mod via_in_pad;
pub mod via_structure;
pub mod walk;

pub use endpoints::{head_ratsnest, snap_end, HeadRatsnest, SnapTarget, TrackSplit};
pub use bus::{route_bus, BusConnection, BusParams, BusResult, BusRoute, BusWaypoint, OpenMember};
pub use microvia::{chain_members, microvia_chain, remove_chain_ops, MicroviaChain, MicroviaStyle};
pub use multi::{drag_set, MultiRoute};
pub use pair::{pad_spec, pair_dims, PairDims, PairRoute};
pub use pair_drag::{drag_pair, drag_pair_with_cancel, partner_of};
pub use pair_leg::{dragged_leg, hold_partner, LegReadout};
pub use pair_override::{pair_limits, DimRange, PairLimits, PairOverride};
pub use posture::infer_posture;
pub use scope::RouteScope;
pub use session::*;
pub use session_state::*;
pub use settings::*;
pub use via::{via_for, Padstack};
pub use via_in_pad::ViaInPadFill;
pub use via_structure::{define_from_selection, place_single_via_structure};
