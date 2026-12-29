//! Plain-data routing settings shared by the UI tool options bar, tl, and MCP.

use std::fmt;
use ticad_model::Nm;

/// Low-level obstacle/edge check flags for a [`crate::Route`] session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteOptions {
    /// Treat zone fills of other nets as obstacles (KiCad's router ignores them; they refill).
    pub zones_are_obstacles: bool,
    pub check_edges: bool,
}

impl Default for RouteOptions {
    fn default() -> Self {
        RouteOptions { zones_are_obstacles: false, check_edges: true }
    }
}

/// How the interactive router responds when a proposed segment hits an obstacle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConflictMode {
    /// Refuse the colliding step with blocker details and furthest legal point.
    #[default]
    Reject,
    /// End the segment at the last legal point before the first obstacle.
    Stop,
    /// Place the segment as drawn and return every clearance violation created.
    Ignore,
    /// Route around obstacles along their clearance hulls without moving them.
    Walkaround,
    /// Push other nets' unlocked tracks (and optionally vias) aside.
    Shove,
    /// Walk around obstacles at minimum clearance, pushing only where walking cannot complete.
    HugAndPush,
}

impl ConflictMode {
    /// Fixed cycle order for `route.next_mode` (REQ_RTE_008).
    pub const CYCLE: [Self; 5] = [
        Self::Reject,
        Self::Stop,
        Self::Ignore,
        Self::Walkaround,
        Self::Shove,
    ];

    /// Return the next conflict mode in the fixed cycle order.
    pub fn next(self) -> Self {
        let idx = Self::CYCLE.iter().position(|&m| m == self).unwrap_or(0);
        Self::CYCLE[(idx + 1) % Self::CYCLE.len()]
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "reject" | "highlight" => Ok(Self::Reject),
            "stop" => Ok(Self::Stop),
            "ignore" => Ok(Self::Ignore),
            "walkaround" | "walk" => Ok(Self::Walkaround),
            "shove" => Ok(Self::Shove),
            "hug" | "hug_and_push" | "hug-and-push" | "hugandpush" | "hug_push" => {
                Ok(Self::HugAndPush)
            }
            _ => Err(format!(
                "unknown conflict mode '{s}' (expected reject, stop, ignore, walkaround, shove, hug)"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reject => "reject",
            Self::Stop => "stop",
            Self::Ignore => "ignore",
            Self::Walkaround => "walkaround",
            Self::Shove => "shove",
            Self::HugAndPush => "hug",
        }
    }
}

impl fmt::Display for ConflictMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Corner geometry used by the session's step planner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerStyle {
    /// Constrain segments to multiples of 45 degrees (default).
    #[default]
    Deg45,
    /// Constrain segments to 0 and 90 degrees only.
    Ortho90,
    /// Straight segment at any angle.
    AnyAngle,
    /// 45-degree segments with tangent arc corners.
    Arc45,
    /// 90-degree segments with tangent arc corners.
    Arc90,
}

impl CornerStyle {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "45" | "deg45" | "45deg" => Ok(Self::Deg45),
            "90" | "ortho" | "ortho90" | "deg90" => Ok(Self::Ortho90),
            "any" | "any_angle" | "any-angle" => Ok(Self::AnyAngle),
            "arc45" | "45arc" | "45_arc" => Ok(Self::Arc45),
            "arc90" | "90arc" | "90_arc" => Ok(Self::Arc90),
            _ => Err(format!("unknown corner style '{s}' (expected 45, 90, any, arc45, arc90)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deg45 => "45",
            Self::Ortho90 => "90",
            Self::AnyAngle => "any",
            Self::Arc45 => "arc45",
            Self::Arc90 => "arc90",
        }
    }
}

impl fmt::Display for CornerStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Two-segment corner posture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Posture {
    /// Infer posture from cursor motion (defaults to diagonal-first when static).
    #[default]
    Auto,
    /// Diagonal (or first-axis) segment first, then straight.
    DiagonalFirst,
    /// Straight segment first, then diagonal (or second-axis).
    StraightFirst,
}

impl Posture {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "diagonal" | "diagonal_first" | "diagonal-first" | "diag" => Ok(Self::DiagonalFirst),
            "straight" | "straight_first" | "straight-first" => Ok(Self::StraightFirst),
            _ => Err(format!("unknown posture '{s}' (expected auto, diagonal_first, straight_first)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::DiagonalFirst => "diagonal_first",
            Self::StraightFirst => "straight_first",
        }
    }

    /// Return the opposite explicit two-segment posture.
    ///
    /// `Auto` defaults to diagonal-first when static, so flipping `Auto` yields
    /// `StraightFirst`.
    pub fn flipped(self) -> Self {
        match self {
            Self::Auto | Self::DiagonalFirst => Self::StraightFirst,
            Self::StraightFirst => Self::DiagonalFirst,
        }
    }
}

impl fmt::Display for Posture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How track width is chosen for a route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidthChoice {
    /// Use the preferred width from the net class and design rules.
    #[default]
    Rule,
    /// Use an explicit width in nanometres (still validated against rule limits).
    Fixed(Nm),
}

/// How via size and drill are chosen for a route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViaChoice {
    /// Use the preferred via diameter and drill from the net class and design rules.
    #[default]
    Rule,
    /// Use an explicit via diameter and drill in nanometres.
    Fixed { size: Nm, drill: Nm },
}

/// Effort level for live route optimisation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptimiserEffort {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl OptimiserEffort {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Ok(Self::Off),
            "low" | "weak" => Ok(Self::Low),
            "medium" | "med" | "normal" => Ok(Self::Medium),
            "high" | "strong" => Ok(Self::High),
            _ => Err(format!("unknown optimiser effort '{s}' (expected off, low, medium, high)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

impl fmt::Display for OptimiserEffort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Plain-data settings for an interactive route session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteSettings {
    pub conflict_mode: ConflictMode,
    pub corner_style: CornerStyle,
    pub posture: Posture,
    pub width_choice: WidthChoice,
    pub via_choice: ViaChoice,
    pub via_kind: Option<ticad_model::stack::ViaKind>,
    pub arc_radius: Option<Nm>,
    pub shove_vias: bool,
    pub loop_removal: bool,
    /// Per-net-class overrides for automatic loop removal (REQ_RTE_028).
    /// Keys are net class names; when a net belongs to multiple classes, the highest-priority
    /// class with an entry wins, falling back to `loop_removal`.
    pub net_class_loop_removal: std::collections::BTreeMap<String, bool>,
    pub neck_down: bool,
    pub optimiser_effort: OptimiserEffort,
    /// Board predefined track widths, via sizes, and differential-pair dimensions (REQ_BRD_072).
    pub predefined_sizes: ticad_model::defaults::PredefinedSizes,
    /// Default fill/cap fabrication attribute for vias placed inside SMD pads (REQ_RTE_113).
    pub via_in_pad_fill: crate::via_in_pad::ViaInPadFill,
    /// Add a return path where a layer change moves the route to another reference plane
    /// (REQ_RTE_174, see [`crate::return_via`]). Off unless asked for.
    pub return_via: bool,
    /// Furthest a return via or stitching capacitor may be from its signal via (centres).
    pub return_via_distance: Nm,
    /// Footprint on the board (reference or library id) copied as the stitching capacitor where
    /// the two planes have different nets; `None` only marks the spot.
    pub return_via_capacitor: Option<String>,
}

impl Default for RouteSettings {
    fn default() -> Self {
        Self {
            conflict_mode: ConflictMode::default(),
            corner_style: CornerStyle::default(),
            posture: Posture::default(),
            width_choice: WidthChoice::default(),
            via_choice: ViaChoice::default(),
            via_kind: None,
            arc_radius: None,
            shove_vias: true,
            loop_removal: true,
            net_class_loop_removal: std::collections::BTreeMap::new(),
            neck_down: true,
            optimiser_effort: OptimiserEffort::default(),
            predefined_sizes: ticad_model::defaults::PredefinedSizes::default(),
            via_in_pad_fill: crate::via_in_pad::ViaInPadFill::default(),
            return_via: false,
            return_via_distance: crate::return_via::DEFAULT_DISTANCE,
            return_via_capacitor: None,
        }
    }
}

impl RouteSettings {
    /// Select a predefined track width by 0-based index, updating `width_choice`.
    pub fn select_predefined_width(&mut self, index: usize) -> Result<Nm, String> {
        let w = *self
            .predefined_sizes
            .track_widths
            .get(index)
            .ok_or_else(|| format!("no predefined track width at index {index}"))?;
        self.width_choice = WidthChoice::Fixed(w);
        Ok(w)
    }

    /// Select a predefined via size by 0-based index, updating `via_choice`.
    pub fn select_predefined_via(&mut self, index: usize) -> Result<(Nm, Nm), String> {
        let v = *self
            .predefined_sizes
            .via_sizes
            .get(index)
            .ok_or_else(|| format!("no predefined via size at index {index}"))?;
        self.via_choice = ViaChoice::Fixed { size: v.diameter, drill: v.drill };
        Ok((v.diameter, v.drill))
    }

    /// Resolve whether automatic loop removal is enabled for `net` on `board`, checking
    /// `net_class_loop_removal` overrides in net-class priority order before falling back to
    /// `self.loop_removal`.
    pub fn loop_removal_for(&self, board: &ticad_model::Board, net: ticad_model::NetId) -> bool {
        if !self.net_class_loop_removal.is_empty() && !net.is_none() {
            for idx in ticad_model::netclass::classes_of_net(board, net) {
                if let Some(cls) = board.rules.netclasses().get(idx)
                    && let Some(&enabled) = self.net_class_loop_removal.get(&cls.name)
                {
                    return enabled;
                }
            }
        }
        self.loop_removal
    }
}
