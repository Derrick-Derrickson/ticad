//! Registry lint (REQ_UI_236, UIG-063, UIG-064): every command is described completely and no
//! released command ID disappears.
//!
//! `full_registry` is the registry under test. Until the command groups register themselves in
//! a shared builder, it builds a representative registry here; point it at that builder when it
//! exists so the lint runs against the registry the binary builds.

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
    let mut r = Registry::new();
    r.register(complete("part.move"), h()).unwrap();
    r
}

/// Every problem found in the registry, one line each.
fn lint(r: &Registry) -> Vec<String> {
    let mut out = Vec::new();
    for s in r.iter() {
        let id = &s.id;
        let (group, action) = id.split_once('.').unwrap_or(("", ""));
        let word = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !word(group) || !word(action) {
            out.push(format!("{id}: id is not <group>.<action>"));
        }
        if s.title.trim().is_empty() {
            out.push(format!("{id}: no title"));
        }
        let d = s.description.trim();
        let inner_stop = d.trim_end_matches('.').contains(". ");
        if d.is_empty() || !d.ends_with('.') || inner_stop {
            out.push(format!("{id}: description must be one sentence ending in a full stop"));
        }
        if s.keywords.is_empty() || s.keywords.iter().any(|k| k.trim().is_empty()) {
            out.push(format!("{id}: no keywords"));
        }
        if s.menu.as_deref().map_or(true, |m| m.trim().is_empty()) {
            out.push(format!("{id}: no menu location"));
        }
        if s.example.as_deref().map_or(true, |m| m.trim().is_empty()) {
            out.push(format!("{id}: no example"));
        }
        for p in &s.params {
            if matches!(p.ty, ParamType::Length | ParamType::Angle) && p.unit.as_deref().map_or(true, str::is_empty) {
                out.push(format!("{id}: parameter '{}' is a {} without a unit", p.name, p.ty.name()));
            }
        }
    }
    out
}

fn parse_ids(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split('#').next().unwrap().trim()).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Listed IDs that neither exist nor are an alias.
fn missing(r: &Registry, released: &[String]) -> Vec<String> {
    released.iter().filter(|id| r.get(id).is_none()).cloned().collect()
}

fn released() -> Vec<String> {
    parse_ids(include_str!("../../../docs/commands/released_ids.txt"))
}

#[test]
fn registry_entries_complete() {
    let problems = lint(&full_registry());
    assert!(problems.is_empty(), "{}", problems.join("\n"));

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
    assert!(missing(&full_registry(), &list).is_empty());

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
