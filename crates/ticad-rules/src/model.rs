//! Rule model types.

use crate::scope::Expr;
use ticad_model::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinOptMax {
    pub min: Option<Nm>,
    pub opt: Option<Nm>,
    pub max: Option<Nm>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerSel {
    Any,
    Outer,
    Inner,
    One(LayerId),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub layer: LayerSel,
    pub condition: Option<Expr>,
    /// constraint type -> values (clearance, track_width, hole_size, via_diameter, diff_pair_gap, ...)
    pub constraints: Vec<(String, MinOptMax)>,
}

impl Rule {
    pub fn constraint(&self, kind: &str) -> Option<&MinOptMax> {
        self.constraints.iter().find(|(k, _)| k == kind).map(|(_, v)| v)
    }
    pub fn layer_ok(&self, l: Option<LayerId>, b: &Board) -> bool {
        let Some(l) = l else { return true };
        match &self.layer {
            LayerSel::Any => true,
            LayerSel::Outer => l == LayerId::F_CU || l == LayerId::B_CU,
            LayerSel::Inner => l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && b.copper_layers().contains(l),
            LayerSel::One(x) => *x == l,
        }
    }
}
