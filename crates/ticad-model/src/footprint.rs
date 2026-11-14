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
    pub attrs: Vec<String>,
    /// Other properties (name, value), e.g. ("mpn", "..."), ("manufacturer", "...").
    pub props: Vec<(String, String)>,
    pub uuid: String,
}

impl Footprint {
    pub fn has_attr(&self, a: &str) -> bool {
        self.attrs.iter().any(|x| x == a)
    }
    /// A property by name (case-insensitive).
    pub fn prop(&self, name: &str) -> Option<&str> {
        self.props.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}
