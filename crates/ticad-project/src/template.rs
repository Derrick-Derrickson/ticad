//! Board and rule templates (REQ_BRD_082, REQ_RUL_022, ARCH_IO_002, ARCH_RULE_003).
//!
//! A template is a project directory: a board with its outline, layer stack, title block and
//! mechanical features, plus the project and rule files beside it. A new board copies it with
//! fresh UUIDs and the new name. A rule template is a `.kicad_dru` file applied to a new board.

use std::path::Path;

#[derive(Debug)]
pub struct TemplateError(pub String);

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for TemplateError {}

impl From<std::io::Error> for TemplateError {
    fn from(e: std::io::Error) -> Self {
        TemplateError(e.to_string())
    }
}

/// The `(uuid ...)` value tokens of a board text, in file order. Quoted or bare.
pub fn uuids_in(text: &str) -> Vec<String> {
    uuid_spans(text).into_iter().map(|(s, e)| text[s..e].to_owned()).collect()
}

/// Byte ranges of the value token of every `(uuid ...)` form.
fn uuid_spans(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = text[i..].find("(uuid") {
        let mut j = i + p + "(uuid".len();
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let (s, e) = if j < b.len() && b[j] == b'"' {
            let s = j + 1;
            let e = text[s..].find('"').map_or(b.len(), |q| s + q);
            (s, e)
        } else {
            let e = text[j..].find(|c: char| c.is_whitespace() || c == ')').map_or(b.len(), |q| j + q);
            (j, e)
        };
        if e > s {
            out.push((s, e));
        }
        i = e.max(j);
    }
    out
}

/// A random RFC 4122 version 4 UUID. The randomness comes from the standard library's hash
/// seeds, so no dependency is needed.
fn new_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(std::process::id() as u64);
    let hi = h.finish();
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(hi);
    let lo = h.finish();
    let mut v = ((hi as u128) << 64) | lo as u128;
    v = (v & !(0xf << 76)) | (0x4 << 76);
    v = (v & !(0x3 << 62)) | (0x2 << 62);
    let h = format!("{v:032x}");
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// `text` with every `(uuid ...)` value replaced by a fresh UUID; everything else is kept
/// byte for byte. Equal UUIDs in the input map to the same new value, so references inside a
/// file stay consistent.
pub fn fresh_uuids(text: &str) -> String {
    let spans = uuid_spans(text);
    let mut map: std::collections::HashMap<&str, String> = Default::default();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for &(s, e) in &spans {
        out.push_str(&text[last..s]);
        let old = &text[s..e];
        let new = map.entry(old).or_insert_with(new_uuid).clone();
        out.push_str(&new);
        last = e;
    }
    out.push_str(&text[last..]);
    out
}

/// The design name of a board file: its name without `.kicad_pcb`.
fn design_name(board: &Path) -> Result<String, TemplateError> {
    board
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".kicad_pcb"))
        .map(str::to_owned)
        .ok_or_else(|| TemplateError(format!("{}: not a .kicad_pcb board", board.display())))
}

/// Create the board `dest` (a `.kicad_pcb` path that must not exist) from the template
/// project directory `template`. Every file of the template is copied into the destination
/// directory; the files named after the template's board take the new name, and the board
/// gets fresh UUIDs.
pub fn new_from_template(template: &Path, dest: &Path) -> Result<(), TemplateError> {
    let new_name = design_name(dest)?;
    if dest.exists() {
        return Err(TemplateError(format!("{} already exists", dest.display())));
    }
    let board = std::fs::read_dir(template)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e == "kicad_pcb"))
        .ok_or_else(|| TemplateError(format!("{}: no .kicad_pcb template board", template.display())))?;
    let old_name = design_name(&board)?;
    let dest_dir = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dest_dir)?;
    for entry in std::fs::read_dir(template)? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let target = match file.strip_prefix(&format!("{old_name}.")) {
            Some(rest) => dest_dir.join(format!("{new_name}.{rest}")),
            None => dest_dir.join(&file),
        };
        if target.extension().is_some_and(|e| e == "kicad_pcb") {
            let text = std::fs::read_to_string(&path)?;
            std::fs::write(&target, fresh_uuids(&text))?;
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// Apply the rule file `rules` (a `.kicad_dru` text) to the new board `dest` by writing it
/// as the board's custom rules. An existing rules file is never replaced.
pub fn apply_rule_template(rules: &Path, dest: &Path) -> Result<(), TemplateError> {
    let name = design_name(dest)?;
    let target = dest.with_file_name(format!("{name}.kicad_dru"));
    if target.exists() {
        return Err(TemplateError(format!("{} already exists", target.display())));
    }
    let text = std::fs::read_to_string(rules)?;
    std::fs::write(&target, text)?;
    Ok(())
}

/// The board text a template keeps: `board` without components (footprints other than
/// mounting holes), nets, segments, vias, arcs and zones. Outline, layers, title block,
/// design rules and other graphic items stay; pads lose their net assignments.
pub fn strip_for_template(board: &str) -> Result<String, TemplateError> {
    use ticad_sexpr::{FormatMode, Sexpr};
    let mut tree = ticad_sexpr::parse(board).map_err(|e| TemplateError(e.to_string()))?;
    let Some(items) = tree.as_list_mut() else {
        return Err(TemplateError("not a board: expected (kicad_pcb ...)".into()));
    };
    items.retain(|n| match n.head() {
        Some("net" | "segment" | "via" | "arc" | "zone") => false,
        Some("footprint") => n.arg(0).and_then(Sexpr::as_str).is_some_and(|lib| lib.contains("MountingHole")),
        _ => true,
    });
    for n in items.iter_mut().filter(|n| n.is("footprint")) {
        for pad in n.as_list_mut().into_iter().flatten().filter(|c| c.is("pad")) {
            if let Some(v) = pad.as_list_mut() {
                v.retain(|c| !c.is("net"));
            }
        }
    }
    Ok(ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal))
}

/// Write `board` (the current board text) as the template `name` in directory `dir`, stripped
/// by [`strip_for_template`]. The design files of the board are not copied.
pub fn save_template(board: &str, dir: &Path, name: &str) -> Result<(), TemplateError> {
    let text = strip_for_template(board)?;
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(format!("{name}.kicad_pcb")), text)?;
    Ok(())
}
