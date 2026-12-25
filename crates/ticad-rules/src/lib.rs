//! The design-rule model: one set of rules and one resolver that the interactive tools, the
//! router, the zone filler and DRC all read (REQ_RUL_001).
//!
//! * `model`: `Rule`, `MinOptMax`, `LayerSel`.
//! * `scope`: the condition-expression language and its evaluator.
//! * `areas`: rule areas as scopes: item membership and the areas at a point.
//! * `assembly`: the assembly spacing matrix by package class, side and orientation (REQ_RUL_055).
//! * `file`: the `.kicad_dru` reader and writer.
//! * `exchange`: export of a rule set or a subset, and the plan for importing it into a board.
//! * `diffpair`: differential pairs, inferred from names or defined by the user.
//! * `profile`: capability profiles (named limits in a TOML file) as ordinary rules.
//! * `pairs`: the clearance table by object-type pair (REQ_RUL_031).
//! * `pinpair`: pin pairs, rule targets between two pads of one net.
//! * `resolver`: clearance, hole clearance, item limits and the GPU encoding.
//! * `trace`: the resolution trace behind a value (`explain_clearance`, `explain_item`).
//! * `stored`: routing priority, corner style and via tenting, read by the router and the via tool.
//! * `xnet`: extended nets, signal paths through two-pin series passives.
//! * `sets`: named rule sets assigned by reference to nets and net classes (REQ_RUL_010).
//! * `si_limits`: signal integrity limits, stored and resolved per net (REQ_RUL_141).

pub mod areas;
pub mod assembly;
pub mod compclass;
pub mod diffpair;
pub mod exchange;
pub mod groups;
pub mod file;
pub mod model;
pub mod netclass;
pub mod openings;
pub mod profile;
pub mod reflect;
pub mod precedence;
pub mod pairs;
pub mod pinpair;
pub mod resolver;
pub mod scope;
pub mod trace;
pub mod stored;
pub mod sets;
pub mod si_limits;
pub mod xnet;

pub use areas::{courtyard_prims, membership, membership_in, shapes_named, AreaIndex, AreaShape, BoardAreas, Membership};
pub use compclass::{Limit, PlacementLimits, Side};
pub use file::{parse_rules, set_rule_severity_in_place, write_rules};
pub use model::{LayerSel, LayerValues, Layout, MinOptMax, Rule, RuleKind, RuleSet, Severity};
pub use resolver::{Resolver, ViaInPadFill, ViaInPadPolicy, ViaStyle};
pub use scope::{area_names, net_group_names, targets_net_group, AreaCache, Ctx, Expr, Subject};
