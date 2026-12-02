//! Layer visibility presets acceptance tests (REQ_UI_083, REQ_UI_084, REQ_UI_085).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::appearance::ObjectClass;
use ticad_edit::commands::registry;
use ticad_edit::keymap::{Context, KeyEvent, Resolve};
use ticad_edit::vis_presets::{invoke_bound_command, preset_command};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::LayerId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_vis_presets_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_corpus_copy(board_dir_name: &str, pcb_name: &str, tag: &str) -> (TempDir, Engine) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards").join(board_dir_name))
        .find(|p| p.is_dir())
        .expect("corpus board directory not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).expect("read corpus dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let name = entry.file_name();
        if path.is_file() && !name.to_string_lossy().starts_with('~') {
            std::fs::copy(&path, dir.0.join(name)).expect("copy corpus file");
        }
    }
    let mut eng = Engine::new();
    eng.open(&dir.0.join(pcb_name)).expect("open corpus copy");
    (dir, eng)
}

fn call(reg: &Registry, eng: &mut Engine, id: &str, kvs: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in kvs {
        p = p.text(k, v);
    }
    reg.invoke(eng, id, p)
}

// req: REQ_UI_083
#[test]
fn req_ui_083_builtin_and_user_presets() {
    let (_dir4, mut eng4) = open_corpus_copy(
        "kit-dev-coldfire-xilinx_5213",
        "kit-dev-coldfire-xilinx_5213.kicad_pcb",
        "req083_4layer",
    );
    let reg = registry();

    // Built-in presets are listed.
    let list_reply = call(&reg, &mut eng4, "view.preset_list", &[]);
    assert!(!list_reply.is_error, "{}", list_reply.text);
    for name in ["all", "front", "back", "copper", "inner"] {
        assert!(
            list_reply.text.contains(name),
            "expected built-in preset '{name}' in list: {}",
            list_reply.text
        );
    }

    // Apply "front": front layers visible, back and inner hidden, back-only classes hidden.
    let r = call(&reg, &mut eng4, "view.preset", &[("name", "front")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg.appearance().get();
    assert!(app.is_layer_visible(LayerId::F_CU));
    assert!(app.is_layer_visible(LayerId::F_SILKS));
    assert!(!app.is_layer_visible(LayerId::B_CU));
    assert!(!app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_class_visible(ObjectClass::PadFront));
    assert!(!app.is_class_visible(ObjectClass::PadBack));

    // Apply "back": back layers visible, front and inner hidden.
    let r = call(&reg, &mut eng4, "view.preset", &[("name", "back")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg.appearance().get();
    assert!(app.is_layer_visible(LayerId::B_CU));
    assert!(app.is_layer_visible(LayerId::B_SILKS));
    assert!(!app.is_layer_visible(LayerId::F_CU));
    assert!(!app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_class_visible(ObjectClass::PadBack));
    assert!(!app.is_class_visible(ObjectClass::PadFront));

    // Apply "copper": all copper layers visible, silkscreen hidden.
    let r = call(&reg, &mut eng4, "view.preset", &[("name", "copper")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg.appearance().get();
    assert!(app.is_layer_visible(LayerId::F_CU));
    assert!(app.is_layer_visible(LayerId::B_CU));
    assert!(app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_layer_visible(LayerId::inner(2)));
    assert!(!app.is_layer_visible(LayerId::F_SILKS));
    assert!(!app.is_layer_visible(LayerId::B_SILKS));
    assert!(app.is_class_visible(ObjectClass::Track));
    assert!(!app.is_class_visible(ObjectClass::Reference));

    // Apply "inner": only inner copper layers visible.
    let r = call(&reg, &mut eng4, "view.preset", &[("name", "inner")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg.appearance().get();
    assert!(!app.is_layer_visible(LayerId::F_CU));
    assert!(!app.is_layer_visible(LayerId::B_CU));
    assert!(app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_layer_visible(LayerId::inner(2)));

    // Apply "all": all board layers and all object classes visible.
    let r = call(&reg, &mut eng4, "view.preset", &[("name", "all")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg.appearance().get();
    assert!(app.is_layer_visible(LayerId::F_CU));
    assert!(app.is_layer_visible(LayerId::B_CU));
    assert!(app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_layer_visible(LayerId::F_SILKS));
    assert!(app.is_class_visible(ObjectClass::Reference));

    // Create a custom appearance state on the 4-layer board: F.Cu + all inner copper, hide B.Cu and Track=off? No, Via=off.
    assert!(!call(&reg, &mut eng4, "view.preset", &[("name", "copper")]).is_error);
    reg.appearance().set_layer_visible(LayerId::B_CU, false);
    reg.appearance().set_class_visible(ObjectClass::Via, false);

    // Save as user preset.
    let r = call(&reg, &mut eng4, "view.preset_save", &[("name", "routing_top_inner")]);
    assert!(!r.is_error, "{}", r.text);

    // Refuses overwriting a built-in preset name.
    assert!(call(&reg, &mut eng4, "view.preset_save", &[("name", "front")]).is_error);

    // Switch away to "all", then apply user preset on a 2-layer board (role-based mapping).
    assert!(!call(&reg, &mut eng4, "view.preset", &[("name", "all")]).is_error);
    let (_dir2, mut eng2) = open_corpus_copy("pic_programmer", "pic_programmer.kicad_pcb", "req083_2layer");
    let r = call(&reg, &mut eng2, "view.preset", &[("name", "routing_top_inner")]);
    assert!(!r.is_error, "{}", r.text);
    let app2 = reg.appearance().get();
    assert!(app2.is_layer_visible(LayerId::F_CU));
    assert!(!app2.is_layer_visible(LayerId::B_CU));
    assert!(!app2.is_layer_visible(LayerId::F_SILKS));
    assert!(app2.is_class_visible(ObjectClass::Track));
    assert!(!app2.is_class_visible(ObjectClass::Via));
}

// req: REQ_UI_084
#[test]
fn req_ui_084_preset_by_hotkey() {
    let (_dir, mut eng) = open_corpus_copy("pic_programmer", "pic_programmer.kicad_pcb", "req084");
    let reg = registry();
    eng.set_dispatch(Arc::new(registry()));

    // Save two user presets with distinct visibility.
    assert!(!call(&reg, &mut eng, "view.preset", &[("name", "front")]).is_error);
    assert!(!call(&reg, &mut eng, "view.preset_save", &[("name", "my_front")]).is_error);

    assert!(!call(&reg, &mut eng, "view.preset", &[("name", "back")]).is_error);
    assert!(!call(&reg, &mut eng, "view.preset_save", &[("name", "my_back")]).is_error);

    // Bind hotkeys to each preset.
    let cmd_front = preset_command("my_front");
    let cmd_back = preset_command("my_back");
    assert!(!call(&reg, &mut eng, "keys.bind", &[("command", &cmd_front), ("key", "F6")]).is_error);
    assert!(!call(&reg, &mut eng, "keys.bind", &[("command", &cmd_back), ("key", "F7")]).is_error);

    // Pressing F6 resolves to my_front and applies it.
    let resolved = {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        match km.resolve(KeyEvent::new(ticad_edit::keymap::Key::F(6), ticad_edit::keymap::Modifiers::NONE), Context::Canvas) {
            Resolve::Command(s) => s.to_owned(),
            other => panic!("expected Resolve::Command, got {other:?}"),
        }
    };
    let r = invoke_bound_command(&reg, &mut eng, &resolved);
    assert!(!r.is_error, "{}", r.text);
    assert!(reg.appearance().get().is_layer_visible(LayerId::F_CU));
    assert!(!reg.appearance().get().is_layer_visible(LayerId::B_CU));

    // Pressing F7 resolves to my_back and applies it.
    let resolved = {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        match km.resolve(KeyEvent::new(ticad_edit::keymap::Key::F(7), ticad_edit::keymap::Modifiers::NONE), Context::Canvas) {
            Resolve::Command(s) => s.to_owned(),
            other => panic!("expected Resolve::Command, got {other:?}"),
        }
    };
    let r = invoke_bound_command(&reg, &mut eng, &resolved);
    assert!(!r.is_error, "{}", r.text);
    assert!(!reg.appearance().get().is_layer_visible(LayerId::F_CU));
    assert!(reg.appearance().get().is_layer_visible(LayerId::B_CU));

    // MRU cycling switches back to my_front (the previous user preset).
    let r = call(&reg, &mut eng, "view.preset_cycle", &[]);
    assert!(!r.is_error, "{}", r.text);
    assert!(reg.appearance().get().is_layer_visible(LayerId::F_CU));
    assert!(!reg.appearance().get().is_layer_visible(LayerId::B_CU));
}

// req: REQ_UI_085
#[test]
fn req_ui_085_preset_import_export_round_trip() {
    let (dir, mut eng) = open_corpus_copy(
        "kit-dev-coldfire-xilinx_5213",
        "kit-dev-coldfire-xilinx_5213.kicad_pcb",
        "req085",
    );
    let reg = registry();

    // Configure a custom visibility state and save it.
    assert!(!call(&reg, &mut eng, "view.preset", &[("name", "copper")]).is_error);
    reg.appearance().set_layer_visible(LayerId::F_CU, false);
    reg.appearance().set_class_visible(ObjectClass::Zone, false);
    assert!(!call(&reg, &mut eng, "view.preset_save", &[("name", "inner_and_back")]).is_error);

    let export_path = dir.0.join("inner_and_back.layerset");
    let export_str = export_path.to_str().unwrap();
    let r = call(
        &reg,
        &mut eng,
        "view.preset_export",
        &[("name", "inner_and_back"), ("file", export_str)],
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(export_path.is_file(), "exported file should exist");

    // Import into a fresh registry under a new name and verify identical appearance.
    let reg2 = registry();
    let r = call(
        &reg2,
        &mut eng,
        "view.preset_import",
        &[("file", export_str), ("name", "reimported")],
    );
    assert!(!r.is_error, "{}", r.text);

    let r = call(&reg2, &mut eng, "view.preset", &[("name", "reimported")]);
    assert!(!r.is_error, "{}", r.text);
    let app = reg2.appearance().get();
    assert!(!app.is_layer_visible(LayerId::F_CU));
    assert!(app.is_layer_visible(LayerId::B_CU));
    assert!(app.is_layer_visible(LayerId::inner(1)));
    assert!(app.is_layer_visible(LayerId::inner(2)));
    assert!(!app.is_layer_visible(LayerId::F_SILKS));
    assert!(app.is_class_visible(ObjectClass::Track));
    assert!(!app.is_class_visible(ObjectClass::Zone));
}
