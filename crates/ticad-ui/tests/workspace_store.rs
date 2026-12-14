mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ticad_edit::view::ScreenPoint;
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::Live;
use ticad_ui::panels::DockEdge;
use ticad_ui::workspace_store::{
    WindowGeometry, WorkspaceStore, SHIPPED_WORKSPACE_PRESETS,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad-{prefix}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn poll_command_reply(shell: &mut HeadlessShell) {
    for i in 0..8 {
        if shell.step_idle(Duration::from_millis(16 * (i + 1))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    shell.render_initial();
}

// req: REQ_UI_190
#[test]
fn req_ui_190_layout_restored_next_session() {
    let tmp = TempDir::new("ws-restore");
    let state_dir = tmp.path().to_path_buf();

    let (expected_layout, expected_floating_pos) = {
        let live = Live {
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell =
            HeadlessShell::new_with_live(None, [1500, 950], live).expect("first session starts");
        shell.render_initial();

        // Rearrange: dock "layers" on Leading, float "overview" on secondary monitor coords,
        // and hide "versions".
        assert!(shell.shell.dock_panel("layers", DockEdge::Leading));
        assert!(shell.shell.float_panel("overview"));
        let pos = egui::pos2(2100.0, 120.0);
        assert!(shell.shell.set_floating_position("overview", pos));
        assert!(shell.shell.hide_panel("versions"));
        shell.render_initial();

        (shell.shell.layout_snapshot(), pos)
    };

    // Restart the app in the test kit with the same state_dir.
    let live2 = Live {
        state_dir: Some(state_dir),
        ..Default::default()
    };
    let mut restarted =
        HeadlessShell::new_with_live(None, [1500, 950], live2).expect("second session starts");
    restarted.render_initial();

    assert_eq!(
        restarted.shell.layout_snapshot(),
        expected_layout,
        "panel layout tree, floating set and hidden set must be restored on next session"
    );
    assert_eq!(
        restarted.shell.panel_dock_edge("layers"),
        Some(DockEdge::Leading),
        "docked panel edge must be restored"
    );
    assert!(
        restarted.shell.is_panel_floating("overview"),
        "floating panel must remain floating"
    );
    let fp = restarted
        .shell
        .floating_panels()
        .into_iter()
        .find(|f| f.id == "overview")
        .expect("floating overview panel present");
    assert_eq!(
        fp.position,
        Some(expected_floating_pos),
        "floating panel position must be restored"
    );
    assert!(
        !restarted.shell.is_panel_visible("versions"),
        "hidden panel must remain hidden"
    );
}

#[test]
fn workspace_switch_keeps_editor_state() {
    let tmp = TempDir::new("ws-switch-state");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let board_copy = tmp.path().join("pic_programmer.kicad_pcb");
    std::fs::copy(
        common::corpus_board("pic_programmer/pic_programmer.kicad_pcb"),
        &board_copy,
    )
    .expect("copy corpus board");

    let live = Live {
        state_dir: Some(state_dir),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(Some(board_copy.clone()), [1500, 950], live)
        .expect("shell starts with board");
    shell.render_initial();

    // Mutate selection, active tool, and view state.
    let item_uuid = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|s| {
            s.board
                .footprints
                .iter()
                .next()
                .map(|f| f.uuid.clone())
                .or_else(|| s.board.tracks.iter().next().map(|t| t.uuid.clone()))
        })
        .expect("corpus board must have a footprint or track");
    // Select through the shared handle, as the canvas does: synchronised views copy it over the
    // editor's own selection on every poll.
    if let Some(shared) = shell.shell.state.editor.shared_selection() {
        shared.add(item_uuid.clone());
    }
    assert!(shell.shell.state.editor.selection.add(item_uuid));

    shell.shell.state.active_tool = "route".into();
    shell.shell.state.editor.view = shell
        .shell
        .state
        .editor
        .view
        .pan_screen(ScreenPoint::new(42.5, -19.25))
        .zoom_center(1.75);

    let expected_rev = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .map(|s| s.board.vars.revision.clone())
        .expect("snapshot loaded");
    let expected_path = shell.shell.state.board_path.clone();
    let expected_selection = shell.shell.state.editor.selection.items().to_vec();
    let expected_tool = shell.shell.state.active_tool.clone();
    let expected_view = shell.shell.state.editor.view.clone();

    // Save a custom workspace, then switch through all five shipped presets and back.
    shell
        .shell
        .state
        .send_command("workspace.save", Params::new().text("name", "custom-bench"));
    poll_command_reply(&mut shell);

    for &preset in SHIPPED_WORKSPACE_PRESETS
        .iter()
        .chain(std::iter::once(&"custom-bench"))
    {
        shell
            .shell
            .state
            .send_command("workspace.switch", Params::new().text("name", preset));
        poll_command_reply(&mut shell);

        assert_eq!(
            shell
                .shell
                .state
                .snapshot
                .as_ref()
                .map(|s| s.board.vars.revision.clone()),
            Some(expected_rev.clone()),
            "workspace.switch({preset}) must not change board revision"
        );
        assert_eq!(
            shell.shell.state.board_path, expected_path,
            "workspace.switch({preset}) must not change board path"
        );
        assert_eq!(
            shell.shell.state.editor.selection.items(),
            expected_selection.as_slice(),
            "workspace.switch({preset}) must not change selection"
        );
        assert_eq!(
            shell.shell.state.active_tool, expected_tool,
            "workspace.switch({preset}) must not change active tool"
        );
        assert_eq!(
            shell.shell.state.editor.view, expected_view,
            "workspace.switch({preset}) must not change view"
        );
    }
}

#[test]
fn unknown_panel_in_saved_layout_still_loads() {
    let tmp = TempDir::new("ws-unknown-panel");
    let state_dir = tmp.path().to_path_buf();

    let json = r#"{
  "version": 1,
  "active_workspace": "Layout",
  "window_geometry": { "x": 100, "y": 80, "width": 1440, "height": 900, "maximized": false },
  "current_layout": {
    "main_tree": {
      "Linear": {
        "horizontal": true,
        "children": [
          { "Panel": "unknown_leading_panel" },
          "Canvas",
          {
            "Tabs": {
              "children": [
                { "Panel": "unknown_tab_panel" },
                { "Panel": "layers" }
              ],
              "active": "unknown_tab_panel"
            }
          }
        ],
        "shares": [0.2, 0.6, 0.2]
      }
    },
    "bottom_tree": {
      "Tabs": {
        "children": [
          { "Panel": "unknown_bottom_panel" }
        ],
        "active": "unknown_bottom_panel"
      }
    },
    "floating": [
      { "id": "unknown_floating_panel", "position": [100.0, 100.0], "size": [300.0, 200.0] },
      { "id": "overview", "position": [500.0, 220.0], "size": [320.0, 240.0] }
    ],
    "hidden": ["unknown_hidden_panel", "versions"],
    "last_location": {},
    "last_floating_pos": {}
  },
  "saved_workspaces": {}
}"#;
    std::fs::write(state_dir.join("workspace.json"), json).expect("write workspace.json");

    let live = Live {
        state_dir: Some(state_dir),
        ..Default::default()
    };
    let mut shell =
        HeadlessShell::new_with_live(None, [1500, 950], live).expect("shell loads with unknown panels");
    shell.render_initial();

    assert!(shell.shell.is_panel_visible("layers"));
    assert!(shell.shell.is_panel_floating("overview"));
    assert!(!shell.shell.is_panel_visible("versions"));
    assert!(!shell.shell.is_panel_visible("unknown_leading_panel"));
    assert!(!shell.shell.is_panel_floating("unknown_floating_panel"));
}

#[test]
fn shipped_presets_save_switch_and_reset() {
    let tmp = TempDir::new("ws-presets");
    let state_dir = tmp.path().to_path_buf();
    let live = Live {
        state_dir: Some(state_dir.clone()),
        ..Default::default()
    };
    let mut shell =
        HeadlessShell::new_with_live(None, [1500, 950], live).expect("shell starts");
    shell.render_initial();

    assert_eq!(
        SHIPPED_WORKSPACE_PRESETS,
        ["Layout", "Placement", "Routing", "Review", "Agent"]
    );

    // Rearrange, save as "MyDesk", switch to "Review", then back to "MyDesk".
    assert!(shell.shell.dock_panel("layers", DockEdge::Leading));
    shell.render_initial();
    let my_desk_layout = shell.shell.layout_snapshot();

    shell
        .shell
        .state
        .send_command("workspace.save", Params::new().text("name", "MyDesk"));
    poll_command_reply(&mut shell);

    shell
        .shell
        .state
        .send_command("workspace.switch", Params::new().text("name", "Review"));
    poll_command_reply(&mut shell);
    assert_eq!(shell.shell.active_workspace_name(), "Review");
    assert!(
        shell.shell.is_panel_visible("overview"),
        "Review preset must show Overview"
    );

    // Modify Review, then workspace.reset restores Review's shipped state.
    assert!(shell.shell.hide_panel("overview"));
    shell.render_initial();
    assert!(!shell.shell.is_panel_visible("overview"));

    shell
        .shell
        .state
        .send_command("workspace.reset", Params::new());
    poll_command_reply(&mut shell);
    assert!(
        shell.shell.is_panel_visible("overview"),
        "workspace.reset in Review must restore shipped Review state"
    );

    // Switch back to saved "MyDesk" and verify exact layout restored.
    shell
        .shell
        .state
        .send_command("workspace.switch", Params::new().text("name", "MyDesk"));
    poll_command_reply(&mut shell);
    assert_eq!(shell.shell.layout_snapshot(), my_desk_layout);
}

#[test]
fn window_geometry_persisted_and_restored() {
    let tmp = TempDir::new("ws-geom");
    let state_dir = tmp.path().to_path_buf();

    let geom = WindowGeometry {
        x: Some(120),
        y: Some(64),
        width: 1680,
        height: 1020,
        maximized: false,
    };

    let mut store = WorkspaceStore::load(Some(&state_dir));
    store.set_window_geometry(geom);
    store.save_if_dirty();

    let reloaded = WorkspaceStore::load(Some(&state_dir));
    assert_eq!(reloaded.window_geometry(), Some(geom));
}

struct StubPanel(&'static str);

impl ticad_ui::panels::Panel for StubPanel {
    fn id(&self) -> &str {
        self.0
    }
    fn title(&self) -> String {
        self.0.to_owned()
    }
    fn ui(&mut self, _ui: &mut egui::Ui, _state: &mut ticad_ui::app::ShellState) {}
}

#[test]
fn all_shipped_presets_arrange_registered_panels() {
    let tmp = TempDir::new("ws-all-presets");
    let live = Live {
        state_dir: Some(tmp.path().to_path_buf()),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(None, [1500, 950], live).expect("shell starts");
    for id in [
        "nets",
        "objects",
        "unplaced",
        "violations",
        "comments",
        "agent",
        "console",
        "properties",
    ] {
        shell
            .shell
            .add_panel(Box::new(StubPanel(id)), ticad_ui::app::DockSide::Trailing);
    }
    shell.render_initial();

    // Placement: objects + unplaced on Trailing, nets hidden.
    shell.shell.switch_workspace("Placement");
    assert!(!shell.shell.is_panel_visible("nets"));
    assert_eq!(shell.shell.panel_dock_edge("objects"), Some(DockEdge::Trailing));
    assert_eq!(shell.shell.panel_dock_edge("unplaced"), Some(DockEdge::Trailing));

    // Routing: nets on Trailing (visible), violations on Bottom (visible).
    shell.shell.switch_workspace("Routing");
    assert!(shell.shell.is_panel_visible("nets"));
    assert_eq!(shell.shell.panel_dock_edge("nets"), Some(DockEdge::Trailing));
    assert!(shell.shell.is_panel_visible("violations"));
    assert_eq!(shell.shell.panel_dock_edge("violations"), Some(DockEdge::Bottom));

    // Review: violations, comments, overview on Trailing and visible.
    shell.shell.switch_workspace("Review");
    for id in ["violations", "comments", "overview"] {
        assert!(shell.shell.is_panel_visible(id), "Review must show {id}");
        assert_eq!(
            shell.shell.panel_dock_edge(id),
            Some(DockEdge::Trailing),
            "Review must dock {id} on Trailing"
        );
    }

    // Agent: agent and console on Trailing (beside each other), properties hidden.
    shell.shell.switch_workspace("Agent");
    assert!(shell.shell.is_panel_visible("agent"));
    assert_eq!(shell.shell.panel_dock_edge("agent"), Some(DockEdge::Trailing));
    assert!(shell.shell.is_panel_visible("console"));
    assert_eq!(shell.shell.panel_dock_edge("console"), Some(DockEdge::Trailing));
    assert!(!shell.shell.is_panel_visible("properties"));

    // Layout (default): resets back so properties and nets are visible again.
    shell.shell.switch_workspace("Layout");
    assert!(shell.shell.is_panel_visible("properties"));
    assert!(shell.shell.is_panel_visible("nets"));
}

#[test]
fn engine_without_registry_does_not_recurse_in_poll_workspace_requests() {
    let mut shell =
        HeadlessShell::new_with_engine(ticad_engine::Engine::new(), [800, 600])
            .expect("headless shell starts with bare engine");
    shell.render_initial();
}
