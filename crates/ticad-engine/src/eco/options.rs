//! Options controlling how `plan_update` compares a netlist against a board snapshot
//! (REQ_LIB_155, REQ_BRD_201).

use crate::place_auto::pack::ArrangeGroupBy;
use std::path::PathBuf;

/// How `plan_update` matches netlist components to footprints already on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchBy {
    /// Match by persistent symbol path (`symbol_path`) first, falling back to `reference`.
    #[default]
    PersistentId,
    /// Match strictly by component `reference`, ignoring persistent symbol paths.
    Reference,
}

/// Options controlling how `plan_update` compares a netlist against a board snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanOptions {
    /// Extra footprint library folders (`.pretty` directories, or folders containing them / `.kicad_mod` files).
    pub libs: Vec<PathBuf>,
    /// Path to the board file (used to resolve project/board-relative footprint libraries).
    pub board_path: Option<PathBuf>,
    /// Which netlist fields to carry onto footprints.
    pub fields: ticad_fab::outputs::Fields,
    /// How netlist components are matched to existing board footprints.
    pub match_by: MatchBy,
    /// Plan replacement of footprints whose library ID differs from the netlist.
    pub replace_footprints: bool,
    /// Plan removal of board footprints absent from the netlist (non-board-only).
    pub remove_extra: bool,
    /// Allow updating or removing locked footprints.
    pub override_locks: bool,
    /// Update user fields on matched footprints from the netlist.
    pub update_fields: bool,
    /// Remove user fields on matched footprints that are absent from the netlist.
    pub remove_extra_fields: bool,
    /// Transfer schematic component groups to board groups.
    pub transfer_groups: bool,
    /// Apply design block layout positions and orientations from the netlist.
    pub apply_design_blocks: bool,
    /// How newly added components are kept together when they are spread beside the board
    /// (REQ_BRD_123). `Auto` groups by room, else sheet, else value.
    pub group_new_by: ArrangeGroupBy,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            libs: Vec::new(),
            board_path: None,
            fields: ticad_fab::outputs::Fields::default(),
            match_by: MatchBy::default(),
            replace_footprints: false,
            remove_extra: false,
            override_locks: false,
            update_fields: true,
            remove_extra_fields: false,
            transfer_groups: false,
            apply_design_blocks: false,
            group_new_by: ArrangeGroupBy::Auto,
        }
    }
}
