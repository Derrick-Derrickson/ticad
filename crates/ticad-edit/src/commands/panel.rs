//! Panel commands (T4.004, REQ_OUT_130): `panel.new`, `panel.array` and `panel.add_instance`. A
//! panel is a `.ticad_panel` file beside the boards it places, so each command reads it, changes it
//! and writes it back. They leave the open board alone and make no history entry.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use ticad_doc::{Panel, PanelError, Transform, panel_file};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::Point;

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Panel".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["panel", "panelize", "step", "repeat"])
        .map(str::to_lowercase)
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn file_param() -> ParamSpec {
    ParamSpec::required("file", ParamType::Text).doc("The panel file, <name>.ticad_panel. A relative path starts at the open board's directory, or at the working directory when no board is open.")
}

fn board_param() -> ParamSpec {
    ParamSpec::required("board", ParamType::Text).doc("The source board file, relative to the panel file's directory.")
}

fn length(name: &str, doc: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Length, Value::Length(0)).unit("mm").doc(doc)
}

/// The panel file a call names.
fn panel_path(e: &Engine, p: &Params) -> Result<PathBuf, PanelError> {
    let file = Path::new(p.str("file").unwrap_or_default().trim());
    if file.extension().is_none_or(|x| x != panel_file::EXTENSION) {
        return Err(PanelError(format!("`{}` is not a .{} file", file.display(), panel_file::EXTENSION)));
    }
    Ok(match e.board_path().as_deref().and_then(Path::parent) {
        Some(dir) => dir.join(file),
        None => file.to_owned(),
    })
}

fn point(p: &Params, x: &str, y: &str) -> Point {
    Point::new(p.length(x).unwrap_or(0), p.length(y).unwrap_or(0))
}

fn create(e: &mut Engine, p: &Params) -> Result<String, PanelError> {
    let path = panel_path(e, p)?;
    if path.symlink_metadata().is_ok() {
        return Err(PanelError(format!("{} already exists", path.display())));
    }
    panel_file::save(&Panel::new(path.parent().unwrap_or(Path::new(""))), &path)?;
    Ok(format!("created an empty panel {}", p.str("file").unwrap_or_default().trim()))
}

/// Read the panel a call names, change it, and write it back.
fn change(e: &Engine, p: &Params, f: impl FnOnce(&mut Panel) -> Result<String, PanelError>) -> Result<String, PanelError> {
    let path = panel_path(e, p)?;
    let mut panel = panel_file::load(&path)?;
    let done = f(&mut panel)?;
    panel_file::save(&panel, &path)?;
    Ok(done)
}

fn array(e: &mut Engine, p: &Params) -> Result<String, PanelError> {
    let count = |name: &str| u32::try_from(p.int(name).unwrap_or(0)).map_err(|_| PanelError(format!("{name} is out of range")));
    let (rows, columns) = (count("rows")?, count("columns")?);
    let board = p.str("board").unwrap_or_default();
    change(e, p, |panel| {
        let ids = panel.array(board, rows, columns, point(p, "spacing_x", "spacing_y"), point(p, "x", "y"))?;
        let (first, last) = (ids.first().copied().unwrap_or(0), ids.last().copied().unwrap_or(0));
        Ok(format!("added instances {first} to {last} of {board}, {rows} by {columns}"))
    })
}

fn add_instance(e: &mut Engine, p: &Params) -> Result<String, PanelError> {
    let board = p.str("board").unwrap_or_default();
    let transform = Transform { offset: point(p, "x", "y"), rotation: p.num("rotation").unwrap_or(0.0), mirror: p.bool("mirror").unwrap_or(false) };
    change(e, p, |panel| panel.add_instance(board, transform).map(|id| format!("added instance {id} of {board}")))
}

fn reply(r: Result<String, PanelError>) -> Reply {
    match r {
        Ok(text) => Reply::text(text),
        Err(e) => Reply::error(e.to_string()),
    }
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec("panel.new", "New Panel", "Create an empty manufacturing panel file, refusing to replace an existing file.", vec![file_param()], "panel.new panel.ticad_panel"),
        Box::new(|e: &mut Engine, p: &Params| reply(create(e, p))),
    )?;
    reg.register(
        spec(
            "panel.array",
            "Panel Step and Repeat",
            "Add rows by columns copies of a board to a panel, spaced from outline to outline.",
            vec![
                file_param(),
                board_param(),
                ParamSpec::required("rows", ParamType::Int).doc("The number of rows, at least 1."),
                ParamSpec::required("columns", ParamType::Int).doc("The number of columns, at least 1."),
                length("spacing_x", "The gap between columns, outline to outline; 0 or more. Default 0."),
                length("spacing_y", "The gap between rows, outline to outline; 0 or more. Default 0."),
                length("x", "Where the left edge of the first outline goes on the panel. Default 0."),
                length("y", "Where the top edge of the first outline goes on the panel. Default 0."),
            ],
            "panel.array panel.ticad_panel board.kicad_pcb 2 3 2 2",
        ),
        Box::new(|e: &mut Engine, p: &Params| reply(array(e, p))),
    )?;
    reg.register(
        spec(
            "panel.add_instance",
            "Add Panel Instance",
            "Place one copy of a board on a panel, mirrored, turned about the board's origin and then moved.",
            vec![
                file_param(),
                board_param(),
                length("x", "The offset of the copy from the source board's coordinates. Default 0."),
                length("y", "The offset of the copy from the source board's coordinates. Default 0."),
                ParamSpec::optional("rotation", ParamType::Angle, Value::Angle(0.0)).unit("deg").doc("Degrees, positive counter-clockwise on screen. Default 0."),
                ParamSpec::optional("mirror", ParamType::Bool, Value::Bool(false)).doc("True mirrors the copy left to right and swaps its front and back layers. Default false."),
            ],
            "panel.add_instance panel.ticad_panel board.kicad_pcb 100 0",
        ),
        Box::new(|e: &mut Engine, p: &Params| reply(add_instance(e, p))),
    )?;
    Ok(())
}
