//! Update Matching Footprints dialog (T3.183, REQ_UI_161), driven through the shell: the menu
//! command opens it, typing a filter shows the count and list of matches, and its button applies.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use ticad_engine::command::Params;
use ticad_ui::testkit::UiTestKit;
use ticad_ui::tr;

fn placed(n: usize, reference: &str, value: &str) -> String {
    format!(
        r#"  (footprint "TestLib:Part" (layer "F.Cu") (uuid "00000000-0000-0000-0000-{n:012}") (at 50 {y})
    (property "Reference" "{reference}" (at 0 -3 0) (layer "F.Fab") (uuid "00000000-0000-0000-0001-{n:012}"))
    (property "Value" "{value}" (at 0 3 0) (layer "F.Fab") (uuid "00000000-0000-0000-0002-{n:012}"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "00000000-0000-0000-0003-{n:012}")))
"#,
        y = 20 * n
    )
}

const LIBRARY: &str = r#"(footprint "Part" (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -3 0) (layer "F.Fab"))
  (property "Value" "Part" (at 0 3 0) (layer "F.Fab"))
  (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu" "F.Mask")))
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-global-fp-dialog-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("TestLib.pretty")).expect("scratch directory");
        std::fs::write(dir.join("TestLib.pretty/Part.kicad_mod"), LIBRARY).expect("library");
        let board = format!(
            r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (35 "F.Fab" user) (25 "Edge.Cuts" user))
  (net 0 "")
{}{})
"#,
            placed(1, "R1", "4k7"),
            placed(2, "R2", "10k")
        );
        std::fs::write(dir.join("board.kicad_pcb"), board).expect("board");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for(kit: &mut UiTestKit, what: &str, done: impl Fn(&mut UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(kit) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        kit.step_frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    kit.settle();
}

fn pad_width(kit: &UiTestKit, reference: &str) -> Option<i64> {
    let snapshot = kit.shell().state.snapshot.as_ref()?;
    Some(snapshot.board.footprint(reference)?.pads[0].size.0)
}

fn shows(kit: &mut UiTestKit, text: &str) -> bool {
    kit.find_by_name(text).is_some()
}

// req: REQ_UI_161
#[test]
fn req_ui_161_dialog_lists_matches_and_applies() {
    let scratch = Scratch::new();
    let mut kit = UiTestKit::new(Some(&scratch.0.join("board.kicad_pcb")), [1280, 800]).expect("headless shell starts");
    kit.render_initial();
    wait_for(&mut kit, "the board", |kit| pad_width(kit, "R1").is_some());

    kit.shell_mut().state.send_command("footprint.update_matching", Params::new());
    // A menu click brings a frame with it; this stands in for it.
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    let (r1, r2) = ("R1 | 4k7 | TestLib:Part | F.Cu", "R2 | 10k | TestLib:Part | F.Cu");
    wait_for(&mut kit, "every component", |kit| shows(kit, r1) && shows(kit, r2));
    assert!(kit.shell().global_footprints.is_open());
    let value = tr!("dialog-fpglobal-value-label");
    let field = kit.find_all_by_name(&value).into_iter().find(|n| n.role == Role::TextInput).expect("the value field");
    kit.click_pos(field.bounds.expect("field bounds").center());
    kit.feed_event(egui::Event::Text("4k7".to_owned()));
    wait_for(&mut kit, "the filtered list", |kit| shows(kit, r1) && !shows(kit, r2));
    assert_eq!(pad_width(&kit, "R1"), Some(1_000_000), "a preview changes nothing");
    if let Ok(path) = std::env::var("TICAD_FP_GLOBAL_SHOT") {
        std::fs::write(path, kit.screenshot().to_png()).expect("screenshot");
    }

    let action = tr!("dialog-fpupdate-action");
    let button = kit.find_all_by_name(&action).into_iter().find(|n| n.role == Role::Button).expect("the confirming button");
    kit.click_pos(button.bounds.expect("button bounds").center());
    wait_for(&mut kit, "the update", |kit| pad_width(kit, "R1") == Some(2_000_000));
    assert_eq!(pad_width(&kit, "R2"), Some(1_000_000));
    assert!(!kit.shell().global_footprints.is_open());
}
