//! Gerber job file (`.gbrjob` JSON) generator (REQ_OUT_005, ARCH_OUT_002).
//!
//! Follows the published Ucamco Gerber Job File Format Specification: lists every file generated
//! in the run with its `FileFunction` and `FilePolarity`, together with board size, layer count,
//! surface finish, layer stack, and design rule summary. Uses the stored board date (`board.vars.date`)
//! rather than the wall clock so output is reproducible.

use crate::framework::{Generator, OutputFile, OutputSink, Schema, Settings, Snapshot};
use serde::Serialize;
use ticad_model::fab::{surface_finish, EdgeConnector};
use ticad_model::stack::StackKind;
use ticad_model::{Board, Nm};

const FALLBACK_DATE: &str = "1970-01-01T00:00:00+00:00";
const DEFAULT_GUID: &str = "00000000-0000-0000-0000-000000000000";

/// Gerber job file generator (`"gerber_job"`), written after the other generators of the run
/// from their [`OutputSink`] entries.
pub struct GerberJobGenerator;

impl Generator for GerberJobGenerator {
    fn id(&self) -> &'static str {
        "gerber_job"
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
        push_gerber_job(snapshot, sink)
    }
}

/// Build the `.gbrjob` JSON for `snapshot` from `files` and push `<name>-job.gbrjob` into `sink`.
pub fn push_gerber_job(snapshot: &Snapshot, sink: &mut OutputSink) -> Result<(), String> {
    let json = gerber_job_json(snapshot, sink.files())?;
    sink.push_text(format!("{}-job.gbrjob", snapshot.name), json);
    Ok(())
}

/// Serialise the Gerber job file JSON for `snapshot` describing `files`.
pub fn gerber_job_json(snapshot: &Snapshot, files: &[OutputFile]) -> Result<String, String> {
    let job = build_job(&snapshot.board, &snapshot.name, files);
    let mut json = serde_json::to_string_pretty(&job).map_err(|e| e.to_string())?;
    json.push('\n');
    Ok(json)
}

#[derive(Serialize)]
struct GerberJob {
    #[serde(rename = "Header")]
    header: JobHeader,
    #[serde(rename = "GeneralSpecs")]
    general_specs: GeneralSpecs,
    #[serde(rename = "DesignRules")]
    design_rules: Vec<DesignRule>,
    #[serde(rename = "FilesAttributes")]
    files_attributes: Vec<FileAttribute>,
    #[serde(rename = "MaterialStackup")]
    material_stackup: Vec<StackLayerEntry>,
}

#[derive(Serialize)]
struct JobHeader {
    #[serde(rename = "GenerationSoftware")]
    generation_software: GenerationSoftware,
    #[serde(rename = "CreationDate")]
    creation_date: String,
}

#[derive(Serialize)]
struct GenerationSoftware {
    #[serde(rename = "Vendor")]
    vendor: &'static str,
    #[serde(rename = "Application")]
    application: &'static str,
    #[serde(rename = "Version")]
    version: &'static str,
}

#[derive(Serialize)]
struct GeneralSpecs {
    #[serde(rename = "ProjectId")]
    project_id: ProjectId,
    #[serde(rename = "Size")]
    size: BoardSize,
    #[serde(rename = "LayerNumber")]
    layer_number: usize,
    #[serde(rename = "BoardThickness")]
    board_thickness: f64,
    #[serde(rename = "Finish")]
    finish: String,
    #[serde(rename = "EdgePlating", skip_serializing_if = "Option::is_none")]
    edge_plating: Option<bool>,
    #[serde(rename = "CastellatedPads", skip_serializing_if = "Option::is_none")]
    castellated_pads: Option<bool>,
    #[serde(rename = "EdgeConnector", skip_serializing_if = "Option::is_none")]
    edge_connector: Option<String>,
    #[serde(rename = "PressFit", skip_serializing_if = "Option::is_none")]
    press_fit: Option<bool>,
}

#[derive(Serialize)]
struct ProjectId {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "GUID")]
    guid: &'static str,
    #[serde(rename = "Revision")]
    revision: String,
}

#[derive(Serialize)]
struct BoardSize {
    #[serde(rename = "X")]
    x: f64,
    #[serde(rename = "Y")]
    y: f64,
}

#[derive(Serialize)]
struct DesignRule {
    #[serde(rename = "Layers")]
    layers: &'static str,
    #[serde(rename = "PadToPad")]
    pad_to_pad: f64,
    #[serde(rename = "PadToTrack")]
    pad_to_track: f64,
    #[serde(rename = "TrackToTrack")]
    track_to_track: f64,
    #[serde(rename = "MinLineWidth")]
    min_line_width: f64,
    #[serde(rename = "MinAnnularRing")]
    min_annular_ring: f64,
    #[serde(rename = "MinHole")]
    min_hole: f64,
}

#[derive(Serialize)]
struct FileAttribute {
    #[serde(rename = "Path")]
    path: String,
    #[serde(rename = "FileFunction")]
    file_function: String,
    #[serde(rename = "FilePolarity")]
    file_polarity: String,
}

#[derive(Serialize)]
struct StackLayerEntry {
    #[serde(rename = "Type")]
    kind: &'static str,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Thickness", skip_serializing_if = "Option::is_none")]
    thickness: Option<f64>,
    #[serde(rename = "Material", skip_serializing_if = "Option::is_none")]
    material: Option<String>,
    #[serde(rename = "Color", skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(rename = "DielectricConstant", skip_serializing_if = "Option::is_none")]
    dielectric_constant: Option<f64>,
    #[serde(rename = "LossTangent", skip_serializing_if = "Option::is_none")]
    loss_tangent: Option<f64>,
    #[serde(rename = "Notes", skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

fn nm_to_mm(nm: Nm) -> f64 {
    nm as f64 / 1_000_000.0
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn parse_2_digits(s: &str) -> Option<u32> {
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn parse_4_digits(s: &str) -> Option<u32> {
    (s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn is_valid_ymd(s: &str) -> bool {
    if !s.is_ascii() {
        return false;
    }
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let Some(year) = parse_4_digits(&s[0..4]) else {
        return false;
    };
    let Some(month) = parse_2_digits(&s[5..7]) else {
        return false;
    };
    let Some(day) = parse_2_digits(&s[8..10]) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day)
}

fn is_valid_iso8601_datetime(s: &str) -> bool {
    if !s.is_ascii() {
        return false;
    }
    let b = s.as_bytes();
    if b.len() < 20 || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return false;
    }
    if !is_valid_ymd(&s[..10]) {
        return false;
    }
    let (Some(hh), Some(mm), Some(ss)) = (
        parse_2_digits(&s[11..13]),
        parse_2_digits(&s[14..16]),
        parse_2_digits(&s[17..19]),
    ) else {
        return false;
    };
    if hh > 23 || mm > 59 || ss > 59 {
        return false;
    }
    let tz = &s[19..];
    if tz == "Z" {
        return true;
    }
    let tb = tz.as_bytes();
    if tb.len() != 6 || (tb[0] != b'+' && tb[0] != b'-') || tb[3] != b':' {
        return false;
    }
    matches!(
        (parse_2_digits(&tz[1..3]), parse_2_digits(&tz[4..6])),
        (Some(th), Some(tm)) if th <= 23 && tm <= 59
    )
}

fn normalize_creation_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if is_valid_ymd(trimmed) {
        return format!("{trimmed}T00:00:00+00:00");
    }
    if is_valid_iso8601_datetime(trimmed) {
        return trimmed.to_string();
    }
    FALLBACK_DATE.to_string()
}

fn build_job(board: &Board, name: &str, files: &[OutputFile]) -> GerberJob {
    let creation_date = normalize_creation_date(&board.vars.date);
    let revision = if board.vars.revision.is_empty() {
        "1".to_string()
    } else {
        board.vars.revision.clone()
    };

    let bbox = board.bbox();
    let (size_x, size_y) = if bbox.is_empty() {
        (0.0, 0.0)
    } else {
        (nm_to_mm(bbox.width()), nm_to_mm(bbox.height()))
    };

    let edge_connector = board.fab.edge_connector.as_ref().map(|ec| match ec {
        EdgeConnector::Plain => "Yes".to_string(),
        EdgeConnector::Bevelled { .. } => "Bevelled".to_string(),
    });

    let rules = &board.rules;
    let clearance = if rules.min_clearance > 0 {
        rules.min_clearance
    } else {
        rules.clearance
    };
    let min_track = if rules.min_track_width > 0 {
        rules.min_track_width
    } else {
        rules.track_width
    };
    let min_drill = if rules.min_through_hole > 0 {
        rules.min_through_hole
    } else {
        rules.via_drill
    };

    let files_attributes = files
        .iter()
        .filter(|f| !f.name.ends_with(".gbrjob"))
        .filter_map(extract_file_attribute)
        .collect();

    let material_stackup = board
        .stack
        .layers
        .iter()
        .map(|l| {
            let t = l.thickness();
            StackLayerEntry {
                kind: stack_kind_str(l.kind),
                name: l.name.clone(),
                thickness: (t > 0).then(|| nm_to_mm(t)),
                material: non_empty(&l.slab.material),
                color: non_empty(&l.slab.color),
                dielectric_constant: l.slab.epsilon_r,
                loss_tangent: l.slab.loss_tangent,
                notes: non_empty(&l.sub_type),
            }
        })
        .collect();

    GerberJob {
        header: JobHeader {
            generation_software: GenerationSoftware {
                vendor: "ticad",
                application: "ticad",
                version: env!("CARGO_PKG_VERSION"),
            },
            creation_date,
        },
        general_specs: GeneralSpecs {
            project_id: ProjectId {
                name: name.to_string(),
                guid: DEFAULT_GUID,
                revision,
            },
            size: BoardSize {
                x: size_x,
                y: size_y,
            },
            layer_number: board.copper_stack().len(),
            board_thickness: nm_to_mm(board.thickness()),
            finish: surface_finish(board).unwrap_or("None").to_string(),
            edge_plating: board.fab.plated_edge,
            castellated_pads: board.fab.castellation,
            edge_connector,
            press_fit: board.fab.press_fit,
        },
        design_rules: vec![DesignRule {
            layers: "All",
            pad_to_pad: nm_to_mm(clearance),
            pad_to_track: nm_to_mm(clearance),
            track_to_track: nm_to_mm(clearance),
            min_line_width: nm_to_mm(min_track),
            min_annular_ring: nm_to_mm(rules.min_annular_ring),
            min_hole: nm_to_mm(min_drill),
        }],
        files_attributes,
        material_stackup,
    }
}

fn stack_kind_str(kind: StackKind) -> &'static str {
    match kind {
        StackKind::Copper => "Copper",
        StackKind::Dielectric => "Dielectric",
        StackKind::SolderMask => "SolderMask",
        StackKind::Silkscreen => "Legend",
        StackKind::Paste => "SolderPaste",
        StackKind::SurfaceFinish => "SurfaceFinish",
        StackKind::Coverlay => "Coverlay",
        StackKind::Stiffener => "Stiffener",
        StackKind::Adhesive => "Adhesive",
        StackKind::BendArea => "BendArea",
        StackKind::PressureSensitiveAdhesive => "PressureSensitiveAdhesive",
    }
}

fn extract_file_attribute(file: &OutputFile) -> Option<FileAttribute> {
    let mut function = None;
    let mut polarity = None;

    if let Ok(text) = std::str::from_utf8(&file.bytes) {
        for line in text.lines().take(64) {
            if function.is_none() {
                function = parse_tf_attr(line, "TF.FileFunction,");
            }
            if polarity.is_none() {
                polarity = parse_tf_attr(line, "TF.FilePolarity,");
            }
            if function.is_some() && polarity.is_some() {
                break;
            }
        }
    }

    let file_function = function?;
    Some(FileAttribute {
        path: file.name.clone(),
        file_function,
        file_polarity: polarity.unwrap_or_else(|| "Positive".to_string()),
    })
}

fn parse_tf_attr(line: &str, key: &str) -> Option<String> {
    let trimmed = line.trim();
    let rest = if let Some(inner) = trimmed.strip_prefix('%').and_then(|s| s.strip_suffix("*%")) {
        inner
    } else if let Some(inner) = trimmed.strip_prefix("G04 ") {
        inner.trim_end_matches('*')
    } else {
        trimmed.strip_prefix("; #@! ")?
    };
    rest.strip_prefix(key).map(|v| v.trim().to_string())
}
