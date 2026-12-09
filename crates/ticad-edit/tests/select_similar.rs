//! Acceptance tests for Find Similar Objects (`select.similar`, T2.107, REQ_UI_150, ARCH_QUERY_001).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::query::Query;
use ticad_edit::select_similar::{build_similar_query, MatchMode, SimilarScope};
use ticad_edit::Registry;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_similar_{prefix}_{}_{}",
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

fn add_via(
    reg: &Registry,
    engine: &mut Engine,
    x_mm: i64,
    diameter_mm: &str,
    drill_mm: &str,
    net: &str,
    layers: (&str, &str),
) -> String {
    let props = format!(
        "Position={x_mm}mm 10mm Diameter={diameter_mm} Drill={drill_mm} Net={net} Start_Layer={} End_Layer={}",
        layers.0, layers.1
    );
    let reply = reg.dispatch(
        engine,
        "object.add",
        Params::new().text("kind", "via").text("props", &props),
    );
    assert!(!reply.is_error, "object.add via failed: {}", reply.text);
    reply.text.rsplit(' ').next().unwrap().to_owned()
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

fn add_footprint(reg: &Registry, engine: &mut Engine, reference: &str, value: &str) -> String {
    let props = format!("Reference={reference} Value={value} Layer=F.Cu");
    let reply = reg.dispatch(
        engine,
        "object.add",
        Params::new().text("kind", "footprint").text("props", &props),
    );
    assert!(!reply.is_error, "object.add footprint failed: {}", reply.text);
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

// req: REQ_UI_150
#[test]
fn req_ui_150_select_similar_same_different_any() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");

    // Pick a real net on pic_programmer (e.g. GND or first non-empty net) and a second distinct net.
    let (net_a, net_b) = {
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
    };

    // Add controlled vias:
    // - via_ref: net_a, diameter 0.8mm, F.Cu..B.Cu
    // - via_match_1: net_a, diameter 0.6mm (different size), F.Cu..B.Cu
    // - via_match_2: net_a, diameter 1.0mm (different size), B.Cu..F.Cu (different Start/End_Layer, any layer)
    // - via_same_size: net_a, diameter 0.8mm (same size -> excluded)
    // - via_other_net: net_b, diameter 0.6mm (different net -> excluded)
    let via_ref = add_via(&reg, &mut engine, 10, "0.8mm", "0.4mm", &net_a, ("F.Cu", "B.Cu"));
    let via_match_1 = add_via(&reg, &mut engine, 12, "0.6mm", "0.3mm", &net_a, ("F.Cu", "B.Cu"));
    let via_match_2 = add_via(&reg, &mut engine, 14, "1.0mm", "0.5mm", &net_a, ("B.Cu", "F.Cu"));
    let via_same_size = add_via(&reg, &mut engine, 16, "0.8mm", "0.4mm", &net_a, ("F.Cu", "B.Cu"));
    let via_other_net = add_via(&reg, &mut engine, 18, "0.6mm", "0.3mm", &net_b, ("F.Cu", "B.Cu"));

    // 1. Whole board: reference via with same net, different size, any layer.
    let reply = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &via_ref)
            .text("scope", "board")
            .text("attributes", "Net=same Size=different Layer=any"),
    );
    assert!(!reply.is_error, "select.similar failed: {}", reply.text);

    // Built query expression is echoed in the reply and is valid in Query::parse.
    let expr = reply
        .text
        .split("expr: ")
        .nth(1)
        .expect("reply should echo built query expression")
        .trim();
    let expected_net_clause = format!("Net == '{net_a}'");
    assert!(expr.contains("Type == 'Via'"), "expr={expr}");
    assert!(expr.contains(&expected_net_clause), "expr={expr}");
    assert!(expr.contains("Diameter != 0.8mm"), "expr={expr}");
    assert!(!expr.contains("Layer"), "any layer should not constrain Layer: {expr}");
    let parsed = Query::parse(expr).expect("echoed expression must parse");

    let snap = engine.snapshot().expect("snapshot");
    let query_ids = parsed.run(&snap);
    let selected = reg.selection().items();
    assert_eq!(selected.len(), query_ids.len());
    assert!(selected.contains(&via_match_1));
    assert!(selected.contains(&via_match_2));
    assert!(!selected.contains(&via_ref));
    assert!(!selected.contains(&via_same_size));
    assert!(!selected.contains(&via_other_net));

    // 2. Scope = selection: only objects within the current selection can match.
    reg.selection().replace(vec![
        via_match_1.clone(),
        via_same_size.clone(),
        via_other_net.clone(),
    ]);
    let reply_sel = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &via_ref)
            .text("scope", "selection")
            .text("attributes", "Net=same Size=different Layer=any"),
    );
    assert!(!reply_sel.is_error, "select.similar (selection) failed: {}", reply_sel.text);
    assert_eq!(reg.selection().items(), vec![via_match_1.clone()]);

    // 3. Direct helper check matches the same expression.
    let ref_id = snap
        .board
        .item_ids(ticad_model::item::ItemKind::Via)
        .into_iter()
        .find(|&id| snap.board.item(id).is_some_and(|it| it.uuid() == via_ref))
        .expect("via_ref ItemId");
    let built = build_similar_query(
        &snap,
        ref_id,
        &[
            ("Net".into(), MatchMode::Same),
            ("Size".into(), MatchMode::Different),
            ("Layer".into(), MatchMode::Any),
        ],
    )
    .expect("build_similar_query");
    assert_eq!(built, expr);
    assert_eq!(SimilarScope::parse("selection").unwrap(), SimilarScope::Selection);

    // 4. Prove Start_Layer=same excludes via_match_2 (B.Cu..F.Cu) while keeping via_match_1 (F.Cu..B.Cu).
    let reply_start_layer = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &via_ref)
            .text("scope", "board")
            .text("attributes", "Net=same Size=different Start_Layer=same"),
    );
    assert!(
        !reply_start_layer.is_error,
        "select.similar (Start_Layer=same) failed: {}",
        reply_start_layer.text
    );
    let sel_start = reg.selection().items();
    assert!(sel_start.contains(&via_match_1));
    assert!(!sel_start.contains(&via_match_2));

    // 5. Prove Layer=any vs Layer=same on tracks with a single Layer property (F.Cu vs B.Cu).
    let track_ref = add_track(&reg, &mut engine, 20, "0.25mm", &net_a, "F.Cu");
    let track_f_cu = add_track(&reg, &mut engine, 22, "0.40mm", &net_a, "F.Cu");
    let track_b_cu = add_track(&reg, &mut engine, 24, "0.40mm", &net_a, "B.Cu");
    let track_same_w = add_track(&reg, &mut engine, 26, "0.25mm", &net_a, "B.Cu");

    let reply_track_any = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &track_ref)
            .text("scope", "board")
            .text("attributes", "Net=same Size=different Layer=any"),
    );
    assert!(
        !reply_track_any.is_error,
        "select.similar (track Layer=any) failed: {}",
        reply_track_any.text
    );
    let sel_track_any = reg.selection().items();
    assert!(sel_track_any.contains(&track_f_cu));
    assert!(sel_track_any.contains(&track_b_cu));
    assert!(!sel_track_any.contains(&track_ref));
    assert!(!sel_track_any.contains(&track_same_w));

    let reply_track_same = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &track_ref)
            .text("scope", "board")
            .text("attributes", "Net=same Size=different Layer=same"),
    );
    assert!(
        !reply_track_same.is_error,
        "select.similar (track Layer=same) failed: {}",
        reply_track_same.text
    );
    let sel_track_same = reg.selection().items();
    assert!(sel_track_same.contains(&track_f_cu));
    assert!(!sel_track_same.contains(&track_b_cu));
}

#[test]
fn select_similar_text_reference_uses_engine_type_name() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let text_ref = add_text(&reg, &mut engine, 10, "REF_LABEL", "F.SilkS");
    let text_match = add_text(&reg, &mut engine, 20, "OTHER_LABEL", "F.SilkS");
    let text_other_layer = add_text(&reg, &mut engine, 30, "BACK_LABEL", "B.SilkS");

    let reply = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &text_ref)
            .text("scope", "board")
            .text("attributes", "Layer=same"),
    );
    assert!(!reply.is_error, "select.similar (text) failed: {}", reply.text);
    assert!(
        reply.text.contains("Type == 'Graphic'"),
        "expected Type == 'Graphic' in {}",
        reply.text
    );

    let selected = reg.selection().items();
    assert!(selected.contains(&text_ref));
    assert!(selected.contains(&text_match));
    assert!(!selected.contains(&text_other_layer));
}

#[test]
fn select_similar_quoting_handles_backslashes_and_quotes() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let fp_backslash = add_footprint(&reg, &mut engine, "QT1", r"A\B");
    let fp_single_quote = add_footprint(&reg, &mut engine, "QT2", "VCC'1");
    let fp_both_quotes = add_footprint(&reg, &mut engine, "QT3", "A'B\"C");

    // Backslash is not escaped; matches itself.
    let reply_bs = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &fp_backslash)
            .text("scope", "board")
            .text("attributes", "Value=same"),
    );
    assert!(!reply_bs.is_error, "backslash failed: {}", reply_bs.text);
    assert!(reply_bs.text.contains(r"Value == 'A\B'"), "{}", reply_bs.text);
    assert_eq!(reg.selection().items(), vec![fp_backslash]);

    // Single quote is wrapped in double quotes; matches itself.
    let reply_sq = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &fp_single_quote)
            .text("scope", "board")
            .text("attributes", "Value=same"),
    );
    assert!(!reply_sq.is_error, "single quote failed: {}", reply_sq.text);
    assert!(
        reply_sq.text.contains("Value == \"VCC'1\""),
        "{}",
        reply_sq.text
    );
    assert_eq!(reg.selection().items(), vec![fp_single_quote]);

    // Both single and double quotes cannot be represented in the query lexer; returns an error.
    let reply_both = reg.dispatch(
        &mut engine,
        "select.similar",
        Params::new()
            .text("reference", &fp_both_quotes)
            .text("scope", "board")
            .text("attributes", "Value=same"),
    );
    assert!(reply_both.is_error, "expected error for both quotes");
}
