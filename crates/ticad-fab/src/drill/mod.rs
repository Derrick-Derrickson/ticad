//! Drill table and drill/route outputs derived from it (ARCH_OUT_003).

pub mod report;
pub mod table;

pub use report::DrillReportGenerator;
pub use table::{BackDrillInfo, DrillHit, DrillSpan, DrillTable, DrillTool, HoleOrigin, HoleShape};
