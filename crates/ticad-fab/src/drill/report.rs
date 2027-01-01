//! Drill report generator (REQ_OUT_027, REQ_OUT_032, ARCH_OUT_003).
//!
//! Renders a deterministic text table and CSV table from a [`DrillTable`] listing each tool's
//! number, symbol, finished size, tool size, tolerance, plating, shape, quantity, layer span, and
//! back-drill depth or stop layer. A table with counterbores or countersinks has one more column,
//! `Feature`, with their side, depth and angle.
//!
//! All numeric readouts follow UIG-124 (space before unit) and UIG-125 (`"."` decimal mark,
//! ASCII `"-"`, no digit grouping, locale-independent).

use std::fmt::Write as _;

use crate::drill::{BackDrillInfo, DrillTable, DrillTool, HoleShape};
use crate::drill_cbore;
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::padstack::Face;
use ticad_model::units::Nm;

/// Output file format for [`DrillReportGenerator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReportFormat {
    Text,
    Csv,
    #[default]
    Both,
}

impl ReportFormat {
    /// Parse a `format` setting (`"text"`, `"csv"`, or `"both"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "both" => Ok(Self::Both),
            "text" | "txt" => Ok(Self::Text),
            "csv" => Ok(Self::Csv),
            other => Err(format!(
                "setting `format`: unknown drill report format `{other}` (expected text, csv, or both)"
            )),
        }
    }
}

/// Length units for [`DrillReportGenerator`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReportUnits {
    #[default]
    Mm,
    Mil,
    Inch,
}

impl ReportUnits {
    /// Parse a `units` setting (`"mm"`, `"mil"`, or `"in"` / `"inch"` / `"inches"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "mm" | "millimetre" | "millimetres" | "millimeter" | "millimeters" => Ok(Self::Mm),
            "mil" | "mils" => Ok(Self::Mil),
            "in" | "inch" | "inches" => Ok(Self::Inch),
            other => Err(format!(
                "setting `units`: unknown drill report unit `{other}` (expected mm, mil, or in)"
            )),
        }
    }

    fn unit_and_precision(self) -> (LengthUnit, u32, &'static str) {
        match self {
            Self::Mm => (LengthUnit::Mm, 4, "mm"),
            Self::Mil => (LengthUnit::Mil, 2, "mil"),
            Self::Inch => (LengthUnit::In, 5, "in"),
        }
    }
}

/// Format a nanometre length with UIG-124 (space before unit) and UIG-125/126 (locale-independent
/// fixed precision with `"."` decimal mark and ASCII `"-"`).
pub fn format_unit_value(nm: Nm, units: ReportUnits) -> String {
    let (lu, prec, label) = units.unit_and_precision();
    let num = format_length_number(nm, lu, prec);
    format!("{num} {label}")
}

fn format_length_number(nm: Nm, lu: LengthUnit, prec: u32) -> String {
    let raw = format_length(nm, lu, prec);
    raw.strip_suffix(lu.suffix()).unwrap_or(&raw).to_owned()
}

fn format_tolerance(tol: Option<(Nm, Nm)>, units: ReportUnits) -> String {
    let Some((plus, minus)) = tol else {
        return "-".into();
    };
    let (lu, prec, label) = units.unit_and_precision();
    if plus == minus {
        let v = format_length_number(plus, lu, prec);
        format!("±{v} {label}")
    } else {
        let p = format_length_number(plus, lu, prec);
        let m = format_length_number(minus, lu, prec);
        format!("+{p}/-{m} {label}")
    }
}

fn format_back_drill(bd: Option<&BackDrillInfo>, units: ReportUnits) -> String {
    let Some(bd) = bd else {
        return "-".into();
    };
    let face = match bd.face {
        Face::Top => "Top",
        Face::Bottom => "Bottom",
    };
    match (&bd.stop_layer, bd.depth, bd.stub) {
        (Some(layer), Some(depth), _) => {
            format!("{face} stop {layer} (depth {})", format_unit_value(depth, units))
        }
        (Some(layer), None, _) => format!("{face} stop {layer}"),
        (None, Some(depth), Some(stub)) => format!(
            "{face} depth {} (stub {})",
            format_unit_value(depth, units),
            format_unit_value(stub, units)
        ),
        (None, Some(depth), None) => format!("{face} depth {}", format_unit_value(depth, units)),
        (None, None, Some(stub)) => format!("{face} stub {}", format_unit_value(stub, units)),
        (None, None, None) => face.into(),
    }
}

/// One formatted row in a drill report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrillReportRow {
    pub tool: String,
    pub symbol: String,
    pub finished_size: String,
    pub tool_size: String,
    pub tolerance: String,
    pub plating: &'static str,
    pub shape: &'static str,
    pub quantity: String,
    pub span: String,
    pub back_drill: String,
    /// Counterbore or countersink of the tool, `-` for none.
    pub feature: String,
}

impl DrillReportRow {
    fn from_tool(tool: &DrillTool, units: ReportUnits) -> Self {
        Self {
            tool: format!("T{}", tool.number),
            symbol: tool.symbol.clone(),
            finished_size: format_unit_value(tool.finished_size, units),
            tool_size: format_unit_value(tool.tool_size, units),
            tolerance: format_tolerance(tool.tolerance, units),
            plating: if tool.plated { "PTH" } else { "NPTH" },
            shape: match tool.shape {
                HoleShape::Round => "Round",
                HoleShape::Slot => "Slot",
                HoleShape::RectSlot => "Rect slot",
            },
            quantity: tool.quantity.to_string(),
            span: format!("{} - {}", tool.span.start.name(), tool.span.end.name()),
            back_drill: format_back_drill(tool.back_drill.as_ref(), units),
            feature: drill_cbore::describe(tool.post_machining.as_ref(), units),
        }
    }

    fn cells(&self) -> [&str; 11] {
        [
            &self.tool,
            &self.symbol,
            &self.finished_size,
            &self.tool_size,
            &self.tolerance,
            self.plating,
            self.shape,
            &self.quantity,
            &self.span,
            &self.back_drill,
            &self.feature,
        ]
    }
}

const HEADERS: [&str; 11] = [
    "Tool",
    "Symbol",
    "Finished Size",
    "Tool Size",
    "Tolerance",
    "Plating",
    "Shape",
    "Quantity",
    "Span",
    "Back-Drill",
    "Feature",
];

/// The number of columns to write: `Feature` only when the table has a feature, so the report of
/// a board without one is unchanged.
fn column_count(table: &DrillTable) -> usize {
    let featured = table.tools().iter().any(|t| t.post_machining.is_some());
    HEADERS.len() - usize::from(!featured)
}

/// Build formatted report rows from a [`DrillTable`].
pub fn build_report_rows(table: &DrillTable, units: ReportUnits) -> Vec<DrillReportRow> {
    table
        .tools()
        .iter()
        .map(|t| DrillReportRow::from_tool(t, units))
        .collect()
}

/// Render a human-readable fixed-column text drill report from `table`.
pub fn render_text(table: &DrillTable, board_name: &str, units: ReportUnits) -> String {
    let rows = build_report_rows(table, units);
    let columns = column_count(table);
    let mut widths: [usize; 11] = HEADERS.map(str::len);
    for row in &rows {
        for (i, cell) in row.cells().iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "Drill Report: {board_name}");
    let _ = writeln!(
        out,
        "Tools: {}  Total holes: {}",
        table.tools().len(),
        table.total_holes()
    );
    out.push('\n');

    write_padded_row(&mut out, &HEADERS[..columns], &widths);
    let sep_len: usize = widths[..columns].iter().sum::<usize>() + (columns - 1) * 2;
    for _ in 0..sep_len {
        out.push('-');
    }
    out.push('\n');

    for row in &rows {
        write_padded_row(&mut out, &row.cells()[..columns], &widths);
    }
    out
}

fn write_padded_row(out: &mut String, cells: &[&str], widths: &[usize]) {
    for (i, (cell, &w)) in cells.iter().zip(widths.iter()).enumerate() {
        if i > 0 {
            out.push_str("  ");
        }
        out.push_str(cell);
        if i + 1 < cells.len() {
            let len = cell.chars().count();
            for _ in len..w {
                out.push(' ');
            }
        }
    }
    out.push('\n');
}

/// Render a CSV drill report from `table`.
pub fn render_csv(table: &DrillTable, units: ReportUnits) -> String {
    let rows = build_report_rows(table, units);
    let mut out = String::new();
    let columns = column_count(table);
    write_csv_row(&mut out, &HEADERS[..columns]);
    for row in &rows {
        write_csv_row(&mut out, &row.cells()[..columns]);
    }
    out
}

fn write_csv_row(out: &mut String, cells: &[&str]) {
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) {
            out.push('"');
            for ch in cell.chars() {
                if ch == '"' {
                    out.push('"');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push('\n');
}

/// Fabrication generator (`"drill_report"`) producing text and CSV drill reports from [`DrillTable`].
pub struct DrillReportGenerator;

impl Generator for DrillReportGenerator {
    fn id(&self) -> &str {
        "drill_report"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field(
                "format",
                SettingKind::Text,
                "Output format: text, csv, or both (default)",
            )
            .field(
                "units",
                SettingKind::Text,
                "Length units: mm (default), mil, or in",
            )
            .field(
                "plating_allowance",
                SettingKind::Float,
                "Plating allowance in mm added to finished size for plated holes",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let format = ReportFormat::parse(settings.get_str("format").unwrap_or(""))?;
        let units = ReportUnits::parse(settings.get_str("units").unwrap_or(""))?;
        let allowance_nm = settings
            .get_float("plating_allowance")
            .map(|mm| (mm * 1_000_000.0).round() as Nm)
            .unwrap_or(0);

        let table = DrillTable::from_snapshot(snapshot, allowance_nm);
        let name = &snapshot.name;

        if matches!(format, ReportFormat::Text | ReportFormat::Both) {
            sink.push_text(
                format!("{name}-drill-report.txt"),
                render_text(&table, name, units),
            );
        }
        if matches!(format, ReportFormat::Csv | ReportFormat::Both) {
            sink.push_text(
                format!("{name}-drill-report.csv"),
                render_csv(&table, units),
            );
        }
        Ok(())
    }
}
