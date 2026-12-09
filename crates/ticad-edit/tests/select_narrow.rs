//! Acceptance tests for Narrow Selection (`select.narrow`, `select.exclude`, T2.106, REQ_UI_115, ARCH_UI_008, ARCH_QUERY_001).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::Registry;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_narrow_{prefix}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Registry) {
    let src = ticad_testkit::corpus(name);
    let tmp = TempDir::new(name);
    let dst = tmp.0.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).expect("copy corpus board");
    let pro_src = src.with_extension("kicad_pro");
    if pro_src.exists() {
        std::fs::copy(&pro_src, dst.with_extension("kicad_pro")).ok();
    }
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    engine.open(&dst).expect("open copied corpus board");
    (tmp, engine, reg)
}

fn add_track(
    reg: &Registry,
    engine: &mut Engine,
    y_mm: i64,
    width_mm: &str,
    net: &str,
    layer: &str,
) -> String {
    let props = format!(
        "Start=0mm {y_mm}mm End=10mm {y_mm}mm Width={width_mm} Net={net} Layer={layer}"
    );
    let reply = reg.dispatch(
        engine,
        "object.add",
        Params::new().text("kind", "track").text("props", &props),
    );
    assert!(!reply.is_error, "object.add track failed: {}", reply.text);
    reply.text.rsplit(' ').next().unwrap().to_owned()
}

fn add_via(reg: &Registry, engine: &mut Engine, x_mm: i64, net: &str) -> String {
    let props = format!(
        "Position={x_mm}mm 10mm Diameter=0.8mm Drill=0.4mm Net={net} Start_Layer=F.Cu End_Layer=B.Cu"
    );
    let reply = reg.dispatch(
        engine,
        "object.add",
        Params::new().text("kind", "via").text("props", &props),
    );
    assert!(!reply.is_error, "object.add via failed: {}", reply.text);
    reply.text.rsplit(' ').next().unwrap().to_owned()
}

fn add_text(reg: &Registry, engine: &mut Engine, x_mm: i64, body: &str, layer: &str) -> String {
    let props = format!("Position={x_mm}mm 5mm Text={body} Layer={layer}");
    let reply = reg.dispatch(
        engine,
        "object.add",
        Params::new().text("kind", "text").text("props", &props),
    );
    assert!(!reply.is_error, "object.add text failed: {}", reply.text);
    reply.text.rsplit(' ').next().unwrap().to_owned()
}

fn first_two_nets(engine: &Engine) -> (String, String) {
    let snap = engine.snapshot().expect("snapshot");
    let mut nets: Vec<String> = snap
        .board
        .tracks
        .iter()
        .map(|t| snap.board.net_name(t.net).to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    nets.sort();
    nets.dedup();
    assert!(nets.len() >= 2, "need at least two nets in pic_programmer");
    (nets[0].clone(), nets[1].clone())
}

// req: REQ_UI_115
#[test]
fn req_ui_115_narrow_selection_by_type_layer_attribute() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let (net_a, net_b) = first_two_nets(&engine);

    let track_f_a = add_track(&reg, &mut engine, 20, "0.25mm", &net_a, "F.Cu");
    let track_b_a = add_track(&reg, &mut engine, 22, "0.25mm", &net_a, "B.Cu");
    let track_f_b = add_track(&reg, &mut engine, 24, "0.50mm", &net_b, "F.Cu");
    let via_a = add_via(&reg, &mut engine, 30, &net_a);
    let text_f = add_text(&reg, &mut engine, 40, "NOTE", "F.SilkS");

    let initial = vec![
        track_f_a.clone(),
        track_b_a.clone(),
        track_f_b.clone(),
        via_a.clone(),
        text_f.clone(),
    ];

    // 1. Narrow by type (tracks,vias) -> emits exactly one change event.
    reg.selection().replace(initial.clone());
    reg.selection().with(|s| {
        s.drain_events();
    });

    let reply = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new().text("types", "tracks,vias"),
    );
    assert!(!reply.is_error, "select.narrow types failed: {}", reply.text);
    assert_eq!(
        reg.selection().items(),
        vec![
            track_f_a.clone(),
            track_b_a.clone(),
            track_f_b.clone(),
            via_a.clone()
        ]
    );
    let events = reg.selection().with(|s| s.drain_events());
    assert_eq!(events.len(), 1, "expected a single change event");
    assert!(events[0].added.is_empty());
    assert_eq!(events[0].removed, vec![text_f.clone()]);

    // 2. Narrow by layer (F.Cu) on the remaining selection (tracks + via on F.Cu..B.Cu).
    let reply = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new().text("layers", "F.Cu"),
    );
    assert!(!reply.is_error, "select.narrow layers failed: {}", reply.text);
    assert_eq!(
        reg.selection().items(),
        vec![track_f_a.clone(), track_f_b.clone(), via_a.clone()]
    );
    let events = reg.selection().with(|s| s.drain_events());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].removed, vec![track_b_a.clone()]);

    // 3. Narrow by attribute query expression (NetName == net_a).
    let query_expr = format!("NetName == '{}'", net_a.replace('\'', "\\'"));
    let reply = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new().text("query", &query_expr),
    );
    assert!(!reply.is_error, "select.narrow query failed: {}", reply.text);
    assert_eq!(
        reg.selection().items(),
        vec![track_f_a.clone(), via_a.clone()]
    );
    let events = reg.selection().with(|s| s.drain_events());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].removed, vec![track_f_b.clone()]);

    // 4. Combined narrow (types + layers + query) in one shot -> one event.
    reg.selection().replace(initial.clone());
    reg.selection().with(|s| {
        s.drain_events();
    });
    let reply = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new()
            .text("types", "tracks")
            .text("layers", "F.Cu")
            .text("query", &query_expr),
    );
    assert!(!reply.is_error, "select.narrow combined failed: {}", reply.text);
    assert_eq!(reg.selection().items(), vec![track_f_a.clone()]);
    let events = reg.selection().with(|s| s.drain_events());
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].removed,
        vec![
            track_b_a.clone(),
            track_f_b.clone(),
            via_a.clone(),
            text_f.clone()
        ]
    );

    // 5. select.exclude is the inverse: excluding tracks on F.Cu removes track_f_a and track_f_b in one event.
    reg.selection().replace(initial.clone());
    reg.selection().with(|s| {
        s.drain_events();
    });
    let reply = reg.dispatch(
        &mut engine,
        "select.exclude",
        Params::new().text("types", "tracks").text("layers", "F.Cu"),
    );
    assert!(!reply.is_error, "select.exclude failed: {}", reply.text);
    assert_eq!(
        reg.selection().items(),
        vec![track_b_a.clone(), via_a.clone(), text_f.clone()]
    );
    let events = reg.selection().with(|s| s.drain_events());
    assert_eq!(events.len(), 1, "expected a single change event for exclude");
    assert!(events[0].added.is_empty());
    assert_eq!(
        events[0].removed,
        vec![track_f_a.clone(), track_f_b.clone()]
    );

    // 6. select.exclude by query expression.
    let reply = reg.dispatch(
        &mut engine,
        "select.exclude",
        Params::new().text("query", &query_expr),
    );
    assert!(!reply.is_error, "select.exclude query failed: {}", reply.text);
    assert_eq!(reg.selection().items(), vec![text_f.clone()]);
}

#[test]
fn select_narrow_no_op_emits_no_event_and_errors_preserve_selection() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let (net_a, _) = first_two_nets(&engine);
    let track = add_track(&reg, &mut engine, 20, "0.25mm", &net_a, "F.Cu");

    reg.selection().replace(vec![track.clone()]);
    reg.selection().with(|s| {
        s.drain_events();
    });

    // Narrowing to tracks when only a track is selected -> no change event.
    let reply = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new().text("types", "tracks"),
    );
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    assert_eq!(reg.selection().items(), vec![track.clone()]);
    assert!(reg.selection().with(|s| s.drain_events()).is_empty());

    // Missing criteria -> error, selection preserved.
    let err = reg.dispatch(&mut engine, "select.narrow", Params::new());
    assert!(err.is_error);
    assert_eq!(reg.selection().items(), vec![track.clone()]);

    // Unknown type -> error, selection preserved.
    let err = reg.dispatch(
        &mut engine,
        "select.exclude",
        Params::new().text("types", "bogus_type"),
    );
    assert!(err.is_error);
    assert_eq!(reg.selection().items(), vec![track.clone()]);

    // Unknown layer -> error, selection preserved.
    let err = reg.dispatch(
        &mut engine,
        "select.narrow",
        Params::new().text("layers", "NoSuch.Layer"),
    );
    assert!(err.is_error);
    assert_eq!(reg.selection().items(), vec![track]);
}
