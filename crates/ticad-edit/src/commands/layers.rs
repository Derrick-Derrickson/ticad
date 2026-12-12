//! Layer pairs and the movable origins (REQ_BRD_056, REQ_BRD_063). Each command builds the new
//! value of one board part and applies it as one `Op::SetBoardPart`, so one undo step restores
//! the old value. The absolute origin is a constant and has no command.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_model::layerdefs::Origins;
use ticad_model::units::{Nm, Point};

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|x| x.0)
}

fn apply(e: &mut Engine, part: BoardPart) -> Result<(), String> {
    e.apply(vec![Op::SetBoardPart(part)]).map_err(|x| x.0)
}

fn pair(e: &mut Engine, a: &str, b: &str) -> Result<String, String> {
    let board = board(e)?;
    let la = board.layer_by_name(a).ok_or_else(|| format!("unknown layer {a}"))?;
    let lb = board.layer_by_name(b).ok_or_else(|| format!("unknown layer {b}"))?;
    let mut next = board.clone();
    next.set_layer_pair(la, lb).map_err(|x| x.to_string())?;
    let pairs = next.layer_pairs;
    apply(e, BoardPart::LayerPairs(pairs))?;
    Ok(format!("paired layer {a} with {b}"))
}

/// Set the origin `origin` (`grid`, `aux` or `drill`) to (`x`, `y`) in nanometres.
fn set_origin(e: &mut Engine, origin: &str, x: Nm, y: Nm) -> Result<String, String> {
    let mut next: Origins = board(e)?.origins;
    let at = Point { x, y };
    match origin {
        "grid" => next.grid = at,
        "aux" => next.aux = at,
        "drill" => next.drill = at,
        "absolute" => return Err("the absolute origin is fixed and cannot be set".into()),
        _ => return Err(format!("unknown origin '{origin}' (grid, aux, drill)")),
    }
    apply(e, BoardPart::Origins(next))?;
    Ok(format!("{origin} origin set"))
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str, menu: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some(menu.into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "layer.pair",
            "Pair Layers",
            "Pair two board layers, a front and a back one, so a flipped footprint moves its items to the other layer of the pair; the pair replaces any pair either layer was in, and a layer cannot pair with itself.",
            vec![ParamSpec::required("a", ParamType::Text), ParamSpec::required("b", ParamType::Text)],
            "layer.pair F.Fab B.Fab",
            "Setup/Layers",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(pair(e, p.str("a").unwrap_or_default(), p.str("b").unwrap_or_default()))),
    )?;
    reg.register(
        spec(
            "origin.set",
            "Set Origin",
            "Set the grid, auxiliary or drill origin `origin` to the point (`x`, `y`), where moving an origin moves no item and the absolute origin is fixed and cannot be set.",
            vec![ParamSpec::required("origin", ParamType::Text), ParamSpec::required("x", ParamType::Length).unit("mm"), ParamSpec::required("y", ParamType::Length).unit("mm")],
            "origin.set grid 10 20",
            "Setup/Origins",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let (x, y) = (p.length("x").unwrap_or(0), p.length("y").unwrap_or(0));
            done(set_origin(e, p.str("origin").unwrap_or_default(), x, y))
        }),
    )?;
    Ok(())
}
