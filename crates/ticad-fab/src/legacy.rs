//! Legacy fabrication writers wrapped as [`Generator`] implementations (ARCH_OUT_001).
//!
//! Each generator delegates directly to the stage 1 writers so output bytes and file ordering
//! remain byte-for-byte identical.

use crate::compose::LayerComposition;
use crate::framework::{Generator, OutputSink, Registry, Schema, SettingKind, Settings, Snapshot};
use crate::origin::{resolve_drill_origin, resolve_placement_origin, OutputOrigin};
use crate::outputs::{render_output_with_settings, OutputSpec};
use crate::variant::{add_variant_settings, components_for_output, NotFittedMode};
use crate::{excellon_with_origin, layers_gerber, position_csv_for_components, work_items};
use serde::Deserialize;
use ticad_geom::par::{par_items, NoCtx};

/// Register all built-in legacy generators on `registry`.
pub fn register_defaults(registry: &mut Registry) {
    registry.register(GerberGenerator);
    registry.register(ExcellonGenerator);
    registry.register(PositionGenerator);
    registry.register(BomGenerator);
    registry.register(PlacementGenerator);
}

/// Gerber X2 (RS-274X) generator for copper, mask, silkscreen, paste, and Edge.Cuts layers.
pub struct GerberGenerator;

impl Generator for GerberGenerator {
    fn id(&self) -> &'static str {
        "gerber"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("layers", SettingKind::TextList, "Optional list of layer file stems to emit")
            .field(
                "files",
                SettingKind::Any,
                "Optional per-file layer composition (list of {name, layers} or map of stem -> layers)",
            )
            .field(
                "add_to_all",
                SettingKind::TextList,
                "Optional list of layers added to every output file",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let b = &snapshot.board;
        let name = &snapshot.name;
        let comp = LayerComposition::from_settings(b, settings)?.compose();

        let work = work_items(b);
        let rendered: Vec<(String, String)> = par_items(&comp, &NoCtx, |_, f, _| {
            let file = format!("{name}-{}.gbr", f.stem);
            let text = layers_gerber(b, &work, &f.layers, name);
            (file, text)
        })
        .expect("no cancellation");

        for (file, text) in rendered {
            sink.push_text(file, text);
        }
        Ok(())
    }
}

/// Excellon drill file generator (PTH and NPTH).
pub struct ExcellonGenerator;

impl Generator for ExcellonGenerator {
    fn id(&self) -> &'static str {
        "excellon"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("plated", SettingKind::Bool, "Emit only PTH (true) or NPTH (false); omit for both")
            .field("plating_allowance", SettingKind::Float, "Plating allowance in mm added to finished size for plated holes")
            .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, drill, or aux")
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let b = &snapshot.board;
        let name = &snapshot.name;
        let which = settings.get_bool("plated");
        let allowance_nm = settings
            .get_float("plating_allowance")
            .map(|mm| (mm * 1_000_000.0).round() as ticad_model::Nm)
            .unwrap_or(0);
        let origin_mode = OutputOrigin::from_settings(settings)?;
        let origin = resolve_drill_origin(b, origin_mode);
        let jobs: Vec<bool> = match which {
            Some(p) => vec![p],
            None => vec![true, false],
        };
        let rendered: Vec<(String, String)> = par_items(&jobs, &NoCtx, |_, &plated, _| {
            let suffix = if plated { "PTH" } else { "NPTH" };
            (format!("{name}-{suffix}.drl"), excellon_with_origin(b, plated, allowance_nm, origin))
        })
        .expect("no cancellation");

        for (file, text) in rendered {
            sink.push_text(file, text);
        }
        Ok(())
    }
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
