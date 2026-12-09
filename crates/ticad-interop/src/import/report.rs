//! Board import translation report (`REQ_LIB_170`), built on [`LossLog`].

use crate::loss::{LossEntry, LossLog, SourceLocation};

/// Translation report returned by every board importer.
///
/// Built on [`LossLog`] so board imports and library readers report dropped and approximated
/// items (both objects and design rules) in one form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Importer format identifier (e.g. `"tiny"`).
    pub format: String,
    /// Source file path or name, if known.
    pub source: Option<String>,
    /// Number of objects successfully translated.
    pub imported_objects: usize,
    /// Number of design rules successfully translated.
    pub imported_rules: usize,
    /// Every dropped or approximated object or design rule.
    pub losses: LossLog,
}

impl ImportReport {
    /// Create a new report for `format`.
    pub fn new(format: impl Into<String>) -> Self {
        Self {
            format: format.into(),
            ..Self::default()
        }
    }

    /// Attach the source file path or label.
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Borrow the underlying [`LossLog`].
    pub fn log(&self) -> &LossLog {
        &self.losses
    }

    /// Mutably borrow the underlying [`LossLog`].
    pub fn log_mut(&mut self) -> &mut LossLog {
        &mut self.losses
    }

    /// All recorded loss entries.
    pub fn entries(&self) -> &[LossEntry] {
        self.losses.entries()
    }

    /// Returns `true` when any item or rule was dropped or approximated.
    pub fn has_losses(&self) -> bool {
        !self.losses.is_empty()
    }

    /// Returns `true` when nothing was dropped or approximated.
    pub fn is_clean(&self) -> bool {
        self.losses.is_empty()
    }

    /// Number of dropped or approximated entries.
    pub fn loss_count(&self) -> usize {
        self.losses.len()
    }

    /// Record a dropped object.
    pub fn drop_object(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.losses.drop_object(item, location, reason);
    }

    /// Record an approximated object.
    pub fn approx_object(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.losses.approx_object(item, location, reason);
    }

    /// Record a dropped design rule.
    pub fn drop_rule(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.losses.drop_rule(item, location, reason);
    }

    /// Record an approximated design rule.
    pub fn approx_rule(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.losses.approx_rule(item, location, reason);
    }

    /// Render the translation report as human-readable text.
    ///
    /// Never returns an empty string when losses were recorded.
    pub fn to_text(&self) -> String {
        let src = self.source.as_deref().unwrap_or("<memory>");
        let mut out = format!(
            "Import report ({}, source: {}): {} object(s) imported, {} rule(s) imported, {} untranslated/approximated ({} object(s), {} rule(s)).\n",
            self.format,
            src,
            self.imported_objects,
            self.imported_rules,
            self.losses.len(),
            self.losses.object_count(),
            self.losses.rule_count(),
        );
        out.push_str(&self.losses.to_text());
        out
    }

    /// Render the translation report losses as CSV (`kind,item,location,reason`).
    pub fn to_csv(&self) -> String {
        self.losses.to_csv()
    }
}
