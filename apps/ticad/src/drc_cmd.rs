//! Headless `ticad drc` subcommand (T2.574, REQ_RUL_167, REQ_RUL_168, ARCH_API_007, ARCH_DRC_008).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;

use serde_json::json;
use ticad_drc::{Severity, ViolationState};
use ticad_engine::command::Params;
use ticad_engine::markers::Marker;

pub const DRC_HELP: &str = "\
ticad drc — run headless Design Rule Check

USAGE:
  ticad drc BOARD [OPTIONS]

OPTIONS:
  --severity error|warning|all   Select violation severities (default: all)
  --refill                       Refill out-of-date copper zones before DRC
  --parity                       Enable netlist parity checks for this run
  --format text|html|json        Output report format (default: text)
  --output FILE                  Write report to FILE instead of stdout
  --threads N                    Worker thread count for this run (>= 1)
  -h, --help                     Print this help message and exit

EXIT CODES:
  0  No unwaived violations of the selected severities remain
  1  One or more unwaived violations of the selected severities remain
  2  Usage error, unreadable board file, or output write error
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeverityFilter {
    Error,
    Warning,
    All,
}

impl SeverityFilter {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Self::Error),
            "warning" => Some(Self::Warning),
            "all" => Some(Self::All),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::All => "all",
        }
    }

    fn matches(self, sev: Severity) -> bool {
        match self {
            Self::Error => sev == Severity::Error,
            Self::Warning => sev == Severity::Warning,
            Self::All => matches!(sev, Severity::Error | Severity::Warning),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportFormat {
    Text,
    Html,
    Json,
}

impl ReportFormat {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "text" => Some(Self::Text),
            "html" => Some(Self::Html),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct DrcOptions {
    board: PathBuf,
    severity: SeverityFilter,
    refill: bool,
    parity: bool,
    format: ReportFormat,
    output: Option<PathBuf>,
    threads: Option<usize>,
}

enum ParseOutcome {
    Help,
    Run(DrcOptions),
    Error(String),
}

fn parse_args(args: &[String]) -> ParseOutcome {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return ParseOutcome::Help;
    }
    let mut board: Option<PathBuf> = None;
    let mut severity = SeverityFilter::All;
    let mut refill = false;
    let mut parity = false;
    let mut format = ReportFormat::Text;
    let mut output: Option<PathBuf> = None;
    let mut threads: Option<usize> = None;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--refill" => refill = true,
            "--parity" => parity = true,
            "--severity" => {
                let Some(val) = args.get(i + 1) else {
                    return ParseOutcome::Error("--severity requires a value (error|warning|all)".into());
                };
                let Some(parsed) = SeverityFilter::parse(val) else {
                    return ParseOutcome::Error(format!("invalid --severity `{val}`; expected error, warning, or all"));
                };
                severity = parsed;
                i += 1;
            }
            "--format" => {
                let Some(val) = args.get(i + 1) else {
                    return ParseOutcome::Error("--format requires a value (text|html|json)".into());
                };
                let Some(parsed) = ReportFormat::parse(val) else {
                    return ParseOutcome::Error(format!("invalid --format `{val}`; expected text, html, or json"));
                };
                format = parsed;
                i += 1;
            }
            "--output" => {
                let Some(val) = args.get(i + 1) else {
                    return ParseOutcome::Error("--output requires a file path".into());
                };
                output = Some(PathBuf::from(val));
                i += 1;
            }
            "--threads" => {
                let Some(val) = args.get(i + 1) else {
                    return ParseOutcome::Error("--threads requires a positive integer".into());
                };
                let Some(n) = val.parse::<usize>().ok().filter(|&n| n >= 1) else {
                    return ParseOutcome::Error(format!("invalid --threads `{val}`; expected a positive integer"));
                };
                threads = Some(n);
                i += 1;
            }
            other if other.starts_with('-') => {
                return ParseOutcome::Error(format!("unknown option `{other}` (see `ticad drc --help`)"));
            }
            path => {
                if board.is_some() {
                    return ParseOutcome::Error(format!("unexpected argument `{path}`"));
                }
                board = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let Some(board) = board else {
        return ParseOutcome::Error("missing BOARD argument (see `ticad drc --help`)".into());
    };

    ParseOutcome::Run(DrcOptions {
        board,
        severity,
        refill,
        parity,
        format,
        output,
        threads,
    })
}

/// Run `ticad drc` and return the process exit code (0 = clean, 1 = violations remain, 2 = error).
pub fn run(args: &[String], recover: bool) -> i32 {
    let opts = match parse_args(args) {
        ParseOutcome::Help => {
            let _ = write!(std::io::stdout(), "{DRC_HELP}");
            return 0;
        }
        ParseOutcome::Error(msg) => {
            eprintln!("ticad drc: {msg}");
            return 2;
        }
        ParseOutcome::Run(o) => o,
    };

    if let Some(n) = opts.threads {
        ticad_engine::set_default_threads(n);
    }

    let mut engine = ticad_dsl::front_end_engine();
    engine.set_online_drc(false);
    if let Err(err) = engine.open_with_recovery(&opts.board, recover) {
        eprintln!("ticad drc: {err}");
        return 2;
    }
    for note in engine.s().map(|s| s.notes.clone()).unwrap_or_default() {
        eprintln!("ticad: {note}");
    }

    if opts.parity {
        for check_name in ["schematic_parity", "footprint_net"] {
            let r = engine.invoke(
                "check.enable",
                Params::new()
                    .text("name", check_name)
                    .text("scope", "batch")
                    .text("state", "on"),
            );
            if r.is_error {
                eprintln!("ticad drc: {}", r.text);
                return 2;
            }
        }
    }

    if opts.refill {
        let r = engine.invoke("zone.fill_all", Params::new());
        if r.is_error {
            eprintln!("ticad drc: {}", r.text);
            return 2;
        }
    }

    let default_text = opts.format == ReportFormat::Text && opts.severity == SeverityFilter::All;
    let default_report = if default_text {
        let text = match engine.drc(None, 1000) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("ticad drc: {err}");
                return 2;
            }
        };
        if let Ok(Some(warn)) = engine.drc_warning() {
            eprintln!("{warn}");
        }
        Some(text)
    } else {
        let drc_reply = engine.invoke("check.drc", Params::new().text("limit", "1000"));
        if drc_reply.is_error {
            eprintln!("ticad drc: {}", drc_reply.text);
            return 2;
        }
        if let Some(warn) = &drc_reply.warning {
            eprintln!("{warn}");
        }
        None
    };

    let store = match engine.markers() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("ticad drc: {err}");
            return 2;
        }
    };

    let selected: Vec<&Marker> = store
        .iter()
        .filter(|m| opts.severity.matches(m.severity))
        .collect();

    let remaining = selected
        .iter()
        .filter(|m| m.state == ViolationState::Open)
        .count();

    let report = match opts.format {
        ReportFormat::Text => match default_report {
            Some(text) => text,
            None => format_filtered_text(&selected, opts.severity),
        },
        ReportFormat::Json => format_json(&opts, &selected),
        ReportFormat::Html => format_html(&opts, &selected),
    };

    if let Some(out_path) = &opts.output {
        if let Err(err) = std::fs::write(out_path, report.as_bytes()) {
            eprintln!("ticad drc: failed to write {}: {err}", out_path.display());
            return 2;
        }
    } else {
        let _ = write!(std::io::stdout(), "{report}");
    }

    if remaining == 0 { 0 } else { 1 }
}

fn severity_label(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Ignore => "ignore",
    }
}

fn state_label(s: ViolationState) -> &'static str {
    match s {
        ViolationState::Open => "open",
        ViolationState::Waived => "waived",
    }
}

fn format_filtered_text(markers: &[&Marker], filter: SeverityFilter) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut open_count = 0usize;
    let mut waived_count = 0usize;
    for m in markers {
        if m.state == ViolationState::Waived {
            waived_count += 1;
        } else {
            open_count += 1;
            *counts.entry(m.kind).or_default() += 1;
        }
    }
    let waived_note = if waived_count > 0 {
        format!(" ({waived_count} waived)")
    } else {
        String::new()
    };
    let mut out = format!(
        "DRC {open_count} violations ({}): {:?}{waived_note}\n",
        filter.as_str(),
        counts
    );
    for (i, m) in markers
        .iter()
        .filter(|m| m.kind != "unconnected_items")
        .take(1000)
        .enumerate()
    {
        let waived_tag = if m.state == ViolationState::Waived {
            " [waived]"
        } else {
            ""
        };
        let layer = m.layer.map(|l| format!(" {l}")).unwrap_or_default();
        let vals = match (m.required, m.actual) {
            (Some(r), Some(a)) if m.kind == "starved_thermal" => {
                format!(" needs {r} spokes, has {a}")
            }
            (Some(r), Some(a)) => format!(
                " need {:.4}mm have {:.4}mm",
                r as f64 / 1_000_000.0,
                a as f64 / 1_000_000.0
            ),
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "#{i} [{}]{waived_tag} {} @{}{layer}{vals} :: {}",
            severity_label(m.severity),
            m.kind,
            m.pos,
            m.items.join(" | ")
        );
    }
    out
}

fn format_json(opts: &DrcOptions, markers: &[&Marker]) -> String {
    let open = markers.iter().filter(|m| m.state == ViolationState::Open).count();
    let waived = markers.iter().filter(|m| m.state == ViolationState::Waived).count();
    let errors = markers
        .iter()
        .filter(|m| m.state == ViolationState::Open && m.severity == Severity::Error)
        .count();
    let warnings = markers
        .iter()
        .filter(|m| m.state == ViolationState::Open && m.severity == Severity::Warning)
        .count();

    let violations: Vec<serde_json::Value> = markers
        .iter()
        .map(|m| {
            json!({
                "key": m.key.to_string(),
                "kind": m.kind,
                "rule": m.rule,
                "severity": severity_label(m.severity),
                "state": state_label(m.state),
                "pos_mm": {
                    "x": m.pos.x as f64 / 1_000_000.0,
                    "y": m.pos.y as f64 / 1_000_000.0,
                },
                "layer": m.layer.map(|l| l.to_string()),
                "required_mm": m.required.map(|v| v as f64 / 1_000_000.0),
                "actual_mm": m.actual.map(|v| v as f64 / 1_000_000.0),
                "items": m.items,
            })
        })
        .collect();

    let doc = json!({
        "board": opts.board.display().to_string(),
        "severity_filter": opts.severity.as_str(),
        "refill": opts.refill,
        "parity": opts.parity,
        "summary": {
            "open": open,
            "waived": waived,
            "errors": errors,
            "warnings": warnings,
        },
        "violations": violations,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_owned()) + "\n"
}

fn html_escape(s: &str) -> String {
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

fn format_html(opts: &DrcOptions, markers: &[&Marker]) -> String {
    let open = markers.iter().filter(|m| m.state == ViolationState::Open).count();
    let waived = markers.iter().filter(|m| m.state == ViolationState::Waived).count();
    let board_esc = html_escape(&opts.board.display().to_string());

    let mut rows = String::new();
    for m in markers {
        let layer = m.layer.map(|l| l.to_string()).unwrap_or_default();
        let pos = format!(
            "{:.3}, {:.3} mm",
            m.pos.x as f64 / 1_000_000.0,
            m.pos.y as f64 / 1_000_000.0
        );
        let items = html_escape(&m.items.join(" | "));
        let _ = writeln!(
            rows,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(m.kind),
            html_escape(&m.rule),
            severity_label(m.severity),
            state_label(m.state),
            html_escape(&pos),
            html_escape(&layer),
            items
        );
    }

    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>DRC Report — {board_esc}</title>\n<style>\nbody {{ font-family: sans-serif; margin: 2rem; color: #1a1a1a; }}\ntable {{ border-collapse: collapse; width: 100%; margin-top: 1rem; }}\nth, td {{ border: 1px solid #ccc; padding: 0.4rem 0.6rem; text-align: left; font-size: 0.9rem; }}\nth {{ background: #f3f3f3; }}\n</style>\n</head>\n<body>\n<h1>DRC Report</h1>\n<p><strong>Board:</strong> {board_esc} | <strong>Severity:</strong> {} | <strong>Open:</strong> {open} | <strong>Waived:</strong> {waived}</p>\n<table>\n<thead><tr><th>Kind</th><th>Rule</th><th>Severity</th><th>State</th><th>Position</th><th>Layer</th><th>Items</th></tr></thead>\n<tbody>\n{rows}</tbody>\n</table>\n</body>\n</html>\n",
        opts.severity.as_str()
    )
}
