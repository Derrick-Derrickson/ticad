//! Acceptance tests for resuming an in-progress edit from the recovery journal
//! (T2.582, REQ_UI_181, ARCH_IO_006, ARCH_UI_006).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_edit::tool_state::{encode_tool_state, DrawToolState, MoveToolState, ToolState};
use ticad_edit::{Input, Key, Modifiers};
use ticad_engine::Engine;
use ticad_project::{board_hash, Journal, RecordPayload};
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::app::HeadlessShell;
use ticad_ui::recovery_resume::{KEY_RECOVERY_DROPPED, KEY_RECOVERY_RESUMED};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad_ui_resume_{prefix}_{}_{id}",
            std::process::id()
        ));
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

fn build_saved_board(dir: &Path) -> (PathBuf, Vec<u8>) {
    let board_path = dir.join("board.kicad_pcb");
    let mut e = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("R1", 10.0, 20.0)
        .smd2("R2", 40.0, 20.0)
        .net("SIG", &[("R1", "2"), ("R2", "1")])
        .build();
    e.save(Some(&board_path)).expect("save");
    e.close_clean().expect("close_clean");
    let bytes = std::fs::read(&board_path).expect("read saved board");
    (board_path, bytes)
}

fn write_tool_state_journal(board_path: &Path, saved_bytes: &[u8], state: &ToolState) {
    let hash = board_hash(saved_bytes);
    let mut j = Journal::create(board_path, hash, 0).expect("create journal");
    let (tool, steps) = encode_tool_state(state);
    j.append_record(&RecordPayload::ToolState {
        tool,
        steps,
        timestamp_ms: 1_700_000_000_000,
    })
    .expect("append ToolState");
    j.flush_and_sync().expect("sync journal");
}

// req: REQ_UI_181
#[test]
fn req_ui_181_edit_in_progress_resumed_for_route_draw_and_move() {
    // 1. Route: partly routed track is back as the active route with its fixed segments and
    //    settings, message bar names it, and Escape cancels it.
    {
        let dir = TempDir::new("route");
        let (board_path, _saved_bytes) = build_saved_board(dir.path());
        {
            let mut e = Engine::new();
            e.open(&board_path).expect("open");
            e.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
            e.route_to(18.0, 20.0).expect("route_to");
            e.flush_journal();
            // Drop without close_clean to simulate crash while route is active.
            std::mem::forget(e);
        }

        let mut shell =
            HeadlessShell::new(Some(board_path.clone()), [800, 600]).expect("open in shell");
        assert!(
            shell.shell.state.handle.has_active_route(),
            "route session must be active on Engine after recovery"
        );
        assert_eq!(
            shell.shell.state.editor.active_tool_id(),
            Some("route"),
            "route tool must be active in EditorState after recovery"
        );
        let msg = shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .find(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESUMED))
            .expect("message bar must name resumed route");
        assert!(
            msg.text.to_lowercase().contains("route"),
            "message bar text should name route: {}",
            msg.text
        );

        // Preview draws the resumed route's fixed segments on the canvas.
        let preview = shell.shell.state.editor.preview();
        assert!(
            !preview.is_empty(),
            "resumed route preview must draw its fixed segments"
        );
        let hint_before = shell
            .shell
            .state
            .editor
            .active_tool()
            .and_then(|t| t.status_hint())
            .expect("status hint");
        assert!(
            hint_before.contains("1 segment(s)"),
            "expected 1 segment(s) in status hint, got: {hint_before}"
        );

        // A rejected route.to click must not inflate the status hint's segment count.
        let snap = shell.shell.state.snapshot.clone().expect("snapshot");
        let click_step = shell.shell.state.editor.on_input(
            &Input::Point(ticad_model::Point::mm(-50.0, -50.0)),
            &snap,
        );
        for cmd in click_step.commands {
            let _ = shell.shell.state.handle.invoke_wait(&cmd.id, cmd.params);
        }
        let hint_after = shell
            .shell
            .state
            .editor
            .active_tool()
            .and_then(|t| t.status_hint())
            .expect("status hint");
        assert!(
            hint_after.contains("1 segment(s)"),
            "rejected route.to must not inflate segment count, got: {hint_after}"
        );

        // Escape cancels the resumed route as usual.
        let snap = shell.shell.state.snapshot.clone().expect("snapshot");
        let step = shell.shell.state.editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
        for cmd in step.commands {
            let _ = shell.shell.state.handle.invoke_wait(&cmd.id, cmd.params);
        }
        assert_ne!(shell.shell.state.editor.active_tool_id(), Some("route"));
        assert!(!shell.shell.state.handle.has_active_route());
    }

    // 2. Draw: partly drawn polygon/graphic is back in DrawTool, message bar names it, Escape cancels.
    {
        let dir = TempDir::new("draw");
        let (board_path, saved_bytes) = build_saved_board(dir.path());
        let draw_state = ToolState::Draw(DrawToolState {
            shape: "polygon".to_owned(),
            target: "graphic".to_owned(),
            layer_override: Some("F.SilkS".to_owned()),
            width_nm: Some(200_000),
            zone_net: String::new(),
            zone_layers: Vec::new(),
            zone_settings: String::new(),
            points: vec![[5_000_000, 5_000_000], [15_000_000, 5_000_000]],
        });
        write_tool_state_journal(&board_path, &saved_bytes, &draw_state);

        let mut shell =
            HeadlessShell::new(Some(board_path.clone()), [800, 600]).expect("open draw in shell");
        assert_eq!(shell.shell.state.editor.active_tool_id(), Some("draw"));
        assert_eq!(
            shell.shell.state.editor.persist_tool_state(),
            Some(draw_state),
            "DrawTool must resume with its exact points and settings"
        );
        let msg = shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .find(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESUMED))
            .expect("message bar must name resumed draw");
        assert!(
            msg.text.to_lowercase().contains("draw"),
            "message bar text should name draw: {}",
            msg.text
        );

        let snap = shell.shell.state.snapshot.clone().expect("snapshot");
        // First Escape cancels the in-progress points; second Escape exits DrawTool.
        let _ = shell.shell.state.editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
        assert!(
            shell.shell.state.editor.persist_tool_state().is_none(),
            "first Escape must clear the in-progress draw points"
        );
        let _ = shell.shell.state.editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
        assert_ne!(shell.shell.state.editor.active_tool_id(), Some("draw"));
    }

    // 3. Move: in-progress move is back in MoveTool, message bar names it, Escape cancels.
    {
        let dir = TempDir::new("move");
        let (board_path, saved_bytes) = build_saved_board(dir.path());
        let mut e = Engine::new();
        e.open(&board_path).expect("open");
        let r1_uuid = e
            .board()
            .unwrap()
            .footprints
            .iter()
            .find(|f| f.reference == "R1")
            .unwrap()
            .uuid
            .clone();
        e.close_clean().expect("close");

        let move_state = ToolState::Move(MoveToolState {
            item_uuids: vec![r1_uuid],
            anchor: [10_000_000, 20_000_000],
            offset: [3_000_000, -2_000_000],
            mode: "interactive".to_owned(),
            move_each: false,
            active_index: 0,
            recorded_deltas: Vec::new(),
        });
        write_tool_state_journal(&board_path, &saved_bytes, &move_state);

        let mut shell =
            HeadlessShell::new(Some(board_path.clone()), [800, 600]).expect("open move in shell");
        assert_eq!(shell.shell.state.editor.active_tool_id(), Some("move"));
        assert!(shell.shell.state.editor.operation_in_progress());
        let msg = shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .find(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESUMED))
            .expect("message bar must name resumed move");
        assert!(
            msg.text.to_lowercase().contains("move"),
            "message bar text should name move: {}",
            msg.text
        );

        let snap = shell.shell.state.snapshot.clone().expect("snapshot");
        // First Escape cancels the active move; second Escape exits MoveTool.
        let _ = shell.shell.state.editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
        assert!(
            !shell.shell.state.editor.operation_in_progress(),
            "first Escape must cancel the in-progress move"
        );
        let _ = shell.shell.state.editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
        assert_ne!(shell.shell.state.editor.active_tool_id(), Some("move"));
    }

    // 4. Stale tool state (objects are gone): dropped with a message, board still restored.
    {
        let dir = TempDir::new("stale");
        let (board_path, saved_bytes) = build_saved_board(dir.path());
        let stale_move = ToolState::Move(MoveToolState {
            item_uuids: vec!["00000000-0000-0000-0000-00000000dead".to_owned()],
            anchor: [10_000_000, 20_000_000],
            offset: [1_000_000, 0],
            mode: "interactive".to_owned(),
            move_each: false,
            active_index: 0,
            recorded_deltas: Vec::new(),
        });
        write_tool_state_journal(&board_path, &saved_bytes, &stale_move);

        let shell =
            HeadlessShell::new(Some(board_path.clone()), [800, 600]).expect("open stale in shell");
        assert_ne!(shell.shell.state.editor.active_tool_id(), Some("move"));
        assert!(
            shell
                .shell
                .state
                .messages
                .messages()
                .iter()
                .any(|m| m.key.as_deref() == Some(KEY_RECOVERY_DROPPED)),
            "stale tool state must be dropped with a message bar notice"
        );
        assert_eq!(
            shell
                .shell
                .state
                .snapshot
                .as_ref()
                .expect("board restored")
                .board
                .footprints
                .len(),
            2
        );
    }
}
