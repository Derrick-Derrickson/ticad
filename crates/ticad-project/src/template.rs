//! Board and rule templates (REQ_BRD_082, REQ_RUL_022, ARCH_IO_002, ARCH_RULE_003).
//!
//! A template is a project directory: a board with its outline, layer stack, title block and
//! mechanical features, plus the project and rule files beside it. A new board copies it with
//! fresh UUIDs and the new name. A rule template is a `.kicad_dru` file applied to a new board.

use crate::template_catalogue::{MANIFEST_FILE, PREVIEW_FILE};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use ticad_sexpr::{FormatMode, Sexpr};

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

/// The text of an atom or quoted string node.
fn token(n: &Sexpr) -> Option<&str> {
    match n {
        Sexpr::Atom(s) | Sexpr::Str(s) => Some(s),
        Sexpr::List(_) => None,
    }
}

/// The value of every `(uuid V)` form under `n`, in tree order.
fn defined_uuids(n: &Sexpr, out: &mut Vec<String>) {
    if let Some(items) = n.as_list() {
        if n.is("uuid")
            && let Some(v) = n.arg(0).and_then(token)
        {
            out.push(v.to_owned());
        }
        for c in items {
            defined_uuids(c, out);
        }
    }
}

/// Replace every token equal to a key of `map` wherever it stands: a `(uuid ..)` value, a group
/// member, or any other reference by UUID. Quoted text that is not exactly a UUID is untouched.
fn remap(n: &mut Sexpr, map: &HashMap<String, String>) {
    match n {
        Sexpr::List(items) => items.iter_mut().for_each(|c| remap(c, map)),
        Sexpr::Atom(s) | Sexpr::Str(s) => {
            if let Some(new) = map.get(s.as_str()) {
                *s = new.clone();
            }
        }
    }
}

/// A board tree, or an error when `text` is not a `(kicad_pcb ...)` file.
fn parse_board(text: &str) -> Result<Sexpr, TemplateError> {
    let tree = ticad_sexpr::parse(text).map_err(|e| TemplateError(e.to_string()))?;
    if !tree.is("kicad_pcb") {
        return Err(TemplateError("not a board: expected (kicad_pcb ...)".into()));
    }
    Ok(tree)
}

/// The UUIDs a board text defines with `(uuid ...)` forms, in file order.
pub fn uuids_in(text: &str) -> Vec<String> {
    let Ok(tree) = ticad_sexpr::parse(text) else { return Vec::new() };
    let mut out = Vec::new();
    defined_uuids(&tree, &mut out);
    out
}

/// `text` with every UUID it defines replaced by a fresh one, and every reference to those UUIDs
/// (group members and the like) replaced with the same new value, so the copy stays consistent.
/// The tree is written back in the standard layout.
pub fn fresh_uuids(text: &str) -> Result<String, TemplateError> {
    fresh_uuids_with(text, &mut || uuid::Uuid::new_v4().to_string())
}

/// As [`fresh_uuids`], with the new uuids taken from `fresh`, in file order of the old ones: a
/// caller with a deterministic sequence gets the same board every time.
pub fn fresh_uuids_with(text: &str, fresh: &mut dyn FnMut() -> String) -> Result<String, TemplateError> {
    let mut tree = parse_board(text)?;
    let mut old = Vec::new();
    defined_uuids(&tree, &mut old);
    let mut map: HashMap<String, String> = HashMap::new();
    for u in old {
        map.entry(u).or_insert_with(&mut *fresh);
    }
    remap(&mut tree, &map);
    Ok(ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal))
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

/// The one board of a template folder. Several boards are allowed only when one is named after
/// the folder; that one is the template's board.
pub(crate) fn find_board(template: &Path) -> Result<PathBuf, TemplateError> {
    let mut boards: Vec<PathBuf> = std::fs::read_dir(template)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "kicad_pcb"))
        .collect();
    boards.sort();
    match boards.len() {
        0 => Err(TemplateError(format!("{}: no .kicad_pcb template board", template.display()))),
        1 => Ok(boards.remove(0)),
        _ => {
            let folder = template.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            boards
                .into_iter()
                .find(|b| b.file_stem().and_then(|s| s.to_str()) == Some(folder))
                .ok_or_else(|| TemplateError(format!("{}: several .kicad_pcb boards and none named after the folder", template.display())))
        }
    }
}

/// Create `target` with `bytes`; an existing file is an error and is never replaced.
fn write_new(target: &Path, bytes: &[u8]) -> Result<(), TemplateError> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            TemplateError(format!("{} already exists", target.display()))
        } else {
            TemplateError(format!("{}: {e}", target.display()))
        }
    })?;
    f.write_all(bytes).map_err(|e| TemplateError(format!("{}: {e}", target.display())))
}

/// Create the board `dest` (a `.kicad_pcb` path that must not exist) from the template
/// project directory `template`. The files of the template are copied into the destination
/// directory, except the catalogue's [`MANIFEST_FILE`] and [`PREVIEW_FILE`]; the files named
/// after the template's board take the new name, and the board gets fresh UUIDs. Every target is checked before anything is written, so a refusal (for
/// example a `.kicad_pro` already in the destination folder) leaves the folder untouched.
pub fn new_from_template(template: &Path, dest: &Path) -> Result<(), TemplateError> {
    new_from_template_with(template, dest, &mut || uuid::Uuid::new_v4().to_string())
}

/// As [`new_from_template`], with the fresh uuids of the board taken from `fresh` (see
/// [`fresh_uuids_with`]).
pub fn new_from_template_with(template: &Path, dest: &Path, fresh: &mut dyn FnMut() -> String) -> Result<(), TemplateError> {
    let new_name = design_name(dest)?;
    if dest.exists() {
        return Err(TemplateError(format!("{} already exists", dest.display())));
    }
    let board = find_board(template)?;
    let old_name = design_name(&board)?;
    let dest_dir = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut plan: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for entry in std::fs::read_dir(template)? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        let file = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        // The catalogue's description and preview belong to the template, not to the project.
        if file == MANIFEST_FILE || file == PREVIEW_FILE {
            continue;
        }
        let target = match file.strip_prefix(&format!("{old_name}.")) {
            Some(rest) => dest_dir.join(format!("{new_name}.{rest}")),
            None => dest_dir.join(&file),
        };
        let bytes = if path == board { fresh_uuids_with(&std::fs::read_to_string(&path)?, fresh)?.into_bytes() } else { std::fs::read(&path)? };
        plan.push((target, bytes));
    }
    if let Some((t, _)) = plan.iter().find(|(t, _)| t.exists()) {
        return Err(TemplateError(format!("{} already exists", t.display())));
    }
    std::fs::create_dir_all(dest_dir)?;
    let mut written: Vec<&Path> = Vec::new();
    for (t, bytes) in &plan {
        if let Err(e) = write_new(t, bytes) {
            for w in written {
                let _ = std::fs::remove_file(w);
            }
            return Err(e);
        }
        written.push(t);
    }
    Ok(())
}

/// The `.kicad_dru` file a rule set applied to the board `dest` would be written to. It must not
/// exist yet: an existing rules file is never replaced.
pub fn rules_target(dest: &Path) -> Result<PathBuf, TemplateError> {
    let name = design_name(dest)?;
    let target = dest.with_file_name(format!("{name}.kicad_dru"));
    if target.exists() {
        return Err(TemplateError(format!("{} already exists", target.display())));
    }
    Ok(target)
}

/// Apply the rule file `rules` (a `.kicad_dru` text) to the new board `dest` by writing it
/// as the board's custom rules. An existing rules file is never replaced.
pub fn apply_rule_template(rules: &Path, dest: &Path) -> Result<(), TemplateError> {
    let target = rules_target(dest)?;
    let text = std::fs::read(rules)?;
    write_new(&target, &text)
}

/// Whether a footprint is a mechanical feature a template keeps: a mounting hole, or a footprint
/// marked `board_only` or `exclude_from_bom` (fiducials, board-only items).
fn is_mechanical(fp: &Sexpr) -> bool {
    let hole = fp.arg(0).and_then(Sexpr::as_str).is_some_and(|lib| lib.contains("MountingHole"));
    let board_only = fp.child("attr").is_some_and(|a| a.has_flag("board_only") || a.has_flag("exclude_from_bom"));
    hole || board_only
}

/// Drop the members of groups that no longer exist; a group left with no members goes too.
fn prune_groups(items: &mut Vec<Sexpr>) {
    let mut live = Vec::new();
    for n in items.iter() {
        defined_uuids(n, &mut live);
    }
    let live: BTreeSet<String> = live.into_iter().collect();
    items.retain_mut(|n| {
        if !n.is("group") {
            return true;
        }
        let Some(list) = n.as_list_mut() else { return true };
        let count = |list: &[Sexpr]| list.iter().filter(|c| c.is("members")).filter_map(|c| c.as_list()).map(|v| v.len().saturating_sub(1)).sum::<usize>();
        let before = count(list);
        for m in list.iter_mut().filter(|c| c.is("members")) {
            if let Some(v) = m.as_list_mut() {
                let mut head = true;
                v.retain(|t| {
                    let keep = head || token(t).is_some_and(|u| live.contains(u));
                    head = false;
                    keep
                });
            }
        }
        before == 0 || count(list) > 0
    });
}

/// The board text a template keeps: `board` without the copper and layout that belongs to a
/// design: components (except mounting holes and board-only footprints), nets, segments, vias,
/// arcs and zones (except keepout and rule areas). Outline, layers, title block, design rules,
/// keepouts and other graphic items stay; pads and zones lose their net assignments; groups keep
/// only the members that remain.
pub fn strip_for_template(board: &str) -> Result<String, TemplateError> {
    let mut tree = parse_board(board)?;
    let Some(items) = tree.as_list_mut() else {
        return Err(TemplateError("not a board: expected (kicad_pcb ...)".into()));
    };
    items.retain(|n| match n.head() {
        Some("net" | "segment" | "via" | "arc") => false,
        Some("zone") => n.child("keepout").is_some(),
        Some("footprint") => is_mechanical(n),
        _ => true,
    });
    for n in items.iter_mut() {
        if n.is("zone")
            && let Some(z) = n.as_list_mut()
        {
            z.retain(|c| !c.is("net") && !c.is("net_name"));
        }
        if n.is("footprint") {
            for pad in n.as_list_mut().into_iter().flatten().filter(|c| c.is("pad")) {
                if let Some(v) = pad.as_list_mut() {
                    v.retain(|c| !c.is("net"));
                }
            }
        }
    }
    prune_groups(items);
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
