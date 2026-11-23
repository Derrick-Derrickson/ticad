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

/// The constraint a rule sets. `as_str` gives the `.kicad_dru` spelling; unknown spellings are
/// kept in `Other` so a file round-trips.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleKind {
    Clearance,
    HoleClearance,
    TrackWidth,
    ViaDiameter,
    HoleSize,
    AnnularWidth,
    DiffPairGap,
    DiffPairUncoupled,
    Length,
    Skew,
    Other(String),
}

impl RuleKind {
    pub fn as_str(&self) -> &str {
        match self {
            RuleKind::Clearance => "clearance",
            RuleKind::HoleClearance => "hole_clearance",
            RuleKind::TrackWidth => "track_width",
            RuleKind::ViaDiameter => "via_diameter",
            RuleKind::HoleSize => "hole_size",
            RuleKind::AnnularWidth => "annular_width",
            RuleKind::DiffPairGap => "diff_pair_gap",
            RuleKind::DiffPairUncoupled => "diff_pair_uncoupled",
            RuleKind::Length => "length",
            RuleKind::Skew => "skew",
            RuleKind::Other(s) => s,
        }
    }
}

impl std::str::FromStr for RuleKind {
    type Err = std::convert::Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "clearance" => RuleKind::Clearance,
            "hole_clearance" => RuleKind::HoleClearance,
            "track_width" => RuleKind::TrackWidth,
            "via_diameter" => RuleKind::ViaDiameter,
            "hole_size" => RuleKind::HoleSize,
            "annular_width" => RuleKind::AnnularWidth,
            "diff_pair_gap" => RuleKind::DiffPairGap,
            "diff_pair_uncoupled" => RuleKind::DiffPairUncoupled,
            "length" => RuleKind::Length,
            "skew" => RuleKind::Skew,
            o => RuleKind::Other(o.to_owned()),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    Ignore,
    Warning,
    #[default]
    Error,
}

impl MinOptMax {
    /// Fields set in `o` replace those of `self`.
    pub fn overlaid(&self, o: &MinOptMax) -> MinOptMax {
        MinOptMax { min: o.min.or(self.min), opt: o.opt.or(self.opt), max: o.max.or(self.max) }
    }
}

/// Values per layer selector. The value for a layer is the last entry whose selector covers it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerValues(pub Vec<(LayerSel, MinOptMax)>);

impl LayerValues {
    pub fn for_layer(&self, l: Option<LayerId>, b: &Board) -> Option<MinOptMax> {
        self.0.iter().rev().find(|(s, _)| sel_covers(s, l, b)).map(|(_, v)| v.clone())
    }
}

fn sel_covers(s: &LayerSel, l: Option<LayerId>, b: &Board) -> bool {
    let Some(l) = l else { return true };
    match s {
        LayerSel::Any => true,
        LayerSel::Outer => l == LayerId::F_CU || l == LayerId::B_CU,
        LayerSel::Inner => l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && b.copper_layers().contains(l),
        LayerSel::One(x) => *x == l,
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub layer: LayerSel,
    pub severity: Severity,
    pub enabled: bool,
    /// Position in the rule text; later rules win on a tie.
    pub priority: usize,
    pub condition: Option<Expr>,
    /// constraint type -> values (clearance, track_width, hole_size, via_diameter, diff_pair_gap, ...)
    pub constraints: Vec<(String, MinOptMax)>,
}

impl Rule {
    pub fn constraint_of(&self, kind: &RuleKind) -> Option<&MinOptMax> {
        self.constraint(kind.as_str())
    }
    pub fn constraint(&self, kind: &str) -> Option<&MinOptMax> {
        self.constraints.iter().find(|(k, _)| k == kind).map(|(_, v)| v)
    }
    pub fn layer_ok(&self, l: Option<LayerId>, b: &Board) -> bool {
        sel_covers(&self.layer, l, b)
    }
}
