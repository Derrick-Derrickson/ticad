//! The written reports of a library (T3.161, REQ_LIB_057, REQ_LIB_087, ARCH_LIB_008): the
//! violations per footprint of a library check, and the documentation report of a library's
//! footprints. Each is written as text, CSV or JSON.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::json;
use ticad_drc::checks::footprint_def::FootprintDefect;
use ticad_drc::{Severity, Violation};
use ticad_geom::index::pad_prims;
use ticad_model::par::TaskCtx;
use ticad_model::{Footprint, GraphicGeom, LayerId, Nm, Point, Rect, fmt_mm};

use crate::check::{LibRules, check_named};
use crate::lib_check::each_footprint;
use crate::library::{LibError, Library};

/// How a report is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Csv,
    Json,
}

impl Format {
    /// The format a file's extension asks for: `.txt`, `.csv` or `.json`.
    pub fn from_path(path: &Path) -> Option<Format> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "txt" => Some(Format::Text),
            "csv" => Some(Format::Csv),
            "json" => Some(Format::Json),
            _ => None,
        }
    }
}

/// One violation of one footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// The footprint checker's defect, or the library check of a user rule.
    pub check: String,
    pub message: String,
    pub severity: Severity,
    pub layer: Option<LayerId>,
    /// In the footprint's coordinates.
    pub pos: Point,
    pub required: Option<Nm>,
    pub actual: Option<Nm>,
}

impl Issue {
    pub(crate) fn of(v: &Violation) -> Issue {
        Issue {
            check: FootprintDefect::of(v).map_or(v.kind, FootprintDefect::id).to_owned(),
            message: v.rule.clone(),
            severity: v.severity,
            layer: v.layer,
            pos: v.pos,
            required: v.required,
            actual: v.actual,
        }
    }

    pub fn severity_word(&self) -> &'static str {
        match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            _ => "ignored",
        }
    }
}

/// What the check found of one footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintResult {
    pub name: String,
    /// Why the footprint could not be read, in which case it was not checked.
    pub error: Option<String>,
    pub issues: Vec<Issue>,
}

impl FootprintResult {
    fn count(&self, severity: Severity) -> usize {
        self.issues.iter().filter(|i| i.severity == severity).count()
    }

    /// `ok`, `unreadable` or the numbers of errors and warnings.
    fn status(&self) -> String {
        if self.error.is_some() {
            "unreadable".to_owned()
        } else if self.issues.is_empty() {
            "ok".to_owned()
        } else {
            format!("{} errors, {} warnings", self.count(Severity::Error), self.count(Severity::Warning))
        }
    }
}

/// The result of checking a library: every footprint in name order.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub library: String,
    pub footprints: Vec<FootprintResult>,
}

/// Text on one line.
fn line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn csv_row<S: AsRef<str>>(out: &mut String, fields: &[S]) {
    for (i, f) in fields.iter().enumerate() {
        let f = f.as_ref();
        if i > 0 {
            out.push(',');
        }
        if f.contains([',', '"', '\n', '\r']) {
            let _ = write!(out, "\"{}\"", f.replace('"', "\"\""));
        } else {
            out.push_str(f);
        }
    }
    out.push('\n');
}

fn mm(v: Option<Nm>) -> String {
    v.map(fmt_mm).unwrap_or_default()
}

fn pretty_json(value: &serde_json::Value) -> String {
    let mut s = format!("{value:#}");
    s.push('\n');
    s
}

impl Report {
    pub fn errors(&self) -> usize {
        self.footprints.iter().map(|f| f.count(Severity::Error)).sum()
    }

    pub fn warnings(&self) -> usize {
        self.footprints.iter().map(|f| f.count(Severity::Warning)).sum()
    }

    pub fn summary(&self) -> String {
        format!(
            "library check of {}: {} footprints, {} with violations, {} unreadable; {} errors, {} warnings",
            self.library,
            self.footprints.len(),
            self.footprints.iter().filter(|f| !f.issues.is_empty()).count(),
            self.footprints.iter().filter(|f| f.error.is_some()).count(),
            self.errors(),
            self.warnings()
        )
    }

    /// The summary, then every footprint with its violations. With a `limit`, footprints that
    /// pass are left out and at most that many of the other lines are listed.
    pub fn to_text(&self, limit: Option<usize>) -> String {
        let mut rows = Vec::new();
        for f in &self.footprints {
            if let Some(e) = &f.error {
                rows.push(format!("{}: cannot be read: {}", f.name, line(e)));
                continue;
            }
            if limit.is_some() && f.issues.is_empty() {
                continue;
            }
            rows.push(format!("{}: {}", f.name, f.status()));
            for i in &f.issues {
                let mut row = format!("  {} {}: {}", i.severity_word(), i.check, line(&i.message));
                if let Some(l) = i.layer {
                    let _ = write!(row, "; {l}");
                }
                let _ = write!(row, " at ({}, {}) mm", fmt_mm(i.pos.x), fmt_mm(i.pos.y));
                if let Some(v) = i.required {
                    let _ = write!(row, "; required {} mm", fmt_mm(v));
                }
                if let Some(v) = i.actual {
                    let _ = write!(row, ", actual {} mm", fmt_mm(v));
                }
                rows.push(row);
            }
        }
        let mut out = self.summary();
        out.push('\n');
        let shown = limit.unwrap_or(rows.len()).min(rows.len());
        for row in &rows[..shown] {
            out.push_str(row);
            out.push('\n');
        }
        if shown < rows.len() {
            let _ = writeln!(out, "... {} more lines: write the report to a file with out=FILE", rows.len() - shown);
        }
        out
    }

    fn to_csv(&self) -> String {
        let mut out = String::new();
        csv_row(&mut out, &["footprint", "severity", "check", "message", "layer", "x_mm", "y_mm", "required_mm", "actual_mm"]);
        for f in &self.footprints {
            if f.error.is_some() || f.issues.is_empty() {
                let message = f.error.as_deref().unwrap_or("");
                csv_row(&mut out, &[&f.name, &f.status(), "", message, "", "", "", "", ""]);
                continue;
            }
            for i in &f.issues {
                let layer = i.layer.map(|l| l.to_string()).unwrap_or_default();
                let (x, y, required, actual) = (fmt_mm(i.pos.x), fmt_mm(i.pos.y), mm(i.required), mm(i.actual));
                csv_row(&mut out, &[&f.name, i.severity_word(), &i.check, &i.message, &layer, &x, &y, &required, &actual]);
            }
        }
        out
    }

    fn to_json(&self) -> String {
        let footprints: Vec<_> = self
            .footprints
            .iter()
            .map(|f| {
                let violations: Vec<_> = f
                    .issues
                    .iter()
                    .map(|i| {
                        json!({
                            "severity": i.severity_word(),
                            "check": i.check,
                            "message": i.message,
                            "layer": i.layer.map(|l| l.to_string()),
                            "x_mm": fmt_mm(i.pos.x),
                            "y_mm": fmt_mm(i.pos.y),
                            "required_mm": i.required.map(fmt_mm),
                            "actual_mm": i.actual.map(fmt_mm),
                        })
                    })
                    .collect();
                json!({ "name": f.name, "status": f.status(), "error": f.error, "violations": violations })
            })
            .collect();
        pretty_json(&json!({
            "library": self.library,
            "errors": self.errors(),
            "warnings": self.warnings(),
            "footprints": footprints,
        }))
    }

    pub fn render(&self, format: Format) -> String {
        match format {
            Format::Text => self.to_text(None),
            Format::Csv => self.to_csv(),
            Format::Json => self.to_json(),
        }
    }
}

/// One footprint of the documentation report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub pads: usize,
    /// Width and height of the courtyard, or of pads and drawings where there is none.
    pub size: Option<(Nm, Nm)>,
    /// Attribute words as in the file.
    pub attributes: Vec<String>,
    /// The check's result: `ok`, `unreadable: why` or the numbers of errors and warnings.
    pub status: String,
}

/// The documentation report of a library: every footprint in name order.
#[derive(Clone, Debug, PartialEq)]
pub struct Documentation {
    pub library: String,
    pub entries: Vec<Entry>,
}

fn extent(f: &Footprint) -> Option<(Nm, Nm)> {
    let mut r = Rect::EMPTY;
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        for p in f.courtyard(side).iter().flat_map(|c| c.rings.iter().flatten()) {
            r.add_point(*p);
        }
    }
    if r.is_empty() {
        for p in &f.pads {
            r = pad_prims(p).iter().fold(r, |r, q| r.union(&q.bbox()));
        }
        for (_, g) in f.board_graphics().filter(|(_, g)| !matches!(g.geom, GraphicGeom::Text { .. })) {
            r = r.union(&ticad_model::geom::graphic_bbox(g));
        }
    }
    (!r.is_empty()).then(|| (r.width(), r.height()))
}

/// Document every footprint of `library`, one task per footprint; `status` is the result of
/// checking it against `rules`. The caller names the library in the report.
pub fn document_library<L>(library: &L, rules: &LibRules, ctx: &dyn TaskCtx) -> Result<Documentation, LibError>
where
    L: Library<Footprint> + Sync + ?Sized,
{
    let entries = each_footprint(library, ctx, |name, loaded| match loaded {
        Ok(f) => {
            let issues = check_named(&f, name, rules).iter().map(Issue::of).collect();
            let status = FootprintResult { name: String::new(), error: None, issues }.status();
            Entry {
                name: name.to_owned(),
                pads: f.pads.len(),
                size: extent(&f),
                attributes: f.attrs.to_words(),
                description: f.description,
                keywords: f.keywords,
                status,
            }
        }
        Err(e) => Entry { name: name.to_owned(), status: format!("unreadable: {e}"), ..Entry::default() },
    })?;
    Ok(Documentation { library: String::new(), entries })
}

impl Documentation {
    /// As text. With a `limit`, at most that many footprints are listed.
    pub fn to_text(&self, limit: Option<usize>) -> String {
        let mut out = format!("library report of {}: {} footprints\n", self.library, self.entries.len());
        let shown = limit.unwrap_or(self.entries.len()).min(self.entries.len());
        for e in &self.entries[..shown] {
            let size = e.size.map(|(w, h)| format!("{} x {} mm", fmt_mm(w), fmt_mm(h))).unwrap_or_default();
            let _ = writeln!(out, "\n{}", e.name);
            let _ = writeln!(out, "  description: {}", line(&e.description));
            let _ = writeln!(out, "  keywords: {}", line(&e.keywords));
            let _ = writeln!(out, "  pads: {}", e.pads);
            let _ = writeln!(out, "  size: {size}");
            let _ = writeln!(out, "  attributes: {}", e.attributes.join(" "));
            let _ = writeln!(out, "  check: {}", line(&e.status));
        }
        if shown < self.entries.len() {
            let _ = writeln!(out, "\n... {} more footprints: write the report to a file with out=FILE", self.entries.len() - shown);
        }
        out
    }

    fn to_csv(&self) -> String {
        let mut out = String::new();
        csv_row(&mut out, &["name", "description", "keywords", "pads", "width_mm", "height_mm", "attributes", "check"]);
        for e in &self.entries {
            let (w, h) = (mm(e.size.map(|s| s.0)), mm(e.size.map(|s| s.1)));
            let (pads, attributes) = (e.pads.to_string(), e.attributes.join(" "));
            csv_row(&mut out, &[&e.name, &e.description, &e.keywords, &pads, &w, &h, &attributes, &e.status]);
        }
        out
    }

    fn to_json(&self) -> String {
        let footprints: Vec<_> = self
            .entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "description": e.description,
                    "keywords": e.keywords,
                    "pads": e.pads,
                    "width_mm": e.size.map(|s| fmt_mm(s.0)),
                    "height_mm": e.size.map(|s| fmt_mm(s.1)),
                    "attributes": e.attributes,
                    "check": e.status,
                })
            })
            .collect();
        pretty_json(&json!({ "library": self.library, "footprints": footprints }))
    }

    pub fn render(&self, format: Format) -> String {
        match format {
            Format::Text => self.to_text(None),
            Format::Csv => self.to_csv(),
            Format::Json => self.to_json(),
        }
    }
}
