//! DRC waiver review and reversal commands: `check.waivers` and `check.unwaive`
//! (T2.556, REQ_RUL_161, REQ_RUL_162, REQ_RUL_163).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.waivers", "List DRC Waivers");
    s.description = "List waived DRC violations separately from open violations with comment, author, timestamp, and active or invalidated state.".into();
    s.keywords = vec!["drc".into(), "waiver".into(), "list".into(), "review".into(), "invalidated".into()];
    s.menu = Some("Tools/Review DRC Waivers".into());
    s.mcp_name = Some("check_waivers".into());
    s.example = Some("check.waivers".into());
    s.read_only = true;
    r.register(s, Box::new(|e, _| reply(e.list_waivers_reply())))?;

    let mut s = CommandSpec::new("check.unwaive", "Reverse DRC Waiver");
    s.description = "Reverse an existing DRC waiver (by ViolationKey or #N index from check.waivers) as one undoable commit so the violation is open again.".into();
    s.keywords = vec!["drc".into(), "unwaive".into(), "reverse".into(), "waiver".into()];
    s.menu = Some("Tools/Unwaive DRC Violation".into());
    s.mcp_name = Some("check_unwaive".into());
    s.example = Some("check.unwaive 0".into());
    s.params = vec![
        ParamSpec::required("violation", ParamType::Text)
            .doc("ViolationKey string or #N / N index from check.waivers."),
    ];
    r.register(
        s,
        Box::new(|e, p| reply(e.unwaive_violation(p.str("violation").unwrap_or("")))),
    )?;

    Ok(())
}
