//! KiCad 9/10 layer ids (see KiCad `include/layer_ids.h`) and layer sets.

use std::fmt;

/// A board layer, numbered exactly as KiCad's `PCB_LAYER_ID`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u8);

impl LayerId {
    pub const F_CU: LayerId = LayerId(0);
    pub const B_CU: LayerId = LayerId(2);
    pub const F_MASK: LayerId = LayerId(1);
    pub const B_MASK: LayerId = LayerId(3);
    pub const F_SILKS: LayerId = LayerId(5);
    pub const B_SILKS: LayerId = LayerId(7);
    pub const F_ADHES: LayerId = LayerId(9);
    pub const B_ADHES: LayerId = LayerId(11);
    pub const F_PASTE: LayerId = LayerId(13);
    pub const B_PASTE: LayerId = LayerId(15);
    pub const DWGS_USER: LayerId = LayerId(17);
    pub const CMTS_USER: LayerId = LayerId(19);
    pub const ECO1_USER: LayerId = LayerId(21);
    pub const ECO2_USER: LayerId = LayerId(23);
    pub const EDGE_CUTS: LayerId = LayerId(25);
    pub const MARGIN: LayerId = LayerId(27);
    pub const B_CRTYD: LayerId = LayerId(29);
    pub const F_CRTYD: LayerId = LayerId(31);
    pub const B_FAB: LayerId = LayerId(33);
    pub const F_FAB: LayerId = LayerId(35);
    pub const RESCUE: LayerId = LayerId(37);

    pub fn inner(n: u8) -> LayerId {
        LayerId(2 + 2 * n)
    }
    pub fn user(n: u8) -> LayerId {
        LayerId(37 + 2 * n)
    }
    pub fn is_copper(self) -> bool {
        self.0 % 2 == 0 && self.0 <= 62
    }
    pub fn is_front(self) -> bool {
        matches!(self, Self::F_CU | Self::F_MASK | Self::F_SILKS | Self::F_ADHES | Self::F_PASTE | Self::F_CRTYD | Self::F_FAB)
    }
    pub fn is_back(self) -> bool {
        matches!(self, Self::B_CU | Self::B_MASK | Self::B_SILKS | Self::B_ADHES | Self::B_PASTE | Self::B_CRTYD | Self::B_FAB)
    }
    /// Mirror front<->back (used when a footprint is flipped). Inner copper maps by the
    /// caller, since it depends on the copper layer count.
    pub fn flipped(self) -> LayerId {
        const PAIRS: [(u8, u8); 7] = [(0, 2), (1, 3), (5, 7), (9, 11), (13, 15), (31, 29), (35, 33)];
        for (a, b) in PAIRS {
            if self.0 == a {
                return LayerId(b);
            }
            if self.0 == b {
                return LayerId(a);
            }
        }
        self
    }

    /// Canonical file name ("F.Cu", "In3.Cu", "User.2", ...).
    pub fn name(self) -> String {
        match self.0 {
            0 => "F.Cu".into(),
            2 => "B.Cu".into(),
            n if n % 2 == 0 && n <= 62 => format!("In{}.Cu", n / 2 - 1),
            1 => "F.Mask".into(),
            3 => "B.Mask".into(),
            5 => "F.SilkS".into(),
            7 => "B.SilkS".into(),
            9 => "F.Adhes".into(),
            11 => "B.Adhes".into(),
            13 => "F.Paste".into(),
            15 => "B.Paste".into(),
            17 => "Dwgs.User".into(),
            19 => "Cmts.User".into(),
            21 => "Eco1.User".into(),
            23 => "Eco2.User".into(),
            25 => "Edge.Cuts".into(),
            27 => "Margin".into(),
            29 => "B.CrtYd".into(),
            31 => "F.CrtYd".into(),
            33 => "B.Fab".into(),
            35 => "F.Fab".into(),
            37 => "Rescue".into(),
            n => format!("User.{}", (n - 37) / 2),
        }
    }

    /// Parse a canonical name, also accepting KiCad's long-form aliases.
    pub fn from_name(s: &str) -> Option<LayerId> {
        Some(match s {
            "F.Cu" => Self::F_CU,
            "B.Cu" => Self::B_CU,
            "F.Mask" => Self::F_MASK,
            "B.Mask" => Self::B_MASK,
            "F.SilkS" | "F.Silkscreen" => Self::F_SILKS,
            "B.SilkS" | "B.Silkscreen" => Self::B_SILKS,
            "F.Adhes" | "F.Adhesive" => Self::F_ADHES,
            "B.Adhes" | "B.Adhesive" => Self::B_ADHES,
            "F.Paste" => Self::F_PASTE,
            "B.Paste" => Self::B_PASTE,
            "Dwgs.User" | "User.Drawings" => Self::DWGS_USER,
            "Cmts.User" | "User.Comments" => Self::CMTS_USER,
            "Eco1.User" | "User.Eco1" => Self::ECO1_USER,
            "Eco2.User" | "User.Eco2" => Self::ECO2_USER,
            "Edge.Cuts" => Self::EDGE_CUTS,
            "Margin" => Self::MARGIN,
            "B.CrtYd" | "B.Courtyard" => Self::B_CRTYD,
            "F.CrtYd" | "F.Courtyard" => Self::F_CRTYD,
            "B.Fab" => Self::B_FAB,
            "F.Fab" => Self::F_FAB,
            "Rescue" => Self::RESCUE,
            _ => {
                if let Some(n) = s.strip_prefix("In").and_then(|r| r.strip_suffix(".Cu")) {
                    let n: u8 = n.parse().ok()?;
                    if (1..=30).contains(&n) {
                        return Some(Self::inner(n));
                    }
                    return None;
                }
                if let Some(n) = s.strip_prefix("User.") {
                    let n: u8 = n.parse().ok()?;
                    if n >= 1 && 37 + 2 * (n as u16) < 128 {
                        return Some(Self::user(n));
                    }
                }
                return None;
            }
        })
    }
}

impl fmt::Display for LayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Set of layers (bit i = LayerId(i)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerSet(pub u128);

impl LayerSet {
    pub const EMPTY: LayerSet = LayerSet(0);
    pub fn all_copper() -> LayerSet {
        let mut s = LayerSet::EMPTY;
        for i in (0..=62).step_by(2) {
            s.insert(LayerId(i));
        }
        s
    }
    pub fn single(l: LayerId) -> LayerSet {
        LayerSet(1u128 << l.0)
    }
    pub fn insert(&mut self, l: LayerId) {
        self.0 |= 1u128 << l.0;
    }
    pub fn remove(&mut self, l: LayerId) {
        self.0 &= !(1u128 << l.0);
    }
    pub fn contains(&self, l: LayerId) -> bool {
        self.0 & (1u128 << l.0) != 0
    }
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }
    pub fn intersect(&self, o: LayerSet) -> LayerSet {
        LayerSet(self.0 & o.0)
    }
    pub fn union(&self, o: LayerSet) -> LayerSet {
        LayerSet(self.0 | o.0)
    }
    pub fn copper(&self) -> LayerSet {
        self.intersect(Self::all_copper())
    }
    pub fn iter(&self) -> impl Iterator<Item = LayerId> + '_ {
        (0u8..128).filter(|&i| self.0 & (1u128 << i) != 0).map(LayerId)
    }
    /// Add a layer spec as written in pad/zone `(layers ...)`, expanding wildcards.
    /// `copper` is the board's copper layer set (for `*.Cu`).
    pub fn add_spec(&mut self, spec: &str, copper: LayerSet) {
        match spec {
            "*.Cu" => *self = self.union(copper),
            "F&B.Cu" => {
                self.insert(LayerId::F_CU);
                self.insert(LayerId::B_CU);
            }
            "*.Mask" => {
                self.insert(LayerId::F_MASK);
                self.insert(LayerId::B_MASK);
            }
            "*.Paste" => {
                self.insert(LayerId::F_PASTE);
                self.insert(LayerId::B_PASTE);
            }
            "*.SilkS" => {
                self.insert(LayerId::F_SILKS);
                self.insert(LayerId::B_SILKS);
            }
            "*.Adhes" => {
                self.insert(LayerId::F_ADHES);
                self.insert(LayerId::B_ADHES);
            }
            "*.CrtYd" => {
                self.insert(LayerId::F_CRTYD);
                self.insert(LayerId::B_CRTYD);
            }
            "*.Fab" => {
                self.insert(LayerId::F_FAB);
                self.insert(LayerId::B_FAB);
            }
            "*.In.Cu" => {
                let mut inner = copper;
                inner.remove(LayerId::F_CU);
                inner.remove(LayerId::B_CU);
                *self = self.union(inner);
            }
            _ => {
                if let Some(l) = LayerId::from_name(spec) {
                    self.insert(l);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_round_trip() {
        for i in (0u8..128).filter(|i| i % 2 == 1 || *i <= 62) {
            let l = LayerId(i);
            assert_eq!(LayerId::from_name(&l.name()), Some(l), "{}", l.name());
        }
    }
}
