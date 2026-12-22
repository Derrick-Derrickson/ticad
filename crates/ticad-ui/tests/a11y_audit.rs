mod common;

use common::UiTestKit;
use egui::accesskit::Role;
use ticad_ui::a11y;
use ticad_ui::testkit::a11y::A11yProblem;

fn report(findings: &[ticad_ui::testkit::a11y::A11yFinding]) -> String {
    findings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

// req: REQ_UI_264
#[test]
fn req_ui_264_default_window_controls_have_role_name_and_state() {
    let mut kit = common::start_with_corpus("microwave/microwave.kicad_pcb", UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    assert!(
        kit.widget_tree().iter().any(|n| n.role == Role::Canvas),
        "the default layout with a board open must show the canvas"
    );
    assert_clean(&kit, "board open");

    // A menu button only counts as expandable once it says so, so check that it does.
    let actions = ticad_ui::tr!(
        "panel-actions-label",
        context: "Accessible name and tooltip for the panel actions menu button",
        panel = "History"
    );
    for name in ["File", "Route menu", actions.as_str()] {
        let button = kit.find_by_name(name).expect("menu button is published");
        assert_eq!(button.expanded, Some(false), "{name}");
    }
    kit.click_by_name("File").expect("open the File menu");
    let file = kit.find_by_name("File").expect("File menu button");
    assert_eq!(file.expanded, Some(true));
    assert_clean(&kit, "File menu open");

    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();
    assert_clean(&kit, "no board open");
}

fn assert_clean(kit: &UiTestKit, state: &str) {
    let findings = kit.audit_accessibility();
    assert!(
        findings.is_empty(),
        "{state}: {} accessibility findings:\n{}",
        findings.len(),
        report(&findings)
    );
}

// Infrastructure test, no requirement (T5.016: the audit reports each kind of fault).
#[test]
fn a11y_audit_reports_unlabelled_fixture_widget() {
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.shell_mut().set_menubar(Box::new(|ui, _state| {
        ui.horizontal(|ui| {
            // No name, and no role: a bare clickable rectangle.
            ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
            // A button without text.
            let _ = ui.button("");
            let _ = ui.button("Twice");
            let _ = ui.button("Twice");
            let _ = ui.button("Once");
            let check = ui.button("Stateless check");
            a11y::label_response(&check, Role::CheckBox, "Stateless check");
            let combo = ui.button("Stateless combo");
            a11y::label_response(&combo, Role::ComboBox, "Stateless combo");
            let inert = ui.add(egui::Label::new("Inert button").selectable(false));
            a11y::label_response(&inert, Role::Button, "Inert button");
            ui.add_enabled(false, egui::Button::new("Greyed out"));
            // Static text is not a control; a focusable "label" is one without a role.
            ui.label("Plain text");
            ui.add(egui::Label::new("Clickable text").sense(egui::Sense::click()));
        });
    }));
    kit.render_initial();

    let findings = kit.audit_accessibility();
    let has = |problem: A11yProblem, role: Role, name: Option<&str>| {
        findings
            .iter()
            .any(|f| f.problem == problem && f.role == role && f.name.as_deref() == name)
    };
    let all = report(&findings);

    assert!(has(A11yProblem::MissingRole, Role::Unknown, None), "{all}");
    assert!(has(A11yProblem::MissingName, Role::Unknown, None), "{all}");
    assert!(has(A11yProblem::MissingName, Role::Button, None), "{all}");
    let twice = findings
        .iter()
        .filter(|f| {
            f.problem == A11yProblem::DuplicateName && f.name.as_deref() == Some("Twice")
        })
        .count();
    assert_eq!(twice, 2, "{all}");
    let checkbox = Some("Stateless check");
    assert!(has(A11yProblem::MissingChecked, Role::CheckBox, checkbox), "{all}");
    let combo = Some("Stateless combo");
    assert!(has(A11yProblem::MissingExpanded, Role::ComboBox, combo), "{all}");
    assert!(has(A11yProblem::MissingValue, Role::ComboBox, combo), "{all}");
    let inert = Some("Inert button");
    assert!(has(A11yProblem::MissingDisabled, Role::Button, inert), "{all}");

    let clickable = Some("Clickable text");
    assert!(has(A11yProblem::MissingRole, Role::Label, clickable), "{all}");

    for name in ["Once", "Greyed out", "Plain text"] {
        assert!(
            !findings.iter().any(|f| f.name.as_deref() == Some(name)),
            "{name} is correctly published:\n{all}"
        );
    }
}
