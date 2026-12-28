//! The Footprint Generator panel (T3.154, REQ_LIB_065, ARCH_LIB_004, ARCH_API_005): the form
//! from a plug-in generator's schema, the preview made in a job, a plug-in's error shown, and
//! Save to Library. Each test works in its own temporary directory, removed when it ends.

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use egui::accesskit::Role;
use ticad_edit::commands::registry_with;
use ticad_edit::commands::script::PluginState;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_ui::panels::generator::{GeneratorPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;

/// Seven pads wait for as long as the gate file is there; thirteen raise.
const PLUGIN: &str = r#"import os
import time

import ticad

GATE = r"@GATE@"


@ticad.footprint_generator("panel_row", "Panel row", description="Pads for the panel test.", params=[
    {"name": "pins", "type": "int", "default": 2, "doc": "Number of pads"},
    {"name": "pad_pitch", "type": "length", "default": 1.27},
])
def panel_row(fp, pins, pad_pitch):
    if pins == 13:
        raise ValueError("thirteen pads is unlucky")
    while pins == 7 and os.path.exists(GATE):
        time.sleep(0.005)
    fp.name = "PANEL_%d" % pins
    fp.pad_row(range(1, pins + 1), at=(0, 0), step=(pad_pitch, 0), size=(0.6, 1.0))
"#;

/// A plug-in path and a project with one library, deleted on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_genpanel_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("plugins/panel_row")).expect("create plug-in");
        fs::create_dir_all(d.join("project/T3154Ui.pretty")).expect("create library");
        fs::write(
            d.join("project/fp-lib-table"),
            "(fp_lib_table\n  (lib (name \"T3154Ui\") (type \"KiCad\") (uri \"${KIPRJMOD}/T3154Ui.pretty\") (options \"\") (descr \"\"))\n)\n",
        )
        .expect("library table");
        fs::write(
            d.join("project/board.kicad_pcb"),
            "(kicad_pcb (version 20241229) (generator \"test\")\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)))\n",
        )
        .expect("board");
        let plugin = PLUGIN.replace("@GATE@", &d.join("gate").display().to_string());
        fs::write(d.join("plugins/panel_row/plugin.py"), plugin).expect("write plugin.py");
        fs::write(d.join("gate"), "").expect("gate");
        Scratch(d)
    }

    fn open_gate(&self) {
        fs::remove_file(self.0.join("gate")).expect("open the gate");
    }

    fn saved(&self, name: &str) -> PathBuf {
        self.0.join("project/T3154Ui.pretty").join(format!("{name}.kicad_mod"))
    }

    /// The panel, shown in the centre of an application on this project's board.
    fn open(&self) -> UiTestKit {
        let registry = registry_with(PluginState::new(vec![self.0.join("plugins")]));
        let mut engine = Engine::new();
        engine.set_dispatch(Arc::new(registry));
        let board = self.0.join("project/board.kicad_pcb");
        let reply = engine.invoke("board.open", Params::new().text("path", &board.display().to_string()));
        assert!(!reply.is_error, "board.open: {}", reply.text);
        let mut kit = UiTestKit::with_engine(engine, [1280, 1200]).expect("headless kit");
        kit.render_initial();
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID), "the panel is registered");
        assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
        kit
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(kit: &UiTestKit) -> Vec<String> {
    kit.widget_tree().into_iter().filter_map(|n| n.name).collect()
}

fn shows(kit: &UiTestKit, needle: &str) -> bool {
    names(kit).iter().any(|n| n.contains(needle))
}

/// Run frames until `done` holds; the panel's jobs answer in their own time.
#[track_caller]
fn wait_until(kit: &mut UiTestKit, what: &str, done: impl Fn(&mut UiTestKit) -> bool) {
    let start = Instant::now();
    let mut frame = 0u32;
    while start.elapsed() < Duration::from_secs(60) {
        kit.settle();
        frame += 1;
        if frame.is_multiple_of(10) {
            kit.feed_event(egui::Event::PointerMoved(egui::pos2(1.0 + (frame % 2) as f32, 1.0)));
        }
        if done(kit) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}; widgets: {:?}", names(kit));
}

#[track_caller]
fn wait_for(kit: &mut UiTestKit, needle: &str) {
    wait_until(kit, needle, |k| shows(k, needle));
}

#[track_caller]
fn widget(kit: &UiTestKit, role: Role, name: &str) -> AccessibleNode {
    kit.find_all_by_name(name)
        .into_iter()
        .find(|n| n.role == role)
        .unwrap_or_else(|| panic!("no {role:?} {name:?}; widgets: {:?}", names(kit)))
}

#[track_caller]
fn click(kit: &mut UiTestKit, role: Role, name: &str) {
    let node = widget(kit, role, name);
    assert!(!node.disabled, "{name} is disabled");
    kit.click_pos(node.bounds.expect("bounds").center());
    kit.settle();
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// Replace the text of the field `name` and commit it with Enter.
#[track_caller]
fn enter(kit: &mut UiTestKit, name: &str, text: &str) {
    click(kit, Role::TextInput, name);
    kit.feed_events(vec![key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Text(text.to_owned())]);
    kit.settle();
    kit.feed_event(key(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
}

fn pending(kit: &mut UiTestKit) -> bool {
    kit.shell_mut()
        .workspace
        .panel_mut::<GeneratorPanel>(PANEL_ID)
        .is_some_and(|p| p.is_pending_fetch())
}

fn save_enabled(kit: &UiTestKit) -> bool {
    !widget(kit, Role::Button, "Save to Library").disabled
}

fn pad_positions(file: PathBuf) -> Vec<i64> {
    let text = fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let (footprint, _) = ticad_model::read::read_footprint_file(&text).expect("saved footprint parses");
    footprint.pads.iter().map(|p| p.pos.x).collect()
}

// req: REQ_LIB_065
#[test]
fn req_lib_065_parameters_shown_as_form_with_live_preview() {
    let s = Scratch::new("live");
    let mut kit = s.open();

    // The form is the schema: a labelled field for each parameter, showing its default.
    wait_for(&mut kit, "Preview of PANEL_2");
    for label in ["Pins:", "Pad pitch:", "Pads for the panel test."] {
        assert!(shows(&kit, label), "{label} missing: {:?}", names(&kit));
    }
    widget(&kit, Role::TextInput, "Pins");
    widget(&kit, Role::TextInput, "Pad pitch");
    wait_for(&mut kit, "PANEL_2, pads: 2");

    // A new value is previewed.
    enter(&mut kit, "Pins", "3");
    wait_for(&mut kit, "PANEL_3, pads: 3");

    // A generator that has not finished does not hold up the UI: frames go on, another field
    // takes what is typed, and nothing can be saved from the overtaken preview.
    enter(&mut kit, "Pins", "7");
    wait_for(&mut kit, "Drawing the preview");
    enter(&mut kit, "Library", "T3154Ui");
    assert!(pending(&mut kit), "the generator is still running");
    assert!(!shows(&kit, "PANEL_7"));
    assert!(!save_enabled(&kit), "Save waits for the preview of the values");

    // Newer values overtake a run that would never end by itself.
    enter(&mut kit, "Pins", "5");
    wait_for(&mut kit, "PANEL_5, pads: 5");

    // And a slow one arrives when it is done.
    enter(&mut kit, "Pins", "7");
    wait_for(&mut kit, "Drawing the preview");
    s.open_gate();
    wait_for(&mut kit, "PANEL_7, pads: 7");

    // The plug-in's exception is shown with its file and line, and the application goes on.
    enter(&mut kit, "Pins", "13");
    wait_for(&mut kit, "thirteen pads is unlucky");
    for part in ["The preview could not be generated", "plugin.py, line 15", "plugin.reload"] {
        assert!(shows(&kit, part), "{part} missing: {:?}", names(&kit));
    }
    widget(&kit, Role::Button, "Reload Plugins");
    assert!(!save_enabled(&kit));
    enter(&mut kit, "Pins", "4");
    wait_for(&mut kit, "PANEL_4, pads: 4");

    // Save to Library writes what is previewed.
    enter(&mut kit, "Pad pitch", "2mm");
    wait_until(&mut kit, "the preview of the new pitch", |k| !pending(k) && save_enabled(k));
    click(&mut kit, Role::Button, "Save to Library");
    wait_for(&mut kit, "Saved T3154Ui:PANEL_4.");
    assert_eq!(pad_positions(s.saved("PANEL_4")), [-3_000_000, -1_000_000, 1_000_000, 3_000_000]);
}

// req: REQ_LIB_065
#[test]
fn req_lib_065_panel_refuses_bad_values_and_replaces_only_when_asked() {
    let s = Scratch::new("replace");
    s.open_gate();
    let mut kit = s.open();
    wait_for(&mut kit, "PANEL_2, pads: 2");
    assert!(!save_enabled(&kit), "no library yet");
    enter(&mut kit, "Library", "T3154Ui");
    enter(&mut kit, "Name", "MINE");

    // An invalid number is marked, with why, and changes nothing (UIG-098).
    enter(&mut kit, "Pins", "many");
    assert!(!pending(&mut kit));
    assert!(shows(&kit, "PANEL_2, pads: 2"));
    assert!(!save_enabled(&kit));
    enter(&mut kit, "Pins", "2");
    wait_until(&mut kit, "a valid form", |k| save_enabled(k));

    click(&mut kit, Role::Button, "Save to Library");
    wait_for(&mut kit, "Saved T3154Ui:MINE.");
    assert_eq!(pad_positions(s.saved("MINE")).len(), 2);

    // A footprint of that name is replaced only by the button that says so.
    enter(&mut kit, "Pins", "3");
    wait_for(&mut kit, "PANEL_3, pads: 3");
    click(&mut kit, Role::Button, "Save to Library");
    wait_for(&mut kit, "exists already");
    assert_eq!(pad_positions(s.saved("MINE")).len(), 2);
    click(&mut kit, Role::Button, "Replace Footprint");
    wait_for(&mut kit, "Saved T3154Ui:MINE.");
    assert_eq!(pad_positions(s.saved("MINE")).len(), 3);
}
