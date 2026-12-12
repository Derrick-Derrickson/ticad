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
    r.register(
        CommandSpec::new("view.zoom_fit", "Zoom To Fit"),
        Box::new(|_, _| Reply::text("fit")),
    )
    .unwrap();
    r
}

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine() -> (TempDir, Engine) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_palette_{}_{n}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bench/exittest-route/ecc83-pp.kicad_pcb");
    let dst = dir.0.join("ecc83-pp.kicad_pcb");
    std::fs::copy(&src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    e.set_dispatch(Arc::new(registry()));
    (dir, e)
}

#[test]
fn palette_finds_by_name_description_keyword_and_runs() {
    let (_dir, mut e) = engine();
    let reg = registry();
    for q in [
        "nudge",
        "ndgfp",
        "nudje",
        "millimetre",
        "displace",
        "NUDGE footprint",
    ] {
        let m = search(&reg, q, &e);
        assert_eq!(
            m.first().map(|m| m.id.as_str()),
            Some("edit.nudge"),
            "query {q}: {m:?}"
        );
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
    assert!(
        run(&reg, &mut e, &z, Params::new())
            .text
            .contains("nothing selected")
    );
}

#[test]
fn palette_ranking_is_deterministic() {
    let (_dir, e) = engine();
    let mut r = Registry::new();
    // identical titles: ties fall back to ID order whatever the registration order
    for id in ["b.same", "c.same", "a.same"] {
        r.register(
            CommandSpec::new(id, "Same Title"),
            Box::new(|_, _| Reply::text("")),
        )
        .unwrap();
    }
    r.register(
        CommandSpec::new("z.other", "Sameness Other"),
        Box::new(|_, _| Reply::text("")),
    )
    .unwrap();
    let ids = |q: &str| {
        search(&r, q, &e)
            .into_iter()
            .map(|m| m.id)
            .collect::<Vec<_>>()
    };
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
        let mut s = CommandSpec::new(
            &format!("grp{}.action{}", i % 20, i),
            &format!("Do thing number {i} to the board"),
        );
        s.description =
            "A reasonably long description of what this command does to the selected items".into();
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

#[test]
fn palette_index_updates_when_commands_are_registered() {
    let e = Engine::new();
    let mut r = Registry::new();
    r.register(
        CommandSpec::new("edit.alpha", "Alpha Action"),
        Box::new(|_, _| Reply::text("a")),
    )
    .unwrap();
    assert_eq!(search(&r, "beta", &e).len(), 0);
    assert_eq!(search(&r, "alpha", &e).len(), 1);

    let mut late = CommandSpec::new("edit.beta", "Beta Action");
    late.keywords = vec!["gamma".into()];
    r.register(late, Box::new(|_, _| Reply::text("b"))).unwrap();

    let hits = search(&r, "beta", &e);
    assert_eq!(
        hits.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["edit.beta"]
    );
    let kw_hits = search(&r, "gamma", &e);
    assert_eq!(
        kw_hits.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["edit.beta"]
    );
}

#[test]
fn palette_index_stays_fresh_across_plugin_reload() {
    let mut e = Engine::new();
    let mut r1 = Registry::new();
    ticad_edit::commands::script::register(
        &mut r1,
        ticad_edit::commands::script::PluginState::new(Vec::new()),
    )
    .unwrap();
    r1.register(
        CommandSpec::new("plugin.stale_one", "Stale One"),
        Box::new(|_, _| Reply::text("1")),
    )
    .unwrap();
    e.set_dispatch(Arc::new(r1));

    {
        let d = e.dispatcher().unwrap();
        let reg = d.as_any().downcast_ref::<Registry>().unwrap();
        assert!(
            search(reg, "stale_one", &e)
                .iter()
                .any(|m| m.id == "plugin.stale_one")
        );
    }

    // plugin.reload rebuilds the registry from scratch and installs it on the engine.
    let reply = e.invoke("plugin.reload", Params::new());
    assert!(!reply.is_error, "{}", reply.text);

    {
        let d = e.dispatcher().unwrap();
        let reg = d.as_any().downcast_ref::<Registry>().unwrap();
        assert!(
            !search(reg, "stale_one", &e)
                .iter()
                .any(|m| m.id == "plugin.stale_one")
        );
        assert!(
            search(reg, "reload plugins", &e)
                .iter()
                .any(|m| m.id == "plugin.reload")
        );
    }
}

#[test]
fn palette_search_edge_cases_and_tiebreaking() {
    let e = Engine::new();
    let mut r = Registry::new();
    let mut exact = CommandSpec::new("z.exact", "Trace");
    exact.description = "Exact title".into();
    let mut prefix = CommandSpec::new("a.prefix", "Traceable");
    prefix.description = "Prefix title".into();
    let mut substr = CommandSpec::new("b.substr", "Retrace");
    substr.description = "Substring title".into();
    let mut subseq = CommandSpec::new("c.subseq", "T-r-a-c-e");
    subseq.description = "Subsequence title".into();
    let mut typo = CommandSpec::new("d.typo", "Trkce");
    typo.description = "Typo title".into();
    for spec in [exact, prefix, substr, subseq, typo] {
        r.register(spec, Box::new(|_, _| Reply::text(""))).unwrap();
    }

    let ids: Vec<String> = search(&r, "trace", &e).into_iter().map(|m| m.id).collect();
    // A one-typo whole word (Trkce) is stronger evidence than letters scattered through the
    // title (T-r-a-c-e), so it ranks above the subsequence match.
    assert_eq!(
        ids,
        ["z.exact", "a.prefix", "b.substr", "d.typo", "c.subseq"]
    );
    assert_eq!(search(&r, "   ", &e).len(), 5);
    assert_eq!(
        search(&r, "k", &e)
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["d.typo"]
    );
    assert!(search(&r, "zzzz", &e).is_empty());
}

#[test]
fn palette_finds_by_menu_path_only() {
    let e = Engine::new();
    let mut r = Registry::new();
    let mut s = CommandSpec::new("item.action", "Do Thing");
    s.description = "Performs the action".into();
    s.menu = Some("Cabinet/Drawer".into());
    r.register(s, Box::new(|_, _| Reply::text(""))).unwrap();
    r.register(
        CommandSpec::new("other.cmd", "Other"),
        Box::new(|_, _| Reply::text("")),
    )
    .unwrap();

    let hits = search(&r, "drawer", &e);
    assert_eq!(
        hits.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["item.action"]
    );
    let hits_top = search(&r, "cabinet", &e);
    assert_eq!(
        hits_top.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["item.action"]
    );
}
