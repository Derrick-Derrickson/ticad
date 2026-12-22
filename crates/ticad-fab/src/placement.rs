//! Component placement (pick-and-place) output generators (REQ_OUT_066, REQ_OUT_067,
//! REQ_OUT_068, ARCH_OUT_006).
//!
//! Provides [`PositionGenerator`] (KiCad-compatible CSV and fixed-column text, per-side or
//! combined, user-selectable columns and order, millimetres or inches) and
//! [`PlacementGenerator`] (template-driven placement lists from `ticad.toml`), along with
//! [`position_csv`] and [`position_csv_with_origin`].

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::outputs::{fiducial_type, run_template_output, template_schema};
use crate::natural_key;
use crate::origin::{relative_point, resolve_placement_origin, OutputOrigin};
use crate::placement_options::PlacementOptions;
use crate::variant::{add_variant_settings, components_for_board, components_for_output, NotFittedMode, OutputComponent};
use std::fmt::Write as _;
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::{Board, LayerId, Nm, Point};

const NM_PER_INCH: f64 = 25_400_000.0;

/// Output file format for [`PositionGenerator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacementFormat {
    #[default]
    Csv,
    Fixed,
}

impl PlacementFormat {
    /// Parse a `format` setting (`"csv"` or `"fixed"` / `"ascii"` / `"text"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "csv" => Ok(Self::Csv),
            "fixed" | "ascii" | "text" => Ok(Self::Fixed),
            other => Err(format!(
                "unknown placement format `{other}` (expected csv or fixed)"
            )),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Fixed => "txt",
        }
    }
}

/// Which board side(s) to emit and whether to split into one file per side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacementSide {
    #[default]
    Both,
    Separate,
    Top,
    Bottom,
}

impl PlacementSide {
    /// Parse a `side` setting (`"both"`, `"separate"`, `"top"`, or `"bottom"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "both" | "all" => Ok(Self::Both),
            "separate" | "per_side" | "per-side" | "each" => Ok(Self::Separate),
            "top" | "front" | "f_cu" => Ok(Self::Top),
            "bottom" | "back" | "b_cu" => Ok(Self::Bottom),
            other => Err(format!(
                "unknown placement side `{other}` (expected both, separate, top, or bottom)"
            )),
        }
    }
}

/// Coordinate unit for [`PositionGenerator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacementUnits {
    #[default]
    Mm,
    Inch,
}

impl PlacementUnits {
    /// Parse a `units` setting (`"mm"` or `"in"` / `"inch"` / `"inches"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "mm" | "millimetre" | "millimetres" | "millimeter" | "millimeters" => Ok(Self::Mm),
            "in" | "inch" | "inches" => Ok(Self::Inch),
            other => Err(format!(
                "unknown placement unit `{other}` (expected mm or in)"
            )),
        }
    }

    fn convert(self, nm: Nm) -> f64 {
        match self {
            Self::Mm => ticad_model::to_mm(nm),
            Self::Inch => nm as f64 / NM_PER_INCH,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Inch => "inches",
        }
    }
}

/// Selectable columns for [`PositionGenerator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementColumn {
    Ref,
    Val,
    Package,
    PosX,
    PosY,
    Rot,
    Side,
    Fitted,
    Type,
}

impl PlacementColumn {
    /// Parse a column identifier.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ref" | "reference" => Ok(Self::Ref),
            "val" | "value" => Ok(Self::Val),
            "package" | "footprint" => Ok(Self::Package),
            "x" | "posx" | "pos_x" => Ok(Self::PosX),
            "y" | "posy" | "pos_y" => Ok(Self::PosY),
            "rot" | "rotation" => Ok(Self::Rot),
            "side" | "layer" => Ok(Self::Side),
            "fitted" => Ok(Self::Fitted),
            "type" => Ok(Self::Type),
            other => Err(format!(
                "unknown placement column `{other}` (expected ref, val, package, x, y, rot, side, fitted, or type)"
            )),
        }
    }

    /// Column header text.
    pub fn header(self) -> &'static str {
        match self {
            Self::Ref => "Ref",
            Self::Val => "Val",
            Self::Package => "Package",
            Self::PosX => "PosX",
            Self::PosY => "PosY",
            Self::Rot => "Rot",
            Self::Side => "Side",
            Self::Fitted => "Fitted",
            Self::Type => "Type",
        }
    }

    fn is_numeric(self) -> bool {
        matches!(self, Self::PosX | Self::PosY | Self::Rot)
    }

    fn is_quoted_text(self) -> bool {
        matches!(self, Self::Ref | Self::Val | Self::Package)
    }
}

/// The default columns gain `type` when a listed part is a fiducial (REQ_BRD_215), so a board
/// without fiducials gives the same file as before.
fn flag_fiducials(columns: &mut Vec<PlacementColumn>, components: &[OutputComponent], options: &PlacementOptions) {
    if components.iter().any(|c| options.filters.includes(c) && !fiducial_type(&c.footprint).is_empty()) {
        columns.push(PlacementColumn::Type);
    }
}

/// Parsed settings for [`PositionGenerator`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementSettings {
    pub format: PlacementFormat,
    pub side: PlacementSide,
    pub units: PlacementUnits,
    pub columns: Vec<PlacementColumn>,
    pub origin: OutputOrigin,
    pub name: Option<String>,
    pub options: PlacementOptions,
}

impl Default for PlacementSettings {
    fn default() -> Self {
        Self {
            format: PlacementFormat::Csv,
            side: PlacementSide::Both,
            units: PlacementUnits::Mm,
            columns: default_columns(false),
            origin: OutputOrigin::Absolute,
            name: None,
            options: PlacementOptions::default(),
        }
    }
}

fn default_columns(include_fitted: bool) -> Vec<PlacementColumn> {
    let mut cols = vec![
        PlacementColumn::Ref,
        PlacementColumn::Val,
        PlacementColumn::Package,
        PlacementColumn::PosX,
        PlacementColumn::PosY,
        PlacementColumn::Rot,
        PlacementColumn::Side,
    ];
    if include_fitted {
        cols.push(PlacementColumn::Fitted);
    }
    cols
}

impl PlacementSettings {
    /// Parse [`PlacementSettings`] from validated framework [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let format = match settings.get_str("format") {
            Some(s) => PlacementFormat::parse(s)?,
            None => PlacementFormat::default(),
        };
        let side = match settings.get_str("side") {
            Some(s) => PlacementSide::parse(s)?,
            None => PlacementSide::default(),
        };
        let units = match settings.get_str("units") {
            Some(s) => PlacementUnits::parse(s)?,
            None => PlacementUnits::default(),
        };
        let origin = OutputOrigin::from_settings(settings)?;
        let include_fitted = NotFittedMode::from_settings(settings)? == Some(NotFittedMode::Flag);
        let columns = match settings.get_str_list("columns") {
            Some(list) => {
                if list.is_empty() {
                    return Err("setting `columns` must not be empty".to_string());
                }
                list.into_iter()
                    .map(PlacementColumn::parse)
                    .collect::<Result<Vec<_>, _>>()?
            }
            None => default_columns(include_fitted),
        };
        let name = settings.get_str("name").map(str::to_string);
        let options = PlacementOptions::from_settings(settings)?;
        Ok(Self {
            format,
            side,
            units,
            columns,
            origin,
            name,
            options,
        })
    }
}

/// Component placement (pick-and-place) generator (`"position"`).
pub struct PositionGenerator;

impl Generator for PositionGenerator {
    fn id(&self) -> &str {
        "position"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(PlacementOptions::add_settings(
            Schema::new()
                .field(
                    "origin",
                    SettingKind::Text,
                    "Coordinate origin: absolute (default), user, placement, or aux",
                )
                .field(
                    "format",
                    SettingKind::Text,
                    "Output format: csv (default) or fixed (fixed-column text)",
                )
                .field(
                    "side",
                    SettingKind::Text,
                    "Board side(s): both (default), separate, top, or bottom",
                )
                .field(
                    "units",
                    SettingKind::Text,
                    "Coordinate units: mm (default) or in",
                )
                .field(
                    "columns",
                    SettingKind::TextList,
                    "Ordered list of columns: ref, val, package, x, y, rot, side, fitted, type",
                )
                .field("name", SettingKind::Text, "Optional output label"),
        ))
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let mut parsed = PlacementSettings::from_settings(settings)?;
        let origin = resolve_placement_origin(&snapshot.board, parsed.origin);
        let components = components_for_output(snapshot, settings)?;
        if settings.get_str_list("columns").is_none() {
            flag_fiducials(&mut parsed.columns, &components, &parsed.options);
        }
        let ext = parsed.format.extension();
        let name = &snapshot.name;

        let jobs: Vec<(String, Option<bool>, &'static str)> = match parsed.side {
            PlacementSide::Both => vec![(format!("{name}-pos.{ext}"), None, "All")],
            PlacementSide::Separate => vec![
                (format!("{name}-top-pos.{ext}"), Some(false), "Top"),
                (format!("{name}-bottom-pos.{ext}"), Some(true), "Bottom"),
            ],
            PlacementSide::Top => vec![(format!("{name}-top-pos.{ext}"), Some(false), "Top")],
            PlacementSide::Bottom => vec![(format!("{name}-bottom-pos.{ext}"), Some(true), "Bottom")],
        };

        for (file, bottom_filter, side_label) in jobs {
            let text = render_placement(&components, origin, &parsed, bottom_filter, side_label);
            sink.push_text(file, text);
        }
        Ok(())
    }
}

/// Template-driven component placement generator (`"placement"`).
pub struct PlacementGenerator;

impl Generator for PlacementGenerator {
    fn id(&self) -> &str {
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

/// Component placement (pick-and-place) file in KiCad's CSV format: millimetres, top-view,
/// Y increasing upward, bottom-side parts first, references in natural order, relative to the
/// absolute origin `(0, 0)`. Footprints marked `exclude_from_pos_files` are left out (KiCad
/// keeps `board_only` ones).
pub fn position_csv(b: &Board) -> String {
    position_csv_with_origin(b, Point::ZERO)
}

/// Component placement (pick-and-place) file in KiCad's CSV format relative to `origin` (in
/// model coordinates, top-view, Y down). Output coordinates are in millimetres, top-view,
/// **Y increasing upward** (`-(pos.y - origin.y)`).
pub fn position_csv_with_origin(b: &Board, origin: Point) -> String {
    let comps = components_for_board(b, &Settings::new()).unwrap_or_default();
    position_csv_for_components(&comps, origin, false)
}

pub(crate) fn position_csv_for_components(
    components: &[OutputComponent],
    origin: Point,
    include_fitted_col: bool,
) -> String {
    let mut settings = PlacementSettings {
        columns: default_columns(include_fitted_col),
        ..PlacementSettings::default()
    };
    flag_fiducials(&mut settings.columns, components, &settings.options);
    render_placement(components, origin, &settings, None, "All")
}

fn cell_value(
    comp: &OutputComponent,
    col: PlacementColumn,
    origin: Point,
    units: PlacementUnits,
    options: &PlacementOptions,
    csv_quote: bool,
) -> String {
    let f = &comp.footprint;
    let quote = |s: &str| {
        if csv_quote {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_owned()
        }
    };
    match col {
        PlacementColumn::Ref => quote(&f.reference),
        PlacementColumn::Val => quote(&f.value),
        PlacementColumn::Package => {
            let package = f.lib_id.rsplit(':').next().unwrap_or("");
            quote(package)
        }
        PlacementColumn::PosX => {
            let rel = relative_point(f.pos, origin);
            let x = options.effective_x_nm(rel.x, f.layer == LayerId::B_CU);
            format!("{:.6}", units.convert(x))
        }
        PlacementColumn::PosY => {
            let rel = relative_point(f.pos, origin);
            format!("{:.6}", -units.convert(rel.y))
        }
        PlacementColumn::Rot => format!("{:.6}", options.effective_rotation(f)),
        PlacementColumn::Side => {
            if f.layer == LayerId::B_CU {
                "bottom".to_owned()
            } else {
                "top".to_owned()
            }
        }
        PlacementColumn::Type => fiducial_type(f).to_owned(),
        PlacementColumn::Fitted => {
            if comp.fitted {
                "yes".to_owned()
            } else {
                "no".to_owned()
            }
        }
    }
}

fn render_placement(
    components: &[OutputComponent],
    origin: Point,
    settings: &PlacementSettings,
    bottom_filter: Option<bool>,
    side_label: &str,
) -> String {
    let mut fps: Vec<&OutputComponent> = components
        .iter()
        .filter(|c| settings.options.filters.includes(c))
        .filter(|c| match bottom_filter {
            None => true,
            Some(want_bottom) => (c.footprint.layer == LayerId::B_CU) == want_bottom,
        })
        .collect();
    fps.sort_by_cached_key(|c| {
        (
            c.footprint.layer != LayerId::B_CU,
            natural_key(&c.footprint.reference),
        )
    });

    match settings.format {
        PlacementFormat::Csv => render_csv(&fps, origin, settings),
        PlacementFormat::Fixed => render_fixed(&fps, origin, settings, side_label),
    }
}

fn render_csv(
    fps: &[&OutputComponent],
    origin: Point,
    settings: &PlacementSettings,
) -> String {
    let chunks: Vec<&[&OutputComponent]> = fps.chunks(512).collect();
    let rows: Vec<String> = par_items(&chunks, &NoCtx, |_, chunk, _| {
        let mut s = String::new();
        for comp in chunk.iter() {
            for (i, &col) in settings.columns.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&cell_value(
                    comp,
                    col,
                    origin,
                    settings.units,
                    &settings.options,
                    col.is_quoted_text(),
                ));
            }
            s.push('\n');
        }
        s
    })
    .expect("no cancellation");

    let mut out = settings
        .columns
        .iter()
        .map(|c| c.header())
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for r in rows {
        out.push_str(&r);
    }
    out
}

fn render_fixed(
    fps: &[&OutputComponent],
    origin: Point,
    settings: &PlacementSettings,
    side_label: &str,
) -> String {
    let chunks: Vec<&[&OutputComponent]> = fps.chunks(512).collect();
    let cell_rows: Vec<Vec<String>> = par_items(&chunks, &NoCtx, |_, chunk, _| {
        chunk
            .iter()
            .map(|comp| {
                settings
                    .columns
                    .iter()
                    .map(|&col| {
                        cell_value(comp, col, origin, settings.units, &settings.options, false)
                    })
                    .collect()
            })
            .collect::<Vec<_>>()
    })
    .expect("no cancellation")
    .into_iter()
    .flatten()
    .collect();

    let mut widths: Vec<usize> = settings
        .columns
        .iter()
        .map(|c| c.header().chars().count())
        .collect();
    for row in &cell_rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "## Unit = {}, Angle = deg.", settings.units.label());
    let _ = writeln!(out, "## Side : {side_label}");

    let format_row = |cells: &[&str], out: &mut String| {
        let mut line = String::new();
        for (i, (&cell, &col)) in cells.iter().zip(settings.columns.iter()).enumerate() {
            if i > 0 {
                line.push_str("  ");
            }
            let w = widths[i];
            if col.is_numeric() {
                let _ = write!(line, "{cell:>w$}");
            } else {
                let _ = write!(line, "{cell:<w$}");
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    };

    let headers: Vec<&str> = settings.columns.iter().map(|c| c.header()).collect();
    format_row(&headers, &mut out);
    for row in &cell_rows {
        let refs: Vec<&str> = row.iter().map(String::as_str).collect();
        format_row(&refs, &mut out);
    }
    out
}
