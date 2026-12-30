//! Board reports as rows (ARCH_OUT_012): one row source rendered as text, CSV, JSON or a table
//! object.
//!
//! A report is a function from a board (and optionally a selection) to rows. The engine's `info`,
//! `footprints` and `unrouted` replies are reports here and keep their text; board statistics are
//! in [`stats`]. Each report is also an output generator ([`ReportGenerator`]).

pub mod stats;

use std::fmt::Write as _;

use ticad_conn::RatsnestEdge;
use ticad_geom::ItemRef;
use ticad_model::annot::table::Cell;
use ticad_model::annot::Table;
use ticad_model::units::{fmt_mm, Point};
use ticad_model::{Board, LayerId};

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};

pub use stats::{statistics, statistics_with};

/// The reports there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind {
    Statistics,
    Info,
    Footprints,
    Unrouted,
}

impl ReportKind {
    pub const ALL: [ReportKind; 4] = [ReportKind::Statistics, ReportKind::Info, ReportKind::Footprints, ReportKind::Unrouted];

    pub fn name(self) -> &'static str {
        match self {
            ReportKind::Statistics => "statistics",
            ReportKind::Info => "info",
            ReportKind::Footprints => "footprints",
            ReportKind::Unrouted => "unrouted",
        }
    }

    pub fn parse(s: &str) -> Result<ReportKind, String> {
        ReportKind::ALL
            .into_iter()
            .find(|k| k.name() == s)
            .ok_or_else(|| format!("unknown report `{s}` (expected statistics, info, footprints, or unrouted)"))
    }

    fn generator_id(self) -> &'static str {
        match self {
            ReportKind::Statistics => "report_statistics",
            ReportKind::Info => "report_info",
            ReportKind::Footprints => "report_footprints",
            ReportKind::Unrouted => "report_unrouted",
        }
    }
}

/// A rendering of a report as bytes of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Text,
    Csv,
    Json,
}

impl ReportFormat {
    pub fn parse(s: &str) -> Result<ReportFormat, String> {
        match s {
            "text" => Ok(ReportFormat::Text),
            "csv" => Ok(ReportFormat::Csv),
            "json" => Ok(ReportFormat::Json),
            other => Err(format!("setting `format`: unknown report format `{other}` (expected text, csv, or json)")),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ReportFormat::Text => "txt",
            ReportFormat::Csv => "csv",
            ReportFormat::Json => "json",
        }
    }
}

/// The rows of one report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub kind: ReportKind,
    pub columns: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
    /// The frozen text of a reply that existed before reports did; `None` lays out the rows.
    frozen_text: Option<String>,
}

impl Report {
    /// The value of the statistics row `item` of `section`.
    pub fn value(&self, section: &str, item: &str) -> Option<&str> {
        self.rows
            .iter()
            .find(|r| r.len() > 2 && r[0] == section && r[1] == item)
            .map(|r| r[2].as_str())
    }

    pub fn render(&self, format: ReportFormat) -> String {
        match format {
            ReportFormat::Text => self.text(),
            ReportFormat::Csv => self.csv(),
            ReportFormat::Json => self.json(),
        }
    }

    /// Plain text. The rows of the statistics report are grouped under their section.
    pub fn text(&self) -> String {
        if let Some(t) = &self.frozen_text {
            return t.clone();
        }
        let width = self.rows.iter().map(|r| r[1].chars().count()).max().unwrap_or(0);
        let mut out = String::new();
        let mut section = "";
        for r in &self.rows {
            if r[0] != section {
                section = &r[0];
                let _ = writeln!(out, "{section}");
            }
            let unit = if r[2] == stats::NONE || r[3].is_empty() { String::new() } else { format!(" {}", r[3]) };
            let _ = writeln!(out, "  {:<width$}  {}{unit}", r[1], r[2]);
        }
        out
    }

    pub fn csv(&self) -> String {
        csv_table(&self.columns, &self.rows)
    }

    pub fn json(&self) -> String {
        let mut s = serde_json::json!({ "report": self.kind.name(), "columns": self.columns, "rows": self.rows }).to_string();
        s.push('\n');
        s
    }

    /// The rows as a table object with a header row, for placing on a drawing. The caller gives
    /// it its uuid and position.
    pub fn table(&self) -> Table {
        let mut t = Table { header_line: true, ..Table::default() };
        let (char_height, char_width) = t.text_size;
        t.column_widths = (0..self.columns.len())
            .map(|c| {
                let chars = self.rows.iter().map(|r| r[c].chars().count()).chain([self.columns[c].len()]).max().unwrap_or(0);
                (chars as i64 + 1) * char_width
            })
            .collect();
        t.row_heights = vec![2 * char_height; self.rows.len() + 1];
        t.cells = self
            .columns
            .iter()
            .map(|c| Cell::new(*c))
            .chain(self.rows.iter().flatten().map(Cell::new))
            .collect();
        t
    }
}

/// A table as CSV: a header line of `columns`, then a line for each row, cells quoted as needed.
pub fn csv_table(columns: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    csv_row(&mut out, columns.iter().copied());
    for r in rows {
        csv_row(&mut out, r.iter().map(String::as_str));
    }
    out
}

fn csv_row<'a>(out: &mut String, cells: impl Iterator<Item = &'a str>) {
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            out.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) {
            let _ = write!(out, "\"{}\"", cell.replace('"', "\"\""));
        } else {
            out.push_str(cell);
        }
    }
    out.push('\n');
}

/// The board summary (`board.info`): `path` is the board's file, `unrouted` its ratsnest length.
pub fn info(board: &Board, path: &str, unrouted: usize) -> Report {
    let b = board;
    let bb = b.bbox();
    let pads: usize = b.footprints.iter().map(|f| f.pads.len()).sum();
    let opt_mm = |v: Option<i64>| v.map_or("-".to_owned(), fmt_mm);
    let mut o = String::new();
    let _ = writeln!(o, "board: {path}");
    let _ = writeln!(
        o,
        "outline: x {}..{} y {}..{} mm ({} x {} mm); +x right, +y DOWN",
        fmt_mm(bb.min.x),
        fmt_mm(bb.max.x),
        fmt_mm(bb.min.y),
        fmt_mm(bb.max.y),
        fmt_mm(bb.width()),
        fmt_mm(bb.height())
    );
    let stack: Vec<String> = b.copper_stack().iter().enumerate().map(|(i, l)| format!("L{}={}", i + 1, l)).collect();
    let _ = writeln!(o, "copper: {}", stack.join(" "));
    let _ = writeln!(o, "counts: {} footprints, {} pads, {} nets, {} tracks, {} vias, {} zones", b.footprints.len(), pads, b.nets.len() - 1, b.tracks.len(), b.vias.len(), b.zones.len());
    let r = &b.rules;
    let _ = writeln!(
        o,
        "rules: clearance {} track {} via {}/{} | min: track {} edge-clearance {} hole-to-hole {}",
        fmt_mm(r.clearance),
        fmt_mm(r.track_width),
        fmt_mm(r.via_size),
        fmt_mm(r.via_drill),
        fmt_mm(r.min_track_width),
        fmt_mm(r.min_copper_edge_clearance),
        fmt_mm(r.min_hole_to_hole)
    );
    for c in r.netclasses() {
        let _ = writeln!(o, "  netclass {}: clearance {} track {} via {}/{} patterns {}", c.name, opt_mm(c.clearance), opt_mm(c.track_width), opt_mm(c.via_diameter), opt_mm(c.via_drill), c.patterns.join(", "));
    }
    let _ = writeln!(o, "unrouted connections: {unrouted}");
    let rows = o
        .lines()
        .map(|l| {
            let (item, value) = l.trim_start().split_once(": ").unwrap_or((l, ""));
            vec![item.to_owned(), value.to_owned()]
        })
        .collect();
    Report { kind: ReportKind::Info, columns: vec!["Item", "Value"], rows, frozen_text: Some(o) }
}

/// The footprint list: those whose reference, value or library ID contains `filter`, at most
/// `limit` of them.
pub fn footprints(board: &Board, filter: Option<&str>, limit: usize) -> Report {
    let mut o = String::new();
    let mut rows = Vec::new();
    let mut n = 0;
    for f in &board.footprints {
        if let Some(q) = filter
            && !f.reference.contains(q) && !f.value.contains(q) && !f.lib_id.contains(q)
        {
            continue;
        }
        n += 1;
        if n > limit {
            continue;
        }
        let side = if f.layer == LayerId::B_CU { "bottom" } else { "top" };
        let row = vec![
            f.reference.clone(),
            f.value.clone(),
            fmt_mm(f.pos.x),
            fmt_mm(f.pos.y),
            f.angle.to_string(),
            side.to_owned(),
            if f.locked { "yes" } else { "no" }.to_owned(),
            f.pads.len().to_string(),
            f.lib_id.clone(),
        ];
        let [reference, value, x, y, angle, side, locked, pads, lib_id] = &row[..] else { unreachable!("the columns below") };
        let locked = if locked == "yes" { " locked" } else { "" };
        let _ = writeln!(o, "{reference} {value} @{x},{y} r{angle} {side}{locked} pads:{pads} {lib_id}");
        rows.push(row);
    }
    if n > limit {
        let _ = writeln!(o, "... {} more (raise limit or filter)", n - limit);
    }
    Report {
        kind: ReportKind::Footprints,
        columns: vec!["Reference", "Value", "X (mm)", "Y (mm)", "Rotation", "Side", "Locked", "Pads", "Library ID"],
        rows,
        frozen_text: Some(o),
    }
}

/// How a reply names the end `p` of a connection that lies on `item`.
pub fn anchor_name(b: &Board, item: ItemRef, p: Point) -> String {
    match item {
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            format!("{}.{}@{}", f.reference, f.pads[pad as usize].number, p)
        }
        ItemRef::Via(_) => format!("via@{p}"),
        ItemRef::Track(_) => format!("track-end@{p}"),
        _ => format!("{p}"),
    }
}

/// The unrouted connections of `ratsnest`, at most `limit` of them.
pub fn unrouted(board: &Board, ratsnest: &[RatsnestEdge], limit: usize) -> Report {
    let mut o = format!("{} unrouted connections\n", ratsnest.len());
    let mut rows = Vec::new();
    for e in ratsnest.iter().take(limit) {
        let a = anchor_name(board, e.a_item, e.a);
        let b = anchor_name(board, e.b_item, e.b);
        let (first, second) = if a <= b { (a, b) } else { (b, a) };
        let net = board.net_name(e.net);
        let length = format!("{:.2}", e.length / 1e6);
        let _ = writeln!(o, "[{net}] {first} -> {second} ({length} mm)");
        // The reply keeps its two decimals; the row has the four of UIG-126.
        rows.push(vec![net.to_owned(), first, second, format!("{:.4}", e.length / 1e6)]);
    }
    if ratsnest.len() > limit {
        let _ = writeln!(o, "... {} more", ratsnest.len() - limit);
    }
    Report { kind: ReportKind::Unrouted, columns: vec!["Net", "From", "To", "Length (mm)"], rows, frozen_text: Some(o) }
}

/// The report `kind` of a board snapshot, complete (no row limit). `selection` (item uuids)
/// narrows the statistics report; the other reports are of the whole board.
pub fn report(snapshot: &Snapshot, kind: ReportKind, selection: Option<&[String]>) -> Result<Report, String> {
    let board = &snapshot.board;
    if selection.is_some() && kind != ReportKind::Statistics {
        return Err(format!("the {} report has no selection scope", kind.name()));
    }
    Ok(match kind {
        ReportKind::Statistics => statistics(board, selection),
        ReportKind::Info => info(board, &snapshot.name, ticad_conn::ratsnest(board).len()),
        ReportKind::Footprints => footprints(board, None, usize::MAX),
        ReportKind::Unrouted => unrouted(board, &ticad_conn::ratsnest(board), usize::MAX),
    })
}

/// A report as an output generator (`report_statistics`, `report_info`, ...).
pub struct ReportGenerator(pub ReportKind);

impl Generator for ReportGenerator {
    fn id(&self) -> &str {
        self.0.generator_id()
    }

    fn settings(&self) -> Schema {
        Schema::new().field("format", SettingKind::Text, "text (default), csv, or json")
    }

    fn generate(&self, snapshot: &Snapshot, settings: &Settings, sink: &mut OutputSink) -> Result<(), String> {
        let format = ReportFormat::parse(settings.get_str("format").unwrap_or("text"))?;
        let report = report(snapshot, self.0, None)?;
        sink.push_text(format!("{}-{}.{}", snapshot.name, self.0.name(), format.extension()), report.render(format));
        Ok(())
    }
}
