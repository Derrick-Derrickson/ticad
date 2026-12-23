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
    DiffPairWidth,
    DiffPairGap,
    DiffPairUncoupled,
    Length,
    /// Propagation delay (picoseconds), as a group or net rule.
    Delay,
    Skew,
    /// Placement: the sides a component may take (`choices`: `top`, `bottom`).
    AllowedSide,
    /// Placement: the rotations in degrees a component may take (`choices`: angles).
    AllowedRotation,
    /// Placement: the height in nanometres a component may take (`max`), for example in a rule area.
    Height,
    /// Solder mask expansion (`solder_mask_expansion`), in nanometres.
    SolderMaskExpansion,
    /// Solder paste absolute margin (`solder_paste_abs_margin`), in nanometres.
    SolderPasteAbsMargin,
    /// Solder paste relative margin (`solder_paste_rel_margin`), in parts per million (1% = 10_000).
    SolderPasteRelMargin,
    /// Pad-to-zone connection style (`zone_connection`: `solid`, `thermal`, `none`, `thru_hole_only`).
    ZoneConnection,
    /// Thermal relief gap (`thermal_relief_gap`), in nanometres.
    ThermalReliefGap,
    /// Thermal relief spoke width (`thermal_spoke_width`), in nanometres.
    ThermalSpokeWidth,
    /// Thermal relief spoke count (`thermal_spoke_count`).
    ThermalSpokeCount,
    /// Thermal relief spoke angle (`thermal_spoke_angle`), in millidegrees.
    ThermalSpokeAngle,
    /// Neck-down minimum track width (`neck_width`), in nanometres.
    NeckWidth,
    /// Maximum continuous length of a neck-down stretch (`neck_length`), in nanometres.
    NeckLength,
    /// Maximum/minimum via count on a net or net class (`via_count`).
    ViaCount,
    /// Parallel-run length threshold (`parallel_length`), in nanometres.
    ParallelLength,
    /// Spacing enforced once parallel length exceeds `ParallelLength` (`parallel_clearance`), in nanometres.
    ParallelClearance,
    /// Assembly spacing matrix (`assembly_spacing`): minimum body-to-body spacing by package class
    /// pair, board side and relative orientation. The matrix cells are the `choices` words, see
    /// `crate::assembly` (REQ_RUL_055).
    AssemblySpacing,
    /// Signal integrity: overshoot voltage (`overshoot`), in microvolts. The four signal
    /// integrity limits are stored and exported, not checked (see `crate::si_limits`).
    Overshoot,
    /// Signal integrity: undershoot voltage (`undershoot`), in microvolts.
    Undershoot,
    /// Signal integrity: edge rate (`slope`), in microvolts per nanosecond.
    Slope,
    /// Signal integrity: flight time (`flight_time`), in picoseconds.
    FlightTime,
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
            RuleKind::DiffPairWidth => "diff_pair_width",
            RuleKind::DiffPairGap => "diff_pair_gap",
            RuleKind::DiffPairUncoupled => "diff_pair_uncoupled",
            RuleKind::Length => "length",
            RuleKind::Delay => "delay",
            RuleKind::Skew => "skew",
            RuleKind::AllowedSide => "allowed_side",
            RuleKind::AllowedRotation => "allowed_rotation",
            RuleKind::Height => "height",
            RuleKind::SolderMaskExpansion => "solder_mask_expansion",
            RuleKind::SolderPasteAbsMargin => "solder_paste_abs_margin",
            RuleKind::SolderPasteRelMargin => "solder_paste_rel_margin",
            RuleKind::ZoneConnection => "zone_connection",
            RuleKind::ThermalReliefGap => "thermal_relief_gap",
            RuleKind::ThermalSpokeWidth => "thermal_spoke_width",
            RuleKind::ThermalSpokeCount => "thermal_spoke_count",
            RuleKind::ThermalSpokeAngle => "thermal_spoke_angle",
            RuleKind::NeckWidth => "neck_width",
            RuleKind::NeckLength => "neck_length",
            RuleKind::ViaCount => "via_count",
            RuleKind::ParallelLength => "parallel_length",
            RuleKind::ParallelClearance => "parallel_clearance",
            RuleKind::AssemblySpacing => "assembly_spacing",
            RuleKind::Overshoot => "overshoot",
            RuleKind::Undershoot => "undershoot",
            RuleKind::Slope => "slope",
            RuleKind::FlightTime => "flight_time",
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
            "diff_pair_width" => RuleKind::DiffPairWidth,
            "diff_pair_gap" => RuleKind::DiffPairGap,
            "diff_pair_uncoupled" => RuleKind::DiffPairUncoupled,
            "length" => RuleKind::Length,
            "delay" => RuleKind::Delay,
            "skew" => RuleKind::Skew,
            "allowed_side" => RuleKind::AllowedSide,
            "allowed_rotation" => RuleKind::AllowedRotation,
            "height" => RuleKind::Height,
            "solder_mask_expansion" => RuleKind::SolderMaskExpansion,
            "solder_paste_abs_margin" => RuleKind::SolderPasteAbsMargin,
            "solder_paste_rel_margin" => RuleKind::SolderPasteRelMargin,
            "zone_connection" => RuleKind::ZoneConnection,
            "thermal_relief_gap" => RuleKind::ThermalReliefGap,
            "thermal_spoke_width" => RuleKind::ThermalSpokeWidth,
            "thermal_spoke_count" => RuleKind::ThermalSpokeCount,
            "thermal_spoke_angle" => RuleKind::ThermalSpokeAngle,
            "neck_width" => RuleKind::NeckWidth,
            "neck_length" => RuleKind::NeckLength,
            "via_count" => RuleKind::ViaCount,
            "parallel_length" => RuleKind::ParallelLength,
            "parallel_clearance" => RuleKind::ParallelClearance,
            "assembly_spacing" => RuleKind::AssemblySpacing,
            "overshoot" => RuleKind::Overshoot,
            "undershoot" => RuleKind::Undershoot,
            "slope" => RuleKind::Slope,
            "flight_time" => RuleKind::FlightTime,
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
    /// The preferred value clamped into the limits (the minimum wins if they conflict).
    pub fn preferred(&self) -> Option<Nm> {
        let mut v = self.opt?;
        if let Some(m) = self.max {
            v = v.min(m);
        }
        if let Some(m) = self.min {
            v = v.max(m);
        }
        Some(v)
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

pub(crate) fn sel_covers(s: &LayerSel, l: Option<LayerId>, b: &Board) -> bool {
    let Some(l) = l else { return true };
    match s {
        LayerSel::Any => true,
        LayerSel::Outer => l == LayerId::F_CU || l == LayerId::B_CU,
        LayerSel::Inner => l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && b.copper_layers().contains(l),
        LayerSel::One(x) => *x == l,
    }
}

/// One typed rule: one `kind`, applying to the items its `condition` (the scope of side A and,
/// when it names `B`, side B) selects, with a `MinOptMax` per layer selector. A `.kicad_dru`
/// rule with several constraints loads as one `Rule` per constraint.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub name: String,
    pub kind: RuleKind,
    pub condition: Option<Expr>,
    pub values: LayerValues,
    /// The words of a placement rule (`allowed_side`, `allowed_rotation`), or the assertion
    /// expression of an `assertion` rule; empty for other kinds.
    pub choices: Vec<String>,
    /// Optional user message from `(message "...")` on the rule or constraint.
    pub message: Option<String>,
    pub severity: Severity,
    pub enabled: bool,
    /// Position in the rule text: the number of rules before the block the rule was read from
    /// (its constraints share it). Later rules win on a tie. `write_rules` does not store it, so
    /// it reads back as the position; see the module doc of `file`.
    pub priority: usize,
}

impl Rule {
    /// The values this rule sets for `kind` on layer `l` (any layer when `None`).
    pub fn value_on(&self, kind: &RuleKind, l: Option<LayerId>, b: &Board) -> Option<MinOptMax> {
        if &self.kind != kind {
            return None;
        }
        self.values.for_layer(l, b)
    }
    /// The first value of a rule of `kind`, whatever its layer selector.
    pub fn constraint(&self, kind: &RuleKind) -> Option<&MinOptMax> {
        if &self.kind != kind {
            return None;
        }
        self.values.0.first().map(|(_, v)| v)
    }
    /// The largest minimum this rule of `kind` sets on any layer (a sound bound for filters).
    pub fn bound(&self, kind: &RuleKind) -> Option<Nm> {
        if &self.kind != kind {
            return None;
        }
        self.values.0.iter().filter_map(|(_, v)| v.min).max()
    }
}

/// The source text a rule set was read from, for `write_rules`: the text before the first rule
/// block, and for each block its text, the text after it up to the next block, and the rules it
/// gave. `prefix` is `None` for a rule set not read from a file (and for a file whose blocks
/// could not be matched to its rules), so the writer adds the version line.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub(crate) prefix: Option<String>,
    pub(crate) chunks: Vec<Chunk>,
}

#[derive(Clone, Debug)]
pub(crate) struct Chunk {
    pub(crate) text: String,
    pub(crate) gap: String,
    pub(crate) rules: Vec<Rule>,
}

/// The parsed rules of a board (`Board::custom_rules` holds the text), in priority order, with
/// the layout of the text they were read from. Equality compares the rules only.
#[derive(Clone, Debug, Default)]
pub struct RuleSet(pub Vec<Rule>, pub Layout);

impl PartialEq for RuleSet {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl RuleSet {
    /// Parse a rules file. Rules that are dropped (a condition that does not parse) are reported
    /// on stderr, once per parse, with the rule name and the reason.
    pub fn parse(src: &str) -> RuleSet {
        let (rules, layout, errors) = crate::file::parse_file(src);
        for e in &errors {
            eprintln!("ticad-rules: {e}");
        }
        RuleSet(rules, layout)
    }
}

impl std::ops::Deref for RuleSet {
    type Target = [Rule];
    fn deref(&self) -> &[Rule] {
        &self.0
    }
}
