//! Library browser parameter filtering (T4.033, REQ_LIB_102, UIG-098, UIG-101, UIG-103).

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::UiTestKit;
use ticad_ui::panels::library_filter::{LibraryFilterPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;

/// A board with a project library of three capacitors, removed on drop.
struct Project(PathBuf);

impl Project {
    fn new() -> Project {
        let dir = std::env::temp_dir().join(format!("ticad-ui-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = dir.join("caps.pretty");
        std::fs::create_dir_all(&lib).unwrap();
        for (name, value) in [("C1", "10nF"), ("C2", "100nF"), ("C3", "1uF")] {
            // A parameter name of its own, so parts of the machine's global table never match.
            let src = format!("(footprint \"{name}\" (layer \"F.Cu\") (property \"T4033Cap\" \"{value}\" (at 0 0 0) (layer \"F.Fab\")))\n");
            std::fs::write(lib.join(format!("{name}.kicad_mod")), src).unwrap();
        }
        std::fs::write(dir.join("board.kicad_pcb"), "(kicad_pcb (version 20241229) (generator \"test\"))\n").unwrap();
        std::fs::write(
            dir.join("fp-lib-table"),
            "(fp_lib_table (lib (name \"T4033Caps\") (type \"KiCad\") (uri \"${KIPRJMOD}/caps.pretty\") (options \"\") (descr \"\")))\n",
        )
        .unwrap();
        Project(dir)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parts(kit: &mut UiTestKit) -> Option<Vec<String>> {
    kit.shell_mut()
        .workspace
        .panel::<LibraryFilterPanel>(PANEL_ID)
        .and_then(LibraryFilterPanel::listed_parts)
}

fn wait_for(kit: &mut UiTestKit, done: impl Fn(&[String]) -> bool) -> Vec<String> {
    let mut last = None;
    for _ in 0..500 {
        kit.settle();
        last = parts(kit);
        if let Some(list) = last.as_ref().filter(|l| done(l)) {
            return list.clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out; listed {last:?}");
}

fn type_text(kit: &mut UiTestKit, text: &str) {
    kit.feed_event(egui::Event::Text(text.to_owned()));
    kit.settle();
}

fn caps(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("T4033Caps:{n}")).collect()
}

// req: REQ_LIB_102
#[test]
fn req_lib_102_library_filter_row_filters_as_the_user_types() {
    let project = Project::new();
    // The panel reads the global library table too: keep this machine's libraries out, so that
    // loading does not depend on what is installed.
    let config = project.0.join("config");
    std::fs::create_dir_all(&config).unwrap();
    // SAFETY: this binary has one test and the shell has not started, so no other thread reads
    // the environment.
    unsafe {
        for name in ["XDG_CONFIG_HOME", "HOME", "APPDATA"] {
            std::env::set_var(name, &config);
        }
    }
    let mut kit = UiTestKit::new(Some(&project.0.join("board.kicad_pcb")), [1280, 800]).expect("headless kit");
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID), "the library browser is registered");
    assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait_for(&mut kit, |l| caps(&["C1", "C2", "C3"]).iter().all(|c| l.contains(c)));

    kit.click_by_name("Filter parameter").expect("parameter choice");
    kit.settle();
    kit.click_by_name("T4033Cap").expect("the library's parameter is offered");
    kit.settle();
    kit.click_by_name("Filter operator").expect("operator choice");
    kit.settle();
    kit.click_by_name(">=").expect(">= is offered");
    kit.settle();
    let field = kit.click_by_name("Filter value").expect("value field");
    kit.settle();

    // The list narrows with each keystroke: no Enter.
    type_text(&mut kit, "1");
    wait_for(&mut kit, |l| l.is_empty());
    assert!(
        kit.widget_tree().iter().any(|n| n.name.as_deref().is_some_and(|s| s.contains("No parts match"))),
        "an empty result says why"
    );
    type_text(&mut kit, "00 nF");
    assert_eq!(wait_for(&mut kit, |l| !l.is_empty()), caps(&["C2", "C3"]));

    // The filter row is above the table.
    let row = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref().is_some_and(|s| s.starts_with("T4033Caps:C2")))
        .expect("table row");
    assert!(field.bounds.expect("field bounds").max.y <= row.bounds.expect("row bounds").min.y);

    // An invalid value gives a reason and keeps the last result.
    kit.click_by_name("Filter value").expect("value field");
    type_text(&mut kit, "x");
    assert!(kit.widget_tree().iter().any(|n| n.name.as_deref().is_some_and(|s| s.starts_with("Enter a number"))));
    assert_eq!(wait_for(&mut kit, |_| true), caps(&["C2", "C3"]));
}
