use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use ticad_edit::palette::{run, search};
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

fn registry() -> Registry {
    let mut r = Registry::new();
    let mut s = CommandSpec::new("edit.nudge", "Nudge Footprint");
    s.description = "Move the first footprint right by one millimetre".into();
    s.keywords = vec!["shift".into(), "displace".into()];
    s.bindings = vec!["Ctrl+Alt+N".into()];
    r.register(
        s,
        Box::new(|e, _| {
            let f = e.board().unwrap().footprints[0].clone();
            match e.place(&f.reference, Some(f.pos.x as f64 / 1e6 + 1.0), None, None) {
                Ok(t) => Reply::text(t),
                Err(x) => Reply::error(x.0),
            }
        }),
    )
    .unwrap();
    r.register_with(
        CommandSpec::new("edit.zap", "Zap Everything"),
        Box::new(|_, _| Reply::text("zapped")),
        Some(Box::new(|_| Err("nothing selected".to_string()))),
    )
    .unwrap();
    r.register(CommandSpec::new("view.zoom_fit", "Zoom To Fit"), Box::new(|_, _| Reply::text("fit"))).unwrap();
    r
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route/ecc83-pp.kicad_pcb")).unwrap();
    e.set_dispatch(Arc::new(registry()));
    e
}

#[test]
fn palette_finds_by_name_description_keyword_and_runs() {
    let mut e = engine();
    let reg = registry();
    for q in ["nudge", "ndgfp", "nudje", "millimetre", "displace", "NUDGE footprint"] {
        let m = search(&reg, q, &e);
        assert_eq!(m.first().map(|m| m.id.as_str()), Some("edit.nudge"), "query {q}: {m:?}");
    }
    assert!(search(&reg, "qqqq", &e).is_empty());
    let m = search(&reg, "nudge", &e).remove(0);
    assert_eq!(m.binding.as_deref(), Some("Ctrl+Alt+N"));
    assert!(m.enabled && m.disabled_reason.is_none());
    let before = e.board().unwrap().footprints[0].pos;
    let r = run(&reg, &mut e, &m, Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.board().unwrap().footprints[0].pos.x, before.x + 1_000_000);
    // a disabled command says why, both in the match and when run
    let z = search(&reg, "zap", &e).remove(0);
    assert!(!z.enabled);
    assert_eq!(z.disabled_reason.as_deref(), Some("nothing selected"));
    assert!(run(&reg, &mut e, &z, Params::new()).text.contains("nothing selected"));
}

#[test]
fn palette_ranking_is_deterministic() {
    let e = engine();
    let mut r = Registry::new();
    // identical titles: ties fall back to ID order whatever the registration order
    for id in ["b.same", "c.same", "a.same"] {
        r.register(CommandSpec::new(id, "Same Title"), Box::new(|_, _| Reply::text(""))).unwrap();
    }
    r.register(CommandSpec::new("z.other", "Sameness Other"), Box::new(|_, _| Reply::text(""))).unwrap();
    let ids = |q: &str| search(&r, q, &e).into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(ids("same title"), ["a.same", "b.same", "c.same"]);
    assert_eq!(ids("same"), ids("same"));
    assert_eq!(ids("")[0], "a.same");
    // an exact word outranks a prefix of a longer one
    assert_eq!(ids("same")[3], "z.other");
}

#[test]
fn palette_search_under_one_millisecond() {
    let e = Engine::new();
    let mut r = Registry::new();
    for i in 0..400 {
        let mut s = CommandSpec::new(&format!("grp{}.action{}", i % 20, i), &format!("Do thing number {i} to the board"));
        s.description = "A reasonably long description of what this command does to the selected items".into();
        s.keywords = vec!["alpha".into(), "beta".into()];
        r.register(s, Box::new(|_, _| Reply::text(""))).unwrap();
    }
    let mut best = u128::MAX;
    for _ in 0..20 {
        let t = Instant::now();
        let m = search(&r, "thng bord", &e);
        best = best.min(t.elapsed().as_micros());
        assert!(!m.is_empty());
    }
    // The 1 ms budget is for optimised builds; unoptimised test builds get a looser one.
    let budget = if cfg!(debug_assertions) { 20_000 } else { 1000 };
    assert!(best < budget, "{best} us");
}
