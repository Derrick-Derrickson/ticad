//! Canvas antialiasing preference integration test (REQ_UI_003).

use std::path::PathBuf;
use std::time::Duration;
use ticad_engine::command::Params;
use ticad_render::{Antialiasing, PREF_ANTIALIASING};
use ticad_ui::app::HeadlessShell;

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn exec(shell: &HeadlessShell, line: &str) {
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, line).expect("exec line");
    assert!(!r.reply.is_error, "'{line}' failed: {}", r.reply.text);
}

// req: REQ_UI_003
#[test]
fn req_ui_003_pref_switches_canvas_antialiasing_at_runtime() {
    let pcb = TempFile(
        std::env::temp_dir().join(format!("ticad_ui_aa_{}.kicad_pcb", std::process::id())),
    );
    let _ = std::fs::remove_file(&pcb.0);

    let mut shell = HeadlessShell::new(None, [640, 480]).expect("headless shell starts");
    exec(&shell, &format!("board.new path=\"{}\"", pcb.0.display()));
    exec(&shell, "outline 0,0 20,20");
    exec(&shell, "track F.Cu 2,2 18,18 w1.5");
    // The status bar shows the size of the recovery journal, which a thread of its own writes
    // behind the commands. Wait for it, so that every frame here shows the same size.
    let state = &mut shell.shell.state;
    state.handle.flush_journal();
    state.journal_size = state.handle.journal_size();
    state.status.journal_bytes = state.journal_size;
    shell.render_initial();

    // Default schema value is high.
    let reply = shell
        .shell
        .state
        .handle
        .invoke("prefs.get", Params::new().text("path", PREF_ANTIALIASING))
        .recv()
        .unwrap();
    assert!(!reply.is_error, "prefs.get failed: {}", reply.text);
    assert_eq!(reply.text, "high");
    assert_eq!(shell.shell.state.antialiasing, Antialiasing::High);
    let rgba_high = shell.screenshot_rgba();

    // Switch to off at run time via prefs.set -> canvas output changes.
    let reply = shell
        .shell
        .state
        .handle
        .invoke(
            "prefs.set",
            Params::new()
                .text("path", PREF_ANTIALIASING)
                .text("value", "off"),
        )
        .recv()
        .unwrap();
    assert!(!reply.is_error, "prefs.set off failed: {}", reply.text);
    assert!(
        shell.step_idle(Duration::from_millis(32)),
        "changing display.antialiasing must trigger a redraw"
    );
    assert_eq!(shell.shell.state.antialiasing, Antialiasing::Off);
    let rgba_off = shell.screenshot_rgba();
    assert_ne!(
        rgba_off, rgba_high,
        "canvas output must differ between High and Off"
    );

    // Switch to fast at run time -> canvas output changes from both Off and High.
    let reply = shell
        .shell
        .state
        .handle
        .invoke(
            "prefs.set",
            Params::new()
                .text("path", PREF_ANTIALIASING)
                .text("value", "fast"),
        )
        .recv()
        .unwrap();
    assert!(!reply.is_error, "prefs.set fast failed: {}", reply.text);
    assert!(shell.step_idle(Duration::from_millis(48)));
    assert_eq!(shell.shell.state.antialiasing, Antialiasing::Fast);
    let rgba_fast = shell.screenshot_rgba();
    assert_ne!(
        rgba_fast, rgba_off,
        "canvas output must differ between Fast and Off"
    );
    assert_ne!(
        rgba_fast, rgba_high,
        "canvas output must differ between Fast and High"
    );

    // Reset back to default (high) -> restores High output.
    let reply = shell
        .shell
        .state
        .handle
        .invoke("prefs.reset", Params::new().text("path", PREF_ANTIALIASING))
        .recv()
        .unwrap();
    assert!(!reply.is_error, "prefs.reset failed: {}", reply.text);
    assert!(shell.step_idle(Duration::from_millis(64)));
    assert_eq!(shell.shell.state.antialiasing, Antialiasing::High);
    let rgba_reset = shell.screenshot_rgba();
    assert_eq!(
        rgba_reset, rgba_high,
        "resetting display.antialiasing must restore High output"
    );
}
