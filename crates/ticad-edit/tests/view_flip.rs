//! Acceptance tests for T2.043 Flipped view (REQ_UI_010, REQ_UI_011, REQ_UI_014).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefValue;
use ticad_edit::tools::select::{register_select_prefs, SelectTool, PREF_LEFT_DRAG_MODE};
use ticad_edit::view_flip::{
    flip_layer_order, flip_render_layers, flip_view, mirror_image_horizontally, render_flipped,
    to_board,
};
use ticad_edit::{
    EditorState, Input, Modifiers, MouseButton, ScreenPoint, Selection, ViewState, ViewportSize,
};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::font::FontDb;
use ticad_model::units::Point;
use ticad_model::{Board, LayerId};
use ticad_render::{Gpu, LayerFilter, Scene, SceneLayer, TokenModel, ViewRequest};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_view_flip_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn make_overlapping_copper_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (footprint "Test:R" (layer "F.Cu") (at 10 10)
    (pad "1" smd rect (at 0 0) (size 4 4) (layers "F.Cu"))
  )
  (segment (start 18 10) (end 22 10) (width 2.0) (layer "F.Cu") (net 0) (uuid "trk-f"))
  (segment (start 18 10) (end 22 10) (width 2.0) (layer "B.Cu") (net 0) (uuid "trk-b"))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

// req: REQ_UI_010
#[test]
fn req_ui_010_flip_shows_board_from_bottom() {
    // 1. Registry command `view.flip` toggles mirrored view state and reverses layer order.
    let reg = registry();
    let (_dir, board_path) = corpus_board_copy("req010");
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    assert!(!reg.view().is_flipped());
    let initial_order = reg.appearance().get().layer_order();

    let reply = reg.invoke(&mut engine, "view.flip", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reg.view().is_flipped());
    assert_ne!(reg.appearance().get().layer_order(), initial_order);

    // Flipping back restores unflipped state and original layer order.
    let reply2 = reg.invoke(&mut engine, "view.flip", Params::new());
    assert!(!reply2.is_error, "{}", reply2.text);
    assert!(!reg.view().is_flipped());
    assert_eq!(reg.appearance().get().layer_order(), initial_order);

    // 2. Rendered screenshot is the mirror image with the bottom layer on top.
    let board = make_overlapping_copper_board();
    let gpu = Gpu::new(None).expect("GPU/software renderer");
    let scene = Scene::build(&board, &FontDb::none());
    let gpu_scene = gpu.upload(&scene);
    let req = ViewRequest {
        center_mm: Some((20.0, 10.0)),
        size_mm: Some((30.0, 15.0)),
        px: Some((150, 75)),
        layers: LayerFilter::Copper,
        active: Some(LayerId::F_CU),
        grid: false,
        labels: false,
        ..Default::default()
    };
    let unflipped_view = req.resolve(&board, &TokenModel::default());
    let unflipped_img = gpu.render(&gpu_scene, &unflipped_view);
    let flipped_img = render_flipped(&gpu, &gpu_scene, &unflipped_view);

    assert_eq!(flipped_img.width, unflipped_img.width);
    assert_eq!(flipped_img.height, unflipped_img.height);

    // Left pad at x=10mm is on the left half in unflipped view, and on the right half (mirrored)
    // in flipped view.
    let (pad_x_unflipped, pad_y) = unflipped_view.mm_to_px(10.0, 10.0);
    let px_u = pad_x_unflipped.round() as u32;
    let py = pad_y.round() as u32;
    let px_f = flipped_img.width - 1 - px_u;
    let bg = unflipped_img.pixel(0, 0);
    assert_ne!(
        unflipped_img.pixel(px_u, py),
        bg,
        "pad should be visible on the left in unflipped view"
    );
    assert_ne!(
        flipped_img.pixel(px_f, py),
        bg,
        "pad should appear at mirrored X in flipped view"
    );
    assert_eq!(
        flipped_img.pixel(px_u, py),
        bg,
        "original left X should be background in flipped view"
    );

    // Where F.Cu and B.Cu overlap at (20mm, 10mm), unflipped shows F.Cu (red-dominant) on top,
    // whereas flipped shows B.Cu (blue-dominant) on top.
    let (overlap_x_u, overlap_y) = unflipped_view.mm_to_px(20.0, 10.0);
    let ox_u = overlap_x_u.round() as u32;
    let oy = overlap_y.round() as u32;
    let ox_f = flipped_img.width - 1 - ox_u;

    let top_px = unflipped_img.pixel(ox_u, oy);
    let bot_px = flipped_img.pixel(ox_f, oy);
    assert!(
        top_px[0] > top_px[2],
        "unflipped overlap should show F.Cu (red > blue), got {top_px:?}"
    );
    assert!(
        bot_px[2] > bot_px[0],
        "flipped overlap should show B.Cu (blue > red), got {bot_px:?}"
    );

    let _ = mirror_image_horizontally(&unflipped_img);
}

// req: REQ_UI_011
#[test]
fn req_ui_011_commands_work_while_flipped() {
    let (_dir_u, path_u) = corpus_board_copy("req011_u");
    let (_dir_f, path_f) = corpus_board_copy("req011_f");

    let reg_u = registry();
    let mut eng_u = Engine::new();
    eng_u.open(&path_u).unwrap();

    let reg_f = registry();
    let mut eng_f = Engine::new();
    eng_f.open(&path_f).unwrap();

    // Flip the second registry's view.
    let flip_reply = reg_f.invoke(&mut eng_f, "view.flip", Params::new());
    assert!(!flip_reply.is_error, "{}", flip_reply.text);
    assert!(reg_f.view().is_flipped());

    // Every editing command remains enabled while flipped.
    for spec in reg_f.iter() {
        assert_eq!(
            reg_f.enabled(&spec.id, &eng_f),
            reg_u.enabled(&spec.id, &eng_u),
            "enabled state differed for command '{}' when flipped",
            spec.id
        );
    }

    // Scripted tool sequence by screen input: pick a footprint and drag-move it.
    let snap_u: Arc<Snapshot> = eng_u.snapshot().unwrap();
    let snap_f: Arc<Snapshot> = eng_f.snapshot().unwrap();
    let target_fp = snap_u
        .board
        .footprints
        .iter()
        .next()
        .expect("footprint on board");
    let fp_pos = target_fp.pos;
    let delta = Point::mm(5.0, 3.0);
    let dst_pos = Point::new(fp_pos.x + delta.x, fp_pos.y + delta.y);

    let vp = ViewportSize::new(1280.0, 720.0);
    let view_u = ViewState {
        center: fp_pos,
        nm_per_px: 50_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };
    let mut view_f = view_u.clone();
    let mut app_f = reg_f.appearance().get();
    flip_view(&mut view_f, &mut app_f);
    assert!(view_f.mirrored);

    // Screen coordinates for the same board points differ in X between unflipped and flipped views.
    let src_screen_u = view_u.board_to_screen(fp_pos, vp);
    let dst_screen_u = view_u.board_to_screen(dst_pos, vp);
    let src_screen_f = view_f.board_to_screen(fp_pos, vp);
    let dst_screen_f = view_f.board_to_screen(dst_pos, vp);
    assert_ne!(dst_screen_u.x, dst_screen_f.x);

    // Drive SelectTool in both views using screen inputs mapped through View::to_board.
    let sel_u = Arc::new(Mutex::new(Selection::new()));
    let sel_f = Arc::new(Mutex::new(Selection::new()));
    let _ = reg_u.prefs().register_schema(register_select_prefs);
    let _ = reg_f.prefs().register_schema(register_select_prefs);
    reg_u
        .prefs()
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .expect("set drag mode unflipped");
    reg_f
        .prefs()
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .expect("set drag mode flipped");

    let mut ed_u = EditorState::with_default_tool(Box::new(SelectTool::new(
        sel_u.clone(),
        reg_u.appearance(),
        reg_u.prefs(),
    )));
    ed_u.view = view_u.clone();
    let mut ed_f = EditorState::with_default_tool(Box::new(SelectTool::new(
        sel_f.clone(),
        reg_f.appearance(),
        reg_f.prefs(),
    )));
    ed_f.view = view_f.clone();

    let run_drag = |ed: &mut EditorState,
                    reg: &ticad_edit::Registry,
                    eng: &mut Engine,
                    snap: &Snapshot,
                    src_scr: ScreenPoint,
                    dst_scr: ScreenPoint| {
        let p0 = to_board(&ed.view, src_scr, vp);
        let p1 = to_board(&ed.view, dst_scr, vp);
        // Click to select
        ed.on_input(
            &Input::PointerDown {
                point: p0,
                button: MouseButton::Left,
                modifiers: Modifiers::NONE,
            },
            snap,
        );
        ed.on_input(
            &Input::PointerUp {
                point: p0,
                button: MouseButton::Left,
                modifiers: Modifiers::NONE,
            },
            snap,
        );
        // Drag-move selected footprint
        ed.on_input(
            &Input::PointerDown {
                point: p0,
                button: MouseButton::Left,
                modifiers: Modifiers::NONE,
            },
            snap,
        );
        ed.on_input(
            &Input::PointerMove {
                point: p1,
                modifiers: Modifiers::NONE,
            },
            snap,
        );
        let step = ed.on_input(
            &Input::PointerUp {
                point: p1,
                button: MouseButton::Left,
                modifiers: Modifiers::NONE,
            },
            snap,
        );
        assert!(
            !step.commands.is_empty(),
            "expected drag-move to emit a command"
        );
        for cmd in step.commands {
            let r = reg.invoke(eng, &cmd.id, cmd.params);
            assert!(!r.is_error, "command {} failed: {}", cmd.id, r.text);
        }
    };

    run_drag(&mut ed_u, &reg_u, &mut eng_u, &snap_u, src_screen_u, dst_screen_u);
    run_drag(&mut ed_f, &reg_f, &mut eng_f, &snap_f, src_screen_f, dst_screen_f);

    assert_eq!(sel_u.lock().unwrap().len(), 1);
    assert_eq!(
        sel_u.lock().unwrap().iter().collect::<Vec<_>>(),
        sel_f.lock().unwrap().iter().collect::<Vec<_>>()
    );
    assert_eq!(
        eng_u.s().unwrap().to_kicad_string(),
        eng_f.s().unwrap().to_kicad_string(),
        "board state after scripted screen-input tool sequence must match between unflipped and flipped views"
    );
}

// req: REQ_UI_014
#[test]
fn req_ui_014_layer_order_consistent_when_flipped() {
    // 6-layer draw order (bottom-first, top-last)
    let draw_order = vec![
        LayerId::B_FAB,
        LayerId::B_CRTYD,
        LayerId::B_MASK,
        LayerId::B_SILKS,
        LayerId::B_CU,
        LayerId::inner(4),
        LayerId::inner(3),
        LayerId::inner(2),
        LayerId::inner(1),
        LayerId::F_CU,
        LayerId::F_FAB,
        LayerId::F_CRTYD,
        LayerId::F_MASK,
        LayerId::F_SILKS,
        LayerId::EDGE_CUTS,
        LayerId::MARGIN,
    ];

    let flipped = flip_layer_order(&draw_order);

    // Copper stack is reversed so B.Cu is on top of In4..In1 on top of F.Cu.
    let cu_flipped: Vec<LayerId> = flipped.iter().copied().filter(|l| l.is_copper()).collect();
    assert_eq!(
        cu_flipped,
        vec![
            LayerId::F_CU,
            LayerId::inner(1),
            LayerId::inner(2),
            LayerId::inner(3),
            LayerId::inner(4),
            LayerId::B_CU,
        ]
    );

    // Same-side non-copper layers preserve their exact relative order.
    let front_nc: Vec<LayerId> = flipped
        .iter()
        .copied()
        .filter(|l| l.is_front() && !l.is_copper())
        .collect();
    assert_eq!(
        front_nc,
        vec![LayerId::F_FAB, LayerId::F_CRTYD, LayerId::F_MASK, LayerId::F_SILKS]
    );

    let back_nc: Vec<LayerId> = flipped
        .iter()
        .copied()
        .filter(|l| l.is_back() && !l.is_copper())
        .collect();
    assert_eq!(
        back_nc,
        vec![LayerId::B_FAB, LayerId::B_CRTYD, LayerId::B_MASK, LayerId::B_SILKS]
    );

    // Neutral/board-wide layers keep their relative order.
    let neutral: Vec<LayerId> = flipped
        .iter()
        .copied()
        .filter(|l| !l.is_copper() && !l.is_front() && !l.is_back())
        .collect();
    assert_eq!(neutral, vec![LayerId::EDGE_CUTS, LayerId::MARGIN]);

    // Flipping twice restores the exact original order.
    assert_eq!(flip_layer_order(&flipped), draw_order);

    // Also verify SceneLayer ordering in ticad-render keeps same-side order consistent
    // and places back layers above front layers.
    let render_layers = vec![
        (SceneLayer::Board(LayerId::B_FAB), [1.0; 4]),
        (SceneLayer::Board(LayerId::B_CRTYD), [1.0; 4]),
        (SceneLayer::Board(LayerId::B_SILKS), [1.0; 4]),
        (SceneLayer::ZoneFill(LayerId::B_CU), [1.0; 4]),
        (SceneLayer::ZoneFill(LayerId::F_CU), [1.0; 4]),
        (SceneLayer::Board(LayerId::B_CU), [1.0; 4]),
        (SceneLayer::Board(LayerId::F_CU), [1.0; 4]),
        (SceneLayer::Holes, [1.0; 4]),
        (SceneLayer::Board(LayerId::F_FAB), [1.0; 4]),
        (SceneLayer::Board(LayerId::F_CRTYD), [1.0; 4]),
        (SceneLayer::Board(LayerId::F_SILKS), [1.0; 4]),
        (SceneLayer::Board(LayerId::EDGE_CUTS), [1.0; 4]),
    ];
    let flipped_render = flip_render_layers(&render_layers);
    let keys: Vec<SceneLayer> = flipped_render.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        keys,
        vec![
            SceneLayer::Board(LayerId::F_FAB),
            SceneLayer::Board(LayerId::F_CRTYD),
            SceneLayer::Board(LayerId::F_SILKS),
            SceneLayer::ZoneFill(LayerId::F_CU),
            SceneLayer::ZoneFill(LayerId::B_CU),
            SceneLayer::Board(LayerId::F_CU),
            SceneLayer::Board(LayerId::B_CU),
            SceneLayer::Holes,
            SceneLayer::Board(LayerId::B_FAB),
            SceneLayer::Board(LayerId::B_CRTYD),
            SceneLayer::Board(LayerId::B_SILKS),
            SceneLayer::Board(LayerId::EDGE_CUTS),
        ]
    );
    assert_eq!(
        flip_render_layers(&flipped_render)
            .into_iter()
            .map(|(k, _)| k)
            .collect::<Vec<_>>(),
        render_layers.into_iter().map(|(k, _)| k).collect::<Vec<_>>()
    );
}
