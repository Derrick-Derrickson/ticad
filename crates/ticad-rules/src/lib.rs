//! The design-rule model: one set of rules and one resolver that the interactive tools, the
//! router, the zone filler and DRC all read (REQ_RUL_001).
//!
//! * `model`: `Rule`, `MinOptMax`, `LayerSel`.
//! * `scope`: the condition-expression language and its evaluator.
//! * `file`: the `.kicad_dru` parser.
//! * `diffpair`: differential pairs, inferred from names or defined by the user.
//! * `resolver`: clearance, hole clearance, item limits and the GPU encoding.
//! * `stored`: routing priority, corner style and via tenting, read by the router and the via tool.

pub mod diffpair;
pub mod file;
pub mod model;
pub mod netclass;
pub mod resolver;
pub mod scope;
pub mod stored;

pub use file::parse_rules;
pub use model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
pub use resolver::Resolver;
pub use scope::{area_hit, area_names, AreaCache, Ctx, Expr, Subject};
