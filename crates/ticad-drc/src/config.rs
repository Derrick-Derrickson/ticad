//! Per-check and per-rule DRC configuration: online/batch enables and severities
//! (REQ_RUL_013, REQ_RUL_014, ARCH_DRC_001).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ticad_model::Board;

use crate::{Severity, Violation};

/// Whether a DRC run is interactive (`Online`) or a full/region check (`Batch`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DrcMode {
    #[default]
    Batch,
    Online,
}

/// Separate online and batch enable flags for one check type or design rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnableState {
    pub online: bool,
    pub batch: bool,
}

impl Default for EnableState {
    fn default() -> Self {
        Self { online: true, batch: true }
    }
}

const NON_UNIFORM_DEFAULTS: &[&str] = &["lib_footprint_mismatch", "lib_footprint_issues"];

impl EnableState {
    /// Default enable state for `name` (library checks are batch-only by default).
    pub fn default_for(name: &str) -> Self {
        if NON_UNIFORM_DEFAULTS.contains(&name) {
            Self { online: false, batch: true }
        } else {
            Self::default()
        }
    }
}

/// Board-stored DRC configuration for per-check and per-rule online/batch enables.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrcConfig {
    #[serde(default)]
    pub enables: BTreeMap<String, EnableState>,
}

impl DrcConfig {
    /// Parses the board's `drc_config` JSON, returning the all-enabled default when empty or invalid.
    pub fn from_board(b: &Board) -> Self {
        if b.drc_config.is_empty() {
            return Self::default();
        }
        serde_json::from_str(&b.drc_config).unwrap_or_default()
    }

    /// Serializes to compact JSON, or an empty string when equal to the all-enabled default.
    pub fn to_json(&self) -> String {
        if self.enables.is_empty() {
            return String::new();
        }
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Returns whether every check/rule has the same enable state in online and batch modes,
    /// accounting for checks whose default state differs between online and batch.
    pub fn online_equals_batch(&self) -> bool {
        !self.enables.values().any(|s| s.online != s.batch)
            && NON_UNIFORM_DEFAULTS
                .iter()
                .all(|name| self.enables.get(*name).is_some_and(|s| s.online == s.batch))
    }

    /// Returns whether check or rule `name` is enabled for `mode`.
    pub fn is_enabled(&self, name: &str, mode: DrcMode) -> bool {
        let state = self
            .enables
            .get(name)
            .copied()
            .unwrap_or_else(|| EnableState::default_for(name));
        match mode {
            DrcMode::Online => state.online,
            DrcMode::Batch => state.batch,
        }
    }

    /// Sets the enable state of `name` for `mode`, pruning entries that return to their default.
    pub fn set_enabled(&mut self, name: impl Into<String>, mode: DrcMode, enabled: bool) {
        let name = name.into();
        let default = EnableState::default_for(&name);
        let mut state = self.enables.get(&name).copied().unwrap_or(default);
        match mode {
            DrcMode::Online => state.online = enabled,
            DrcMode::Batch => state.batch = enabled,
        }
        if state == default {
            self.enables.remove(&name);
        } else {
            self.enables.insert(name, state);
        }
    }
}

/// Parses `"online"` or `"batch"` (case-insensitive).
pub fn parse_mode(s: &str) -> Option<DrcMode> {
    match s.trim().to_ascii_lowercase().as_str() {
        "online" => Some(DrcMode::Online),
        "batch" => Some(DrcMode::Batch),
        _ => None,
    }
}

/// Parses `"error"`, `"warning"`, or `"ignore"` (case-insensitive).
pub fn parse_severity(s: &str) -> Option<Severity> {
    match s.trim().to_ascii_lowercase().as_str() {
        "error" => Some(Severity::Error),
        "warning" => Some(Severity::Warning),
        "ignore" => Some(Severity::Ignore),
        _ => None,
    }
}

/// Canonical string form of a [`Severity`].
pub fn severity_str(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Ignore => "ignore",
    }
}

/// Returns whether `kind` is suppressed by `b.rules.ignored` or `rule_severities[kind] == "ignore"`.
pub fn is_ignored(b: &Board, kind: &str) -> bool {
    b.rules.ignored.iter().any(|k| k == kind)
        || b.rules
            .rule_severities
            .get(kind)
            .and_then(|s| parse_severity(s))
            == Some(Severity::Ignore)
}

/// Stamps configured severity onto `v` and returns `false` if the violation is ignored.
pub fn apply_severity(b: &Board, v: &mut Violation) -> bool {
    if b.rules.ignored.iter().any(|k| k == v.kind) || v.severity == Severity::Ignore {
        return false;
    }
    if let Some(sev_str) = b.rules.rule_severities.get(v.kind) {
        match parse_severity(sev_str) {
            Some(Severity::Ignore) => return false,
            Some(sev) => v.severity = sev,
            None => {}
        }
    }
    true
}

/// Filters `out` by `DrcConfig` enables for `mode` and stamps/filters severities.
pub fn filter_and_stamp(b: &Board, mode: DrcMode, out: &mut Vec<Violation>) {
    let cfg = DrcConfig::from_board(b);
    out.retain(|v| {
        cfg.is_enabled(v.kind, mode) && (v.rule.is_empty() || cfg.is_enabled(&v.rule, mode))
    });
    out.retain_mut(|v| apply_severity(b, v));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_equals_batch_accounts_for_non_uniform_defaults() {
        let mut cfg = DrcConfig::default();
        assert!(
            !cfg.online_equals_batch(),
            "default config has batch-only library checks so online != batch"
        );

        cfg.set_enabled("lib_footprint_mismatch", DrcMode::Online, true);
        assert!(!cfg.online_equals_batch());

        cfg.set_enabled("lib_footprint_issues", DrcMode::Online, true);
        assert!(cfg.online_equals_batch());

        cfg.set_enabled("clearance", DrcMode::Online, false);
        assert!(!cfg.online_equals_batch());
    }
}
