//! DRC report generation in text, HTML, and JSON formats (T2.557, REQ_RUL_166, ARCH_DRC_008).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;
use ticad_model::{fmt_mm, Board, LayerId, Nm, Point};

use crate::check::Registry;
use crate::config::DrcConfig;
use crate::violation::{describe, fmt_mm_readout, Severity, Violation, ViolationState};
use crate::waiver::{parse_waivers, WaiverStatus};

/// Output format for [`report`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReportFormat {
    #[default]
    Text,
    Html,
    Json,
}

impl ReportFormat {
    /// Canonical lowercase format name.
    pub fn as_str(self) -> &'static str {
        match self {
            ReportFormat::Text => "text",
            ReportFormat::Html => "html",
            ReportFormat::Json => "json",
        }
    }

    /// Infer format from a file path extension (`.html`/`.htm` -> `Html`, `.json` -> `Json`, `.txt` -> `Text`).
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "txt" | "text" => Some(ReportFormat::Text),
            "html" | "htm" => Some(ReportFormat::Html),
            "json" => Some(ReportFormat::Json),
            _ => None,
        }
    }
}

/// Parse `"text"`/`"txt"`, `"html"`/`"htm"`, or `"json"` (case-insensitive).
pub fn parse_report_format(s: &str) -> Option<ReportFormat> {
    match s.trim().to_ascii_lowercase().as_str() {
        "text" | "txt" => Some(ReportFormat::Text),
        "html" | "htm" => Some(ReportFormat::Html),
        "json" => Some(ReportFormat::Json),
        _ => None,
    }
}

/// Pre-described violation record used by [`DrcResults`] and [`report`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReportViolation {
    pub key: String,
    pub kind: String,
    pub rule: String,
    pub severity: Severity,
    pub state: ViolationState,
    pub pos: Point,
    pub layer: Option<LayerId>,
    pub required: Option<Nm>,
    pub actual: Option<Nm>,
    pub items: Vec<String>,
    pub item_uuids: Vec<String>,
}

impl ReportViolation {
    /// How far the measured value misses the limit (see [`Violation::margin`]).
    pub fn margin(&self) -> Option<Nm> {
        Some((self.actual? - self.required?).abs())
    }

    /// Convert a [`Violation`] on `board` into a [`ReportViolation`].
    pub fn from_violation(board: &Board, v: &Violation) -> Self {
        let mut items: Vec<String> = v.items.iter().map(|i| describe(board, *i)).collect();
        if items.is_empty() && !v.rule.is_empty() {
            items.push(v.rule.clone());
        }
        Self {
            key: v.key().to_string(),
            kind: v.kind.to_owned(),
            rule: v.rule.clone(),
            severity: v.severity,
            state: v.state,
            pos: v.pos,
            layer: v.layer,
            required: v.required,
            actual: v.actual,
            items,
            item_uuids: v.item_uuids.clone(),
        }
    }
}

/// Inputs required to render a DRC report across text, HTML, and JSON.
pub struct DrcResults<'a> {
    pub board: &'a Board,
    pub violations: &'a [ReportViolation],
    /// Optional pre-rendered `ticad drc` text lines to preserve verbatim at the top of a text report.
    pub existing_text: Option<&'a str>,
}

impl<'a> DrcResults<'a> {
    /// Construct report inputs from a board and a slice of [`ReportViolation`]s.
    pub fn new(board: &'a Board, violations: &'a [ReportViolation]) -> Self {
        Self {
            board,
            violations,
            existing_text: None,
        }
    }

    /// Attach existing `ticad drc` text output to preserve verbatim at the start of a text report.
    pub fn with_existing_text(mut self, text: &'a str) -> Self {
        self.existing_text = Some(text);
        self
    }
}

fn is_unconnected(kind: &str) -> bool {
    kind == "unconnected_items"
}

fn is_parity(kind: &str) -> bool {
    matches!(
        kind,
        "schematic_parity"
            | "missing_footprint"
            | "extra_footprint"
            | "duplicate_footprint"
            | "net_conflict"
            | "footprint_net"
    )
}

fn severity_str(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Ignore => "ignore",
    }
}

fn state_str(s: ViolationState) -> &'static str {
    match s {
        ViolationState::Open => "open",
        ViolationState::Waived => "waived",
    }
}

fn fmt_pos(p: Point) -> String {
    format!("({}, {})", fmt_mm_readout(p.x), fmt_mm_readout(p.y))
}

fn fmt_metric(kind: &str, v: Nm) -> String {
    if kind == "starved_thermal" {
        format!("{v} spokes")
    } else {
        fmt_mm_readout(v)
    }
}

#[derive(Serialize)]
struct JsonReport {
    schema_version: u32,
    summary: JsonSummary,
    violations_by_severity: JsonBySeverity,
    waivers: Vec<JsonWaiver>,
    unconnected_items: Vec<JsonViolation>,
    parity_items: Vec<JsonViolation>,
    rule_set_summary: JsonRuleSetSummary,
}

#[derive(Serialize)]
struct JsonSummary {
    total_violations: usize,
    open_violations: usize,
    waived_violations: usize,
    by_severity: JsonSeverityCounts,
    waivers: usize,
    active_waivers: usize,
    invalidated_waivers: usize,
    unconnected_items: usize,
    parity_items: usize,
}

#[derive(Serialize)]
struct JsonSeverityCounts {
    error: usize,
    warning: usize,
    ignore: usize,
}

#[derive(Serialize)]
struct JsonBySeverity {
    error: Vec<JsonViolation>,
    warning: Vec<JsonViolation>,
    ignore: Vec<JsonViolation>,
}

#[derive(Clone, Serialize)]
struct JsonViolation {
    key: String,
    kind: String,
    rule: String,
    severity: &'static str,
    state: &'static str,
    pos_nm: [Nm; 2],
    pos: String,
    layer: Option<String>,
    required_nm: Option<Nm>,
    required: Option<String>,
    actual_nm: Option<Nm>,
    actual: Option<String>,
    margin_nm: Option<Nm>,
    margin: Option<String>,
    items: Vec<String>,
    item_uuids: Vec<String>,
}

#[derive(Serialize)]
struct JsonWaiver {
    status: &'static str,
    check: String,
    rule: String,
    layer: Option<String>,
    pos_nm: [Nm; 2],
    pos: String,
    item_uuids: Vec<String>,
    comment: String,
    author: String,
    timestamp_ms: u64,
}

#[derive(Serialize)]
struct JsonRuleSetSummary {
    rules_in_force: JsonRulesInForce,
    check_configuration: JsonCheckConfig,
}

#[derive(Serialize)]
struct JsonRulesInForce {
    clearance: String,
    clearance_nm: Nm,
    track_width: String,
    track_width_nm: Nm,
    via_size: String,
    via_size_nm: Nm,
    via_drill: String,
    via_drill_nm: Nm,
    min_track_width: String,
    min_track_width_nm: Nm,
    min_clearance: String,
    min_clearance_nm: Nm,
    min_via_diameter: String,
    min_via_diameter_nm: Nm,
    min_through_hole: String,
    min_through_hole_nm: Nm,
    min_hole_clearance: String,
    min_hole_clearance_nm: Nm,
    min_copper_edge_clearance: String,
    min_copper_edge_clearance_nm: Nm,
    min_hole_to_hole: String,
    min_hole_to_hole_nm: Nm,
    min_annular_ring: String,
    min_annular_ring_nm: Nm,
    min_silk_clearance: String,
    min_silk_clearance_nm: Nm,
    min_connection: String,
    min_connection_nm: Nm,
    min_sliver: String,
    min_sliver_nm: Nm,
    min_resolved_spokes: u32,
    netclasses: Vec<JsonNetClass>,
    custom_rules: Vec<JsonCustomRule>,
}

#[derive(Serialize)]
struct JsonNetClass {
    name: String,
    clearance: Option<String>,
    track_width: Option<String>,
    via_diameter: Option<String>,
    via_drill: Option<String>,
}

#[derive(Serialize)]
struct JsonCustomRule {
    name: String,
    kind: String,
    severity: &'static str,
    enabled: bool,
}

#[derive(Serialize)]
struct JsonCheckConfig {
    checks: Vec<JsonCheckEntry>,
    rule_severities: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct JsonCheckEntry {
    id: String,
    online: bool,
    batch: bool,
    severity_override: Option<String>,
}

fn to_json_violation(v: &ReportViolation) -> JsonViolation {
    JsonViolation {
        key: v.key.clone(),
        kind: v.kind.clone(),
        rule: v.rule.clone(),
        severity: severity_str(v.severity),
        state: state_str(v.state),
        pos_nm: [v.pos.x, v.pos.y],
        pos: fmt_pos(v.pos),
        layer: v.layer.map(|l| l.name().to_owned()),
        required_nm: v.required,
        required: v.required.map(|r| fmt_metric(&v.kind, r)),
        actual_nm: v.actual,
        actual: v.actual.map(|a| fmt_metric(&v.kind, a)),
        margin_nm: v.margin(),
        margin: v.margin().map(|m| fmt_metric(&v.kind, m)),
        items: v.items.clone(),
        item_uuids: v.item_uuids.clone(),
    }
}

fn build_report_data(results: &DrcResults<'_>) -> JsonReport {
    let mut error_list = Vec::new();
    let mut warning_list = Vec::new();
    let mut ignore_list = Vec::new();
    let mut unconnected_items = Vec::new();
    let mut parity_items = Vec::new();
    let mut open_violations = 0usize;
    let mut waived_violations = 0usize;

    for v in results.violations {
        let entry = to_json_violation(v);
        if is_unconnected(&v.kind) {
            unconnected_items.push(entry);
        } else if is_parity(&v.kind) {
            parity_items.push(entry);
        } else {
            match v.state {
                ViolationState::Open => open_violations += 1,
                ViolationState::Waived => waived_violations += 1,
            }
            match v.severity {
                Severity::Error => error_list.push(entry),
                Severity::Warning => warning_list.push(entry),
                Severity::Ignore => ignore_list.push(entry),
            }
        }
    }

    let mut raw_waivers = parse_waivers(&results.board.waivers);
    raw_waivers.sort_by(|a, b| {
        a.check
            .cmp(&b.check)
            .then_with(|| a.layer.cmp(&b.layer))
            .then_with(|| a.item_uuids.cmp(&b.item_uuids))
    });
    let mut active_waivers = 0usize;
    let mut invalidated_waivers = 0usize;
    let waivers: Vec<JsonWaiver> = raw_waivers
        .into_iter()
        .map(|w| {
            let status = match w.status(results.board) {
                WaiverStatus::Active => {
                    active_waivers += 1;
                    "active"
                }
                WaiverStatus::Invalidated => {
                    invalidated_waivers += 1;
                    "invalidated"
                }
            };
            JsonWaiver {
                status,
                check: w.check,
                rule: w.rule,
                layer: w.layer.map(|l| l.name().to_owned()),
                pos_nm: w.pos,
                pos: fmt_pos(Point::new(w.pos[0], w.pos[1])),
                item_uuids: w.item_uuids,
                comment: w.comment,
                author: w.author,
                timestamp_ms: w.timestamp_ms,
            }
        })
        .collect();

    let r = &results.board.rules;
    let netclasses = r
        .netclasses()
        .iter()
        .map(|nc| JsonNetClass {
            name: nc.name.clone(),
            clearance: nc.clearance.map(fmt_mm_readout),
            track_width: nc.track_width.map(fmt_mm_readout),
            via_diameter: nc.via_diameter.map(fmt_mm_readout),
            via_drill: nc.via_drill.map(fmt_mm_readout),
        })
        .collect();

    let custom_rules = ticad_rules::parse_rules(&results.board.custom_rules)
        .into_iter()
        .map(|cr| JsonCustomRule {
            name: cr.name,
            kind: format!("{:?}", cr.kind),
            severity: severity_str(cr.severity),
            enabled: cr.enabled,
        })
        .collect();

    let cfg = DrcConfig::from_board(results.board);
    let mut check_ids: Vec<String> = Registry::default_checks()
        .ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    for k in cfg.enables.keys() {
        if !check_ids.contains(k) {
            check_ids.push(k.clone());
        }
    }
    let checks = check_ids
        .into_iter()
        .map(|id| JsonCheckEntry {
            online: cfg.is_enabled(&id, crate::DrcMode::Online),
            batch: cfg.is_enabled(&id, crate::DrcMode::Batch),
            severity_override: r.rule_severities.get(&id).cloned(),
            id,
        })
        .collect();

    let summary = JsonSummary {
        total_violations: error_list.len() + warning_list.len() + ignore_list.len(),
        open_violations,
        waived_violations,
        by_severity: JsonSeverityCounts {
            error: error_list.len(),
            warning: warning_list.len(),
            ignore: ignore_list.len(),
        },
        waivers: waivers.len(),
        active_waivers,
        invalidated_waivers,
        unconnected_items: unconnected_items.len(),
        parity_items: parity_items.len(),
    };

    JsonReport {
        schema_version: 1,
        summary,
        violations_by_severity: JsonBySeverity {
            error: error_list,
            warning: warning_list,
            ignore: ignore_list,
        },
        waivers,
        unconnected_items,
        parity_items,
        rule_set_summary: JsonRuleSetSummary {
            rules_in_force: JsonRulesInForce {
                clearance: fmt_mm_readout(r.clearance),
                clearance_nm: r.clearance,
                track_width: fmt_mm_readout(r.track_width),
                track_width_nm: r.track_width,
                via_size: fmt_mm_readout(r.via_size),
                via_size_nm: r.via_size,
                via_drill: fmt_mm_readout(r.via_drill),
                via_drill_nm: r.via_drill,
                min_track_width: fmt_mm_readout(r.min_track_width),
                min_track_width_nm: r.min_track_width,
                min_clearance: fmt_mm_readout(r.min_clearance),
                min_clearance_nm: r.min_clearance,
                min_via_diameter: fmt_mm_readout(r.min_via_diameter),
                min_via_diameter_nm: r.min_via_diameter,
                min_through_hole: fmt_mm_readout(r.min_through_hole),
                min_through_hole_nm: r.min_through_hole,
                min_hole_clearance: fmt_mm_readout(r.min_hole_clearance),
                min_hole_clearance_nm: r.min_hole_clearance,
                min_copper_edge_clearance: fmt_mm_readout(r.min_copper_edge_clearance),
                min_copper_edge_clearance_nm: r.min_copper_edge_clearance,
                min_hole_to_hole: fmt_mm_readout(r.min_hole_to_hole),
                min_hole_to_hole_nm: r.min_hole_to_hole,
                min_annular_ring: fmt_mm_readout(r.min_annular_ring),
                min_annular_ring_nm: r.min_annular_ring,
                min_silk_clearance: fmt_mm_readout(r.min_silk_clearance),
                min_silk_clearance_nm: r.min_silk_clearance,
                min_connection: fmt_mm_readout(r.min_connection),
                min_connection_nm: r.min_connection,
                min_sliver: fmt_mm_readout(r.min_sliver),
                min_sliver_nm: r.min_sliver,
                min_resolved_spokes: r.min_resolved_spokes,
                netclasses,
                custom_rules,
            },
            check_configuration: JsonCheckConfig {
                checks,
                rule_severities: r.rule_severities.clone(),
            },
        },
    }
}

/// Render a DRC report in `format` (text, HTML, or JSON).
pub fn report(results: &DrcResults<'_>, format: ReportFormat) -> String {
    let data = build_report_data(results);
    match format {
        ReportFormat::Json => serde_json::to_string_pretty(&data).unwrap_or_default(),
        ReportFormat::Text => render_text(results, &data),
        ReportFormat::Html => render_html(&data),
    }
}

fn render_text(results: &DrcResults<'_>, data: &JsonReport) -> String {
    let mut o = String::new();
    if let Some(existing) = results.existing_text {
        o.push_str(existing);
        if !o.is_empty() && !o.ends_with('\n') {
            o.push('\n');
        }
    } else {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut open_count = 0usize;
        let mut waived_count = 0usize;
        for v in results.violations {
            if v.state == ViolationState::Waived {
                waived_count += 1;
            } else {
                open_count += 1;
                *counts.entry(v.kind.as_str()).or_default() += 1;
            }
        }
        let waived_note = if waived_count > 0 {
            format!(" ({waived_count} waived)")
        } else {
            String::new()
        };
        let _ = writeln!(o, "DRC {open_count} violations: {counts:?}{waived_note}");
        for (i, x) in results
            .violations
            .iter()
            .filter(|x| !is_unconnected(&x.kind))
            .enumerate()
        {
            let sev = if x.severity == Severity::Warning { " [warning]" } else { "" };
            let waived = if x.state == ViolationState::Waived { " [waived]" } else { "" };
            let layer = x.layer.map(|l| format!(" {l}")).unwrap_or_default();
            let measure = match (x.required, x.actual) {
                (Some(r), Some(a)) if x.kind == "starved_thermal" => {
                    format!(" needs {r} spokes, has {a}")
                }
                (Some(r), Some(a)) => format!(" need {} have {}", fmt_mm(r), fmt_mm(a)),
                _ => String::new(),
            };
            let _ = writeln!(
                o,
                "#{i}{sev}{waived} {} @{}{layer}{measure} :: {}",
                x.kind,
                x.pos,
                x.items.join(" | ")
            );
        }
    }

    // Extended sections
    let _ = writeln!(
        o,
        "\n[Violations by severity] total={} open={} waived={} (error={}, warning={}, ignore={})",
        data.summary.total_violations,
        data.summary.open_violations,
        data.summary.waived_violations,
        data.summary.by_severity.error,
        data.summary.by_severity.warning,
        data.summary.by_severity.ignore,
    );
    for (label, list) in [
        ("error", &data.violations_by_severity.error),
        ("warning", &data.violations_by_severity.warning),
        ("ignore", &data.violations_by_severity.ignore),
    ] {
        let _ = writeln!(o, "  {label} ({}):", list.len());
        for v in list {
            write_text_violation(&mut o, v);
        }
    }

    let _ = writeln!(
        o,
        "\n[Waivers] total={} active={} invalidated={}",
        data.summary.waivers, data.summary.active_waivers, data.summary.invalidated_waivers
    );
    for w in &data.waivers {
        let layer = w.layer.as_deref().unwrap_or("-");
        let _ = writeln!(
            o,
            "  [{}] {} ({}) @{} layer={} author=\"{}\" comment=\"{}\" ts={} uuids={}",
            w.status,
            w.check,
            w.rule,
            w.pos,
            layer,
            w.author,
            w.comment,
            w.timestamp_ms,
            w.item_uuids.join(",")
        );
    }

    let _ = writeln!(o, "\n[Unconnected items] total={}", data.summary.unconnected_items);
    for v in &data.unconnected_items {
        write_text_violation(&mut o, v);
    }

    let _ = writeln!(o, "\n[Parity items] total={}", data.summary.parity_items);
    for v in &data.parity_items {
        write_text_violation(&mut o, v);
    }

    let rif = &data.rule_set_summary.rules_in_force;
    let _ = writeln!(o, "\n[Rule set summary]");
    let _ = writeln!(
        o,
        "  Rules in force: clearance={} track_width={} via_size={} via_drill={} min_track_width={} min_clearance={} min_via_diameter={} min_through_hole={} min_hole_clearance={} min_copper_edge_clearance={} min_hole_to_hole={} min_annular_ring={} min_silk_clearance={} min_connection={} min_sliver={} min_resolved_spokes={}",
        rif.clearance,
        rif.track_width,
        rif.via_size,
        rif.via_drill,
        rif.min_track_width,
        rif.min_clearance,
        rif.min_via_diameter,
        rif.min_through_hole,
        rif.min_hole_clearance,
        rif.min_copper_edge_clearance,
        rif.min_hole_to_hole,
        rif.min_annular_ring,
        rif.min_silk_clearance,
        rif.min_connection,
        rif.min_sliver,
        rif.min_resolved_spokes
    );
    if !rif.netclasses.is_empty() {
        let _ = writeln!(o, "  Net classes ({}):", rif.netclasses.len());
        for nc in &rif.netclasses {
            let _ = writeln!(
                o,
                "    {} clearance={} track_width={} via_diameter={} via_drill={}",
                nc.name,
                nc.clearance.as_deref().unwrap_or("-"),
                nc.track_width.as_deref().unwrap_or("-"),
                nc.via_diameter.as_deref().unwrap_or("-"),
                nc.via_drill.as_deref().unwrap_or("-"),
            );
        }
    }
    if !rif.custom_rules.is_empty() {
        let _ = writeln!(o, "  Custom rules ({}):", rif.custom_rules.len());
        for cr in &rif.custom_rules {
            let _ = writeln!(
                o,
                "    {} kind={} severity={} enabled={}",
                cr.name, cr.kind, cr.severity, cr.enabled
            );
        }
    }
    let cc = &data.rule_set_summary.check_configuration;
    let _ = writeln!(o, "  Check configuration ({} checks):", cc.checks.len());
    for c in &cc.checks {
        let sev = c.severity_override.as_deref().unwrap_or("default");
        let _ = writeln!(
            o,
            "    {} online={} batch={} severity={sev}",
            c.id, c.online, c.batch
        );
    }
    if !cc.rule_severities.is_empty() {
        let _ = writeln!(o, "  Rule severities:");
        for (k, v) in &cc.rule_severities {
            let _ = writeln!(o, "    {k}={v}");
        }
    }

    o
}

fn write_text_violation(o: &mut String, v: &JsonViolation) {
    let layer = v.layer.as_deref().unwrap_or("-");
    let measure = match (&v.required, &v.actual) {
        (Some(r), Some(a)) => match &v.margin {
            Some(m) => format!(" required={r} actual={a} margin={m}"),
            None => format!(" required={r} actual={a}"),
        },
        (Some(r), None) => format!(" required={r}"),
        (None, Some(a)) => format!(" actual={a}"),
        (None, None) => String::new(),
    };
    let _ = writeln!(
        o,
        "    [{}][{}] {} ({}) @{} layer={}{measure} :: {}",
        v.severity,
        v.state,
        v.kind,
        v.rule,
        v.pos,
        layer,
        v.items.join(" | ")
    );
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_html(data: &JsonReport) -> String {
    let mut o = String::new();
    o.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>DRC Report</title>\n<style>\n");
    o.push_str("body{font-family:system-ui,-apple-system,sans-serif;margin:2rem;color:#1f2937;background:#ffffff;line-height:1.45;}\n");
    o.push_str("h1{font-size:1.5rem;margin-bottom:0.5rem;} h2{font-size:1.15rem;margin-top:2rem;border-bottom:1px solid #d1d5db;padding-bottom:0.25rem;}\n");
    o.push_str("table{border-collapse:collapse;width:100%;margin-top:0.5rem;font-size:0.9rem;}\n");
    o.push_str("th,td{border:1px solid #e5e7eb;padding:0.4rem 0.6rem;text-align:left;vertical-align:top;}\n");
    o.push_str("th{background:#f3f4f6;font-weight:600;} .num{font-variant-numeric:tabular-nums;}\n");
    o.push_str(".badge{display:inline-block;padding:0.1rem 0.45rem;border-radius:0.25rem;font-size:0.8rem;font-weight:600;}\n");
    o.push_str(".sev-error{background:#fee2e2;color:#991b1b;} .sev-warning{background:#fef3c7;color:#92400e;} .sev-ignore{background:#e5e7eb;color:#374151;}\n");
    o.push_str(".st-active{background:#dcfce7;color:#166534;} .st-invalidated{background:#fee2e2;color:#991b1b;}\n");
    o.push_str("</style>\n</head>\n<body>\n");
    let _ = writeln!(o, "<h1>DRC Report</h1>");
    let _ = writeln!(
        o,
        "<p class=\"num\">Violations: {} total ({} open, {} waived) &mdash; Error: {}, Warning: {}, Ignore: {} | Waivers: {} ({} active, {} invalidated) | Unconnected: {} | Parity: {}</p>",
        data.summary.total_violations,
        data.summary.open_violations,
        data.summary.waived_violations,
        data.summary.by_severity.error,
        data.summary.by_severity.warning,
        data.summary.by_severity.ignore,
        data.summary.waivers,
        data.summary.active_waivers,
        data.summary.invalidated_waivers,
        data.summary.unconnected_items,
        data.summary.parity_items,
    );

    o.push_str("<h2>Violations by Severity</h2>\n");
    for (label, list) in [
        ("Error", &data.violations_by_severity.error),
        ("Warning", &data.violations_by_severity.warning),
        ("Ignore", &data.violations_by_severity.ignore),
    ] {
        let _ = writeln!(o, "<h3>{} ({})</h3>", escape_html(label), list.len());
        write_html_violation_table(&mut o, list);
    }

    let _ = writeln!(o, "<h2>Waivers ({})</h2>", data.waivers.len());
    o.push_str("<table><thead><tr><th>Status</th><th>Check</th><th>Rule</th><th>Layer</th><th>Position</th><th>Author</th><th>Comment</th><th>UUIDs</th></tr></thead><tbody>\n");
    for w in &data.waivers {
        let badge = if w.status == "active" { "st-active" } else { "st-invalidated" };
        let _ = writeln!(
            o,
            "<tr><td><span class=\"badge {badge}\">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(w.status),
            escape_html(&w.check),
            escape_html(&w.rule),
            escape_html(w.layer.as_deref().unwrap_or("-")),
            escape_html(&w.pos),
            escape_html(&w.author),
            escape_html(&w.comment),
            escape_html(&w.item_uuids.join(", ")),
        );
    }
    o.push_str("</tbody></table>\n");

    let _ = writeln!(o, "<h2>Unconnected Items ({})</h2>", data.unconnected_items.len());
    write_html_violation_table(&mut o, &data.unconnected_items);

    let _ = writeln!(o, "<h2>Parity Items ({})</h2>", data.parity_items.len());
    write_html_violation_table(&mut o, &data.parity_items);

    o.push_str("<h2>Rule Set Summary</h2>\n");
    let rif = &data.rule_set_summary.rules_in_force;
    o.push_str("<h3>Rules in Force</h3>\n<table><thead><tr><th>Rule</th><th>Value</th></tr></thead><tbody>\n");
    for (name, val) in [
        ("Clearance", rif.clearance.as_str()),
        ("Track width", rif.track_width.as_str()),
        ("Via size", rif.via_size.as_str()),
        ("Via drill", rif.via_drill.as_str()),
        ("Min track width", rif.min_track_width.as_str()),
        ("Min clearance", rif.min_clearance.as_str()),
        ("Min via diameter", rif.min_via_diameter.as_str()),
        ("Min through hole", rif.min_through_hole.as_str()),
        ("Min hole clearance", rif.min_hole_clearance.as_str()),
        ("Min copper edge clearance", rif.min_copper_edge_clearance.as_str()),
        ("Min hole-to-hole", rif.min_hole_to_hole.as_str()),
        ("Min annular ring", rif.min_annular_ring.as_str()),
        ("Min silk clearance", rif.min_silk_clearance.as_str()),
        ("Min connection", rif.min_connection.as_str()),
        ("Min sliver", rif.min_sliver.as_str()),
    ] {
        let _ = writeln!(
            o,
            "<tr><td>{}</td><td class=\"num\">{}</td></tr>",
            escape_html(name),
            escape_html(val)
        );
    }
    let _ = writeln!(
        o,
        "<tr><td>Min resolved spokes</td><td class=\"num\">{}</td></tr>",
        rif.min_resolved_spokes
    );
    o.push_str("</tbody></table>\n");

    if !rif.netclasses.is_empty() {
        let _ = writeln!(o, "<h3>Net Classes ({})</h3>", rif.netclasses.len());
        o.push_str("<table><thead><tr><th>Name</th><th>Clearance</th><th>Track Width</th><th>Via Diameter</th><th>Via Drill</th></tr></thead><tbody>\n");
        for nc in &rif.netclasses {
            let _ = writeln!(
                o,
                "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                escape_html(&nc.name),
                escape_html(nc.clearance.as_deref().unwrap_or("-")),
                escape_html(nc.track_width.as_deref().unwrap_or("-")),
                escape_html(nc.via_diameter.as_deref().unwrap_or("-")),
                escape_html(nc.via_drill.as_deref().unwrap_or("-")),
            );
        }
        o.push_str("</tbody></table>\n");
    }

    if !rif.custom_rules.is_empty() {
        let _ = writeln!(o, "<h3>Custom Rules ({})</h3>", rif.custom_rules.len());
        o.push_str("<table><thead><tr><th>Name</th><th>Kind</th><th>Severity</th><th>Enabled</th></tr></thead><tbody>\n");
        for cr in &rif.custom_rules {
            let _ = writeln!(
                o,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape_html(&cr.name),
                escape_html(&cr.kind),
                escape_html(cr.severity),
                cr.enabled,
            );
        }
        o.push_str("</tbody></table>\n");
    }

    let cc = &data.rule_set_summary.check_configuration;
    let _ = writeln!(o, "<h3>Check Configuration ({})</h3>", cc.checks.len());
    o.push_str("<table><thead><tr><th>Check</th><th>Online</th><th>Batch</th><th>Severity Override</th></tr></thead><tbody>\n");
    for c in &cc.checks {
        let _ = writeln!(
            o,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&c.id),
            c.online,
            c.batch,
            escape_html(c.severity_override.as_deref().unwrap_or("default")),
        );
    }
    o.push_str("</tbody></table>\n");

    o.push_str("</body>\n</html>\n");
    o
}

fn write_html_violation_table(o: &mut String, list: &[JsonViolation]) {
    o.push_str("<table><thead><tr><th>Severity</th><th>State</th><th>Check</th><th>Rule</th><th>Position</th><th>Layer</th><th>Required</th><th>Actual</th><th>Margin</th><th>Items</th></tr></thead><tbody>\n");
    for v in list {
        let sev_cls = match v.severity {
            "error" => "sev-error",
            "warning" => "sev-warning",
            _ => "sev-ignore",
        };
        let _ = writeln!(
            o,
            "<tr><td><span class=\"badge {sev_cls}\">{}</span></td><td>{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>",
            escape_html(v.severity),
            escape_html(v.state),
            escape_html(&v.kind),
            escape_html(&v.rule),
            escape_html(&v.pos),
            escape_html(v.layer.as_deref().unwrap_or("-")),
            escape_html(v.required.as_deref().unwrap_or("-")),
            escape_html(v.actual.as_deref().unwrap_or("-")),
            escape_html(v.margin.as_deref().unwrap_or("-")),
            escape_html(&v.items.join(" | ")),
        );
    }
    o.push_str("</tbody></table>\n");
}
