//! The design-rule model: one set of rules and one resolver that the interactive tools, the
//! router, the zone filler and DRC all read (REQ_RUL_001).
//!
//! * `model`: `Rule`, `MinOptMax`, `LayerSel`.
//! * `scope`: the condition-expression language and its evaluator.
//! * `file`: the `.kicad_dru` reader and writer.
//! * `diffpair`: differential pairs, inferred from names or defined by the user.
//! * `resolver`: clearance, hole clearance, item limits and the GPU encoding.

pub mod diffpair;
pub mod file;
pub mod model;
pub mod netclass;
pub mod resolver;
pub mod scope;

pub use file::{parse_rules, write_rules};
pub use model::{LayerSel, LayerValues, Layout, MinOptMax, Rule, RuleKind, RuleSet, Severity};
pub use resolver::Resolver;
pub use scope::{area_hit, area_names, AreaCache, Ctx, Expr, Subject};
