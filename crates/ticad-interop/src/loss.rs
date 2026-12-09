//! Record of items dropped or approximated while translating from or to a foreign format.
//!
//! Used by both library readers and board importers (`ImportReport`) so losses are represented
//! in one uniform structure.

use std::fmt;

/// Kind of translation loss recorded for an object or design rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LossKind {
    /// A board or library object could not be translated and was omitted.
    DroppedObject,
    /// A board or library object was translated with an approximation.
    ApproximatedObject,
    /// A design rule or net class could not be translated and was omitted.
    DroppedRule,
    /// A design rule or net class was translated with an approximation.
    ApproximatedRule,
}

impl LossKind {
    /// Returns `true` when this entry describes a design rule or net class.
    pub fn is_rule(self) -> bool {
        matches!(self, Self::DroppedRule | Self::ApproximatedRule)
    }

    /// Returns `true` when the item was dropped rather than approximated.
    pub fn is_dropped(self) -> bool {
        matches!(self, Self::DroppedObject | Self::DroppedRule)
    }

    /// Canonical lowercase label for text and CSV output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DroppedObject => "dropped_object",
            Self::ApproximatedObject => "approximated_object",
            Self::DroppedRule => "dropped_rule",
            Self::ApproximatedRule => "approximated_rule",
        }
    }
}

impl fmt::Display for LossKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Location in a foreign source file where a dropped or approximated item originated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceLocation {
    /// Source file or stream name, if known.
    pub file: Option<String>,
    /// 1-based line number, if applicable.
    pub line: Option<usize>,
    /// 1-based column number, if applicable.
    pub column: Option<usize>,
    /// Logical record or item path within the source (e.g. `track#3` or `rule:Clearance`).
    pub path: Option<String>,
}

impl SourceLocation {
    /// An empty source location.
    pub fn new() -> Self {
        Self::default()
    }

    /// Location at a 1-based line number.
    pub fn line(line: usize) -> Self {
        Self {
            line: Some(line),
            ..Self::default()
        }
    }

    /// Location at a file and 1-based line number.
    pub fn at(file: impl Into<String>, line: usize) -> Self {
        Self {
            file: Some(file.into()),
            line: Some(line),
            ..Self::default()
        }
    }

    /// Location identified by a logical item path.
    pub fn with_path(path: impl Into<String>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::default()
        }
    }

    /// Attach a file name.
    pub fn in_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    /// Attach a 1-based line number.
    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }

    /// Attach a 1-based column number.
    pub fn at_column(mut self, column: usize) -> Self {
        self.column = Some(column);
        self
    }

    /// Attach a logical item path.
    pub fn with_item_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut wrote = false;
        if let Some(file) = &self.file {
            f.write_str(file)?;
            wrote = true;
        }
        if let Some(line) = self.line {
            if wrote {
                write!(f, ":{line}")?;
            } else {
                write!(f, "line {line}")?;
            }
            if let Some(col) = self.column {
                write!(f, ":{col}")?;
            }
            wrote = true;
        }
        if let Some(path) = &self.path {
            if wrote {
                write!(f, " ({path})")?;
            } else {
                f.write_str(path)?;
            }
            wrote = true;
        }
        if !wrote {
            f.write_str("<unknown>")?;
        }
        Ok(())
    }
}

/// One dropped or approximated item or rule in a [`LossLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossEntry {
    pub kind: LossKind,
    /// Short name or type of the item or rule.
    pub item: String,
    /// Where the item appeared in the source file.
    pub location: SourceLocation,
    /// Human-readable reason the item could not be translated cleanly.
    pub reason: String,
}

/// Collected translation losses (objects and design rules) with deterministic ordering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LossLog {
    entries: Vec<LossEntry>,
}

impl LossLog {
    /// Create an empty loss log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a [`LossEntry`].
    pub fn push(&mut self, entry: LossEntry) {
        self.entries.push(entry);
    }

    /// Record a translation loss.
    pub fn record(
        &mut self,
        kind: LossKind,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.entries.push(LossEntry {
            kind,
            item: item.into(),
            location,
            reason: reason.into(),
        });
    }

    /// Record a dropped object.
    pub fn drop_object(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.record(LossKind::DroppedObject, item, location, reason);
    }

    /// Record an approximated object.
    pub fn approx_object(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.record(LossKind::ApproximatedObject, item, location, reason);
    }

    /// Record a dropped design rule.
    pub fn drop_rule(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.record(LossKind::DroppedRule, item, location, reason);
    }

    /// Record an approximated design rule.
    pub fn approx_rule(
        &mut self,
        item: impl Into<String>,
        location: SourceLocation,
        reason: impl Into<String>,
    ) {
        self.record(LossKind::ApproximatedRule, item, location, reason);
    }

    /// All recorded entries in insertion order.
    pub fn entries(&self) -> &[LossEntry] {
        &self.entries
    }

    /// Returns `true` when no losses were recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of recorded entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Number of object entries (dropped or approximated).
    pub fn object_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.kind.is_rule()).count()
    }

    /// Number of rule entries (dropped or approximated).
    pub fn rule_count(&self) -> usize {
        self.entries.iter().filter(|e| e.kind.is_rule()).count()
    }

    /// Append all entries from `other`.
    pub fn extend(&mut self, other: LossLog) {
        self.entries.extend(other.entries);
    }

    /// Render the log as plain text lines.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&format!(
                "[{}] {} @ {}: {}\n",
                e.kind, e.item, e.location, e.reason
            ));
        }
        out
    }

    /// Render the log as CSV with header `kind,item,location,reason`.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("kind,item,location,reason\n");
        for e in &self.entries {
            let loc = e.location.to_string();
            out.push_str(&format!(
                "{},{},{},{}\n",
                csv_escape(e.kind.as_str()),
                csv_escape(&e.item),
                csv_escape(&loc),
                csv_escape(&e.reason),
            ));
        }
        out
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for ch in s.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        s.to_owned()
    }
}
