//! Acceptance tests for layer opacity, class opacity, and active-layer draw order
//! (REQ_UI_007, REQ_UI_013, ARCH_REND_003).

use std::path::PathBuf;
use std::time::Duration;
use ticad_edit::view::ViewportSize;
use ticad_model::units::Point;
use ticad_ui::app::HeadlessShell;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_temp_board(name: &str) -> (TempDir, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "ticad-ui-appearance-map-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    (TempDir(dir), pcb)
}

fn exec(shell: &HeadlessShell, line: &str) {
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, line).expect("exec tl");
    assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
}

fn sample_board_rgba(shell: &mut HeadlessShell, x_mm: f64, y_mm: f64) -> [u8; 4] {
    let canvas_rect = shell.regions().canvas.expect("canvas region present");
    let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = shell
        .shell
        .state
        .editor
        .view
        .board_to_screen(Point::mm(x_mm, y_mm), viewport);
    let pos = egui::pos2(canvas_rect.min.x + sp.x as f32, canvas_rect.min.y + sp.y as f32);
    let size = [640u32, 480u32];
    let rgba = shell.screenshot_rgba();
    let x = (pos.x.round() as u32).min(size[0].saturating_sub(1));
    let y = (pos.y.round() as u32).min(size[1].saturating_sub(1));
    let idx = ((y * size[0] + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

// req: REQ_UI_007
#[test]
fn req_ui_007_layer_and_class_opacity() {
    let (_dir, pcb) = make_temp_board("opacity");
    let mut shell = HeadlessShell::new(None, [640, 480]).expect("headless shell starts");
    exec(&shell, &format!("board.new path=\"{}\"", pcb.display()));
    exec(&shell, "outline 0,0 40,30");
    // Overlapping tracks on F.Cu and B.Cu at (10, 10) .. (30, 10).
    exec(&shell, "route.begin 10,10 B.Cu 3.0mm");
    exec(&shell, "route.to 30 10");
    exec(&shell, "route.commit");
    exec(&shell, "route.begin 10,10 F.Cu 3.0mm");
    exec(&shell, "route.to 30 10");
    exec(&shell, "route.commit");
    // A separate graphic rectangle on F.Cu at (15, 22) .. (25, 26) to verify class opacity
    // affects only the targeted class.
    exec(&shell, "draw.rect F.Cu 15,22 25,26 1.5");
    // Hide the grid overlay so the sampled pixels show only the copper layers.
    exec(&shell, "view.grid off");
    shell.shell.state.poll_changes();
    shell.render_initial();

    // Baseline: F.Cu is active (on top) at 100% opacity over B.Cu.
    let f_full = sample_board_rgba(&mut shell, 20.0, 10.0);
    let graphic_before = sample_board_rgba(&mut shell, 20.0, 22.0);
    assert!(
        f_full[0] > f_full[2] + 40,
        "F.Cu (red) should dominate at 100% opacity, got {f_full:?}"
    );

    // Set F.Cu layer opacity to 50%: F.Cu blends over B.Cu (blue) via re-composite only.
    exec(&shell, "view.opacity F.Cu 50%");
    assert!(
        shell.step_idle(Duration::from_millis(32)),
        "changing layer opacity must trigger a redraw"
    );
    let stats_opacity = shell.last_canvas_stats();
    assert_eq!(
        stats_opacity.geometry_passes, 0,
        "layer opacity change must re-composite without rebuilding geometry"
    );
    assert_eq!(stats_opacity.composite_passes, 1);
    let blended = sample_board_rgba(&mut shell, 20.0, 10.0);
    assert!(
        blended[0] < f_full[0] - 20 && blended[2] > f_full[2] + 20,
        "50% F.Cu over B.Cu must blend red and blue: full={f_full:?}, blended={blended:?}"
    );

    // Restore F.Cu layer opacity to 100% and verify graphic is unaffected by track class opacity.
    exec(&shell, "view.opacity F.Cu 100%");
    assert!(shell.step_idle(Duration::from_millis(32)));
    let track_before = sample_board_rgba(&mut shell, 20.0, 10.0);
    let graphic_restored = sample_board_rgba(&mut shell, 20.0, 22.0);
    assert_eq!(graphic_restored, graphic_before);

    // Set track class opacity to 0.25: track dims/blends, graphic on F.Cu stays unchanged.
    exec(&shell, "view.opacity track 0.25");
    assert!(
        shell.step_idle(Duration::from_millis(32)),
        "changing class opacity must trigger a redraw"
    );
    let track_after = sample_board_rgba(&mut shell, 20.0, 10.0);
    let graphic_after = sample_board_rgba(&mut shell, 20.0, 22.0);
    assert_ne!(
        track_after, track_before,
        "track class opacity 0.25 must change track pixel"
    );
    assert_eq!(
        graphic_after, graphic_restored,
        "track class opacity must not affect graphic class on the same layer"
    );
}

// req: REQ_UI_013
#[test]
fn req_ui_013_active_layer_drawn_on_top() {
    let (_dir, pcb) = make_temp_board("active-on-top");
    let mut shell = HeadlessShell::new(None, [640, 480]).expect("headless shell starts");
    exec(&shell, &format!("board.new path=\"{}\"", pcb.display()));
    exec(&shell, "outline 0,0 40,30");
    // Overlapping tracks on B.Cu and F.Cu at (10, 15) .. (30, 15).
    exec(&shell, "route.begin 10,15 B.Cu 3.0mm");
    exec(&shell, "route.to 30 15");
    exec(&shell, "route.commit");
    exec(&shell, "route.begin 10,15 F.Cu 3.0mm");
    exec(&shell, "route.to 30 15");
    exec(&shell, "route.commit");
    shell.shell.state.poll_changes();
    let tracks_len = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .map(|s| s.board.tracks.len())
        .unwrap_or(0);
    assert_eq!(tracks_len, 2, "expected 2 tracks on board");
    shell.render_initial();
    let stats = shell.last_canvas_stats();
    assert!(
        stats.composite_passes >= 1,
        "expected composite pass, got {stats:?}"
    );

    // Active layer = F.Cu (red): F.Cu pixel wins.
    exec(&shell, "layer.set F.Cu");
    let _ = shell.step_idle(Duration::from_millis(32));
    let px_f = sample_board_rgba(&mut shell, 20.0, 15.0);
    assert!(
        px_f[0] > px_f[2] + 40,
        "with F.Cu active, F.Cu (red) must win over B.Cu, got {px_f:?}"
    );

    // Active layer = B.Cu (blue): B.Cu pixel wins via re-composite only.
    exec(&shell, "layer.set B.Cu");
    assert!(
        shell.step_idle(Duration::from_millis(32)),
        "changing active layer must trigger a redraw"
    );
    let stats_active = shell.last_canvas_stats();
    assert_eq!(
        stats_active.geometry_passes, 0,
        "active layer change must re-composite without rebuilding geometry"
    );
    assert_eq!(stats_active.composite_passes, 1);
    let px_b = sample_board_rgba(&mut shell, 20.0, 15.0);
    assert!(
        px_b[2] > px_b[0] + 40,
        "with B.Cu active, B.Cu (blue) must win over F.Cu, got {px_b:?}"
    );
}
