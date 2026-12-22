use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::edit;
use ticad_edit::params::ParamType;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::units::Point;

fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

fn registry() -> Registry {
    let mut r = Registry::new();
    edit::register(&mut r).unwrap();
    r
}

fn engine_pair() -> (Engine, Engine) {
    let mk = || {
        let mut e = Engine::new();
        e.open(&corpus_board()).unwrap();
        e
    };
    let mut a = mk();
    a.set_dispatch(Arc::new(registry()));
    (a, mk())
}

/// The board as saved KiCad text (the in-memory board has hash maps with no stable order).
fn state(e: &mut Engine) -> String {
    // The saved board and the project files beside it are removed by the testkit.
    String::from_utf8(ticad_testkit::saved_bytes(e)).unwrap()
}

fn mm(nm: i64) -> String {
    format!("{}mm", nm as f64 / 1e6)
}

// A command and the direct method must give the same reply text and the same board.
#[track_caller]
fn same(cmd: &mut Engine, direct: &mut Engine, got: Reply, want: Result<String, EngineError>) {
    match want {
        Ok(s) => assert!(!got.is_error && got.text == s, "{} vs {s}", got.text),
        Err(e) => assert!(got.is_error && got.text == e.0, "{} vs {}", got.text, e.0),
    }
    let (a, b) = (state(cmd), state(direct));
    if a != b {
        let i = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let cut = |s: &str| s[i.saturating_sub(150)..(i + 150).min(s.len())].to_string();
        panic!("boards differ at {i}:\n{}\n---\n{}", cut(&a), cut(&b));
    }
}

#[test]
fn commands_edit_boards_match_engine_methods() {
    let (mut c, mut d) = engine_pair();
    let (track_pt, track_layer, net) = {
        let b = c.board().unwrap();
        let t = b.tracks.iter().next().unwrap();
        (t.endpoints().0, t.layer.to_string(), b.net_name(t.net).to_string())
    };
    let before = state(&mut c);

    // move: position and rotation, via the name and via aliases
    let r = c.invoke("place.move", Params::new().text("reference", "U3").text("x", "40mm").text("y", "35").text("rotation", "90"));
    let w = d.place("U3", Some(40.0), Some(35.0), Some(90.0));
    same(&mut c, &mut d, r, w);
    let r = c.invoke("rot", Params::new().text("reference", "U3").text("rotation", "180"));
    let w = d.place("U3", None, None, Some(180.0));
    same(&mut c, &mut d, r, w);
    let r = c.invoke("mv", Params::new().text("reference", "U3").text("x", "41").text("y", "36"));
    let w = d.place("U3", Some(41.0), Some(36.0), None);
    same(&mut c, &mut d, r, w);
    // fractional and non-mm values go through nm -> mm -> nm
    let r = c.invoke("place.move", Params::new().text("reference", "U3").text("x", "12.3456mm").text("y", "0.000001"));
    let w = d.place("U3", Some(12.3456), Some(0.000001), None);
    same(&mut c, &mut d, r, w);
    let r = c.invoke("place.move", Params::new().text("reference", "U3").text("x", "1in").text("y", "0.0254mm"));
    let w = d.place("U3", Some(25.4), Some(0.0254), None);
    same(&mut c, &mut d, r, w);
    let r = c.invoke("place.move", Params::new().text("reference", "NOPE").text("x", "1"));
    let w = d.place("NOPE", Some(1.0), None, None);
    same(&mut c, &mut d, r, w);
    assert_ne!(state(&mut c), before);

    // place table
    let csv = std::env::temp_dir().join(format!("ticad_commands_edit_{}.csv", std::process::id()));
    std::fs::write(&csv, "ref,x,y,rot\nU3,50,30,270\n").unwrap();
    let r = c.invoke("place", Params::new().text("path", csv.to_str().unwrap()));
    let w = d.place_table(&csv);
    same(&mut c, &mut d, r, w);
    let r = c.invoke("place.table", Params::new().text("path", "/nonexistent/none.csv"));
    let w = d.place_table(Path::new("/nonexistent/none.csv"));
    same(&mut c, &mut d, r, w);
    std::fs::remove_file(&csv).ok();

    // delete at a point
    let (x, y) = (mm(track_pt.x), mm(track_pt.y));
    let r = c.invoke("del", Params::new().text("x", &x).text("y", &y).text("layer", "all"));
    let w = d.delete_all_at(track_pt);
    same(&mut c, &mut d, r, w);
    let lay = d.layer(&track_layer).unwrap();
    let r = c.invoke("edit.delete_at", Params::new().text("x", &x).text("y", &y).text("layer", &track_layer));
    let w = d.delete_track_at(track_pt, Some(lay));
    same(&mut c, &mut d, r, w);
    let r = c.invoke("delete_at", Params::new().text("x", "300").text("y", "300"));
    let w = d.delete_track_at(Point::mm(300.0, 300.0), None);
    same(&mut c, &mut d, r, w);

    // rip a net
    let r = c.invoke("rip", Params::new().text("net", &net));
    let w = d.rip_net(&net);
    same(&mut c, &mut d, r, w);
    let r = c.invoke("edit.rip_net", Params::new().text("net", "no_such_net"));
    let w = d.rip_net("no_such_net");
    same(&mut c, &mut d, r, w);
}

#[test]
fn commands_edit_specs_complete() {
    let r = registry();
    let want = [
        ("place.move", vec!["mv", "rot"], "place"),
        ("place.table", vec!["place", "place_table"], "place_table"),
        ("edit.delete_at", vec!["del", "delete_at"], "delete_at"),
        ("edit.rip_net", vec!["rip", "rip_net"], "rip_net"),
    ];
    for (id, aliases, mcp) in want {
        let s = r.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert!(!s.title.is_empty() && !s.description.is_empty() && !s.keywords.is_empty(), "{id}");
        assert!(s.menu.is_some() && s.example.is_some() && s.tl_short.is_some(), "{id}");
        assert_eq!(s.mcp_name.as_deref(), Some(mcp), "{id}");
        for a in aliases {
            assert_eq!(r.get(a).unwrap().id, id, "alias {a}");
        }
        for p in s.params.iter().filter(|p| p.ty == ParamType::Length) {
            assert_eq!(p.unit.as_deref(), Some("mm"), "{id}.{}", p.name);
        }
    }
    let problems = ticad_edit::lint::lint(&r);
    assert!(problems.is_empty(), "{problems:?}");
    let mv = r.get("place.move").unwrap();
    let ty = |n: &str| mv.params.iter().find(|p| p.name == n).unwrap().ty;
    assert_eq!((ty("x"), ty("y"), ty("rotation")), (ParamType::Length, ParamType::Length, ParamType::Angle));
    assert_eq!(mv.params.iter().find(|p| p.name == "rotation").unwrap().unit.as_deref(), Some("deg"));
}

#[test]
fn place_move_optionals_have_no_default() {
    let r = registry();
    let mv = r.get("place.move").unwrap();
    for n in ["x", "y", "rotation"] {
        let p = mv.params.iter().find(|p| p.name == n).unwrap();
        assert!(p.default.is_none() && !p.is_required(), "{n}");
    }
}

#[test]
fn del_on_locked_track_is_refused() {
    let mut r = Registry::new();
    edit::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(r));

    let b = e.board().unwrap();
    let t = b.tracks.iter().next().expect("corpus board has at least one track");
    let uuid = t.uuid.clone();
    let mid = Point::new(
        (t.endpoints().0.x + t.endpoints().1.x) / 2,
        (t.endpoints().0.y + t.endpoints().1.y) / 2,
    );
    let layer = t.layer.to_string();

    e.apply(vec![ticad_core::Op::SetLocked {
        items: vec![ticad_core::ops::ItemRef::new(ticad_model::ItemKind::Track, uuid.clone())],
        locked: true,
    }])
    .unwrap();

    let reply = e.invoke(
        "del",
        Params::new()
            .text("x", &mm(mid.x))
            .text("y", &mm(mid.y))
            .text("layer", &layer),
    );
    assert!(reply.is_error, "del on locked track should fail, got: {}", reply.text);
    assert!(
        reply.text.contains("is locked"),
        "expected lock error, got: {}",
        reply.text
    );
    assert!(
        e.board().unwrap().tracks.by_uuid(&uuid).is_some(),
        "locked track must still exist"
    );
}

#[test]
fn rip_on_net_with_locked_track_is_refused() {
    let mut r = Registry::new();
    edit::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(r));

    let (net, locked_uuid, total_on_net) = {
        let b = e.board().unwrap();
        let t = b
            .tracks
            .iter()
            .find(|t| !b.net_name(t.net).is_empty())
            .expect("named net track");
        let net_name = b.net_name(t.net).to_owned();
        let count = b.tracks.iter().filter(|x| x.net == t.net).count()
            + b.vias.iter().filter(|v| v.net == t.net).count();
        (net_name, t.uuid.clone(), count)
    };

    e.apply(vec![ticad_core::Op::SetLocked {
        items: vec![ticad_core::ops::ItemRef::new(ticad_model::ItemKind::Track, locked_uuid.clone())],
        locked: true,
    }])
    .unwrap();

    let reply = e.invoke("rip", Params::new().text("net", &net));
    assert!(reply.is_error, "rip on net with locked track should fail, got: {}", reply.text);
    assert!(
        reply.text.contains("is locked"),
        "expected lock error, got: {}",
        reply.text
    );

    let b = e.board().unwrap();
    let net_id = b.net(&net).unwrap();
    let remaining = b.tracks.iter().filter(|x| x.net == net_id).count()
        + b.vias.iter().filter(|v| v.net == net_id).count();
    assert_eq!(remaining, total_on_net, "rip must be all-or-nothing when any item is locked");
}

#[test]
fn route_unroute_reports_skipped_locked_and_refuses_unknown_uuid() {
    let mut r = Registry::new();
    ticad_edit::commands::route_unroute::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(r));

    let bad = e.invoke(
        "route.unroute",
        Params::new()
            .text("scope", "segment")
            .text("target", "00000000-0000-0000-0000-000000000000"),
    );
    assert!(bad.is_error, "unknown UUID should fail, got: {}", bad.text);
    assert!(
        bad.text.contains("unknown track or via"),
        "unexpected error: {}",
        bad.text
    );

    let (net, locked_uuid) = {
        let b = e.board().unwrap();
        let t = b
            .tracks
            .iter()
            .find(|t| {
                !b.net_name(t.net).is_empty()
                    && b.tracks.iter().filter(|x| x.net == t.net).count() >= 2
            })
            .expect("net with at least 2 tracks");
        (b.net_name(t.net).to_owned(), t.uuid.clone())
    };

    e.apply(vec![ticad_core::Op::SetLocked {
        items: vec![ticad_core::ops::ItemRef::new(ticad_model::ItemKind::Track, locked_uuid.clone())],
        locked: true,
    }])
    .unwrap();

    let ok = e.invoke(
        "route.unroute",
        Params::new().text("scope", "net").text("target", &net),
    );
    assert!(!ok.is_error, "route.unroute net should succeed: {}", ok.text);
    assert!(
        ok.text.contains("skipped 1 locked item(s)"),
        "expected skipped locked summary, got: {}",
        ok.text
    );
    assert!(
        ok.text.contains(&locked_uuid),
        "expected locked uuid in reply, got: {}",
        ok.text
    );
}
