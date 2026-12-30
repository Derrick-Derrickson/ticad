//! What kind of document is open, and which commands apply to it (T3.093, ARCH_UI_002).
//!
//! A footprint document is a board holding one footprint, edited with the board editor's commands.
//! Those that only mean something for a board are disabled there, with the reason, and stay in
//! the menus and the palette.

use std::path::Path;
use ticad_engine::Engine;

/// The kind of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentKind {
    Board,
    Footprint,
}

/// Why a command is disabled in a footprint document.
pub const FOOTPRINT_REASON: &str = "does not apply to a footprint document";

/// Command families that need a board: routing, nets, placement, rules, stack, variants,
/// manufacturing.
const BOARD_FAMILIES: &[&str] = &[
    "analysis.", "clearance.", "component.", "diffpair.", "export.", "fab.", "job.", "matched.", "net.", "netclass.",
    "netgroup.", "netlist.", "pinpair.", "place.", "region.", "reuse.", "room.", "route.", "rule.", "rules.",
    "ruleset.", "sim.", "stack.", "swap.", "thieving.", "variant.", "via.",
];

/// Other commands that need a board.
const BOARD_COMMANDS: &[&str] = &[
    "barcode.add", "block.save", "board.outline", "board.save_template", "board.setup", "check.unwaive", "check.waive",
    "check.waive_rule", "edit.rip_net", "edit.test_point", "edit.wire_bond", "footprint.change", "footprint.update",
    "group.add",
    "group.create", "import.idf", "import.stack", "layer.add_user", "layer.pair", "layer.rename", "lib.from_board",
    "mech.release", "pads.unused_layers", "panel.add_instance", "panel.array", "panel.new", "plane.split",
    "project.add_revision_entry", "project.set_revision", "setup.import", "setup.origin", "setup.set",
    "setup.sizes", "table.add_generated", "zone.fill", "zone.fill_all", "zone.fill_stale", "zone.unfill",
    "zone.unfill_all",
];

impl DocumentKind {
    /// The kind of the document saved at `path`.
    pub fn of_path(path: Option<&Path>) -> DocumentKind {
        match path {
            Some(p) if ticad_lib::fpdoc::is_footprint_file(p) => DocumentKind::Footprint,
            _ => DocumentKind::Board,
        }
    }

    /// The kind of the document open in `engine`.
    pub fn of(engine: &Engine) -> DocumentKind {
        DocumentKind::of_path(engine.board_path().as_deref())
    }

    /// Whether the command `id` applies to a document of this kind.
    pub fn applies(self, id: &str) -> bool {
        self == DocumentKind::Board
            || !(BOARD_FAMILIES.iter().any(|f| id.starts_with(f)) || BOARD_COMMANDS.contains(&id))
    }
}

/// `Err` with the reason when the command `id` does not apply to the open document.
pub(crate) fn block(id: &str, engine: &Engine) -> Result<(), String> {
    if DocumentKind::of(engine).applies(id) { Ok(()) } else { Err(FOOTPRINT_REASON.into()) }
}
