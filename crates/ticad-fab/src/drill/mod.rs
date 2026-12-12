//! Drill table and drill/route outputs derived from it (ARCH_OUT_003).

pub mod excellon;
pub mod gerber_drill;
pub mod map;
pub mod report;
pub mod route;
pub mod spans;
pub mod table;

pub use excellon::{
    excellon, excellon_with_allowance, excellon_with_origin, CoordinateFormat, ExcellonGenerator,
    ExcellonSettings, ExcellonUnits, SlotMode, ZeroSuppression,
};
pub use gerber_drill::{
    generate_gerber_drill_files, GerberDrillGenerator, GerberDrillSettings,
};
pub use map::{drill_map_gerber, symbol_primitives, DrillMap, DrillMapGenerator, DrillMapPrimitive};
pub use report::DrillReportGenerator;
pub use route::{nc_route, render_nc_route, NcRouteGenerator, NcRouteSettings, ToolCompensation};
pub use table::{BackDrillInfo, DrillHit, DrillSpan, DrillTable, DrillTool, HoleOrigin, HoleShape};
