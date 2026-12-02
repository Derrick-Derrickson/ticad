use std::time::Duration;
use ticad_core::Snapshot;
use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{mm_f64, Point};
use ticad_ui::app::HeadlessShell;
use ticad_ui::status::{JobProgress, Message, MessageSeverity};

struct StubRouteTool;

impl Tool for StubRouteTool {
    fn id(&self) -> &str {
        "route.stub"
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::default()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }
}

// Infrastructure test, no requirement (T2.006: message bar shows info/warning/error with actions and dismisses non-modally).
#[test]
fn message_bar_shows_and_dismisses() {
    let mut shell = HeadlessShell::new(None, [1024, 640]).expect("headless shell starts");
    shell.render_initial();
    assert!(shell.shell.state.messages.is_empty());

    let info_id = shell.shell.state.notify(
        Message::info("Zone fills are out of date.")
            .with_key("zones-outdated")
            .with_action("fill_zones", "Fill All Zones"),
    );
    let warn_id = shell.shell.state.notify(
        Message::warning("Board file changed on disk.")
            .with_action("reload_board", "Reload"),
    );
    let err_id = shell.shell.state.notify(
        Message::error("Could not open DRC rules: file not found."),
    );

    assert_eq!(shell.shell.state.messages.len(), 3);
    assert_eq!(
        shell.shell.state.messages.messages()[0].severity,
        MessageSeverity::Info
    );
    assert_eq!(
        shell.shell.state.messages.messages()[1].severity,
        MessageSeverity::Warning
    );
    assert_eq!(
        shell.shell.state.messages.messages()[2].severity,
        MessageSeverity::Error
    );

    // Render a frame and verify the message bar text and action button appear without modal dialogs.
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
        Duration::from_millis(100),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(
        texts.contains("Zone fills are out of date."),
        "info message missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Fill All Zones"),
        "action button missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Board file changed on disk."),
        "warning message missing from visible strings: {texts}"
    );
    assert!(
        texts.contains("Could not open DRC rules: file not found."),
        "error message missing from visible strings: {texts}"
    );

    // Dismissing by key or id removes the message and updates the next rendered frame.
    assert!(shell.shell.state.messages.dismiss_key("zones-outdated"));
    assert_eq!(shell.shell.state.messages.len(), 2);
    assert!(shell.shell.state.messages.dismiss(warn_id));
    assert!(shell.shell.state.messages.dismiss(err_id));
    assert!(!shell.shell.state.messages.dismiss(info_id));
    assert!(shell.shell.state.messages.is_empty());

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(12.0, 12.0)),
        Duration::from_millis(120),
    );
    let after_dismiss = shell.visible_strings().join("\n");
    assert!(!after_dismiss.contains("Zone fills are out of date."));
    assert!(!after_dismiss.contains("Board file changed on disk."));
    assert!(!after_dismiss.contains("Could not open DRC rules: file not found."));
}

// Infrastructure test, no requirement (T2.006: status bar fields update from editor state and background jobs).
#[test]
fn status_fields_update_from_editor_state() {
    let mut shell = HeadlessShell::new(None, [1280, 720]).expect("headless shell starts");
    shell.render_initial();

    // Activate a tool in EditorState and update status fields from it.
    let snap = Snapshot::new(0, std::sync::Arc::new(ticad_model::Board::default()));
    shell
        .shell
        .state
        .editor
        .activate_tool(Box::new(StubRouteTool), &snap);
    shell.shell.state.status.update_from_editor(
        &shell.shell.state.editor,
        Some(Point::new(mm_f64(12.0), mm_f64(-4.0))),
        Some(mm_f64(1.0)),
        Some(150.0),
        Some("F.Cu"),
        LengthUnit::Mm,
    );
    shell.shell.state.status.set_jobs(vec![JobProgress {
        key: "drc".to_owned(),
        title: "Running DRC".to_owned(),
        progress: Some((3, 10)),
        cancelled: false,
    }]);

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(20.0, 20.0)),
        Duration::from_millis(100),
    );
    let texts = shell.visible_strings().join("\n");
    assert!(texts.contains("12.00mm"), "cursor X missing: {texts}");
    assert!(texts.contains("-4.00mm"), "cursor Y missing: {texts}");
    assert!(texts.contains("F.Cu"), "active layer missing: {texts}");
    assert!(texts.contains("1.00mm"), "grid missing: {texts}");
    assert!(texts.contains("mm"), "units missing: {texts}");
    assert!(texts.contains("Route"), "active tool/mode missing: {texts}");
    assert!(texts.contains("Running DRC"), "job progress missing: {texts}");

    // Switching units to mil and popping the tool updates the status bar on the next frame.
    shell.shell.state.editor.pop_tool(&snap);
    shell.shell.state.status.update_from_editor(
        &shell.shell.state.editor,
        Some(Point::new(mm_f64(25.4), mm_f64(0.0))),
        Some(mm_f64(1.0)),
        Some(100.0),
        Some("B.Cu"),
        LengthUnit::Mil,
    );
    shell.shell.state.status.set_jobs(Vec::new());

    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(22.0, 22.0)),
        Duration::from_millis(120),
    );
    let updated = shell.visible_strings().join("\n");
    assert!(updated.contains("mil"), "updated units missing: {updated}");
    assert!(updated.contains("B.Cu"), "updated layer missing: {updated}");
    assert!(updated.contains("Select"), "default mode missing: {updated}");
    assert!(!updated.contains("Running DRC"), "cleared job still shown: {updated}");
}
