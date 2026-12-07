//! Batch DRC reporting mode (REQ_RUL_152).

/// How violations are reported per object in a batch DRC run (REQ_RUL_152).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReportMode {
    /// Report only the first violation of each check for each object (by the stable sort key).
    First,
    /// Report every violation (default).
    #[default]
    All,
}

/// Parses `"first"` or `"all"` (case-insensitive).
pub fn parse_report_mode(s: &str) -> Option<ReportMode> {
    match s.trim().to_ascii_lowercase().as_str() {
        "first" => Some(ReportMode::First),
        "all" => Some(ReportMode::All),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_report_mode_accepts_first_and_all() {
        assert_eq!(parse_report_mode("first"), Some(ReportMode::First));
        assert_eq!(parse_report_mode("FIRST "), Some(ReportMode::First));
        assert_eq!(parse_report_mode("all"), Some(ReportMode::All));
        assert_eq!(parse_report_mode(" All"), Some(ReportMode::All));
        assert_eq!(parse_report_mode("other"), None);
    }
}
