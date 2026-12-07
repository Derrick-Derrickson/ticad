//! DRC waiver commands: `check.waive` and `check.waive_rule`
//! (T2.525, REQ_RUL_158, REQ_RUL_159, REQ_RUL_160).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.waive", "Waive DRC violation");
    s.description = "Waive an individual DRC violation (by ViolationKey or #index from check.drc) with a comment, recording author and timestamp in the board as one undoable commit.".into();
    s.keywords = vec!["drc".into(), "waive".into(), "exclude".into(), "ignore".into(), "comment".into()];
    s.menu = Some("Tools/Waive DRC Violation".into());
    s.mcp_name = Some("check_waive".into());
    s.example = Some("check.waive 0 \"accepted\"".into());
    s.params = vec![
        ParamSpec::required("violation", ParamType::Text).doc("ViolationKey string or #N / N index from check.drc."),
        ParamSpec::optional("comment", ParamType::Text, Value::Text(String::new())).doc("Reason or comment for the waiver."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            reply(e.waive_violation(
                p.str("violation").unwrap_or(""),
                p.str("comment").unwrap_or(""),
            ))
        }),
    )?;

    let mut s = CommandSpec::new("check.waive_rule", "Waive DRC rule violations");
    s.description = "Waive all current open DRC violations of one design rule (by rule name or check type) with a comment as one undoable commit.".into();
    s.keywords = vec!["drc".into(), "waive".into(), "rule".into(), "exclude".into(), "bulk".into()];
    s.menu = Some("Tools/Waive DRC Rule".into());
    s.mcp_name = Some("check_waive_rule".into());
    s.example = Some("check.waive_rule clearance \"accepted\"".into());
    s.params = vec![
        ParamSpec::required("rule", ParamType::Text).doc("Design rule name or DRC check type (e.g. clearance, track_width)."),
        ParamSpec::optional("comment", ParamType::Text, Value::Text(String::new())).doc("Reason or comment for the waivers."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            reply(e.waive_rule(
                p.str("rule").unwrap_or(""),
                p.str("comment").unwrap_or(""),
            ))
        }),
    )?;

    Ok(())
}
