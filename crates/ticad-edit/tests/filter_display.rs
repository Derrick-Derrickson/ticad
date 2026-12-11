//! Acceptance tests for filter result display modes (T2.152, REQ_UI_130, REQ_UI_131, REQ_UI_132).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::filter_display::FilterDisplayMode;
use ticad_edit::{pick, Filter, Registry};
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::Engine;
use ticad_model::board::TrackGeom;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::units::Point;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_filter_display_{prefix}_{}_{}",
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

fn first_track_and_via(engine: &Engine) -> (ItemId, Point, ItemId, Point) {
    let snap = engine.snapshot().expect("snapshot");
    let (track_idx, track) = snap
        .board
        .tracks
        .iter()
        .enumerate()
        .next()
        .expect("board has at least one track");
    let track_mid = match track.geom {
        TrackGeom::Segment { a, b } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        TrackGeom::Arc { mid, .. } => mid,
    };
    let (via_idx, via) = snap
        .board
        .vias
        .iter()
        .enumerate()
        .next()
        .expect("board has at least one via");
    (
        ItemId::new(ItemKind::Track, track_idx as u32),
        track_mid,
        ItemId::new(ItemKind::Via, via_idx as u32),
        via.pos,
    )
}

// req: REQ_UI_130
#[test]
fn req_ui_130_mask_dim_or_highlight_non_matching() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let (track_id, track_pt, via_id, via_pt) = first_track_and_via(&engine);

    let r = reg.dispatch(&mut engine, "filter.query", Params::new().text("expr", "Type == 'Via'"));
    assert!(!r.is_error, "filter.query failed: {}", r.text);

    // Mask mode: non-matching objects are masked and cannot be picked; matching objects can.
    let r = reg.dispatch(
        &mut engine,
        "filter.display_mode",
        Params::new().text("mode", "mask"),
    );
    assert!(!r.is_error, "filter.display_mode mask failed: {}", r.text);

    let snap = engine.snapshot().expect("snapshot");
    let app = reg.appearance().get();
    assert_eq!(app.filter_display_mode(), FilterDisplayMode::Mask);
    assert!(app.is_item_masked(track_id));
    assert!(!app.is_item_masked(via_id));

    let picked_at_track = pick(track_pt, 500_000, &Filter::all(), &app, &snap);
    assert!(
        !picked_at_track.iter().any(|c| c.id == track_id),
        "masked track must not be pickable"
    );
    let picked_at_via = pick(via_pt, 500_000, &Filter::all(), &app, &snap);
    assert!(
        picked_at_via.iter().any(|c| c.id == via_id),
        "matching via must remain pickable in mask mode"
    );

    // Dim mode: non-matching objects are dimmed but remain pickable/editable.
    let r = reg.dispatch(
        &mut engine,
        "filter.display_mode",
        Params::new().text("mode", "dim"),
    );
    assert!(!r.is_error, "filter.display_mode dim failed: {}", r.text);

    let app = reg.appearance().get();
    assert_eq!(app.filter_display_mode(), FilterDisplayMode::Dim);
    assert!(!app.is_item_masked(track_id));
    assert!(app.is_item_dimmed(track_id));
    assert!(!app.is_item_dimmed(via_id));

    let picked_at_track = pick(track_pt, 500_000, &Filter::all(), &app, &snap);
    assert!(
        picked_at_track.iter().any(|c| c.id == track_id),
        "dimmed track must still be pickable"
    );

    // Highlight mode: matching objects are highlighted; non-matching remain pickable.
    let r = reg.dispatch(
        &mut engine,
        "filter.display_mode",
        Params::new().text("mode", "highlight"),
    );
    assert!(!r.is_error, "filter.display_mode highlight failed: {}", r.text);

    let app = reg.appearance().get();
    assert_eq!(app.filter_display_mode(), FilterDisplayMode::Highlight);
    assert!(app.is_item_highlighted(via_id));
    assert!(!app.is_item_highlighted(track_id));
    assert!(!app.is_item_masked(track_id));

    let picked_at_track = pick(track_pt, 500_000, &Filter::all(), &app, &snap);
    assert!(
        picked_at_track.iter().any(|c| c.id == track_id),
        "non-matching track must remain pickable in highlight mode"
    );
}

// req: REQ_UI_131
#[test]
fn req_ui_131_intensity_adjustable() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let r = reg.dispatch(&mut engine, "filter.query", Params::new().text("expr", "Type == 'Via'"));
    assert!(!r.is_error, "filter.query failed: {}", r.text);

    let r = reg.dispatch(
        &mut engine,
        "filter.display_mode",
        Params::new().text("mode", "dim"),
    );
    assert!(!r.is_error);

    let r = reg.dispatch(
        &mut engine,
        "filter.intensity",
        Params::new().text("value", "0.2"),
    );
    assert!(!r.is_error, "filter.intensity 0.2 failed: {}", r.text);
    let app = reg.appearance().get();
    assert!((app.filter_display_intensity() - 0.2).abs() < 1e-6);
    assert!((app.filter_non_matching_opacity_factor() - 0.8).abs() < 1e-6);

    let r = reg.dispatch(
        &mut engine,
        "filter.intensity",
        Params::new().text("value", "85%"),
    );
    assert!(!r.is_error, "filter.intensity 85% failed: {}", r.text);
    let app = reg.appearance().get();
    assert!((app.filter_display_intensity() - 0.85).abs() < 1e-6);
    assert!((app.filter_non_matching_opacity_factor() - 0.15).abs() < 1e-5);

    for bad in ["", "1.5", "-0.1", "101%", "abc"] {
        let err = reg.dispatch(
            &mut engine,
            "filter.intensity",
            Params::new().text("value", bad),
        );
        assert!(err.is_error, "expected error for invalid intensity '{bad}'");
    }
    assert!(
        (reg.appearance().get().filter_display_intensity() - 0.85).abs() < 1e-6,
        "invalid intensity must not alter existing setting"
    );
}

// req: REQ_UI_132
#[test]
fn req_ui_132_clear_filter_display() {
    let (_tmp, mut engine, reg) = open_corpus_copy("pic_programmer");
    let (track_id, track_pt, via_id, _) = first_track_and_via(&engine);

    let r = reg.dispatch(&mut engine, "filter.query", Params::new().text("expr", "Type == 'Via'"));
    assert!(!r.is_error, "filter.query failed: {}", r.text);
    let r = reg.dispatch(
        &mut engine,
        "filter.display_mode",
        Params::new().text("mode", "mask"),
    );
    assert!(!r.is_error);

    let snap = engine.snapshot().expect("snapshot");
    let app = reg.appearance().get();
    assert!(app.has_active_filter());
    assert!(app.is_item_masked(track_id));
    assert!(
        !pick(track_pt, 500_000, &Filter::all(), &app, &snap)
            .iter()
            .any(|c| c.id == track_id)
    );

    let r = reg.dispatch(&mut engine, "filter.clear", Params::new());
    assert!(!r.is_error, "filter.clear failed: {}", r.text);

    assert!(reg.query_filter().get().is_none());
    let app = reg.appearance().get();
    assert!(!app.has_active_filter());
    assert!(!app.is_item_masked(track_id));
    assert!(!app.is_item_dimmed(track_id));
    assert!(!app.is_item_highlighted(via_id));
    assert!((app.filter_non_matching_opacity_factor() - 1.0).abs() < 1e-6);

    let picked_at_track = pick(track_pt, 500_000, &Filter::all(), &app, &snap);
    assert!(
        picked_at_track.iter().any(|c| c.id == track_id),
        "previously masked track must be pickable again after filter.clear"
    );
}
