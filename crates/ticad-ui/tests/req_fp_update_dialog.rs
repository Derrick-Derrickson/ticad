//! Update Footprints from Library dialog (T3.155, REQ_BRD_179, REQ_LIB_107), driven through the
//! shell: the menu command opens it, it lists the differences, and its button applies them.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use ticad_engine::command::Params;
use ticad_ui::testkit::UiTestKit;
use ticad_ui::tr;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (35 "F.Fab" user) (25 "Edge.Cuts" user))
  (net 0 "")
  (footprint "TestLib:Part" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000001") (at 50 50)
    (property "Reference" "R1" (at 0 -3 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000002"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "00000000-0000-0000-0000-000000000003")))
)
"#;

const LIBRARY: &str = r#"(footprint "Part" (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -3 0) (layer "F.Fab"))
  (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu" "F.Mask")))
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-fp-update-dialog-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("TestLib.pretty")).expect("scratch directory");
        std::fs::write(dir.join("TestLib.pretty/Part.kicad_mod"), LIBRARY).expect("library");
        std::fs::write(dir.join("board.kicad_pcb"), BOARD).expect("board");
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

fn pad_width(kit: &UiTestKit) -> Option<i64> {
    let snapshot = kit.shell().state.snapshot.as_ref()?;
    Some(snapshot.board.footprint("R1")?.pads[0].size.0)
}

// req: REQ_LIB_107
#[test]
fn req_lib_107_dialog_previews_and_updates() {
    let scratch = Scratch::new();
    let mut kit = UiTestKit::new(Some(&scratch.0.join("board.kicad_pcb")), [1280, 800]).expect("headless shell starts");
    kit.render_initial();
    wait_for(&mut kit, "the board", |kit| pad_width(kit).is_some());

    kit.shell_mut().state.send_command("footprint.update", Params::new());
    // A menu click brings a frame with it; this stands in for it.
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    let row = "R1 | TestLib:Part | pad 1 | size | 1 x 1 mm | 2 x 1 mm";
    wait_for(&mut kit, "the preview", |kit| kit.find_by_name(row).is_some());
    assert!(kit.shell().update_footprints.is_open());
    assert_eq!(pad_width(&kit), Some(1_000_000), "a preview changes nothing");
    if let Ok(path) = std::env::var("TICAD_FP_UPDATE_SHOT") {
        std::fs::write(path, kit.screenshot().to_png()).expect("screenshot");
    }

    let action = tr!("dialog-fpupdate-action");
    let button = kit.find_all_by_name(&action).into_iter().find(|n| n.role == Role::Button).expect("the confirming button");
    kit.click_pos(button.bounds.expect("button bounds").center());
    wait_for(&mut kit, "the update", |kit| pad_width(kit) == Some(2_000_000));
    assert!(!kit.shell().update_footprints.is_open());
}
