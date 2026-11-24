//! Registry lint (REQ_UI_236, UIG-063, UIG-064): every command is described completely and no
//! released command ID disappears.
//!
//! `full_registry` is the registry the binary builds (`ticad_edit::commands::registry`). The
//! synthetic registries below only exercise `lint` and `missing` themselves.

use ticad_edit::lint::{lint, missing};
use ticad_edit::{CommandSpec, Handler, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

fn h() -> Handler {
    Box::new(|_: &mut Engine, _: &Params| Reply::text(""))
}

fn complete(id: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, "Move part");
    s.description = "Moves a part to a position on the board.".into();
    s.keywords = vec!["move".into(), "place".into()];
    s.menu = Some("Edit".into());
    s.example = Some(format!("{id} U1 12.5"));
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        ParamSpec::required("x", ParamType::Length).unit("mm"),
        ParamSpec::optional("angle", ParamType::Angle, Value::Angle(0.0)).unit("deg"),
    ];
    s
}

fn full_registry() -> Registry {
    ticad_edit::commands::registry()
}

fn parse_ids(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split('#').next().unwrap().trim()).filter(|l| !l.is_empty()).map(String::from).collect()
}

fn released() -> Vec<String> {
    parse_ids(include_str!("../../../docs/commands/released_ids.txt"))
}

#[test]
fn registry_entries_complete() {
    let problems = lint(&full_registry());
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    // a complete synthetic entry is clean, and abbreviations are not a second sentence
    let mut ok = Registry::new();
    let mut s = complete("part.move");
    s.description = "Moves a part, e.g. to a grid point.".into();
    ok.register(s, h()).unwrap();
    assert!(lint(&ok).is_empty());

    // the lint itself catches each kind of gap
    let mut bad = Registry::new();
    let mut s = CommandSpec::new("bad.cmd", "");
    s.description = "Two sentences. Here.".into();
    s.params = vec![ParamSpec::required("w", ParamType::Length), ParamSpec::required("a", ParamType::Angle)];
    bad.register(s, h()).unwrap();
    let p = lint(&bad).join("\n");
    for needle in ["no title", "one sentence", "no keywords", "no menu", "no example", "'w'", "'a'"] {
        assert!(p.contains(needle), "{needle} not reported in:\n{p}");
    }
}

// req: REQ_UI_236
#[test]
fn req_ui_236_released_ids_never_disappear() {
    // the checked-in list holds against the real registry
    let gone = missing(&full_registry(), &released());
    assert!(gone.is_empty(), "released command IDs missing: {gone:?}");

    let list = vec!["part.move".to_string()];
    let mut full = Registry::new();
    full.register(complete("part.move"), h()).unwrap();
    assert!(missing(&full, &list).is_empty());

    // removed: reported
    assert_eq!(missing(&Registry::new(), &list), ["part.move"]);

    // renamed without an alias: reported
    let mut r = Registry::new();
    r.register(complete("part.shift"), h()).unwrap();
    assert_eq!(missing(&r, &list), ["part.move"]);

    // renamed with the old ID kept as an alias: fine
    let mut r = Registry::new();
    let mut s = complete("part.shift");
    s.aliases = vec!["part.move".into()];
    r.register(s, h()).unwrap();
    assert!(missing(&r, &list).is_empty());

    // list parsing ignores comments and blanks
    assert_eq!(parse_ids("# c\n\npart.move # x\n"), ["part.move"]);
}
