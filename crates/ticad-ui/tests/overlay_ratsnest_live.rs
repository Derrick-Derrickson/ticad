use std::path::PathBuf;
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{Input, MoveContext, MovedTrackEnd, Tool, ToolStep, TrackEnd};
use ticad_edit::Registry;
use ticad_engine::Engine;
use ticad_model::{LayerId, Point};
use ticad_render::overlay::{
    draw_overlays, OverlayColor, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme,
};
use ticad_render::scene::SceneLayer;
use ticad_render::{Image, View};
use ticad_ui::overlays::ratsnest::RatsnestProvider;
use ticad_ui::overlays::ratsnest_live::{RatsnestLiveProvider, DEFAULT_MAX_LIVE_RATSNEST_LINES};
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_overlay_ratsnest_live_{}_{tag}",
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

/// Mock move tool that exposes a `MoveContext` for footprints and/or track ends.
struct MockMoveTool {
    ctx: MoveContext,
}

impl MockMoveTool {
    fn footprint(uuid: &str, offset: Point) -> Self {
        Self {
            ctx: MoveContext {
                footprints: vec![uuid.to_owned()],
                offset,
                track_ends: Vec::new(),
            },
        }
    }

    fn track_end(track_uuid: &str, end: TrackEnd, new_pos: Point) -> Self {
        Self {
            ctx: MoveContext {
                footprints: Vec::new(),
                offset: Point::ZERO,
                track_ends: vec![MovedTrackEnd {
                    track_uuid: track_uuid.to_owned(),
                    end,
                    new_pos,
                }],
            },
        }
    }
}

impl Tool for MockMoveTool {
    fn id(&self) -> &str {
        "mock.move"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        if let Input::Point(p) = input {
            self.ctx.offset = *p;
        }
        ToolStep::cont()
    }

    fn move_context(&self) -> Option<MoveContext> {
        Some(self.ctx.clone())
    }
}

const TWO_FP_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Test:Test" (layer "F.Cu") (at 10 20) (uuid "fp-R1")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p1"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 20 20) (uuid "fp-R2")
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p2"))
  )
)
"#;

const LAYER_COLOUR_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "FRONT_NET")
  (net 2 "BACK_NET")
  (net 3 "MIXED_NET")
  (footprint "Test:Test" (layer "F.Cu") (at 10 10) (uuid "fp-U1")
    (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "FRONT_NET") (uuid "f1"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "B.Cu") (net 2 "BACK_NET") (uuid "b1"))
    (pad "3" smd rect (at 0 20) (size 1.2 1.2) (layers "F.Cu") (net 3 "MIXED_NET") (uuid "m1"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 30 10) (uuid "fp-U2")
    (property "Reference" "U2" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "FRONT_NET") (uuid "f2"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "B.Cu") (net 2 "BACK_NET") (uuid "b2"))
    (pad "3" smd rect (at 0 20) (size 1.2 1.2) (layers "B.Cu") (net 3 "MIXED_NET") (uuid "m2"))
  )
)
"#;

const LOCAL_RATSNEST_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "NET_A")
  (net 2 "NET_B")
  (net 3 "NET_C")
  (footprint "Test:Test" (layer "F.Cu") (at 10 10) (uuid "fp-A")
    (property "Reference" "A" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "NET_A") (uuid "pad-A1"))
    (pad "2" smd rect (at 0 5) (size 1.2 1.2) (layers "F.Cu") (net 2 "NET_B") (uuid "pad-A2"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 20 10) (uuid "fp-B")
    (property "Reference" "B" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "NET_A") (uuid "pad-B1"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "F.Cu") (net 3 "NET_C") (uuid "pad-B2"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 30 10) (uuid "fp-C")
    (property "Reference" "C" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 5) (size 1.2 1.2) (layers "F.Cu") (net 2 "NET_B") (uuid "pad-C1"))
    (pad "2" smd rect (at 0 10) (size 1.2 1.2) (layers "F.Cu") (net 3 "NET_C") (uuid "pad-C2"))
  )
)
"#;

const MST_AND_TRACK_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Test:Test" (layer "F.Cu") (at 10 20) (uuid "fp-R1")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p1"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 15 20) (uuid "fp-R2")
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p2"))
  )
  (footprint "Test:Test" (layer "F.Cu") (at 22 20) (uuid "fp-R3")
    (property "Reference" "R3" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "SIG") (uuid "p3"))
  )
  (segment (start 22 20) (end 26 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-1"))
)
"#;

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: vec![
            (SceneLayer::Board(LayerId::F_CU), [0.85, 0.2, 0.2, 1.0]),
            (SceneLayer::Board(LayerId::B_CU), [0.2, 0.35, 0.9, 1.0]),
        ],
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

fn build_engine_from_src(tag: &str, kicad_pcb: &str) -> (TempDir, Registry, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("test.kicad_pcb");
    std::fs::write(&path, kicad_pcb).unwrap();

    let reg = registry();
    let mut eng = Engine::new();
    eng.open(&path).unwrap();
    let _ = eng.connectivity().unwrap();
    let _ = eng.item_index().unwrap();
    (dir, reg, eng)
}

fn editor_with_reg(reg: &Registry) -> EditorState {
    let mut editor = EditorState::new();
    editor.attach_ratsnest(reg.ratsnest());
    editor
}

fn extract_line_segments(list: &OverlayList) -> Vec<((f64, f64), (f64, f64))> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Line { a_mm, b_mm, .. } => Some((*a_mm, *b_mm)),
            _ => None,
        })
        .collect()
}

fn approx_eq_pt(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
}

fn approx_eq_seg(s1: ((f64, f64), (f64, f64)), s2: ((f64, f64), (f64, f64))) -> bool {
    (approx_eq_pt(s1.0, s2.0) && approx_eq_pt(s1.1, s2.1))
        || (approx_eq_pt(s1.0, s2.1) && approx_eq_pt(s1.1, s2.0))
}

// req: REQ_UI_098
#[test]
fn req_ui_098_live_ratsnest_while_moving() {
    let (_dir, reg, eng) = build_engine_from_src("live_move", TWO_FP_PCB);
    let snap = eng.snapshot().unwrap();
    let mut editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));

    let static_provider = RatsnestProvider::new();
    let live_provider = RatsnestLiveProvider::new();

    // Idle: static provider emits (10,20)-(20,20); live provider emits nothing.
    let mut list = OverlayList::new();
    static_provider.build(&snap, &editor, &view, &mut list);
    live_provider.build(&snap, &editor, &view, &mut list);
    let segs = extract_line_segments(&list);
    assert_eq!(segs.len(), 1);
    assert!(approx_eq_seg(segs[0], ((10.0, 20.0), (20.0, 20.0))));

    // Push mock move tool shifting fp-R1 by (+5mm, +3mm) -> pad at (15, 23).
    editor.push_tool(
        Box::new(MockMoveTool::footprint("fp-R1", Point::mm(5.0, 3.0))),
        &snap,
    );
    list.clear();
    static_provider.build(&snap, &editor, &view, &mut list);
    live_provider.build(&snap, &editor, &view, &mut list);
    let segs = extract_line_segments(&list);
    assert_eq!(segs.len(), 1);
    assert!(
        approx_eq_seg(segs[0], ((15.0, 23.0), (20.0, 20.0))),
        "expected live ratsnest from (15,23) to (20,20), got {segs:?}"
    );

    // Move tool to next frame offset (-2mm, -5mm) -> pad at (8, 15).
    editor.on_input(&Input::Point(Point::mm(-2.0, -5.0)), &snap);
    list.clear();
    static_provider.build(&snap, &editor, &view, &mut list);
    live_provider.build(&snap, &editor, &view, &mut list);
    let segs = extract_line_segments(&list);
    assert_eq!(segs.len(), 1);
    assert!(
        approx_eq_seg(segs[0], ((8.0, 15.0), (20.0, 20.0))),
        "expected live ratsnest from (8,15) to (20,20), got {segs:?}"
    );

    // Also verify default OverlayRegistry includes ratsnest_live.
    let reg_ov = OverlayRegistry::with_defaults();
    assert!(reg_ov.provider_names().contains(&"ratsnest_live"));
}

// req: REQ_UI_099
#[test]
fn req_ui_099_colour_by_layers() {
    let (_dir, reg, eng) = build_engine_from_src("layer_colour", LAYER_COLOUR_PCB);
    let snap = eng.snapshot().unwrap();
    let editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let bg = [18, 20, 24];
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let provider = RatsnestProvider::new();

    // Off: all 3 lines use the default OverlayToken::Ratsnest colour.
    editor.ratsnest().set_colour_by_layers(false);
    let mut list_off = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_off);
    assert_eq!(list_off.len(), 3);
    for p in &list_off.primitives {
        match p {
            OverlayPrimitive::Line { color, .. } => {
                assert!(matches!(color, OverlayColor::Token(_)));
            }
            other => panic!("expected Line, got {other:?}"),
        }
    }

    // On: F.Cu-F.Cu line is red-dominant, B.Cu-B.Cu is blue-dominant, F.Cu-B.Cu blends red->blue.
    editor.ratsnest().set_colour_by_layers(true);
    let mut list_on = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list_on);
    let mut img = blank_image(200, 200, bg);
    draw_overlays(&mut img, &view, &list_on, &palette);

    let sample_rgb = |x_mm: f64, y_mm: f64| -> [u8; 3] {
        let (px, py) = view.mm_to_px(x_mm, y_mm);
        let x = px.round() as u32;
        let y = py.round() as u32;
        let i = ((y * img.width + x) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
    };

    // y=10 is F.Cu-F.Cu (reddish).
    let front_mid = sample_rgb(20.0, 10.0);
    assert!(
        front_mid[0] > front_mid[2] + 50,
        "expected F.Cu line to be red-dominant, got {front_mid:?}"
    );

    // y=20 is B.Cu-B.Cu (bluish).
    let back_mid = sample_rgb(20.0, 20.0);
    assert!(
        back_mid[2] > back_mid[0] + 50,
        "expected B.Cu line to be blue-dominant, got {back_mid:?}"
    );

    // y=30 is F.Cu (at x=10) to B.Cu (at x=30): start near x=12 is red-dominant, end near x=28 is blue-dominant.
    let mixed_start = sample_rgb(12.0, 30.0);
    let mixed_end = sample_rgb(28.0, 30.0);
    assert!(
        mixed_start[0] > mixed_start[2],
        "expected start of F.Cu->B.Cu line to be red-dominant, got {mixed_start:?}"
    );
    assert!(
        mixed_end[2] > mixed_end[0],
        "expected end of F.Cu->B.Cu line to be blue-dominant, got {mixed_end:?}"
    );
}

// req: REQ_RTE_165
#[test]
fn req_rte_165_ratsnest_for_selection_only() {
    let (_dir, reg, eng) = build_engine_from_src("local_ratsnest", LOCAL_RATSNEST_PCB);
    let snap = eng.snapshot().unwrap();
    let mut editor = editor_with_reg(&reg);
    let view = test_view((20.0, 15.0), (40.0, 40.0), (200, 200));
    let provider = RatsnestProvider::new();

    // Global mode: all 3 nets (NET_A, NET_B, NET_C) emit 3 lines.
    editor.ratsnest().set_local_only(false);
    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 3);

    // Local mode with nothing selected: 0 lines.
    editor.ratsnest().set_local_only(true);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 0);

    // Select footprint fp-A (has NET_A and NET_B, not NET_C) -> 2 lines.
    editor.selection.replace(["fp-A".to_owned()]);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 2);

    // Select only pad-A1 (NET_A) -> 1 line.
    editor.selection.replace(["pad-A1".to_owned()]);
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert_eq!(list.len(), 1);
    let segs = extract_line_segments(&list);
    assert!(approx_eq_seg(segs[0], ((10.0, 10.0), (20.0, 10.0))));
}

// req: REQ_BRD_106
#[test]
fn req_brd_106_ratsnest_updates_live_while_component_moves() {
    let (_dir, reg, eng) = build_engine_from_src("brd_106_drag", TWO_FP_PCB);
    let snap = eng.snapshot().unwrap();
    let mut editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let reg_ov = OverlayRegistry::with_defaults();

    let offsets = [(2.0, 0.0), (4.0, 3.0), (-3.0, 6.0), (7.5, -2.5)];
    editor.push_tool(
        Box::new(MockMoveTool::footprint("fp-R1", Point::ZERO)),
        &snap,
    );

    for (dx, dy) in offsets {
        editor.on_input(&Input::Point(Point::mm(dx, dy)), &snap);
        let assembled = reg_ov.assemble(&snap, &editor, &view);
        let drawn = extract_line_segments(&assembled);

        // Compute expected ratsnest on a board with fp-R1 translated by (dx, dy).
        let mut expected_board = (*snap.board).clone();
        let d = Point::mm(dx, dy);
        let fp0 = expected_board.footprints.iter_mut().next().unwrap();
        fp0.pos = fp0.pos + d;
        fp0.pads[0].pos = fp0.pads[0].pos + d;
        let expected_edges = ticad_conn::ratsnest(&expected_board);
        assert_eq!(drawn.len(), expected_edges.len());
        for edge in &expected_edges {
            let exp_seg = (
                (ticad_model::to_mm(edge.a.x), ticad_model::to_mm(edge.a.y)),
                (ticad_model::to_mm(edge.b.x), ticad_model::to_mm(edge.b.y)),
            );
            assert!(
                drawn.iter().any(|&s| approx_eq_seg(s, exp_seg)),
                "at offset ({dx}, {dy}): expected {exp_seg:?}, got {drawn:?}"
            );
        }
    }
}

// req: REQ_RTE_163
#[test]
fn req_rte_163_ratsnest_drawn_by_shortest_total_length_and_updated_during_move() {
    let (_dir, reg, eng) = build_engine_from_src("rte_163_mst", MST_AND_TRACK_PCB);
    let snap = eng.snapshot().unwrap();
    let mut editor = editor_with_reg(&reg);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (200, 200));
    let reg_ov = OverlayRegistry::with_defaults();

    // 1. Idle ratsnest equals the minimum spanning tree of SIG:
    // Clusters: R1(10,20), R2(15,20), and [R3(22,20) + trk-1(22..26,20)].
    // Shortest edges: (10,20)-(15,20) [len 5] and (15,20)-(22,20) [len 7], total length 12.
    let idle_list = reg_ov.assemble(&snap, &editor, &view);
    let idle_segs = extract_line_segments(&idle_list);
    assert_eq!(idle_segs.len(), 2);
    let total_len: f64 = idle_segs
        .iter()
        .map(|(a, b)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt())
        .sum();
    assert!((total_len - 12.0).abs() < 1e-3, "expected MST total length 12.0, got {total_len}");

    // 2. Follows a moved footprint (R1 shifted by (0, +4mm) -> (10, 24)).
    editor.push_tool(
        Box::new(MockMoveTool::footprint("fp-R1", Point::mm(0.0, 4.0))),
        &snap,
    );
    let fp_move_list = reg_ov.assemble(&snap, &editor, &view);
    let fp_move_segs = extract_line_segments(&fp_move_list);
    assert!(
        fp_move_segs
            .iter()
            .any(|&s| approx_eq_seg(s, ((10.0, 24.0), (15.0, 20.0)))),
        "expected moved footprint line to (10,24)-(15,20), got {fp_move_segs:?}"
    );
    editor.pop_tool(&snap);

    // 3. Follows a moved track end (trk-1 start at (22, 20) moved to (18, 22)).
    editor.push_tool(
        Box::new(MockMoveTool::track_end(
            "trk-1",
            TrackEnd::Start,
            Point::mm(18.0, 22.0),
        )),
        &snap,
    );
    let trk_move_list = reg_ov.assemble(&snap, &editor, &view);
    let trk_move_segs = extract_line_segments(&trk_move_list);
    assert!(
        trk_move_segs
            .iter()
            .any(|&s| approx_eq_seg(s, ((18.0, 22.0), (15.0, 20.0)))),
        "expected moved track end edge (18,22)-(15,20) in live ratsnest, got {trk_move_segs:?}"
    );
    assert!(
        !trk_move_segs
            .iter()
            .any(|&s| approx_eq_seg(s, ((22.0, 20.0), (15.0, 20.0)))),
        "expected stale edge (22,20)-(15,20) to be absent, got {trk_move_segs:?}"
    );
    // Sanity check: default live ratsnest cap is bounded well below 1000.
    const {
        assert!(DEFAULT_MAX_LIVE_RATSNEST_LINES <= 512);
    }
}

#[test]
fn live_ratsnest_caps_1000_pin_component_to_nearest_few() {
    use std::fmt::Write;

    let mut pcb = String::from(
        r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
"#,
    );
    for i in 1..=1000 {
        let _ = writeln!(pcb, "  (net {i} \"N{i}\")");
    }
    pcb.push_str(
        r#"  (footprint "Test:BGA1000" (layer "F.Cu") (at 50 50) (uuid "fp-bga")
    (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
"#,
    );
    for i in 1..=1000 {
        let x = ((i - 1) % 40) as f64 * 0.5;
        let y = ((i - 1) / 40) as f64 * 0.5;
        let _ = writeln!(
            pcb,
            "    (pad \"{i}\" smd rect (at {x} {y}) (size 0.25 0.25) (layers \"F.Cu\") (net {i} \"N{i}\") (uuid \"bp-{i}\"))"
        );
    }
    pcb.push_str(
        r#"  )
  (footprint "Test:Anchors" (layer "F.Cu") (at 50 50) (uuid "fp-anc")
    (property "Reference" "U2" (at 0 0 0) (layer "F.SilkS"))
"#,
    );
    // Anchor pads are offset in Y by 0.5 + (i % 10) mm so distances vary from 0.5mm to 9.5mm.
    for i in 1..=1000 {
        let x = ((i - 1) % 40) as f64 * 0.5;
        let y = ((i - 1) / 40) as f64 * 0.5 + 0.5 + ((i % 10) as f64);
        let _ = writeln!(
            pcb,
            "    (pad \"{i}\" smd rect (at {x} {y}) (size 0.25 0.25) (layers \"F.Cu\") (net {i} \"N{i}\") (uuid \"ap-{i}\"))"
        );
    }
    pcb.push_str("  )\n)\n");

    let (_dir, reg, eng) = build_engine_from_src("cap_1000", &pcb);
    let snap = eng.snapshot().unwrap();
    let mut editor = editor_with_reg(&reg);
    editor.push_tool(
        Box::new(MockMoveTool::footprint("fp-bga", Point::mm(0.2, 0.0))),
        &snap,
    );

    let view = test_view((60.0, 60.0), (100.0, 100.0), (400, 400));
    let live = RatsnestLiveProvider::new();
    let mut list = OverlayList::new();
    live.build(&snap, &editor, &view, &mut list);

    assert_eq!(list.len(), DEFAULT_MAX_LIVE_RATSNEST_LINES);
    let max_emitted_len = extract_line_segments(&list)
        .iter()
        .map(|(a, b)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt())
        .fold(0.0_f64, f64::max);
    // Shortest 256 of 1000 (100 per bucket for offset 0.5..9.5) must all be <= 2.6 mm.
    assert!(
        max_emitted_len < 3.0,
        "expected cap to keep nearest edges (< 3.0mm), got max {max_emitted_len}"
    );
}
