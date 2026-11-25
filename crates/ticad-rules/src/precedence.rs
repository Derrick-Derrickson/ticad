//! The precedence of clearance resolution, stated once (REQ_RUL_007, ARCH_RULE_002).
//!
//! Highest first:
//! 1. a per-object override: the clearance of a pad (routing and DRC use the same value);
//! 2. the custom rules in priority order: the later matching rule wins on a tie, as in KiCad;
//! 3. the diff-pair gap of the net class, for the two nets of a coupled pair;
//! 4. the net class clearance (the larger of the two nets; the board clearance without a class);
//! 5. the zone's own clearance, when an item is a zone fill and it is larger than the value of 3 or 4;
//! 6. the board minimum clearance, which is a floor under everything else.
//!
//! `Resolver::clearance_source` reports which level supplied the value; `describe` gives the
//! order as text for display. Nothing else in the workspace may encode this order.

/// One level of the clearance precedence, highest first in [`ORDER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    PadOverride,
    CustomRule,
    PairGap,
    NetClass,
    ZoneClearance,
    BoardMinimum,
}

/// Every level, highest precedence first.
pub const ORDER: [Level; 6] = [Level::PadOverride, Level::CustomRule, Level::PairGap, Level::NetClass, Level::ZoneClearance, Level::BoardMinimum];

impl Level {
    /// The level's name as shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            Level::PadOverride => "object override (pad clearance)",
            Level::CustomRule => "custom rule (later rule in priority order wins)",
            Level::PairGap => "net class diff pair gap (coupled pair)",
            Level::NetClass => "net class clearance (board clearance without a class)",
            Level::ZoneClearance => "zone clearance (a zone fill's own clearance, when larger)",
            Level::BoardMinimum => "board minimum clearance",
        }
    }
}

/// The precedence order as numbered text, one level per line, highest first.
pub fn describe() -> String {
    ORDER.iter().enumerate().map(|(i, l)| format!("{}. {}", i + 1, l.name())).collect::<Vec<_>>().join("\n")
}
