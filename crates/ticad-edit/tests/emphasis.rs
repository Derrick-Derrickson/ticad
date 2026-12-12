use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::appearance::EmphasisMode;
use ticad_edit::commands::registry;
use ticad_edit::emphasis::{effective_layer_opacity, is_layer_effectively_visible};
use ticad_edit::keymap::{Context as KeyContext, Key, KeyEvent, KeySequence, Keymap, Modifiers, Resolve};
use ticad_edit::pick::{pick, Filter};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Track, TrackGeom};
use ticad_model::item::ItemKind;
use ticad_model::{LayerId, NetId, Point};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_emphasis_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e)
}

fn invoke(reg: &ticad_edit::Registry, eng: &mut Engine, cmd: &str, kvs: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in kvs {
        p.0.insert((*k).to_owned(), Value::Text((*v).to_owned()));
    }
    reg.invoke(eng, cmd, p)
}

fn two_layer_track_snapshot(base: &Snapshot, pos: Point) -> Arc<Snapshot> {
    let mut board = (*base.board).clone();
    board.tracks.clear();
    board.vias.clear();
    board.footprints.clear();
    board.zones.clear();
    board.graphics.clear();
    board.texts.clear();
    board.dimensions.clear();

    board.tracks.push(Track {
        uuid: "trk-front".into(),
        geom: TrackGeom::Segment {
            a: Point::new(pos.x - 1_000_000, pos.y),
            b: Point::new(pos.x + 1_000_000, pos.y),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
    });
    board.tracks.push(Track {
        uuid: "trk-back".into(),
        geom: TrackGeom::Segment {
            a: Point::new(pos.x, pos.y - 1_000_000),
            b: Point::new(pos.x, pos.y + 1_000_000),
        },
        width: 250_000,
        layer: LayerId::B_CU,
        net: NetId::NONE,
        locked: false,
    });
    Arc::new(Snapshot::new(1, Arc::new(board)))
}

// req: REQ_UI_008
#[test]
fn req_ui_008_dim_or_hide_other_layers() {
    let (_dir, mut eng) = open_corpus_copy("req_ui_008");
    let reg = registry();
    let app_handle = reg.appearance();
    let base_snap = eng.snapshot().unwrap();
    let rev0 = base_snap.rev;
    let hist0 = eng.s_mut().unwrap().history().len();

    let probe = Point::new(50_000_000, 50_000_000);
    let snap = two_layer_track_snapshot(&base_snap, probe);

    // Ensure F.Cu is active and configure a known dim factor.
    let r = invoke(&reg, &mut eng, "layer.set", &[("name", "F.Cu")]);
    assert!(!r.is_error, "{}", r.text);
    app_handle.set_emphasis_dim_factor(0.3);

    // Normal mode: both layers full opacity, visible, and pickable.
    let r = invoke(&reg, &mut eng, "view.emphasis", &[("mode", "normal")]);
    assert!(!r.is_error, "{}", r.text);
    let app = app_handle.get();
    assert_eq!(app.emphasis_mode(), EmphasisMode::Normal);
    assert!((effective_layer_opacity(&app, LayerId::F_CU) - 1.0).abs() < 1e-6);
    assert!((effective_layer_opacity(&app, LayerId::B_CU) - 1.0).abs() < 1e-6);
    assert!(is_layer_effectively_visible(&app, LayerId::F_CU));
    assert!(is_layer_effectively_visible(&app, LayerId::B_CU));
    let hits_normal = pick(probe, 100_000, &Filter::default(), &app, &snap);
    assert_eq!(hits_normal.len(), 2);

    // Dim mode: active layer stays full opacity, other layers use dim intensity, both still pickable.
    let r = invoke(&reg, &mut eng, "view.emphasis", &[("mode", "dim")]);
    assert!(!r.is_error, "{}", r.text);
    let app = app_handle.get();
    assert_eq!(app.emphasis_mode(), EmphasisMode::Dim);
    assert!((effective_layer_opacity(&app, LayerId::F_CU) - 1.0).abs() < 1e-6);
    assert!((effective_layer_opacity(&app, LayerId::B_CU) - 0.3).abs() < 1e-6);
    assert!(is_layer_effectively_visible(&app, LayerId::F_CU));
    assert!(is_layer_effectively_visible(&app, LayerId::B_CU));
    let hits_dim = pick(probe, 100_000, &Filter::default(), &app, &snap);
    assert_eq!(hits_dim.len(), 2);

    // Hide (single-layer) mode: only active layer is visible and pickable; hidden layers are not pickable.
    let r = invoke(&reg, &mut eng, "view.emphasis", &[("mode", "hide")]);
    assert!(!r.is_error, "{}", r.text);
    let app = app_handle.get();
    assert_eq!(app.emphasis_mode(), EmphasisMode::Hide);
    assert!(is_layer_effectively_visible(&app, LayerId::F_CU));
    assert!(!is_layer_effectively_visible(&app, LayerId::B_CU));
    let hits_hide = pick(probe, 100_000, &Filter::default(), &app, &snap);
    assert_eq!(hits_hide.len(), 1);
    assert_eq!(hits_hide[0].kind, ItemKind::Track);
    assert_eq!(hits_hide[0].layer, LayerId::F_CU);

    // Invalid mode reports an error.
    let bad = invoke(&reg, &mut eng, "view.emphasis", &[("mode", "bogus")]);
    assert!(bad.is_error);

    // Emphasis is view state only: no board commit or history entry.
    assert_eq!(eng.snapshot().unwrap().rev, rev0);
    assert_eq!(eng.s_mut().unwrap().history().len(), hist0);
}

// req: REQ_UI_009
#[test]
fn req_ui_009_emphasis_cycles_on_hotkey() {
    let reg = registry();
    let app_handle = reg.appearance();
    let mut eng = Engine::new();

    // `view.emphasis_cycle` declares a default hotkey binding and resolves through Keymap.
    let spec = reg
        .get("view.emphasis_cycle")
        .expect("view.emphasis_cycle registered");
    assert!(!spec.bindings.is_empty(), "view.emphasis_cycle needs a default hotkey");
    let seq = KeySequence::parse(&spec.bindings[0]).expect("valid hotkey sequence");

    let mut km = Keymap::new();
    km.bind(KeyContext::Canvas, seq, "view.emphasis_cycle")
        .expect("bind hotkey");
    let Resolve::Command(resolved) = km.resolve(
        KeyEvent::new(Key::Char('s'), Modifiers::SHIFT),
        KeyContext::Canvas,
    ) else {
        panic!("expected Shift+S to resolve to view.emphasis_cycle");
    };
    let resolved = resolved.to_string();
    assert_eq!(resolved, "view.emphasis_cycle");

    // Starts in Normal and cycles Normal -> Dim -> Hide -> Normal.
    assert_eq!(app_handle.emphasis_mode(), EmphasisMode::Normal);
    for expected in [EmphasisMode::Dim, EmphasisMode::Hide, EmphasisMode::Normal] {
        let r = reg.invoke(&mut eng, &resolved, Params::new());
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(app_handle.emphasis_mode(), expected);
    }
}

// req: REQ_RTE_166
#[test]
fn req_rte_166_single_layer_highlight_and_dim_modes() {
    let (_dir, mut eng) = open_corpus_copy("req_rte_166");
    let reg = registry();
    let app_handle = reg.appearance();
    let base_snap = eng.snapshot().unwrap();
    let probe = Point::new(50_000_000, 50_000_000);
    let snap = two_layer_track_snapshot(&base_snap, probe);

    app_handle.set_emphasis_dim_factor(0.25);
    assert!(!invoke(&reg, &mut eng, "layer.set", &[("name", "F.Cu")]).is_error);

    // Single-layer (hide) mode follows active layer when switching during routing.
    assert!(!invoke(&reg, &mut eng, "view.emphasis", &[("mode", "hide")]).is_error);
    let hits_front = pick(probe, 100_000, &Filter::default(), &app_handle.get(), &snap);
    assert_eq!(hits_front.len(), 1);
    assert_eq!(hits_front[0].layer, LayerId::F_CU);

    // Switch active layer to B.Cu: emphasis follows the new active layer.
    assert!(!invoke(&reg, &mut eng, "layer.set", &[("name", "B.Cu")]).is_error);
    let app = app_handle.get();
    assert_eq!(app.emphasis_mode(), EmphasisMode::Hide);
    assert!(!is_layer_effectively_visible(&app, LayerId::F_CU));
    assert!(is_layer_effectively_visible(&app, LayerId::B_CU));
    let hits_back = pick(probe, 100_000, &Filter::default(), &app, &snap);
    assert_eq!(hits_back.len(), 1);
    assert_eq!(hits_back[0].layer, LayerId::B_CU);

    // Dim mode also follows active layer as it changes.
    assert!(!invoke(&reg, &mut eng, "view.emphasis", &[("mode", "dim")]).is_error);
    let app = app_handle.get();
    assert!((effective_layer_opacity(&app, LayerId::B_CU) - 1.0).abs() < 1e-6);
    assert!((effective_layer_opacity(&app, LayerId::F_CU) - 0.25).abs() < 1e-6);

    assert!(!invoke(&reg, &mut eng, "layer.toggle_pair", &[]).is_error);
    let app = app_handle.get();
    assert_eq!(app.active_layer(), LayerId::F_CU);
    assert!((effective_layer_opacity(&app, LayerId::F_CU) - 1.0).abs() < 1e-6);
    assert!((effective_layer_opacity(&app, LayerId::B_CU) - 0.25).abs() < 1e-6);
}
