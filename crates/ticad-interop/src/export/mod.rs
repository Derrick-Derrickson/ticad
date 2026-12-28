//! Exporters that write the board for other design tools (`ARCH_IO_008`).

pub mod altium;
pub mod dsn;
pub mod pcad;

use crate::loss::{LossEntry, LossKind, SourceLocation};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use ticad_fab::framework::{
    Generator, OutputFile, OutputSink, Registry, Schema, Settings, Snapshot,
};
use ticad_model::{Board, LayerId};

/// Error returned by a board exporter or registry lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(pub String);

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExportError {}

/// Options controlling board export.
#[derive(Debug, Clone, Default)]
pub struct ExportOptions {}

/// Structured translation report produced alongside every exported board.
#[derive(Debug, Clone, Default)]
pub struct ExportReport {
    /// Exporter format identifier (e.g. `"altium"`).
    pub format: String,
    /// Destination path written, if any.
    pub target: Option<String>,
    /// Number of objects written cleanly.
    pub exported_objects: usize,
    /// Items or rules dropped or approximated during export.
    pub losses: Vec<LossEntry>,
}

impl ExportReport {
    /// Create an empty report for `format`.
    pub fn new(format: impl Into<String>) -> Self {
        Self {
            format: format.into(),
            ..Self::default()
        }
    }

    /// Attach the destination file path.
    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Record a dropped object so nothing is omitted silently.
    pub fn drop_object(
        &mut self,
        item: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.losses.push(LossEntry {
            kind: LossKind::DroppedObject,
            item: item.into(),
            location: SourceLocation::new(),
            reason: reason.into(),
        });
    }

    /// Record an approximated object.
    pub fn approx_object(
        &mut self,
        item: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.losses.push(LossEntry {
            kind: LossKind::ApproximatedObject,
            item: item.into(),
            location: SourceLocation::new(),
            reason: reason.into(),
        });
    }

    /// Render a deterministic, human-readable summary of the export.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "Exported {} object(s) as {}\n",
            self.exported_objects, self.format
        );
        if let Some(t) = &self.target {
            out.push_str(&format!("File: {t}\n"));
        }
        let dropped = self.losses.iter().filter(|l| l.kind.is_dropped()).count();
        let approx = self.losses.len().saturating_sub(dropped);
        if !self.losses.is_empty() {
            out.push_str(&format!(
                "Notes: {dropped} dropped, {approx} approximated\n"
            ));
            for l in self.losses.iter().take(20) {
                out.push_str(&format!("  [{}] {}: {}\n", l.kind, l.item, l.reason));
            }
            if self.losses.len() > 20 {
                out.push_str(&format!("  ... and {} more\n", self.losses.len() - 20));
            }
        }
        out
    }
}

/// A board exporter for one foreign design tool or format (`ARCH_IO_008`).
pub trait Exporter: Send + Sync {
    /// Short format identifier (e.g. `"altium"`).
    fn id(&self) -> &'static str;

    /// Human-readable format name.
    fn name(&self) -> &'static str;

    /// File name extension of the format, without the dot.
    fn extension(&self) -> &'static str;

    /// The files of `board` under the base name `name`, the main file first, with the report.
    fn files(
        &self,
        board: &Board,
        name: &str,
        options: &ExportOptions,
    ) -> Result<(Vec<OutputFile>, ExportReport), ExportError>;

    /// Write `board` to `path` and return an [`ExportReport`].
    fn export(
        &self,
        board: &Board,
        path: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let stem = path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
        let (files, report) = self.files(board, &stem, options)?;
        let Some(main) = files.first() else {
            return Err(ExportError(format!("the {} export wrote no file", self.id())));
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| ExportError(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(path, &main.bytes)
            .map_err(|e| ExportError(format!("{}: {e}", path.display())))?;
        Ok(report.with_target(path.display().to_string()))
    }
}

/// `board` as an output-job step exports it: without its Review Markup layers
/// ([`Board::is_review_markup`]) and what is drawn on them. A board with no such layer is
/// returned as it is.
fn without_review_markup(board: &Board) -> Cow<'_, Board> {
    let markup: Vec<LayerId> = board.layers.iter().map(|d| d.id).filter(|&l| board.is_review_markup(l)).collect();
    if markup.is_empty() {
        return Cow::Borrowed(board);
    }
    let keep = |l: LayerId| !markup.contains(&l);
    let mut b = board.clone();
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let mut kept = |uuid: &str, stays: bool| {
        if !stays {
            gone.insert(uuid.to_owned());
        }
        stays
    };
    b.graphics.retain(|g| kept(&g.uuid, keep(g.layer)));
    b.texts.retain(|t| kept(&t.uuid, keep(t.layer)));
    b.dimensions.retain(|d| kept(&d.uuid, keep(d.layer)));
    b.leaders.retain(|l| kept(&l.uuid, keep(l.callout.layer)));
    b.tables.retain(|t| kept(&t.uuid, keep(t.layer)));
    b.barcodes.retain(|c| kept(&c.uuid, keep(c.layer)));
    // A zone leaves only when every layer it is on is a markup layer.
    b.zones.retain(|z| kept(&z.uuid, z.layers.is_empty() || z.layers.iter().any(keep)));
    for z in b.zones.iter_mut() {
        markup.iter().for_each(|&l| z.layers.remove(l));
    }
    for fp in b.footprints.iter_mut() {
        fp.graphics.retain(|g| keep(g.layer));
        fp.barcodes.retain(|c| keep(c.layer));
        fp.zones.retain(|z| z.layers.is_empty() || z.layers.iter().any(keep));
        for &l in &markup {
            fp.zones.iter_mut().for_each(|z| z.layers.remove(l));
            fp.pads.iter_mut().for_each(|p| p.layers.remove(l));
        }
    }
    // Groups lose the removed members, and a group emptied by that goes too.
    while !gone.is_empty() {
        let emptied: BTreeSet<String> = b
            .groups
            .iter()
            .filter(|g| !g.members.is_empty() && g.members.iter().all(|m| gone.contains(m)))
            .map(|g| g.uuid.clone())
            .collect();
        b.groups.retain(|g| !emptied.contains(&g.uuid));
        for g in b.groups.iter_mut() {
            g.members.retain(|m| !gone.contains(m));
        }
        for g in b.generated.iter_mut() {
            g.members.retain(|m| !gone.contains(m));
        }
        gone = emptied;
    }
    b.layers.retain(|d| keep(d.id));
    Cow::Owned(b)
}

/// An [`Exporter`] as an output-job step (`ARCH_OUT_001`). Review markup is left out. Anything dropped or approximated is
/// written to a `<name>-<id>-report.txt` file beside the export.
pub struct ExporterGenerator(pub Arc<dyn Exporter>);

impl Generator for ExporterGenerator {
    fn id(&self) -> &str {
        self.0.id()
    }

    fn settings(&self) -> Schema {
        Schema::new()
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        _settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let (files, report) = self
            .0
            .files(&without_review_markup(&snapshot.board), &snapshot.name, &ExportOptions::default())
            .map_err(|e| e.0)?;
        for f in files {
            sink.push_bytes(f.name, f.bytes);
        }
        if !report.losses.is_empty() {
            sink.push_text(
                format!("{}-{}-report.txt", snapshot.name, self.0.id()),
                report.to_text(),
            );
        }
        Ok(())
    }
}

/// Register every built-in exporter as a generator of the output framework.
pub fn register_generators(registry: &mut Registry) -> Result<(), String> {
    for exporter in builtins() {
        registry.register(ExporterGenerator(exporter))?;
    }
    Ok(())
}

fn builtins() -> [Arc<dyn Exporter>; 3] {
    [
        Arc::new(altium::AltiumExporter),
        Arc::new(pcad::PcadExporter),
        Arc::new(dsn::DsnExporter),
    ]
}

/// Registry of board exporters.
pub struct ExporterRegistry {
    exporters: Vec<Arc<dyn Exporter>>,
}

impl Default for ExporterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ExporterRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            exporters: Vec::new(),
        }
    }

    /// Create a registry pre-populated with all built-in exporters.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.exporters.extend(builtins());
        reg
    }

    /// Register an exporter.
    pub fn register(&mut self, exporter: Box<dyn Exporter>) {
        self.exporters.push(exporter.into());
    }

    /// Look up an exporter by its format identifier (case-insensitive).
    pub fn get(&self, id: &str) -> Option<&dyn Exporter> {
        self.exporters
            .iter()
            .find(|e| e.id().eq_ignore_ascii_case(id))
            .map(|e| &**e)
    }

    /// Registered `(id, name)` pairs in registration order.
    pub fn list(&self) -> Vec<(&'static str, &'static str)> {
        self.exporters.iter().map(|e| (e.id(), e.name())).collect()
    }

    /// Export `board` to `path` using `format` (or the default `"altium"` when omitted).
    pub fn export_file(
        &self,
        board: &Board,
        path: &Path,
        format: Option<&str>,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let fmt = format
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("altium");
        let exporter = self
            .get(fmt)
            .ok_or_else(|| ExportError(format!("unknown board export format '{fmt}'")))?;
        exporter.export(board, path, options)
    }
}
