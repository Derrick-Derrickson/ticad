//! Footprints.

use crate::board::{Graphic, Pad};
use crate::layer::LayerId;
use crate::units::Point;

#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub lib_id: String,
    pub reference: String,
    pub value: String,
    pub pos: Point,
    pub angle: f64,
    /// F.Cu or B.Cu.
    pub layer: LayerId,
    pub locked: bool,
    pub pads: Vec<Pad>,
    pub graphics: Vec<Graphic>,
    /// Net-tie pad groups (`net_tie_pad_groups`): copper graphics may join these pads' nets.
    pub net_tie_groups: Vec<Vec<String>>,
    /// Footprint attributes (`(attr smd exclude_from_pos_files dnp ...)`).
    pub attrs: Attrs,
    /// Free-text description (`descr`, or the `Description` property).
    pub description: String,
    /// Keywords (`tags`), space separated as KiCad stores them.
    pub keywords: String,
    /// Datasheet link (the `Datasheet` property).
    pub datasheet: String,
    /// Other properties (name, value), e.g. ("mpn", "..."), ("manufacturer", "...").
    pub props: Vec<(String, String)>,
    pub uuid: String,
}

impl Footprint {
    pub fn has_attr(&self, a: &str) -> bool {
        self.attrs.has(a)
    }
    /// A board-only footprint (mounting hole, logo, drawing format, outline template) has no
    /// place in the netlist and is kept when a netlist is imported.
    pub fn is_board_only(&self) -> bool {
        self.attrs.board_only
    }
    /// A property by name (case-insensitive).
    pub fn prop(&self, name: &str) -> Option<&str> {
        self.props.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// How a footprint is mounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MountType {
    Smd,
    ThroughHole,
    /// Neither (mechanical, graphical).
    #[default]
    Other,
}

/// Typed footprint attributes. Words this version does not know are kept in `unknown` (in file
/// order among themselves); saving keeps the whole `(attr ...)` node, so they survive a round trip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    pub mount: MountType,
    pub exclude_from_pos_files: bool,
    pub exclude_from_bom: bool,
    /// Not in the netlist.
    pub board_only: bool,
    pub dnp: bool,
    pub allow_missing_courtyard: bool,
    pub allow_soldermask_bridges: bool,
    pub unknown: Vec<String>,
}

impl Attrs {
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Attrs {
        let mut a = Attrs::default();
        for w in words {
            match w {
                "smd" => a.mount = MountType::Smd,
                "through_hole" => a.mount = MountType::ThroughHole,
                "exclude_from_pos_files" => a.exclude_from_pos_files = true,
                "exclude_from_bom" => a.exclude_from_bom = true,
                "board_only" => a.board_only = true,
                "dnp" => a.dnp = true,
                "allow_missing_courtyard" => a.allow_missing_courtyard = true,
                "allow_soldermask_bridges" => a.allow_soldermask_bridges = true,
                other => a.unknown.push(other.to_owned()),
            }
        }
        a
    }

    /// The words of an `(attr ...)` node: known words in KiCad's order, then unknown ones.
    /// File order is not kept when known and unknown words are mixed.
    pub fn to_words(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        match self.mount {
            MountType::Smd => v.push("smd".into()),
            MountType::ThroughHole => v.push("through_hole".into()),
            MountType::Other => {}
        }
        for (on, w) in [
            (self.board_only, "board_only"),
            (self.exclude_from_pos_files, "exclude_from_pos_files"),
            (self.exclude_from_bom, "exclude_from_bom"),
            (self.allow_missing_courtyard, "allow_missing_courtyard"),
            (self.allow_soldermask_bridges, "allow_soldermask_bridges"),
            (self.dnp, "dnp"),
        ] {
            if on {
                v.push(w.into());
            }
        }
        v.extend(self.unknown.iter().cloned());
        v
    }

    /// Whether the attribute word is set (known or unknown).
    pub fn has(&self, word: &str) -> bool {
        match word {
            "smd" => self.mount == MountType::Smd,
            "through_hole" => self.mount == MountType::ThroughHole,
            "exclude_from_pos_files" => self.exclude_from_pos_files,
            "exclude_from_bom" => self.exclude_from_bom,
            "board_only" => self.board_only,
            "dnp" => self.dnp,
            "allow_missing_courtyard" => self.allow_missing_courtyard,
            "allow_soldermask_bridges" => self.allow_soldermask_bridges,
            other => self.unknown.iter().any(|x| x == other),
        }
    }
}
