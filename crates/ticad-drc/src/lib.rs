//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], crossing tracks
//! [tracks_crossing], board-edge clearance [copper_edge_clearance], track width
//! [track_width], via diameter [via_diameter], annular ring [annular_width],
//! minimum hole [drill_out_of_range], hole-to-hole [hole_to_hole], unconnected
//! [unconnected_items].

pub mod batch;
pub mod broadphase_stage;
pub mod check;
pub mod checks;
pub mod config;
pub mod courtyard;
pub mod findings;
pub mod net_check;
pub mod report;
pub mod rules;
pub mod variant_filter;
pub mod violation;
pub mod waiver;
pub mod waiver_state;

pub use batch::{parse_report_mode, ReportMode};
pub use report::{parse_report_format, report, DrcResults, ReportFormat, ReportViolation};
pub use check::{
    run, run_board, run_in, run_with, run_with_library, sizes, sizes_with_index,
    sizes_with_index_for_mode, sizes_with_index_for_mode_in, DrcOptions, DRC_EPSILON, DRC_TILE,
};
pub(crate) use check::{anchor, fan, fan_vecs, par_chunks};
pub use checks::clearance::{
    copper_clearance, copper_clearance_gpu, copper_clearance_gpu_caps, copper_clearance_in,
    copper_clearance_with_tile, pair_clearance,
};
pub use checks::edge::{
    board_bodies, board_outline_poly, edge_clearance, edge_clearance_in, edge_prims,
};
pub use checks::holes::{hole_to_hole, hole_to_hole_in, holes};
pub use checks::pour::starved_thermals;
pub use checks::silk;
pub use config::{DrcConfig, DrcMode, EnableState};
pub use net_check::{check_groups, changed_group_nets, CheckGroup, GroupCheck, GroupKind, NetCheck, PerGroup, PerNet};
pub use ticad_rules::Resolver;
pub use violation::{
    describe, fmt_mm_readout, item_uuid, Severity, Violation, ViolationKey, ViolationState,
};
pub(crate) use violation::sort_violations_in;
