//! Reusable via structure command: `via.structure_define NAME` (T2.543).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("via.structure_define", "Define via structure");
    s.description = "Define a named reusable via structure from the current selection (a signal via or via pair with optional return-path vias, short tracks and anti-pad voids) and store it with the board.".into();
    s.keywords = vec![
        "via".into(),
        "structure".into(),
        "define".into(),
        "return".into(),
        "antipad".into(),
    ];
    s.menu = Some("Route/Define Via Structure…".into());
    s.mcp_name = Some("via_structure_define".into());
    s.example = Some("via.structure_define HS_VIA".into());
    s.acts_on_selection = true;
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Name for the reusable via structure."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs (defaults to the current selection)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let name = p.str("name").unwrap_or("");
            let items = match resolve_uuids(e, &sel, p.str("items").unwrap_or("")) {
                Ok(items) => items,
                Err(err) => return reply(Err(err)),
            };
            reply(e.define_via_structure(name, &items))
        }),
    )
}
