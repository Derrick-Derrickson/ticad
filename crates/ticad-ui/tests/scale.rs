use std::path::PathBuf;
use ticad_edit::prefs::PrefValue;
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::scale::{
    one_physical_pixel, rasterize_test_icon, register_scale_prefs, DisplayScale, IconScaleCache,
    ScaleSetting, PREF_CANVAS_SCALE, PREF_FONT_SCALE, PREF_ICON_SCALE,
};
use ticad_ui::tokens::{Tokens, PT_TO_PX};

struct TempBoard {
    dir: PathBuf,
}

impl TempBoard {
    fn open_in(shell: &mut HeadlessShell, tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-scale-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pcb = dir.join("board.kicad_pcb");
        let cmd = format!("board.new path=\"{}\"", pcb.display());
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &cmd).expect("exec board.new");
        assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
        shell.shell.state.poll_changes();
        Self { dir }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn set_pref_tl(shell: &mut HeadlessShell, path: &str, value: &str) {
    let mut params = Params::default();
    params.0.insert("path".into(), ticad_engine::command::Value::Text(path.into()));
    params.0.insert("value".into(), ticad_engine::command::Value::Text(value.into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("prefs.set", params)
        .recv()
        .expect("prefs.set reply");
    assert!(!reply.is_error, "prefs.set {path}={value} failed: {}", reply.text);
}

// req: REQ_UI_004
#[test]
fn req_ui_004_native_resolution_on_high_dpi() {
    // 1x display: 1280x800 physical = 1280x800 logical.
    let mut shell_1x = HeadlessShell::new(None, [1280, 800]).expect("headless shell 1x");
    let _board_1x = TempBoard::open_in(&mut shell_1x, "1x");
    shell_1x.set_scale_factor(1.0);
    shell_1x.render_initial();
    let canvas_rect_1x = shell_1x.regions().canvas.expect("canvas rect 1x");
    let target_1x = shell_1x.canvas_target_size().expect("canvas target 1x");

    // 2x display: 2560x1600 physical = 1280x800 logical (same logical window size).
    let mut shell_2x = HeadlessShell::new(None, [2560, 1600]).expect("headless shell 2x");
    let _board_2x = TempBoard::open_in(&mut shell_2x, "2x");
    shell_2x.set_scale_factor(2.0);
    shell_2x.render_initial();
    let canvas_rect_2x = shell_2x.regions().canvas.expect("canvas rect 2x");
    let target_2x = shell_2x.canvas_target_size().expect("canvas target 2x");

    // Logical canvas dimensions match, while physical canvas target has twice the pixels in each axis.
    assert!(
        (canvas_rect_1x.width() - canvas_rect_2x.width()).abs() <= 2.0,
        "logical canvas width should match: 1x={} 2x={}",
        canvas_rect_1x.width(),
        canvas_rect_2x.width()
    );
    assert_eq!(target_2x.0, target_1x.0 * 2, "canvas target width must double at 2x");
    assert_eq!(target_2x.1, target_1x.1 * 2, "canvas target height must double at 2x");

    // Icons at scale factor 2 have twice the pixels in each dimension.
    let fg = egui::Color32::WHITE;
    let icon_1x = rasterize_test_icon(22, 1.0, fg);
    let icon_2x = rasterize_test_icon(22, 2.0, fg);
    assert_eq!((icon_1x.width, icon_1x.height), (22, 22));
    assert_eq!((icon_2x.width, icon_2x.height), (44, 44));

    // One-pixel lines stay one physical pixel:
    // - In egui logical points at 2x, 1 physical pixel is 0.5 logical points.
    assert!((one_physical_pixel(1.0) - 1.0).abs() < 1e-6);
    assert!((one_physical_pixel(2.0) - 0.5).abs() < 1e-6);
    // - In the rasterised 2x icon, the horizontal midline stroke is 1 physical pixel thick.
    let mid_y = icon_2x.height / 2;
    let mid_x = icon_2x.width / 2;
    let mut lit_rows_near_mid = 0;
    for y in (mid_y - 2)..=(mid_y + 2) {
        let idx = ((y * icon_2x.width + (mid_x - 4)) * 4) as usize;
        if icon_2x.rgba[idx + 3] > 0 {
            lit_rows_near_mid += 1;
        }
    }
    assert_eq!(
        lit_rows_near_mid, 1,
        "1-px line in 2x icon must stay 1 physical pixel thick, got {lit_rows_near_mid} rows"
    );
}

// req: REQ_UI_005
#[test]
fn req_ui_005_canvas_and_icon_scale_override() {
    let mut shell = HeadlessShell::new(None, [2560, 1600]).expect("headless shell");
    let _board = TempBoard::open_in(&mut shell, "override");
    shell.set_scale_factor(2.0);
    shell.render_initial();
    let auto_target = shell.canvas_target_size().expect("auto target");

    // Override display.canvas_scale to 1.0 -> canvas target drops to half physical resolution.
    set_pref_tl(&mut shell, PREF_CANVAS_SCALE, "1.0");
    shell.render_initial();
    let override_target = shell.canvas_target_size().expect("override target");
    assert_eq!(override_target.0, auto_target.0 / 2);
    assert_eq!(override_target.1, auto_target.1 / 2);

    // Reset display.canvas_scale back to auto -> returns to 2x native physical resolution.
    set_pref_tl(&mut shell, PREF_CANVAS_SCALE, "auto");
    shell.render_initial();
    let restored_target = shell.canvas_target_size().expect("restored target");
    assert_eq!(restored_target, auto_target);

    // Test display.icon_scale override and re-rasterisation through IconScaleCache + PrefsHandle.
    let reg = Registry::new();
    let prefs = reg.prefs();
    prefs.register_schema(register_scale_prefs).unwrap();

    let mut scale = DisplayScale {
        window_scale: 2.0,
        ..DisplayScale::default()
    };
    scale.sync_from_prefs(&prefs);
    assert_eq!(scale.effective_icon_scale(), 2.0);

    let mut cache = IconScaleCache::new();
    let icon_auto = cache.get_or_rasterize("test", 22, scale.effective_icon_scale(), egui::Color32::WHITE);
    assert_eq!((icon_auto.width, icon_auto.height), (44, 44));
    assert_eq!(cache.re_rasterizations(), 1);

    // Same scale -> cached, no re-rasterisation.
    let _ = cache.get_or_rasterize("test", 22, scale.effective_icon_scale(), egui::Color32::WHITE);
    assert_eq!(cache.re_rasterizations(), 1);

    // Override display.icon_scale to 1.5 -> re-rasterises to 33x33.
    prefs.set(PREF_ICON_SCALE, PrefValue::String("1.5".into())).unwrap();
    assert!(scale.sync_from_prefs(&prefs));
    assert_eq!(scale.icon_scale, ScaleSetting::Factor(1.5));
    assert!((scale.effective_icon_scale() - 1.5).abs() < 1e-6);

    let icon_override = cache.get_or_rasterize("test", 22, scale.effective_icon_scale(), egui::Color32::WHITE);
    assert_eq!((icon_override.width, icon_override.height), (33, 33));
    assert_eq!(cache.re_rasterizations(), 2);
}

// req: REQ_UI_266
#[test]
fn req_ui_266_font_scale() {
    let base = Tokens::dark();
    let scaled = base.clone().with_font_scale(2.0);

    assert!((scaled.text_body.size - 20.0 * PT_TO_PX).abs() < 1e-4);
    assert!((scaled.text_small.size - 16.0 * PT_TO_PX).abs() < 1e-4);
    assert!((scaled.text_mono.size - 20.0 * PT_TO_PX).abs() < 1e-4);
    assert!((scaled.text_heading.size - 20.0 * PT_TO_PX).abs() < 1e-4);
    assert!((scaled.text_title.size - 26.0 * PT_TO_PX).abs() < 1e-4);

    // Apply 200% font scale to the real shell with populated chrome text.
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell");
    shell.shell.set_menubar(Box::new(|ui, _| {
        ui.label("File  Edit  View");
    }));
    shell.shell.set_toolbar(Box::new(|ui, _| {
        let _ = ui.button("Select");
    }));
    shell.shell.set_command_line(Box::new(|ui, _| {
        ui.label("> route");
    }));
    shell.shell.set_status_bar(Box::new(|ui, _| {
        ui.label("Grid: 0.1 mm");
    }));

    set_pref_tl(&mut shell, PREF_FONT_SCALE, "2.0");
    shell.render_initial();

    // Verify egui context text styles reflect the 200% font scale.
    let style = shell.egui_ctx().style_of(shell.egui_ctx().theme());
    let body_size = style.text_styles[&egui::TextStyle::Body].size;
    assert!(
        (body_size - 20.0 * PT_TO_PX).abs() < 1e-3,
        "expected 20pt body font at 200%, got {body_size}"
    );

    // UIG-032: hit targets stay at least 24 logical pixels.
    assert!(style.spacing.interact_size.x >= 24.0);
    assert!(style.spacing.interact_size.y >= 24.0);

    // UIG-132: no clipped text at 200% — every chrome bar must be at least as tall as its text.
    let regions = shell.regions();
    let menubar = regions.menubar.expect("menubar");
    let toolbar = regions.toolbar.expect("toolbar");
    let cmd = regions.command_line.expect("command_line");
    let status = regions.status_bar.expect("status_bar");
    for (name, rect) in [
        ("menubar", menubar),
        ("toolbar", toolbar),
        ("command_line", cmd),
        ("status_bar", status),
    ] {
        assert!(
            rect.height() >= body_size,
            "{name} height ({}) is smaller than 200% text height ({body_size}) — text would clip",
            rect.height()
        );
    }
}
