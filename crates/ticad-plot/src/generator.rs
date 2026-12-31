//! Plot formats, and the `plot` output generator (ARCH_OUT_001).

use crate::filter::PlotFilter;
use crate::options::{PlotAppearance, PlotFiles, PlotOptions};
use crate::plotter::Plotter;
use crate::style::PlotStyle;
use crate::theme::{user_themes_dir, ThemeAppearance};
use crate::traverse::{plot, plot_layers};
use std::path::PathBuf;
use std::sync::Arc;
use ticad_fab::compose::parse_layer;
use ticad_fab::framework::{Generator, OutputFile, OutputSink, Registry, Schema, SettingKind, Settings, Snapshot};

/// A plotter that yields the documents it drew.
pub trait FormatPlotter: Plotter {
    /// The bytes of each document, one for every call of `end`, in order.
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String>;
}

/// A vector file format.
pub trait PlotFormat: Send + Sync {
    /// The name users choose the format by.
    fn id(&self) -> &str;
    /// File name extension, without the dot.
    fn extension(&self) -> &str;
    /// A plotter for one plot.
    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String>;
}

/// The available formats.
#[derive(Clone, Default)]
pub struct Formats(Vec<Arc<dyn PlotFormat>>);

impl Formats {
    /// The formats this crate has. Each format module adds its line here.
    pub fn builtin() -> Formats {
        Formats(vec![
            Arc::new(crate::pdf::PdfFormat),
            Arc::new(crate::svg::SvgFormat),
            Arc::new(crate::dxf::DxfFormat),
            Arc::new(crate::ps::PsFormat),
            Arc::new(crate::hpgl::HpglFormat),
        ])
    }

    /// Add `format`, rejecting a second one with the same id.
    pub fn add(&mut self, format: Arc<dyn PlotFormat>) -> Result<(), String> {
        if self.0.iter().any(|f| f.id() == format.id()) {
            return Err(format!("duplicate plot format `{}`", format.id()));
        }
        self.0.push(format);
        Ok(())
    }

    /// The format named `id`, or an error naming those there are.
    pub fn get(&self, id: &str) -> Result<&dyn PlotFormat, String> {
        self.0.iter().find(|f| f.id() == id).map(AsRef::as_ref).ok_or_else(|| {
            let ids: Vec<&str> = self.0.iter().map(|f| f.id()).collect();
            let ids = if ids.is_empty() { "none yet".to_string() } else { ids.join(", ") };
            format!("setting `format`: unknown plot format `{id}` (available: {ids})")
        })
    }
}

/// Plot `snapshot` in `format` to named files: `<name>.<ext>` for a multi-page plot, else
/// `<name>-<layer>.<ext>` for each layer.
pub fn plot_files<A: PlotAppearance + ?Sized>(
    snapshot: &Snapshot,
    appearance: &A,
    options: &PlotOptions,
    format: &dyn PlotFormat,
    settings: &Settings,
) -> Result<Vec<OutputFile>, String> {
    let layers = plot_layers(&snapshot.board, appearance, options);
    if layers.is_empty() {
        return Err("no layer to plot: set `layers` to layers of the board".into());
    }
    let mut plotter = format.plotter(settings)?;
    plot(snapshot, appearance, options, &mut *plotter);
    let documents = plotter.finish()?;
    let (name, ext) = (&snapshot.name, format.extension());
    let names: Vec<String> = match options.files {
        PlotFiles::MultiPage => vec![format!("{name}.{ext}")],
        PlotFiles::PerLayer => layers
            .iter()
            .map(|l| {
                let layer = l.name().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
                format!("{name}-{layer}.{ext}")
            })
            .collect(),
    };
    if documents.len() != names.len() {
        return Err(format!("plot format `{}` made {} documents, not {}", format.id(), documents.len(), names.len()));
    }
    Ok(names.into_iter().zip(documents).map(|(name, bytes)| OutputFile { name, bytes }).collect())
}

/// The `plot` output generator: settings `format`, `layers` (default: all), `multi_page`, `scale`,
/// `mirror`, `x_correction`, `y_correction` and `width_adjust` (see
/// [`crate::transform::PlotTransform::from_settings`]), `drill_marks`, `references`, `values`,
/// `footprint_text`, `pad_numbers`, `sheet_frame` and `sketch_pads` (see
/// [`PlotFilter::from_settings`]), for PDF
/// `page`, `created`, `modified`, `title`, `author`, `subject`, `keywords`, `creator`, `popups` and
/// `popup_fields` (see [`crate::pdf::PdfFormat`] and [`crate::pdf_extras`]), for SVG `page`, `precision` and `text`
/// (see [`crate::svg::SvgFormat`]), for DXF `units`, `mode`, `polygons` and `layer_map` (see
/// [`crate::dxf::DxfFormat`]), for PostScript `page` (see [`crate::ps::PsFormat`]) and for HPGL
/// `page`, `pen` and `pen_diameter` (see [`crate::hpgl::HpglFormat`]), `colour`, `background`,
/// `dnp` and `variant` (see [`PlotStyle::from_settings`]), and `theme`, the named colour theme
/// (see [`ThemeAppearance`]). With no theme named every layer is black, white on a dark
/// background.
pub struct PlotGenerator {
    formats: Formats,
    themes_dir: Option<PathBuf>,
}

impl PlotGenerator {
    pub fn new(formats: Formats) -> PlotGenerator {
        PlotGenerator { formats, themes_dir: user_themes_dir() }
    }

    /// Look for user themes in `dir` and not in the user's configuration folder.
    pub fn with_themes_dir(self, dir: PathBuf) -> PlotGenerator {
        PlotGenerator { themes_dir: Some(dir), ..self }
    }
}

impl Generator for PlotGenerator {
    fn id(&self) -> &str {
        "plot"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .required("format", SettingKind::Text, "Vector file format")
            .field("layers", SettingKind::TextList, "Layers to plot (default: all)")
            .field("multi_page", SettingKind::Bool, "One multi-page file instead of one file per layer")
            .field("scale", SettingKind::Any, "Plot scale: \"1:1\" (default), \"fit\" (to the sheet) or a factor")
            .field("mirror", SettingKind::Text, "Mirroring: off (default), mirrored or readable_text")
            .field("x_correction", SettingKind::Float, "X scale correction factor (default: 1)")
            .field("y_correction", SettingKind::Float, "Y scale correction factor (default: 1)")
            .field("width_adjust", SettingKind::Float, "mm added to stroke widths; pads, vias and fills keep their size")
            .field("drill_marks", SettingKind::Text, "Holes: none (default), small or actual size")
            .field("references", SettingKind::Bool, "Footprint reference designators (default: true)")
            .field("values", SettingKind::Bool, "Footprint values (default: true)")
            .field("footprint_text", SettingKind::Bool, "Other footprint texts (default: true)")
            .field("pad_numbers", SettingKind::Bool, "Pad numbers (default: false)")
            .field("sheet_frame", SettingKind::Bool, "Drawing sheet border and title block (default: false)")
            .field("sketch_pads", SettingKind::Bool, "Pads as outlines on F.Fab and B.Fab (default: false)")
            .field("page", SettingKind::Text, "PDF, SVG, PostScript or HPGL page size: auto (default), sheet or board")
            .field("created", SettingKind::Text, "PDF creation date (default: none)")
            .field("modified", SettingKind::Text, "PDF modification date (default: the creation date)")
            .field("title", SettingKind::Text, "PDF title (default: the board's title, else its name)")
            .field("author", SettingKind::Text, "PDF author (default: project variable AUTHOR, else the company)")
            .field("subject", SettingKind::Text, "PDF subject (default: project variable SUBJECT)")
            .field("keywords", SettingKind::Text, "PDF keywords (default: project variable KEYWORDS)")
            .field("creator", SettingKind::Text, "PDF creator (default: ticad)")
            .field("popups", SettingKind::Bool, "PDF component property pop-ups (default: false)")
            .field("popup_fields", SettingKind::TextList, "Footprint fields PDF pop-ups list besides reference, value and footprint")
            .field("precision", SettingKind::Int, "SVG decimals of a millimetre, 1 to 6 (default: 4)")
            .field("text", SettingKind::Text, "SVG text: elements (default) or strokes")
            .field("units", SettingKind::Text, "DXF unit: mm (default) or inch")
            .field("mode", SettingKind::Text, "DXF tracks and pads: filled (default) or outline")
            .field("polygons", SettingKind::Text, "DXF zones: polyline (default) or hatch")
            .field("layer_map", SettingKind::TextList, "DXF layers as Board.Layer=NAME[:COLOUR index]")
            .field("pen", SettingKind::Int, "HPGL pen number, 1 to 255 (default: 1)")
            .field("pen_diameter", SettingKind::Float, "HPGL pen diameter in mm (default: 0.3)")
            .field("colour", SettingKind::Text, "Layer colours: theme (default, see the theme setting), stack (best with a background: a white legend does not show on white) or black_and_white")
            .field("theme", SettingKind::Text, "Colour theme: standard-dark, standard-light, colour-blind-dark, colour-blind-light or a user theme (default: none, every layer black, or white on a dark background)")
            .field("background", SettingKind::Text, "Page colour as #RRGGBB (default: none; DXF and HPGL have none)")
            .field("dnp", SettingKind::Text, "Not-fitted parts on F.Fab and B.Fab: shown (default), hidden, sketched or crossed_out")
            .field("variant", SettingKind::Text, "Assembly variant name (defaults to the board's active variant)")
    }

    fn generate(&self, snapshot: &Snapshot, settings: &Settings, sink: &mut OutputSink) -> Result<(), String> {
        let format = self.formats.get(settings.get_str("format").unwrap_or_default())?;
        let layers = settings
            .get_str_list("layers")
            .map(|names| names.into_iter().map(parse_layer).collect::<Result<Vec<_>, _>>())
            .transpose()
            .map_err(|e| format!("setting `layers`: {e}"))?;
        let files = if settings.get_bool("multi_page") == Some(true) { PlotFiles::MultiPage } else { PlotFiles::PerLayer };
        let mut options = PlotOptions { layers, files, ..PlotOptions::default() };
        let style = PlotStyle::from_settings(settings)?;
        style.check(&snapshot.board)?;
        let appearance = match settings.get_str("theme") {
            Some(name) => ThemeAppearance::named(name, self.themes_dir.as_deref())?,
            None => ThemeAppearance::ink(style.ink()),
        };
        options.hooks.push(Arc::new(PlotFilter::from_settings(settings)?));
        options.hooks.push(Arc::new(style));
        let documents = plot_files(snapshot, &appearance, &options, format, settings)?;
        if options.files == PlotFiles::PerLayer {
            // One document for each layer, in their order.
            for (file, layer) in documents.iter().zip(plot_layers(&snapshot.board, &appearance, &options)) {
                sink.set_layer(file.name.clone(), layer);
            }
        }
        for file in documents {
            sink.push_bytes(file.name, file.bytes);
        }
        Ok(())
    }
}

/// Register the `plot` generator, with the built-in formats, under the output framework.
pub fn register(registry: &mut Registry) -> Result<(), String> {
    registry.register(PlotGenerator::new(Formats::builtin()))
}
