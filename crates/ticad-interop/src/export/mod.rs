//! Exporters that write the board for other design tools (`ARCH_IO_008`).

pub mod altium;
pub mod pcad;

use crate::loss::{LossEntry, LossKind, SourceLocation};
use std::fmt;
use std::path::Path;
use ticad_model::Board;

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

    /// Write `board` to `path` and return an [`ExportReport`].
    fn export(
        &self,
        board: &Board,
        path: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError>;
}

/// Registry of board exporters.
pub struct ExporterRegistry {
    exporters: Vec<Box<dyn Exporter>>,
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
        reg.register(Box::new(altium::AltiumExporter));
        reg.register(Box::new(pcad::PcadExporter));
        reg
    }

    /// Register an exporter.
    pub fn register(&mut self, exporter: Box<dyn Exporter>) {
        self.exporters.push(exporter);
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
