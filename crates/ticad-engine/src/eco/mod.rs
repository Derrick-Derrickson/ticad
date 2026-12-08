//! Engineering Change Orders (ECO): plan a netlist update against a snapshot, inspect or
//! filter the typed change list, and apply it in one commit.

pub mod back_annotation;
pub mod export;
pub mod options;
pub mod parity;
pub mod plan;
pub mod read_ascii;
pub mod read_telesis;
pub mod record;
pub mod rules;

pub use back_annotation::{
    append_swap_op, back_annotation, back_annotation_swaps_only, BackAnnotationChange,
    BackAnnotationKind, ChangeList,
};
pub use export::export_netlist;
pub use options::{MatchBy, PlanOptions};
pub use parity::{compute_parity, for_board_path};
pub use plan::{plan_update, Change, ChangeId, ChangeKind, Eco};
pub use rules::{rule_diff, NetlistLengthGroup, NetlistRules, RuleDiff, RuleDiffEntry, RuleDiffKind};
