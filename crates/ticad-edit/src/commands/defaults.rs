//! Predefined routing size commands (T2.422, REQ_BRD_072): `setup.sizes`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("setup.sizes", "Manage predefined sizes");
    s.description = "Add, remove, or list the board's predefined track widths, via sizes, and differential-pair dimensions.".into();
    s.menu = Some("Setup/Design".into());
    s.keywords = ["setup", "sizes", "track", "via", "diffpair", "predefined"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.params = vec![
        ParamSpec::required("action", ParamType::Text).doc("Action: add, remove, or list."),
        ParamSpec::optional_keep("kind", ParamType::Text).doc("Size kind: track, via, or diffpair."),
        ParamSpec::optional_keep("value", ParamType::Text)
            .rest()
            .doc("Size value: e.g. 0.25mm (track), 0.6/0.3mm (via), or 0.2/0.15/0.4mm (diffpair)."),
    ];
    s.example = Some("setup.sizes add track 0.25mm".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.setup_sizes(
                p.str("action").unwrap_or_default(),
                p.str("kind"),
                p.str("value"),
            ))
        }),
    )?;

    Ok(())
}
