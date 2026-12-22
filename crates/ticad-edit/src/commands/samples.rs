//! The shipped sample designs (T5.007, REQ_UI_270, ARCH_UI_015): `samples.list` and
//! `samples.open`.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::PathBuf;
use ticad_engine::{Engine, Reply};
use ticad_project::{copy_sample, default_copy_dir, list_samples, samples_dir};

use super::reply;

fn root() -> Result<PathBuf, String> {
    samples_dir().ok_or_else(|| "the sample designs are not installed".to_owned())
}

fn spec(id: &str, title: &str, description: &str, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = ["sample", "samples", "example", "demo"].map(str::to_owned).to_vec();
    s.menu = Some("Help/Sample Designs".into());
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = spec("samples.list", "List Sample Designs", "List the sample designs that come with ticad, with a line about each.", "samples.list");
    s.read_only = true;
    reg.register(
        s,
        Box::new(|_, _| match root().and_then(|r| list_samples(&r).map_err(|e| e.to_string())) {
            Ok(samples) => Reply::text(samples.iter().map(|s| format!("{}\t{}\n", s.name, s.description)).collect::<String>()),
            Err(e) => Reply::error(e),
        }),
    )?;

    let docs = reg.documents();
    let net_colours = reg.net_colours();
    let mut s = spec("samples.open", "Open Sample Design", "Copy the sample design `name` to the folder `dir`/`name` and open the copy, opening an existing copy as it is.", "samples.open blinker");
    s.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Sample name, as samples.list gives it."),
        ParamSpec::optional_keep("dir", ParamType::Text).doc("Folder to copy into; omit for ticad/samples in your documents folder."),
    ];
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let dir = match p.str("dir").filter(|d| !d.is_empty()) {
                Some(d) => Some(PathBuf::from(d)),
                None => default_copy_dir(),
            };
            let Some(dir) = dir else { return Reply::error("no documents folder: give dir=") };
            let copy = match root().and_then(|r| copy_sample(&r, p.str("name").unwrap_or_default(), &dir).map_err(|e| e.to_string())) {
                Ok(c) => c,
                Err(e) => return Reply::error(e),
            };
            let note = if copy.existed { "existing copy" } else { "new copy" };
            if docs.request_open(&copy.board) {
                return Reply::text(format!("board open requested {} ({note})", copy.board.display()));
            }
            let res = e.open(&copy.board);
            if res.is_ok()
                && let Some(bp) = e.board_path()
            {
                let _ = net_colours.load_from_project(&bp);
            }
            reply(res.map(|summary| format!("{note}: {}\n{summary}", copy.board.display())))
        }),
    )
}
