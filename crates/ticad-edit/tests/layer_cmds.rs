//! Acceptance and unit tests for active layer commands and layer hotkeys (T2.044).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::keymap::{Context, KeyEvent, KeySequence, Resolve};
use ticad_edit::layer_cmds::{default_layer_binding, PREF_LAYER_CYCLE_SKIP_HIDDEN};
use ticad_edit::prefs::PrefValue;
use ticad_edit::tl;
use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
use ticad_edit::EditorState;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::LayerId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_layer_cmds_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(dir: &Path, rel: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = manifest.join("../../corpus/boards").join(rel);
    let dst = dir.join(src.file_name().expect("corpus file name"));
    std::fs::copy(&src, &dst).expect("copy corpus board");
    dst
}

fn resolve_keymap_reply(
    reg: &ticad_edit::Registry,
    eng: &mut Engine,
    event: KeyEvent,
) -> ticad_engine::Reply {
    let km = reg.keymap();
    let mut guard = km.lock();
    let resolved = guard.resolve(event, Context::Canvas);
    let line = match resolved {
        Resolve::Command(cmd) => cmd.to_owned(),
        other => panic!("expected command for {event:?}, got {other:?}"),
    };
    drop(guard);
    let (id, params) = tl::parse_line(reg, &line)
        .expect("parse keymap command")
        .expect("non-empty keymap command");
    reg.invoke(eng, &id, params)
}

fn dispatch_keymap(
    reg: &ticad_edit::Registry,
    eng: &mut Engine,
    event: KeyEvent,
) -> String {
    let reply = resolve_keymap_reply(reg, eng, event);
    assert!(!reply.is_error, "{event:?} failed: {}", reply.text);
    reply.text
}

struct MockRouteTool {
    received: Arc<Mutex<Vec<Input>>>,
}

impl Tool for MockRouteTool {
    fn id(&self) -> &str {
        "route"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        self.received.lock().unwrap().push(input.clone());
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }
}

// req: REQ_UI_081
#[test]
fn req_ui_081_layer_hotkeys_set_active_layer() {
    let tmp = TempDir::new("req_ui_081");
    let board_path = copy_corpus_board(tmp.path(), "cm5_minima/CM5_MINIMA_3.kicad_pcb");

    let mut eng = Engine::new();
    eng.open(&board_path).expect("open 6-layer corpus board");
    let reg = registry();

    // Default layer hotkeys must live in preset/base bindings, not user overrides.
    let saved_keymap = reg.keymap().lock().to_text();
    assert!(
        !saved_keymap.lines().any(|line| line.contains("layer.")),
        "default layer.* bindings leaked into keymap overrides:\n{saved_keymap}"
    );

    // Verify 6 copper layers on the corpus board: F.Cu, In1.Cu..In4.Cu, B.Cu.
    let copper = eng.board().unwrap().copper_stack();
    assert_eq!(
        copper,
        vec![
            LayerId::F_CU,
            LayerId::inner(1),
            LayerId::inner(2),
            LayerId::inner(3),
            LayerId::inner(4),
            LayerId::B_CU,
        ]
    );

    // Default bindings exist for top, bottom, and every inner layer.
    assert_eq!(default_layer_binding(LayerId::F_CU).as_deref(), Some("PageUp"));
    assert_eq!(default_layer_binding(LayerId::B_CU).as_deref(), Some("PageDown"));
    for n in 1..=30 {
        let binding = default_layer_binding(LayerId::inner(n))
            .unwrap_or_else(|| panic!("missing default binding for In{n}.Cu"));
        assert!(
            KeySequence::parse(&binding).is_ok(),
            "invalid default binding '{binding}' for In{n}.Cu"
        );
    }

    // Exercise hotkeys via the registry keymap for every copper layer of the 6-layer board.
    dispatch_keymap(
        &reg,
        &mut eng,
        KeyEvent::new(
            ticad_edit::keymap::Key::PageDown,
            ticad_edit::keymap::Modifiers::NONE,
        ),
    );
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);

    dispatch_keymap(
        &reg,
        &mut eng,
        KeyEvent::new(
            ticad_edit::keymap::Key::PageUp,
            ticad_edit::keymap::Modifiers::NONE,
        ),
    );
    assert_eq!(reg.appearance().active_layer(), LayerId::F_CU);

    for n in 1..=4u8 {
        let ch = char::from_digit(u32::from(n), 10).unwrap();
        dispatch_keymap(
            &reg,
            &mut eng,
            KeyEvent::new(
                ticad_edit::keymap::Key::Char(ch),
                ticad_edit::keymap::Modifiers::ALT,
            ),
        );
        assert_eq!(reg.appearance().active_layer(), LayerId::inner(n));
    }

    // Direct command invocation `layer.set NAME` works and rejects unknown layers.
    let ok = reg.invoke(&mut eng, "layer.set", Params::new().text("name", "B.Cu"));
    assert!(!ok.is_error, "{}", ok.text);
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);

    let err = reg.invoke(&mut eng, "layer.set", Params::new().text("name", "NoSuch.Layer"));
    assert!(err.is_error);
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);

    // Syntactically valid copper layers not present on the 6-layer board must be rejected.
    let err_missing_inner = reg.invoke(&mut eng, "layer.set", Params::new().text("name", "In5.Cu"));
    assert!(err_missing_inner.is_error);
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);

    let err_alt5 = resolve_keymap_reply(
        &reg,
        &mut eng,
        KeyEvent::new(
            ticad_edit::keymap::Key::Char('5'),
            ticad_edit::keymap::Modifiers::ALT,
        ),
    );
    assert!(err_alt5.is_error);
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);
}

// req: REQ_UI_082
#[test]
fn req_ui_082_next_previous_and_pair_layer() {
    let tmp = TempDir::new("req_ui_082");
    let board_path = copy_corpus_board(tmp.path(), "cm5_minima/CM5_MINIMA_3.kicad_pcb");

    let mut eng = Engine::new();
    eng.open(&board_path).expect("open 6-layer corpus board");
    let reg = registry();

    // Default layer hotkeys must live in preset/base bindings, not user overrides.
    let saved_keymap = reg.keymap().lock().to_text();
    assert!(
        !saved_keymap.lines().any(|line| line.contains("layer.")),
        "default layer.* bindings leaked into keymap overrides:\n{saved_keymap}"
    );

    // Start on F.Cu.
    reg.invoke(&mut eng, "layer.set", Params::new().text("name", "F.Cu"));
    assert_eq!(reg.appearance().active_layer(), LayerId::F_CU);

    // Next and previous follow the board's layer list and wrap around.
    let layers: Vec<LayerId> = eng.board().unwrap().layers.iter().map(|d| d.id).collect();
    assert!(layers.len() > 6);

    dispatch_keymap(&reg, &mut eng, KeyEvent::char(']'));
    assert_eq!(reg.appearance().active_layer(), layers[1]);

    dispatch_keymap(&reg, &mut eng, KeyEvent::char('['));
    assert_eq!(reg.appearance().active_layer(), layers[0]);

    // Wrap backwards from index 0 to last layer, then forward back to index 0.
    dispatch_keymap(&reg, &mut eng, KeyEvent::char('['));
    assert_eq!(reg.appearance().active_layer(), *layers.last().unwrap());
    dispatch_keymap(&reg, &mut eng, KeyEvent::char(']'));
    assert_eq!(reg.appearance().active_layer(), layers[0]);

    // Skip hidden layers only when the preference says so.
    {
        let mut app = reg.appearance().get();
        app.set_active_layer(LayerId::F_CU);
        app.set_layer_visible(layers[1], false);
        reg.appearance().set(app);
    }
    // Default (skip_hidden = false): still visits hidden layer[1].
    reg.invoke(&mut eng, "layer.next", Params::new());
    assert_eq!(reg.appearance().active_layer(), layers[1]);

    // Enable skip_hidden: steps over hidden layers.
    reg.prefs()
        .set(PREF_LAYER_CYCLE_SKIP_HIDDEN, PrefValue::Bool(true))
        .expect("set skip_hidden preference");
    reg.invoke(&mut eng, "layer.set", Params::new().text("name", "F.Cu"));
    reg.invoke(&mut eng, "layer.next", Params::new());
    assert_ne!(reg.appearance().active_layer(), layers[1]);
    assert!(reg.appearance().get().is_layer_visible(reg.appearance().active_layer()));

    // Toggle pair: F.Cu <-> B.Cu by default, and custom pair In1.Cu <-> In2.Cu.
    reg.invoke(&mut eng, "layer.set", Params::new().text("name", "F.Cu"));
    dispatch_keymap(&reg, &mut eng, KeyEvent::char('v'));
    assert_eq!(reg.appearance().active_layer(), LayerId::B_CU);
    dispatch_keymap(&reg, &mut eng, KeyEvent::char('v'));
    assert_eq!(reg.appearance().active_layer(), LayerId::F_CU);

    let pair_reply = reg.invoke(
        &mut eng,
        "layer.pair",
        Params::new().text("a", "In1.Cu").text("b", "In2.Cu"),
    );
    assert!(!pair_reply.is_error, "{}", pair_reply.text);
    reg.invoke(&mut eng, "layer.set", Params::new().text("name", "In1.Cu"));
    reg.invoke(&mut eng, "layer.toggle_pair", Params::new());
    assert_eq!(reg.appearance().active_layer(), LayerId::inner(2));
    reg.invoke(&mut eng, "layer.toggle_pair", Params::new());
    assert_eq!(reg.appearance().active_layer(), LayerId::inner(1));

    // Works for 50 layers.
    let mut eng50 = Engine::new();
    let p50 = tmp.path().join("board50.kicad_pcb");
    eng50.new_board(&p50, 32, &[], None).expect("new 32-cu board");
    let reg50 = registry();
    while eng50.board().unwrap().layers.len() < 50 {
        let idx = eng50.board().unwrap().layers.len();
        let r = reg50.invoke(
            &mut eng50,
            "layer.add_user",
            Params::new()
                .text("name", &format!("Mech{idx}"))
                .text("function", "mechanical"),
        );
        assert!(!r.is_error, "{}", r.text);
    }
    assert_eq!(eng50.board().unwrap().layers.len(), 50);
    reg50.invoke(&mut eng50, "layer.set", Params::new().text("name", "F.Cu"));
    let mut visited = Vec::new();
    for _ in 0..50 {
        visited.push(reg50.appearance().active_layer());
        reg50.invoke(&mut eng50, "layer.next", Params::new());
    }
    assert_eq!(visited.len(), 50);
    assert_eq!(reg50.appearance().active_layer(), LayerId::F_CU);

    // During routing, layer change is passed to the active tool as Input::Layer.
    let received = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::new(Mutex::new(EditorState::new()));
    let snap = eng.snapshot().expect("snapshot");
    state.lock().unwrap().push_tool(
        Box::new(MockRouteTool {
            received: received.clone(),
        }),
        &snap,
    );
    let state_cb = state.clone();
    reg.layer_change().set_handler(move |e, layer| {
        if let Ok(s) = e.snapshot() {
            state_cb.lock().unwrap().on_input(&Input::Layer(layer), &s);
        }
    });

    reg.invoke(&mut eng, "layer.set", Params::new().text("name", "F.Cu"));
    reg.invoke(&mut eng, "layer.toggle_pair", Params::new());
    let events = received.lock().unwrap();
    assert!(
        events.contains(&Input::Layer(LayerId::B_CU)),
        "expected Input::Layer(B.Cu) in {events:?}"
    );
}
