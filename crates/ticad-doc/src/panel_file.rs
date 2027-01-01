//! The panel's file, `<name>.ticad_panel`, an s-expression.
//!
//! The same panel always gives the same bytes. Source boards are named by path, relative to the
//! panel file's directory, and read again on loading. An unknown node of the panel is kept and
//! written back; an instance that holds anything this version would not write again is an error. So
//! the values of an instance must be in the form this version writes: `(rotation 90.0)` is refused.

use crate::file::at_entry;
use crate::panel::{Instance, Panel, PanelError, Transform};
use std::path::Path;
use ticad_model::{Point, fmt_mm, parse_mm};
use ticad_project::write_atomic;
use ticad_sexpr::{FormatMode, Sexpr, prettify, to_compact};

pub const EXTENSION: &str = "ticad_panel";
const HEAD: &str = "ticad_panel";
const VERSION: &str = "1";

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn atom(name: &str, value: impl ToString) -> Sexpr {
    node(name, vec![Sexpr::atom(value.to_string())])
}

fn instance_node(i: &Instance) -> Sexpr {
    let t = &i.transform;
    node(
        "instance",
        vec![
            atom("id", i.id),
            node("board", vec![Sexpr::string(&i.board)]),
            node("offset", vec![Sexpr::atom(fmt_mm(t.offset.x)), Sexpr::atom(fmt_mm(t.offset.y))]),
            atom("rotation", t.rotation),
            atom("mirror", if t.mirror { "yes" } else { "no" }),
        ],
    )
}

/// The file text of a panel.
pub fn to_text(panel: &Panel) -> String {
    let mut top = vec![atom("version", VERSION)];
    top.extend(panel.instances().iter().map(instance_node));
    top.extend(panel.extra.iter().cloned());
    prettify(&to_compact(&node(HEAD, top)), FormatMode::Normal)
}

fn bad(what: &str) -> PanelError {
    PanelError(format!("missing or invalid `{what}`"))
}

/// Reads the text of a panel file whose source boards are relative to `dir`.
pub fn parse(text: &str, dir: &Path) -> Result<Panel, PanelError> {
    let root = ticad_sexpr::parse(text).map_err(|e| PanelError(e.to_string()))?;
    if !root.is(HEAD) {
        return Err(PanelError("not a ticad panel".to_owned()));
    }
    let version = root.child_str("version").ok_or_else(|| bad("version"))?;
    if version != VERSION {
        return Err(PanelError(format!("panel format version {version} is not supported")));
    }
    let mut panel = Panel::new(dir);
    for (i, e) in root.args().iter().enumerate() {
        match e.head() {
            Some("version") => {}
            Some("instance") => parse_instance(e, &mut panel).map_err(|err| PanelError(at_entry(text, &[i], e, &err.0)))?,
            _ => panel.extra.push(e.clone()),
        }
    }
    Ok(panel)
}

fn parse_instance(e: &Sexpr, panel: &mut Panel) -> Result<(), PanelError> {
    let text = |name: &str| e.child_str(name).ok_or_else(|| bad(name));
    let offset = |i: usize| e.child("offset").and_then(|o| o.arg(i)).and_then(Sexpr::as_str).and_then(parse_mm).ok_or_else(|| bad("offset"));
    let instance = Instance {
        id: text("id")?.parse().map_err(|_| bad("id"))?,
        board: text("board")?.to_owned(),
        transform: Transform {
            offset: Point::new(offset(0)?, offset(1)?),
            rotation: text("rotation")?.parse().map_err(|_| bad("rotation"))?,
            mirror: match text("mirror")? {
                "yes" => true,
                "no" => false,
                _ => return Err(bad("mirror")),
            },
        },
    };
    if to_compact(&instance_node(&instance)) != to_compact(e) {
        return Err(PanelError(format!("instance {} holds something this version cannot keep", instance.id)));
    }
    panel.insert(instance)
}

/// Reads a panel file and its source boards.
pub fn load(path: &Path) -> Result<Panel, PanelError> {
    let at = |e: String| PanelError(format!("{}: {e}", path.display()));
    let text = std::fs::read_to_string(path).map_err(|e| at(e.to_string()))?;
    parse(&text, path.parent().unwrap_or(Path::new(""))).map_err(|e| at(e.0))
}

/// Writes a panel file atomically. A file that already holds the same bytes is left alone.
pub fn save(panel: &Panel, path: &Path) -> Result<(), PanelError> {
    let real = |dir: &Path| std::fs::canonicalize(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }).ok();
    let parent = path.parent().unwrap_or(Path::new(""));
    if panel.instances().iter().any(|i| Path::new(&i.board).is_relative()) && real(parent) != real(panel.dir()) {
        return Err(PanelError(format!("{}: the panel's board paths are relative to another directory", path.display())));
    }
    let text = to_text(panel);
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    write_atomic(path, &text).map_err(|e| PanelError(format!("panel not saved: {e}")))
}
