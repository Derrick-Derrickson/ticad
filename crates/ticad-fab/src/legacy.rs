//! Legacy fabrication writers wrapped as [`Generator`] implementations (ARCH_OUT_001).
//!
//! Each generator delegates directly to the stage 1 writers so output bytes and file ordering
//! remain byte-for-byte identical.

pub use crate::bom::BomGenerator;
pub use crate::drill::excellon::ExcellonGenerator;
pub use crate::drill::{DrillMapGenerator, DrillReportGenerator};
pub use crate::gerber::{GerberGenerator, GerberJobGenerator, GerberX3Generator};
pub use crate::placement::{PlacementGenerator, PositionGenerator};
use crate::framework::{OutputSink, Registry, Schema, SettingKind, Settings, Snapshot};
use crate::outputs::{render_output_with_settings, OutputSpec};
use crate::variant::add_variant_settings;
use serde::Deserialize;

/// Register all built-in legacy generators on `registry`.
pub fn register_defaults(registry: &mut Registry) {
    registry.register(GerberGenerator).expect("unique built-in id");
    registry.register(GerberX3Generator).expect("unique built-in id");
    registry.register(GerberJobGenerator).expect("unique built-in id");
    registry.register(ExcellonGenerator).expect("unique built-in id");
    registry.register(DrillMapGenerator).expect("unique built-in id");
    registry.register(DrillReportGenerator).expect("unique built-in id");
    registry.register(PositionGenerator).expect("unique built-in id");
    registry.register(BomGenerator).expect("unique built-in id");
    registry.register(PlacementGenerator).expect("unique built-in id");
}

pub(crate) fn template_schema() -> Schema {
    add_variant_settings(
        Schema::new()
            .required("file", SettingKind::Text, "Output file name template")
            .required("columns", SettingKind::Any, "List of [header, template] column pairs")
            .field("group_by", SettingKind::TextList, "Templates whose values group rows")
            .field("skip", SettingKind::TextList, "Footprint attributes to omit")
            .field("sort", SettingKind::Text, "Row sort template")
            .field("separator", SettingKind::Text, "Column separator")
            .field("quote", SettingKind::Text, "Quoting mode: always | needed | never")
            .field("refs_separator", SettingKind::Text, "Separator inside {refs}")
            .field("name", SettingKind::Text, "Optional output label"),
    )
}

pub(crate) fn run_template_output(
    snapshot: &Snapshot,
    settings: &Settings,
    kind: &str,
    sink: &mut OutputSink,
) -> Result<(), String> {
    let mut table = settings.to_toml_table();
    table.insert("kind".into(), toml::Value::String(kind.into()));
    table.remove("variant");
    table.remove("not_fitted");
    let spec = OutputSpec::deserialize(toml::Value::Table(table)).map_err(|e| e.to_string())?;
    let (file, text) = render_output_with_settings(snapshot, settings, &spec)?;
    sink.push_text(file, text);
    Ok(())
}
