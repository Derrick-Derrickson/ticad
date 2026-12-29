//! Drawing commands (T4.049, REQ_OUT_092): `drawing.new`, `drawing.add_sheet`,
//! `drawing.remove_sheet`, `drawing.rename_sheet`, `drawing.goto_sheet` and `drawing.place_view`.
//! A drawing is a document of its own, opened on the canvas; each edit of one is one commit in
//! its history, and everything else done to it is done with the board's commands.

use std::path::{Path, PathBuf};

use crate::documents::DocumentsHandle;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Enabled, Registry};
use ticad_core::Op;
use ticad_doc::commands::{self as doc, ViewSpec};
use ticad_doc::{DocError, file};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::Point;
use ticad_model::sheet::Sheet as Paper;

/// The space left around a sheet that the view goes to.
const GOTO_MARGIN: f64 = 0.05;

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Drawing".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(["drawing", "sheet", "fabrication", "assembly", "draftsman"])
        .map(str::to_lowercase)
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn text(name: &str, doc: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new())).doc(doc)
}

fn sheet_param() -> ParamSpec {
    ParamSpec::required("sheet", ParamType::Text).doc("The sheet: its number from the left (1 is the first) or its name.")
}

fn reply(r: Result<String, DocError>) -> Reply {
    match r {
        Ok(text) => Reply::text(text),
        Err(e) => Reply::error(e.to_string()),
    }
}

fn apply(e: &mut Engine, ops: Vec<Op>) -> Result<(), DocError> {
    if ops.is_empty() {
        return Ok(());
    }
    e.apply(ops).map_err(|x| DocError(x.0))
}

fn board(e: &Engine) -> Result<&ticad_model::Board, DocError> {
    e.board().map_err(|_| DocError("no drawing is open".to_owned()))
}

/// A path a call names; a relative one starts beside the open document.
fn beside_document(e: &Engine, name: &str) -> PathBuf {
    match e.board_path().as_deref().and_then(Path::parent) {
        Some(dir) => dir.join(name),
        None => PathBuf::from(name),
    }
}

fn new(e: &mut Engine, docs: &DocumentsHandle, p: &Params) -> Result<String, DocError> {
    let shown = p.str("path").unwrap_or_default().trim();
    let path = beside_document(e, shown);
    let template = p.str("template").map(str::trim).filter(|t| !t.is_empty()).map(|t| beside_document(e, t));
    doc::create(&path, template.as_deref())?;
    if !docs.request_open(&path) {
        e.open(&path).map_err(|x| DocError(x.0))?;
    }
    Ok(format!("created drawing {shown}"))
}

fn paper(p: &Params) -> Result<Paper, DocError> {
    let name = p.str("paper").map(str::trim).filter(|x| !x.is_empty()).unwrap_or("A4");
    let mut paper = Paper::parse(name).map_err(DocError)?;
    paper.portrait |= p.bool("portrait").unwrap_or(false);
    Ok(paper)
}

fn add_sheet(e: &mut Engine, p: &Params) -> Result<String, DocError> {
    let name = p.str("name").filter(|x| !x.is_empty());
    let (ops, name) = doc::add_sheet(board(e)?, name, paper(p)?)?;
    apply(e, ops)?;
    Ok(format!("added sheet {name}"))
}

fn remove_sheet(e: &mut Engine, p: &Params) -> Result<String, DocError> {
    let (ops, name) = doc::remove_sheet(board(e)?, p.str("sheet").unwrap_or_default())?;
    apply(e, ops)?;
    Ok(format!("removed sheet {name}"))
}

fn rename_sheet(e: &mut Engine, p: &Params) -> Result<String, DocError> {
    let name = p.str("name").unwrap_or_default();
    let (ops, old) = doc::rename_sheet(board(e)?, p.str("sheet").unwrap_or_default(), name)?;
    apply(e, ops)?;
    Ok(format!("renamed sheet {old} to {name}"))
}

fn place_view(e: &mut Engine, p: &Params) -> Result<String, DocError> {
    let region = p.str("region").map(str::trim).filter(|x| !x.is_empty()).map(doc::parse_region).transpose()?;
    let spec = ViewSpec {
        at: Point::new(p.length("x").unwrap_or(0), p.length("y").unwrap_or(0)),
        region,
        layers: doc::parse_layers(p.str("layers").unwrap_or_default())?,
        scale: doc::parse_scale(p.str("scale").unwrap_or_default())?,
    };
    let extents = match e.board_path() {
        Some(path) if region.is_none() => doc::source_extents(&path),
        _ => None,
    };
    let (ops, sheet) = doc::place_view(board(e)?, p.str("sheet").unwrap_or_default(), spec, extents)?;
    apply(e, ops)?;
    Ok(format!("placed a view on sheet {sheet}"))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let docs = reg.documents();
    reg.register(
        spec(
            "drawing.new",
            "New Drawing",
            "Create a multi-sheet drawing file, empty or copied from a drawing of your own, and open it in a tab.",
            vec![
                ParamSpec::required("path", ParamType::Text).doc("The new <name>.ticad_dwg file; a relative path starts beside the open document."),
                text("template", "A drawing file to copy, such as your own fabrication or assembly template."),
            ],
            &format!("drawing.new fab.{}", file::EXTENSION),
        ),
        Box::new(move |e: &mut Engine, p: &Params| reply(new(e, &docs, p))),
    )?;

    type Run = fn(&mut Engine, &Params) -> Result<String, DocError>;
    let edits: [(CommandSpec, Run); 4] = [
        (
            spec(
                "drawing.add_sheet",
                "Add Drawing Sheet",
                "Add a sheet after the last sheet of the open drawing.",
                vec![
                    text("name", "The sheet's name; omit for the next free \"Sheet N\"."),
                    text("paper", "The paper size, such as A3, USLetter or \"User 300 200\"; A4 when omitted."),
                    ParamSpec::optional("portrait", ParamType::Bool, Value::Bool(false)).doc("True stands the sheet upright."),
                ],
                "drawing.add_sheet name=Assembly paper=A3",
            ),
            add_sheet,
        ),
        (
            spec(
                "drawing.remove_sheet",
                "Remove Drawing Sheet",
                "Remove a sheet of the open drawing with everything on it.",
                vec![sheet_param()],
                "drawing.remove_sheet 1",
            ),
            remove_sheet,
        ),
        (
            spec(
                "drawing.rename_sheet",
                "Rename Drawing Sheet",
                "Give a sheet of the open drawing another name.",
                vec![sheet_param(), ParamSpec::required("name", ParamType::Text).doc("The new name, not used by another sheet.")],
                "drawing.rename_sheet 1 Fabrication",
            ),
            rename_sheet,
        ),
        (
            spec(
                "drawing.place_view",
                "Place Board View",
                "Place a view of the board on a sheet of the open drawing.",
                vec![
                    sheet_param(),
                    ParamSpec::required("x", ParamType::Length).unit("mm").doc("The view's left edge, from the sheet's left edge."),
                    ParamSpec::required("y", ParamType::Length).unit("mm").doc("The view's top edge, from the sheet's top edge."),
                    ParamSpec::optional("scale", ParamType::Text, Value::Text("1:1".into())).doc("Paper to board, such as 2:1."),
                    ParamSpec::optional("layers", ParamType::Text, Value::Text("F.Cu,Edge.Cuts".into())).doc("The layers shown, separated by commas."),
                    text("region", "The part of the board shown, x0,y0,x1,y1 in millimetres; omit for the whole board."),
                ],
                "drawing.place_view 1 20 20 scale=2:1",
            ),
            place_view,
        ),
    ];
    for (spec, run) in edits {
        reg.register_with(spec, Box::new(move |e: &mut Engine, p: &Params| reply(run(e, p))), Some(drawing_open()))?;
    }

    let view = reg.view();
    let mut goto = spec(
        "drawing.goto_sheet",
        "Go to Drawing Sheet",
        "Bring a sheet of the open drawing into view.",
        vec![sheet_param()],
        "drawing.goto_sheet 1",
    );
    goto.read_only = true;
    reg.register_with(
        goto,
        Box::new(move |e: &mut Engine, p: &Params| {
            reply(board(e).and_then(|b| doc::find_sheet(b, p.str("sheet").unwrap_or_default())).map(|sheet| {
                view.update(|state, viewport, _| state.fit_rect(sheet.frame(), viewport, GOTO_MARGIN));
                format!("sheet {}", sheet.name)
            }))
        }),
        Some(drawing_open()),
    )?;
    Ok(())
}

fn drawing_open() -> Enabled {
    Box::new(|e: &Engine| if e.is_drawing() { Ok(()) } else { Err("no drawing is open".to_owned()) })
}
