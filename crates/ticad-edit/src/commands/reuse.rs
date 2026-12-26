//! Layout reuse command family: `reuse.replicate_placement` (T3.081, REQ_BRD_167).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::reuse::replicate::{replicate_placement, ReplicationRequest, ReplicationSource};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let selection = r.selection();
    let mut s = CommandSpec::new("reuse.replicate_placement", "Replicate Placement");
    s.description = "Copy the component placement of a reference channel to each matching channel about an anchor component in one undo step.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "multichannel".into(), "channel".into(), "room".into()];
    s.menu = Some("Place/Replicate Placement".into());
    s.mcp_name = Some("reuse_replicate_placement".into());
    s.example = Some("reuse.replicate_placement /CH1/ U1".into());
    s.params = vec![
        ParamSpec::required("source", ParamType::Text)
            .doc("The reference channel: a sheet name such as /CH1/, or 'selection' for the selected components."),
        ParamSpec::required("anchor", ParamType::Text)
            .doc("Component of the source whose position in each target channel fixes where the copy goes."),
        ParamSpec::optional("targets", ParamType::Text, Value::Text(String::new())).doc(
            "Target channels separated by ';', each a sheet name or a component list; default every other instance of the source's sheet.",
        ),
        ParamSpec::optional("map", ParamType::Text, Value::Text(String::new()))
            .doc("Pairs chosen by hand, R1:R101,..., one group per target channel with ';' between groups."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let source = p.str("source").unwrap_or("").trim();
                let selected;
                let source = if source.eq_ignore_ascii_case("selection") {
                    selected = selection.items();
                    ReplicationSource::Items(&selected)
                } else {
                    ReplicationSource::Sheet(source)
                };
                let request = ReplicationRequest {
                    source,
                    anchor: p.str("anchor").unwrap_or(""),
                    targets: p.str("targets"),
                    map: p.str("map").unwrap_or(""),
                };
                let outcome = replicate_placement(&*e.snapshot()?, &request)?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(outcome.text)
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
