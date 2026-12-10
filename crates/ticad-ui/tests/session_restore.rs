mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ticad_edit::appearance::Appearance;
use ticad_edit::prefs::PrefValue;
use ticad_edit::view::ViewState;
use ticad_model::layer::LayerId;
use ticad_model::units::Point;
use ticad_ui::app::HeadlessShell;
use ticad_ui::session_restore::{
    KEY_SESSION_MISSING_FILE, PREF_REOPEN_FILES, PREF_RESTORE_VIEW,
};
use ticad_ui::status::MessageSeverity;
use ticad_ui::Live;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad-session-{prefix}-{}-{seq}",
            std::process::id()
        ));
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

fn minimal_board_kicad() -> &'static str {
    "(kicad_pcb (version 20241229) (generator \"ticad\")\n  (general (thickness 1.6))\n  (layers\n    (0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n    (44 \"Edge.Cuts\" user)\n  )\n  (net 0 \"\")\n  (net 1 \"GND\")\n)\n"
}

fn write_board(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, minimal_board_kicad()).expect("write minimal board");
    path
}

fn pump_until(shell: &mut HeadlessShell, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut i = 0u64;
    while std::time::Instant::now() < deadline {
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
        i += 1;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(i * 16));
    }
}

fn pump_frames(shell: &mut HeadlessShell, frames: usize) {
    for i in 0..frames {
        std::thread::sleep(Duration::from_millis(15));
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis((i as u64 + 1) * 16));
    }
}

// req: REQ_UI_221
#[test]
fn req_ui_221_reopen_previous_files_setting() {
    let tmp = TempDir::new("reopen");
    let state_dir = tmp.path().join("state");
    let board_a = write_board(tmp.path(), "board_a.kicad_pcb");
    let board_b = write_board(tmp.path(), "board_b.kicad_pcb");

    // Session 1: open two boards and exit cleanly.
    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 1 starts");
        shell.shell.open_board(board_a.clone());
        shell.shell.open_board(board_b.clone());
        pump_until(&mut shell, |s| {
            s.shell.documents.len() == 2
                && s.shell.state.snapshot.is_some()
                && s.shell.state.board_path.as_deref() == Some(board_b.as_path())
        });
        assert_eq!(shell.shell.documents.len(), 2);
    }

    // Session 2: setting ON (default true) -> both boards are reopened.
    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 2 starts");
        pump_until(&mut shell, |s| {
            s.shell.documents.len() == 2
                && s.shell
                    .documents
                    .slots()
                    .iter()
                    .all(|slot| slot.path.is_some())
        });
        let paths: Vec<PathBuf> = shell
            .shell
            .documents
            .slots()
            .iter()
            .filter_map(|s| s.path.clone())
            .collect();
        assert_eq!(paths, vec![board_a.clone(), board_b.clone()]);

        // Turn the setting OFF for the next session.
        let prefs = shell.shell.state.prefs_handle().expect("prefs handle");
        prefs
            .set(PREF_REOPEN_FILES, PrefValue::Bool(false))
            .expect("set reopen_files false");
        prefs.flush().expect("flush prefs");
    }

    // Session 3: setting OFF -> no boards are reopened.
    {
        let live = Live {
            state_dir: Some(state_dir),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 3 starts");
        pump_frames(&mut shell, 6);
        assert!(
            shell.shell.documents.is_empty(),
            "expected no boards reopened when {PREF_REOPEN_FILES} is false"
        );
    }
}

// req: REQ_UI_222
#[test]
fn req_ui_222_restore_view_and_layer_state_setting() {
    let tmp = TempDir::new("view-layer");
    let state_dir = tmp.path().join("state");
    let board_a = write_board(tmp.path(), "board_a.kicad_pcb");

    let expected_view = ViewState {
        center: Point::new(12_345_000, -6_789_000),
        nm_per_px: 42_500.0,
        rotation_deg: 90.0,
        mirrored: true,
    };
    let named_view = ViewState {
        center: Point::new(1_000_000, 2_000_000),
        nm_per_px: 15_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let mut expected_appearance = Appearance::default();
    expected_appearance.set_layer_visible(LayerId::F_CU, false);
    expected_appearance.set_layer_opacity(LayerId::B_CU, 0.45);
    expected_appearance.set_active_layer(LayerId::B_CU);

    // Session 1: open board_a, customise view, appearance, and named view, then exit.
    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 1 starts");
        shell.shell.open_board(board_a.clone());
        pump_until(&mut shell, |s| s.shell.state.snapshot.is_some());

        let vh = shell.shell.state.view_handle().expect("view_handle");
        vh.set_state(named_view.clone());
        vh.save_named_view("zoomed").expect("save named view");
        vh.set_state(expected_view.clone());

        let ah = shell
            .shell
            .state
            .appearance_handle()
            .expect("appearance_handle");
        ah.set(expected_appearance.clone());

        pump_frames(&mut shell, 3);
    }

    // Session 2: setting ON (default true) -> view, layer appearance, and named views restored.
    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 2 starts");
        pump_until(&mut shell, |s| {
            s.shell.documents.len() == 1 && s.shell.state.snapshot.is_some()
        });

        let vh = shell.shell.state.view_handle().expect("view_handle");
        assert_eq!(vh.state(), expected_view);
        assert_eq!(vh.named_view("zoomed"), Some(named_view.clone()));

        let ah = shell
            .shell
            .state
            .appearance_handle()
            .expect("appearance_handle");
        let restored_app = ah.get();
        assert!(!restored_app.is_layer_visible(LayerId::F_CU));
        assert!((restored_app.layer_opacity(LayerId::B_CU) - 0.45).abs() < 1e-6);
        assert_eq!(restored_app.active_layer(), LayerId::B_CU);

        // Turn view/layer restore OFF for the next session.
        let prefs = shell.shell.state.prefs_handle().expect("prefs handle");
        prefs
            .set(PREF_RESTORE_VIEW, PrefValue::Bool(false))
            .expect("set restore_view false");
        prefs.flush().expect("flush prefs");
    }

    // Session 3: setting OFF -> file reopened, but view & layer state use defaults.
    {
        let live = Live {
            state_dir: Some(state_dir),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 3 starts");
        pump_until(&mut shell, |s| {
            s.shell.documents.len() == 1 && s.shell.state.snapshot.is_some()
        });

        let vh = shell.shell.state.view_handle().expect("view_handle");
        assert_ne!(vh.state(), expected_view);
        assert_eq!(vh.state().rotation_deg, 0.0);
        assert!(!vh.state().mirrored);
        assert!(vh.named_view("zoomed").is_none());

        let ah = shell
            .shell
            .state
            .appearance_handle()
            .expect("appearance_handle");
        let default_app = ah.get();
        assert!(default_app.is_layer_visible(LayerId::F_CU));
        assert_eq!(default_app.active_layer(), LayerId::F_CU);
    }
}

#[test]
fn session_restore_missing_file_shows_message_bar_not_dialog() {
    let tmp = TempDir::new("missing");
    let state_dir = tmp.path().join("state");
    let board_a = write_board(tmp.path(), "board_a.kicad_pcb");
    let board_b = write_board(tmp.path(), "board_b.kicad_pcb");

    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 1 starts");
        shell.shell.open_board(board_a.clone());
        shell.shell.open_board(board_b.clone());
        pump_until(&mut shell, |s| {
            s.shell.documents.len() == 2 && s.shell.state.snapshot.is_some()
        });
    }

    // Remove board_b before starting the next session.
    std::fs::remove_file(&board_b).expect("remove board_b");

    let live = Live {
        state_dir: Some(state_dir),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 2 starts");
    pump_until(&mut shell, |s| {
        s.shell.documents.len() == 1 && s.shell.state.snapshot.is_some()
    });

    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_a.as_path())
    );
    let msgs = shell.shell.state.messages.messages();
    assert!(
        msgs.iter().any(|m| {
            m.severity == MessageSeverity::Warning
                && m.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with(KEY_SESSION_MISSING_FILE))
        }),
        "expected a warning message bar for missing file, got: {msgs:?}"
    );
    assert!(
        shell.shell.documents.pending_close_confirmation().is_none()
            && !shell.shell.preferences.is_open()
            && !shell.shell.board_setup.is_open(),
        "missing file must not open a modal dialog"
    );
}

#[test]
fn session_restore_cli_board_takes_precedence() {
    let tmp = TempDir::new("cli-precedence");
    let state_dir = tmp.path().join("state");
    let board_a = write_board(tmp.path(), "board_a.kicad_pcb");
    let board_b = write_board(tmp.path(), "board_b.kicad_pcb");

    {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1200, 800], live).expect("session 1 starts");
        shell.shell.open_board(board_a.clone());
        pump_until(&mut shell, |s| s.shell.state.snapshot.is_some());
    }

    // Start session 2 with board_b passed on the command line.
    let live = Live {
        state_dir: Some(state_dir),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(Some(board_b.clone()), [1200, 800], live)
        .expect("session 2 starts");
    pump_until(&mut shell, |s| s.shell.state.snapshot.is_some());
    pump_frames(&mut shell, 4);

    assert_eq!(shell.shell.documents.len(), 1);
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_b.as_path())
    );
}
