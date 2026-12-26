//! This module reads Gerber job files (`.gbrjob`) for the layer order and stack (ARCH_OUT_010).
//!
//! The input is untrusted: the JSON reader bounds nesting, and this module bounds the size.

use serde_json::Value;
use ticad_model::Nm;

/// This is the job file size limit.
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

/// This is one data file listed by the job file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobLayer {
    pub path: String,
    /// These are the comma-separated `FileFunction` fields.
    pub function: Vec<String>,
    pub polarity: Option<String>,
}

/// This is one entry of the material stack, listed from top to bottom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StackEntry {
    pub kind: String,
    pub name: String,
    pub thickness: Option<Nm>,
    pub material: Option<String>,
    pub color: Option<String>,
    pub dielectric_constant: Option<f64>,
    pub loss_tangent: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobFile {
    /// The parser sorts layers top to bottom, followed by profile, drill, and other files.
    pub layers: Vec<JobLayer>,
    pub stack: Vec<StackEntry>,
    pub layer_count: Option<u32>,
    pub board_thickness: Option<Nm>,
    /// This is the board width and height.
    pub size: Option<(Nm, Nm)>,
    pub finish: Option<String>,
}

fn millimetres(v: &Value) -> Option<Nm> {
    let mm = v.as_f64().filter(|v| (0.0..=1e6).contains(v))?;
    Some((mm * 1e6).round() as Nm)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?.as_str().map(str::to_string)
}

fn entries<'a>(root: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match root.get(key) {
        None => Ok(&[]),
        Some(Value::Array(a)) if a.len() <= MAX_ENTRIES => Ok(a),
        Some(Value::Array(_)) => Err(format!("job file: `{key}` has too many entries")),
        Some(_) => Err(format!("job file: `{key}` is not a list")),
    }
}

/// This function ranks a file function by board position, top first.
fn rank(function: &[String]) -> (u8, u32) {
    let field = |i: usize| function.get(i).map(String::as_str).unwrap_or("");
    let bottom = function.iter().any(|f| f == "Bot");
    let side = |top: u8, bot: u8| (if bottom { bot } else { top }, 0);
    match field(0) {
        "Component" => side(0, 10),
        "Paste" | "SolderPaste" => side(1, 9),
        "Legend" => side(2, 8),
        // Both spellings of the mask function occur: KiCad writes `SolderMask`.
        "Soldermask" | "SolderMask" => side(3, 7),
        "Copper" => (5, field(1).strip_prefix('L').and_then(|n| n.parse().ok()).unwrap_or(0)),
        "Profile" => (11, 0),
        "Plated" | "NonPlated" | "MixedPlating" => (12, 0),
        _ => (13, 0),
    }
}

/// This function parses a job file and reports unreadable JSON by line.
pub fn parse(src: &str) -> Result<JobFile, String> {
    if src.len() > MAX_BYTES {
        return Err("job file: larger than 16 MiB".into());
    }
    let root: Value = serde_json::from_str(src).map_err(|e| format!("job file: {e}"))?;
    if !root.is_object() {
        return Err("job file: not a JSON object".into());
    }
    let mut layers = Vec::new();
    for f in entries(&root, "FilesAttributes")? {
        let path = text(f, "Path").ok_or("job file: a file entry has no `Path`")?;
        let function = text(f, "FileFunction")
            .map(|s| s.split(',').map(|p| p.trim().to_string()).collect())
            .unwrap_or_default();
        layers.push(JobLayer { path, function, polarity: text(f, "FilePolarity") });
    }
    // The sort is stable, so equal ranks keep the file order.
    layers.sort_by_key(|l| rank(&l.function));
    let stack = entries(&root, "MaterialStackup")?
        .iter()
        .map(|e| StackEntry {
            kind: text(e, "Type").unwrap_or_default(),
            name: text(e, "Name").unwrap_or_default(),
            thickness: e.get("Thickness").and_then(millimetres),
            material: text(e, "Material"),
            color: text(e, "Color"),
            dielectric_constant: e.get("DielectricConstant").and_then(Value::as_f64),
            loss_tangent: e.get("LossTangent").and_then(Value::as_f64),
        })
        .collect();
    let specs = root.get("GeneralSpecs").unwrap_or(&Value::Null);
    let size = specs.get("Size").and_then(|s| {
        Some((s.get("X").and_then(millimetres)?, s.get("Y").and_then(millimetres)?))
    });
    Ok(JobFile {
        layers,
        stack,
        layer_count: specs
            .get("LayerNumber")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
        board_thickness: specs.get("BoardThickness").and_then(millimetres),
        size,
        finish: text(specs, "Finish"),
    })
}
