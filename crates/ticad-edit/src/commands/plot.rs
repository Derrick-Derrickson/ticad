//! Plot commands (T4.002, ARCH_OUT_005): `plot.layers`.

use crate::appearance::{Appearance, AppearanceHandle, Color};
use crate::canvas_theme::CanvasTheme;
use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::PathBuf;
use std::sync::Arc;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_fab::framework::{Settings, Snapshot};
use ticad_model::LayerId;
use ticad_plot::{plot, plot_files, Call, Formats, PlotAppearance, PlotFiles, PlotOptions, RecordingPlotter};

/// A plot takes its layers, colours and object visibility from the value the canvas draws with.
impl PlotAppearance for Appearance {
    fn draw_order(&self) -> Vec<LayerId> {
        self.layer_order()
    }

    fn shows_layer(&self, layer: LayerId) -> bool {
        self.is_layer_visible(layer)
    }

    fn color_of(&self, layer: LayerId) -> [u8; 4] {
        let Color { r, g, b, a } = self.layer_color_override(layer).unwrap_or_else(|| {
            CanvasTheme::builtin(self.theme_name()).unwrap_or_else(CanvasTheme::standard_dark).layer_color(layer)
        });
        [r, g, b, a]
    }

    fn classes(&self) -> ticad_render::ClassTable {
        let mut table = self.to_class_table();
        // Ratsnest and markers are canvas aids, never part of a plot.
        table.set_visible(ticad_render::ObjectClass::Ratsnest, false);
        table.set_visible(ticad_render::ObjectClass::DrcMarker, false);
        table
    }
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    register_with(reg, Formats::builtin())
}

/// Register `plot.layers` offering `formats`.
pub fn register_with(reg: &mut Registry, formats: Formats) -> Result<(), String> {
    let mut s = CommandSpec::new("plot.layers", "Plot Layers");
    s.description = "Plot the shown layers (or those named) to vector files, or list them when no format is given.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["plot", "layers", "vector", "export", "print"].into_iter().map(str::to_owned).collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::optional("format", ParamType::Text, Value::Text(String::new()))
            .doc("Vector file format; empty lists what would be plotted."),
        ParamSpec::optional("layers", ParamType::TextList, Value::Text(String::new()))
            .doc("Layers to plot, e.g. F.Cu,Edge.Cuts (default: the layers shown)."),
        ParamSpec::optional("dir", ParamType::Text, Value::Text(String::new()))
            .doc("Output folder (default: the board's folder)."),
        ParamSpec::optional("multi_page", ParamType::Bool, Value::Bool(false))
            .doc("One multi-page file instead of one file per layer."),
    ];
    s.example = Some("plot.layers".into());

    let appearance = reg.appearance();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| reply(run(e, p, &appearance, &formats))),
    )
}

fn run(e: &mut Engine, p: &Params, appearance: &AppearanceHandle, formats: &Formats) -> Result<String, EngineError> {
    let appearance = appearance.get();
    let names = p.str("layers").unwrap_or_default();
    let layers = names
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| e.layer(n))
        .collect::<Result<Vec<_>, _>>()?;
    let options = PlotOptions {
        layers: (!layers.is_empty()).then_some(layers),
        files: if p.bool("multi_page") == Some(true) { PlotFiles::MultiPage } else { PlotFiles::PerLayer },
        ..PlotOptions::default()
    };
    let name = e
        .board_path()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "board".into());
    let snapshot = Snapshot::new(Arc::new(e.board()?.clone()), name);

    let format = p.str("format").unwrap_or_default().trim();
    if format.is_empty() {
        let mut recorder = RecordingPlotter::default();
        plot(&snapshot, &appearance, &options, &mut recorder);
        let mut counts: Vec<(String, usize)> = Vec::new();
        for call in recorder.calls {
            match call {
                Call::BeginLayer(layer) => counts.push((layer.name, 0)),
                Call::Draw(_) => counts.last_mut().expect("a layer is begun first").1 += 1,
                _ => {}
            }
        }
        return Ok(counts.iter().map(|(layer, n)| format!("{layer}: {n} primitives")).collect::<Vec<_>>().join("\n"));
    }

    let format = formats.get(format).map_err(EngineError)?;
    let dir = match p.str("dir").map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => e
            .board_path()
            .and_then(|p| p.parent().map(PathBuf::from))
            .ok_or_else(|| EngineError("the board has no file: give dir=".into()))?,
    };
    let files = plot_files(&snapshot, &appearance, &options, format, &Settings::new()).map_err(EngineError)?;
    std::fs::create_dir_all(&dir).map_err(|err| EngineError(format!("{}: {err}", dir.display())))?;
    let mut written = Vec::new();
    for file in files {
        let path = dir.join(&file.name);
        std::fs::write(&path, &file.bytes).map_err(|err| EngineError(format!("{}: {err}", path.display())))?;
        written.push(format!("wrote {}", path.display()));
    }
    Ok(written.join("\n"))
}
