use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::ratsnest_view::RatsnestLineMode;
use ticad_edit::state::EditorState;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_render::overlay::{
    draw_overlays, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, OverlayToken,
};
use ticad_render::{Image, ObjectClass, View};
use ticad_ui::overlays::ratsnest::RatsnestProvider;
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_overlay_ratsnest_{}_{tag}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SINGLE_EDGE_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Test:Test" (layer "F.Cu") (at 10 20) (uuid "fp-R1")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p1"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 30 20) (uuid "fp-R2")
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p2"))
  )
)
"#;

const MULTI_NET_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "SIG1")
  (net 2 "PWR1")
  (net 3 "PWR2")
  (footprint "Test:Test" (layer "F.Cu") (at 10 10) (uuid "fp-U1")
    (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG1") (uuid "s1a"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "F.Cu") (net 2 "PWR1") (uuid "p1a"))
    (pad "3" smd rect (at 0 20) (size 1.2 1.2) (layers "F.Cu") (net 3 "PWR2") (uuid "p2a"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 30 10) (uuid "fp-U2")
    (property "Reference" "U2" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG1") (uuid "s1b"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "F.Cu") (net 2 "PWR1") (uuid "p1b"))
    (pad "3" smd rect (at 0 20) (size 1.2 1.2) (layers "F.Cu") (net 3 "PWR2") (uuid "p2b"))
  )
)
"#;

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn count_non_bg_pixels(img: &Image, bg: [u8; 3]) -> usize {
    let mut n = 0usize;
    for chunk in img.rgba.as_chunks::<4>().0 {
        if chunk[0] != bg[0] || chunk[1] != bg[1] || chunk[2] != bg[2] {
            n += 1;
        }
    }
    n
}

fn count_non_bg_in_rect(img: &Image, bg: [u8; 3], x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut n = 0usize;
    for y in y0..y1.min(img.height) {
        for x in x0..x1.min(img.width) {
            let idx = ((y * img.width + x) * 4) as usize;
            if img.rgba[idx] != bg[0]
                || img.rgba[idx + 1] != bg[1]
                || img.rgba[idx + 2] != bg[2]
            {
                n += 1;
            }
        }
    }
    n
}

fn build_engine_from_src(tag: &str, kicad_pcb: &str) -> (TempDir, Registry, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("test.kicad_pcb");
    std::fs::write(&path, kicad_pcb).unwrap();

    let reg = registry();
    let mut eng = Engine::new();
    eng.open(&path).unwrap();
    let _ = eng.connectivity().unwrap();
    (dir, reg, eng)
}

fn call(reg: &Registry, eng: &mut Engine, id: &str, kvs: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in kvs {
        p.0.insert((*k).to_owned(), Value::Text((*v).to_owned()));
    }
    reg.invoke(eng, id, p)
}

fn editor_with_reg(reg: &Registry) -> EditorState {
    let mut editor = EditorState::new();
    editor.attach_ratsnest(reg.ratsnest());
    editor
}

// req: REQ_UI_095
#[test]
fn req_ui_095_ratsnest_toggle() {
    let (_dir, reg, mut eng) = build_engine_from_src("toggle", SINGLE_EDGE_PCB);
    let snap = eng.snapshot().unwrap();
    assert_eq!(snap.resolved_connectivity().unwrap().ratsnest.len(), 1);

    let mut editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let bg = [18, 20, 24];
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let provider = RatsnestProvider::new();

    // Initially visible.
    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 1);
    let mut img_on = blank_image(200, 200, bg);
    draw_overlays(&mut img_on, &view, &list, &palette);
    assert!(count_non_bg_pixels(&img_on, bg) > 10);

    // `view.ratsnest off` hides the ratsnest.
    let r = call(&reg, &mut eng, "view.ratsnest", &[("visible", "off")]);
    assert!(!r.is_error, "{}", r.text);
    assert!(!editor.ratsnest().get().visible);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(list.is_empty());
    let mut img_off = blank_image(200, 200, bg);
    draw_overlays(&mut img_off, &view, &list, &palette);
    assert_eq!(count_non_bg_pixels(&img_off, bg), 0);

    // `view.ratsnest on` restores the ratsnest.
    let r = call(&reg, &mut eng, "view.ratsnest", &[("visible", "on")]);
    assert!(!r.is_error, "{}", r.text);
    assert!(editor.ratsnest().get().visible);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 1);

    // `view.ratsnest_toggle` flips off and back on.
    let r = call(&reg, &mut eng, "view.ratsnest_toggle", &[]);
    assert!(!r.is_error, "{}", r.text);
    assert!(!editor.ratsnest().get().visible);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(list.is_empty());

    let r = call(&reg, &mut eng, "view.ratsnest_toggle", &[]);
    assert!(!r.is_error, "{}", r.text);
    assert!(editor.ratsnest().get().visible);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 1);

    // Also included in default OverlayRegistry.
    let reg_ov = OverlayRegistry::with_defaults();
    assert!(reg_ov.provider_names().contains(&"ratsnest"));
    let assembled = reg_ov.assemble(&snap, &editor, &view);
    assert!(!assembled.is_empty());
    let _ = editor.sync_snapshot(&snap);
}

// req: REQ_UI_096
#[test]
fn req_ui_096_straight_or_curved_and_thickness() {
    let (_dir, reg, mut eng) = build_engine_from_src("style", SINGLE_EDGE_PCB);
    let snap = eng.snapshot().unwrap();
    let editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let bg = [18, 20, 24];
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let provider = RatsnestProvider::new();

    // Thin straight line (1.0 px).
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_style",
        &[("mode", "straight"), ("thickness", "1.0")],
    );
    assert!(!r.is_error, "{}", r.text);
    let mut list_thin = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_thin);
    assert_eq!(list_thin.len(), 1);
    match &list_thin.primitives[0] {
        OverlayPrimitive::Line { width_px, .. } => assert!((*width_px - 1.0).abs() < 1e-4),
        other => panic!("expected straight Line, got {other:?}"),
    }
    let mut img_thin = blank_image(200, 200, bg);
    draw_overlays(&mut img_thin, &view, &list_thin, &palette);
    let thin_px = count_non_bg_pixels(&img_thin, bg);

    // Thick straight line (4.0 px) produces more lit pixels.
    let r = call(&reg, &mut eng, "view.ratsnest_style", &[("thickness", "4.0")]);
    assert!(!r.is_error, "{}", r.text);
    let mut list_thick = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_thick);
    assert_eq!(list_thick.len(), 1);
    match &list_thick.primitives[0] {
        OverlayPrimitive::Line { width_px, .. } => assert!((*width_px - 4.0).abs() < 1e-4),
        other => panic!("expected straight Line, got {other:?}"),
    }
    let mut img_thick = blank_image(200, 200, bg);
    draw_overlays(&mut img_thick, &view, &list_thick, &palette);
    let thick_px = count_non_bg_pixels(&img_thick, bg);
    assert!(
        thick_px > thin_px * 2,
        "expected thicker ratsnest ({thick_px}) > 2x thin ({thin_px})"
    );

    // Curved mode preserves thickness.
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_style",
        &[("mode", "curved"), ("thickness", "3.0")],
    );
    assert!(!r.is_error, "{}", r.text);
    let mut list_curved = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_curved);
    assert_eq!(list_curved.len(), 1);
    match &list_curved.primitives[0] {
        OverlayPrimitive::Polyline {
            points_mm,
            width_px,
            closed,
            ..
        } => {
            assert!(!closed);
            assert!((*width_px - 3.0).abs() < 1e-4);
            assert!(points_mm.len() > 2, "curved mode must emit multiple segments");
        }
        other => panic!("expected curved Polyline, got {other:?}"),
    }
}

// req: REQ_RTE_162
#[test]
fn req_rte_162_ratsnest_visibility_per_net_and_class() {
    let (_dir, reg, mut eng) = build_engine_from_src("vis", MULTI_NET_PCB);
    let r = call(
        &reg,
        &mut eng,
        "netclass.assign",
        &[("pattern", "PWR*"), ("class", "Power")],
    );
    assert!(!r.is_error, "{}", r.text);
    let _ = eng.connectivity().unwrap();
    let snap = eng.snapshot().unwrap();
    assert_eq!(snap.resolved_connectivity().unwrap().ratsnest.len(), 3);

    let editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let provider = RatsnestProvider::new();

    // All 3 nets visible initially.
    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 3);

    // Hide SIG1 per net -> 2 edges remain.
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_net",
        &[("net", "SIG1"), ("visible", "off")],
    );
    assert!(!r.is_error, "{}", r.text);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 2);

    // Show SIG1 again -> 3 edges.
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_net",
        &[("net", "SIG1"), ("visible", "on")],
    );
    assert!(!r.is_error, "{}", r.text);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 3);

    // Hide Power net class -> PWR1 and PWR2 hidden, only SIG1 remains.
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_class",
        &[("class", "Power"), ("visible", "off")],
    );
    assert!(!r.is_error, "{}", r.text);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 1);

    // Explicitly show PWR1 while Power class is hidden -> SIG1 + PWR1 (2 edges).
    let r = call(
        &reg,
        &mut eng,
        "view.ratsnest_net",
        &[("net", "PWR1"), ("visible", "on")],
    );
    assert!(!r.is_error, "{}", r.text);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 2);

    // Global off overrides everything -> 0 edges.
    let r = call(&reg, &mut eng, "view.ratsnest", &[("visible", "off")]);
    assert!(!r.is_error, "{}", r.text);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 0);
}

// req: REQ_RTE_164
#[test]
fn req_rte_164_ratsnest_line_mode() {
    let (_dir, reg, mut eng) = build_engine_from_src("mode", SINGLE_EDGE_PCB);
    let snap = eng.snapshot().unwrap();
    let editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let bg = [18, 20, 24];
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let provider = RatsnestProvider::new();

    // Straight mode: pixels lie along y = 20mm (px y = 100), not bowed off-chord.
    assert_eq!(editor.ratsnest().get().line_mode, RatsnestLineMode::Straight);
    let mut list_straight = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_straight);
    assert!(matches!(
        list_straight.primitives.as_slice(),
        [OverlayPrimitive::Line { .. }]
    ));
    let mut img_straight = blank_image(200, 200, bg);
    draw_overlays(&mut img_straight, &view, &list_straight, &palette);
    assert!(count_non_bg_in_rect(&img_straight, bg, 90, 97, 110, 103) > 0);

    // Switch to curved mode: midpoint bows away from the straight chord y = 100 px.
    let r = call(&reg, &mut eng, "view.ratsnest_style", &[("mode", "curved")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(editor.ratsnest().get().line_mode, RatsnestLineMode::Curved);

    let mut list_curved = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_curved);
    let pts = match list_curved.primitives.as_slice() {
        [OverlayPrimitive::Polyline { points_mm, .. }] => points_mm,
        other => panic!("expected curved Polyline, got {other:?}"),
    };
    assert!(pts.len() >= 9);
    let mid = pts[pts.len() / 2];
    assert!(
        (mid.1 - 20.0).abs() > 0.5,
        "curved midpoint {mid:?} should bow away from chord y=20.0"
    );

    let mut img_curved = blank_image(200, 200, bg);
    draw_overlays(&mut img_curved, &view, &list_curved, &palette);
    // Straight chord midpoint (x=95..105, y=99..101) should now be empty background.
    assert_eq!(count_non_bg_in_rect(&img_curved, bg, 95, 99, 105, 101), 0);
    // Curved image should still have lit pixels.
    assert!(count_non_bg_pixels(&img_curved, bg) > 10);
}

#[test]
fn ratsnest_culling_and_no_connectivity_guard() {
    let (_dir, reg, eng) = build_engine_from_src("cull", SINGLE_EDGE_PCB);
    let snap = eng.snapshot().unwrap();
    let editor = editor_with_reg(&reg);
    let provider = RatsnestProvider::new();

    // Offscreen view culls the (10,20)-(30,20) edge.
    let offscreen = test_view((200.0, 200.0), (40.0, 40.0), (200, 200));
    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &offscreen, &mut list);
    assert!(list.is_empty());

    // Respects ObjectClass::Ratsnest visibility in View.
    let mut hidden_class_view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    hidden_class_view.classes.set_visible(ObjectClass::Ratsnest, false);
    provider.build(&snap, &editor, &hidden_class_view, &mut list);
    assert!(list.is_empty());

    // Snapshot without computed connectivity emits nothing (never computes on UI thread).
    let raw_snap = ticad_core::Snapshot::new(1, Arc::new(snap.board.as_ref().clone()));
    let vis_view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    provider.build(&raw_snap, &editor, &vis_view, &mut list);
    assert!(list.is_empty());
    let _ = OverlayToken::Ratsnest;
}
