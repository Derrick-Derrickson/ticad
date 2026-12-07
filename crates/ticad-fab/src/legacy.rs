//! Legacy fabrication writers wrapped as [`Generator`] implementations (ARCH_OUT_001).
//!
//! Each generator delegates directly to the stage 1 writers so output bytes and file ordering
//! remain byte-for-byte identical.

pub use crate::drill::excellon::ExcellonGenerator;
pub use crate::gerber::GerberGenerator;
use crate::framework::{Generator, OutputSink, Registry, Schema, SettingKind, Settings, Snapshot};
use crate::origin::{resolve_placement_origin, OutputOrigin};
use crate::outputs::{render_output_with_settings, OutputSpec};
use crate::variant::{add_variant_settings, components_for_output, NotFittedMode};
use crate::position_csv_for_components;
use serde::Deserialize;

/// Register all built-in legacy generators on `registry`.
pub fn register_defaults(registry: &mut Registry) {
    registry.register(GerberGenerator);
    registry.register(ExcellonGenerator);
    registry.register(PositionGenerator);
    registry.register(BomGenerator);
    registry.register(PlacementGenerator);
}

/// KiCad-format component position CSV generator (`{name}-pos.csv`).
pub struct PositionGenerator;

impl Generator for PositionGenerator {
    fn id(&self) -> &'static str {
        "position"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(
            Schema::new()
                .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, placement, or aux")
                .field("name", SettingKind::Text, "Optional output label"),
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let origin_mode = OutputOrigin::from_settings(settings)?;
        let origin = resolve_placement_origin(&snapshot.board, origin_mode);
        let components = components_for_output(snapshot, settings)?;
        let include_fitted_col = NotFittedMode::from_settings(settings)? == Some(NotFittedMode::Flag);
        let text = position_csv_for_components(&components, origin, include_fitted_col);
        sink.push_text(format!("{}-pos.csv", snapshot.name), text);
        Ok(())
    }
}

fn template_schema() -> Schema {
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

fn run_template_output(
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

/// Template-driven BOM CSV generator.
pub struct BomGenerator;

impl Generator for BomGenerator {
    fn id(&self) -> &'static str {
        "bom"
    }

    fn settings(&self) -> Schema {
        template_schema().field(
            "origin",
            SettingKind::Text,
            "Coordinate origin: absolute (default), user, placement, or aux",
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        run_template_output(snapshot, settings, "bom", sink)
    }
}

/// Template-driven component placement CSV generator.
pub struct PlacementGenerator;

impl Generator for PlacementGenerator {
    fn id(&self) -> &'static str {
        "placement"
    }

    fn settings(&self) -> Schema {
        template_schema().field(
            "origin",
            SettingKind::Text,
            "Coordinate origin: absolute (default), user, placement, or aux",
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        run_template_output(snapshot, settings, "placement", sink)
    }
}
