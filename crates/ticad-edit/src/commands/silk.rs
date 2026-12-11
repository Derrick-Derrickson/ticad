//! Reference designator family: `silk.ref`, `silk.refs_auto`.

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::silk::RefEdit;

fn nm_to_mm(nm: i64) -> f64 {
    nm as f64 / 1_000_000.0
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("silk.ref", "Move, Rotate, Hide or Show a Reference");
    s.description = "Move, rotate, hide or show the reference designator of one footprint; the position needs both x and y, and whatever is left out is kept.".into();
    s.keywords = vec!["reference".into(), "designator".into(), "silk".into(), "move".into(), "hide".into()];
    s.menu = Some("Place/Reference".into());
    s.aliases = vec!["ref".into()];
    s.tl_short = Some("ref".into());
    s.example = Some("silk.ref U3 x=12mm y=30mm rotation=90".into());
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        ParamSpec::optional_keep("x", ParamType::Length).unit("mm"),
        ParamSpec::optional_keep("y", ParamType::Length).unit("mm"),
        ParamSpec::optional_keep("rotation", ParamType::Angle).unit("deg"),
        ParamSpec::optional_keep("hidden", ParamType::Bool),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let pos = match (p.length("x"), p.length("y")) {
                (Some(x), Some(y)) => Some((nm_to_mm(x), nm_to_mm(y))),
                (None, None) => None,
                _ => return ticad_engine::Reply::error("silk.ref: x and y go together".to_string()),
            };
            let ed = RefEdit { pos, angle: p.num("rotation"), hidden: p.bool("hidden") };
            reply(e.set_ref(p.str("ref").unwrap_or(""), ed))
        }),
    )?;

    let mut s = CommandSpec::new("silk.refs_auto", "Place Every Reference Beside Its Part");
    s.description = "Place every visible reference beside its part, outside the courtyard and clear of pads and other references; with hide, hide those that have no room.".into();
    s.keywords = vec!["reference".into(), "designator".into(), "silk".into(), "auto".into()];
    s.menu = Some("Place/References auto".into());
    s.aliases = vec!["refs".into()];
    s.tl_short = Some("refs".into());
    s.example = Some("silk.refs_auto hide=true".into());
    s.params = vec![ParamSpec::optional("hide", ParamType::Bool, Value::Bool(false))];
    r.register(s, Box::new(|e, p| reply(e.refs_auto(p.bool("hide").unwrap_or(false)))))?;
    Ok(())
}
