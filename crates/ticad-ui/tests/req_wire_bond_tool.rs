//! Wire bonds on the canvas: display, the bonding tool, editing and deleting (T3.194,
//! REQ_RUL_220).

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ticad_edit::appearance::ObjectClass;
use ticad_edit::pick::{pick, Filter};
use ticad_edit::registry::Registry;
use ticad_edit::tool::{OverlayColor, OverlayPrimitive};
use ticad_edit::view::ViewportSize;
use ticad_engine::command::{Params, Value};
use ticad_model::item::ItemKind;
use ticad_model::units::Point;
use ticad_model::wire_bond::WireBond;
use ticad_ui::testkit::{AccessibleNode, Screenshot, UiTestKit};

/// Die U1 (0.2 mm pads at x = 10) and bond fingers J1 (0.5 mm pads at x = 13): SIG1 at y = 10,
/// SIG2 at y = 12.
const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG1")
  (net 2 "SIG2")
  (gr_rect (start 8 8) (end 15 14) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:Die" (layer "F.Cu") (uuid "fp-die") (at 10 11)
    (property "Reference" "U1" (at 0 -2.5) (layer "F.SilkS"))
    (property "Value" "DIE" (at 0 2.5) (layer "F.Fab"))
    (pad "1" smd rect (at 0 -1) (size 0.2 0.2) (layers "F.Cu") (net 1 "SIG1") (uuid "die-pad-1"))
    (pad "2" smd rect (at 0 1) (size 0.2 0.2) (layers "F.Cu") (net 2 "SIG2") (uuid "die-pad-2")))
  (footprint "Lib:Finger" (layer "F.Cu") (uuid "fp-finger") (at 13 11)
    (property "Reference" "J1" (at 0 -2.5) (layer "F.SilkS"))
    (property "Value" "FINGER" (at 0 2.5) (layer "F.Fab"))
    (pad "1" smd rect (at 0 -1) (size 0.5 0.5) (layers "F.Cu") (net 1 "SIG1") (uuid "finger-pad-1"))
    (pad "2" smd rect (at 0 1) (size 0.5 0.5) (layers "F.Cu") (net 2 "SIG2") (uuid "finger-pad-2")))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_wire_bond_tool_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn board(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, PCB).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(board: &Path) -> UiTestKit {
    let mut kit = UiTestKit::new(Some(board), [1280, 800]).expect("headless UiTestKit opens board");
    kit.render_initial();
    kit
}

/// Park the pointer off the canvas so no hover or cursor overlay is in a screenshot.
fn park(kit: &mut UiTestKit) {
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(2.0, 2.0)));
    kit.feed_event(egui::Event::PointerGone);
}

/// Run frames until `done`, or fail with `what`.
fn wait_until(kit: &mut UiTestKit, what: &str, mut done: impl FnMut(&mut UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        if done(kit) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(2.0, 2.0)));
    }
}

fn bonds(kit: &UiTestKit) -> Vec<WireBond> {
    let snap = kit.shell().state.snapshot.as_ref().expect("board open");
    snap.board.wire_bonds.iter().cloned().collect()
}

fn wait_bonds(kit: &mut UiTestKit, n: usize) {
    wait_until(kit, &format!("{n} wire bonds"), |k| bonds(k).len() == n);
}

fn run(kit: &mut UiTestKit, id: &str, params: Params) -> String {
    let reply = kit.shell().state.handle.invoke_wait(id, params);
    assert!(!reply.is_error, "{id} failed: {}", reply.text);
    kit.shell_mut().state.poll_changes();
    kit.settle();
    reply.text
}

fn screen(kit: &UiTestKit, x: f64, y: f64) -> egui::Pos2 {
    let canvas = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(canvas.width() as f64, canvas.height() as f64);
    let p = kit.shell().state.editor.view.board_to_screen(Point::mm(x, y), viewport);
    egui::pos2(canvas.min.x + p.x as f32, canvas.min.y + p.y as f32)
}

fn click_board(kit: &mut UiTestKit, x: f64, y: f64) {
    let pos = screen(kit, x, y);
    assert!(kit.regions().canvas.unwrap().contains(pos), "({x}, {y}) is off the canvas");
    kit.click_pos(pos);
}

fn press(kit: &mut UiTestKit, key: egui::Key) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    kit.settle();
}

fn is_bond_pixel(kit: &UiTestKit, px: [u8; 4]) -> bool {
    let c = kit.shell().state.appearance_and_theme().1.system.wire_bonds;
    let near = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= 48;
    near(px[0], c.r) && near(px[1], c.g) && near(px[2], c.b)
}

/// The columns across the bond on row `y` (in mm), between the pads, that show bond colour, and
/// the mean height in pixels of the bond colour in those columns.
fn bond_coverage(kit: &UiTestKit, shot: &Screenshot, y: f64) -> (usize, f64) {
    let from = screen(kit, 10.5, y);
    let to = screen(kit, 12.4, y);
    let mut columns = 0;
    let mut total = 0usize;
    for x in from.x.round() as u32..to.x.round() as u32 {
        let row = from.y.round() as i64;
        let height = (row - 20..=row + 20)
            .filter(|&r| is_bond_pixel(kit, shot.pixel(x, r as u32)))
            .count();
        if height > 0 {
            columns += 1;
            total += height;
        }
    }
    (columns, total as f64 / columns.max(1) as f64)
}

fn shot(kit: &mut UiTestKit) -> Screenshot {
    park(kit);
    kit.settle();
    kit.screenshot()
}

/// Wait until the canvas shows the bond state `ok` accepts: the scene is rebuilt off the UI thread.
fn wait_canvas(
    kit: &mut UiTestKit,
    what: &str,
    ok: impl Fn((usize, f64), (usize, f64)) -> bool,
) -> ((usize, f64), (usize, f64)) {
    let mut seen = ((0, 0.0), (0, 0.0));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        kit.shell_mut().state.poll_changes();
        let s = shot(kit);
        seen = if Instant::now() < deadline {
            (bond_coverage(kit, &s, 10.0), bond_coverage(kit, &s, 12.0))
        } else {
            panic!("timed out waiting for {what}; last coverage {seen:?}");
        };
        if ok(seen.0, seen.1) {
            return seen;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The text field of the Properties panel named `name`.
fn text_field(kit: &UiTestKit, name: &str) -> AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("text field '{name}' not found"))
}

/// The saved board text with bond UUIDs replaced by their position, so two boards compare.
fn saved_board(kit: &mut UiTestKit, path: &Path) -> String {
    run(kit, "board.save", Params::new().text("path", &path.display().to_string()));
    let mut text = std::fs::read_to_string(path).unwrap();
    for (i, w) in bonds(kit).iter().enumerate() {
        text = text.replace(&w.uuid, &format!("bond-{i}"));
    }
    text
}

fn selected(kit: &UiTestKit) -> Vec<String> {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.selection().items()))
        .expect("registry selection")
}

fn activate_bond_tool(kit: &mut UiTestKit) {
    kit.click_by_name("Wire Bond").expect("Wire Bond toolbox button");
    kit.settle();
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("wire_bond"));
}

// req: REQ_RUL_220
#[test]
fn req_rul_220_user_places_edits_and_deletes_wire_bond_on_canvas() {
    let dir = TempDir::new("place_edit_delete");
    let mut kit = open(&dir.board("ui.kicad_pcb"));
    // The Properties panel narrows the canvas, so open it before taking canvas positions.
    assert!(kit.shell_mut().workspace.show_panel("properties"));
    kit.settle();
    run(&mut kit, "view.zoom_fit_board", Params::new());
    park(&mut kit);

    // Place two bonds with the tool; it stays active until Escape.
    activate_bond_tool(&mut kit);
    click_board(&mut kit, 10.0, 10.0);
    click_board(&mut kit, 13.0, 10.0);
    wait_bonds(&mut kit, 1);
    click_board(&mut kit, 10.0, 12.0);
    click_board(&mut kit, 13.0, 12.0);
    wait_bonds(&mut kit, 2);
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("wire_bond"));
    press(&mut kit, egui::Key::Escape);
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("select"));

    let placed = bonds(&kit);
    assert_eq!(placed[0].die_pad, "die-pad-1");
    assert_eq!(placed[0].finger_pad, "finger-pad-1");
    assert_eq!(placed[1].die_pad, "die-pad-2");
    assert_eq!(placed[1].finger_pad, "finger-pad-2");

    // Both bonds are drawn, dashed: bond colour on many columns but not on every one.
    let columns = (screen(&kit, 12.4, 10.0).x - screen(&kit, 10.5, 10.0).x).round() as usize;
    let (first, second) = wait_canvas(&mut kit, "two bonds on the canvas", |a, b| {
        a.0 > columns / 3 && b.0 > columns / 3
    });
    assert!(first.0 < columns && second.0 < columns, "bonds must be dashed: {first:?} {second:?}");

    // Select the first bond and change its diameter in the Properties panel.
    click_board(&mut kit, 11.0, 10.0);
    wait_until(&mut kit, "the first bond selected", |k| selected(k) == [placed[0].uuid.clone()]);
    wait_until(&mut kit, "the Properties panel", |k| {
        k.widget_tree()
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.starts_with("Diameter")))
    });
    let field = text_field(&kit, "Diameter");
    kit.click_pos(field.bounds.unwrap().center());
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text("0.1mm".to_owned()),
    ]);
    kit.settle();
    press(&mut kit, egui::Key::Enter);
    wait_until(&mut kit, "the new diameter", |k| bonds(k)[0].diameter == 100_000);
    assert_eq!(bonds(&kit)[1].diameter, 25_000);
    let (thick, thin) = wait_canvas(&mut kit, "a thicker first bond", |a, b| a.1 >= b.1 + 3.0 && b.0 > 0);
    assert!(thick.1 >= first.1 + 3.0, "first bond was {first:?}, now {thick:?}");
    assert!((thin.1 - second.1).abs() <= 1.0, "second bond was {second:?}, now {thin:?}");

    // Select the second bond on the canvas and delete it with Delete.
    click_board(&mut kit, 11.0, 12.0);
    wait_until(&mut kit, "the second bond selected", |k| selected(k) == [placed[1].uuid.clone()]);
    press(&mut kit, egui::Key::Delete);
    wait_bonds(&mut kit, 1);
    assert_eq!(bonds(&kit)[0].uuid, placed[0].uuid);
    wait_canvas(&mut kit, "the second bond gone", |a, b| a.0 > 0 && b.0 == 0);

    // The board equals the one made by commands.
    let mut by_command = open(&dir.board("commands.kicad_pcb"));
    for (die, finger) in [("die-pad-1", "finger-pad-1"), ("die-pad-2", "finger-pad-2")] {
        run(
            &mut by_command,
            "place.wire_bond",
            Params::new().text("die_pad", die).text("finger_pad", finger),
        );
    }
    let made = bonds(&by_command);
    run(
        &mut by_command,
        "object.set",
        Params::new().text("target", &made[0].uuid).text("props", "Diameter=0.1mm"),
    );
    run(&mut by_command, "object.remove", Params::new().text("target", &made[1].uuid));
    assert_eq!(
        saved_board(&mut kit, &dir.0.join("ui_saved.kicad_pcb")),
        saved_board(&mut by_command, &dir.0.join("commands_saved.kicad_pcb")),
    );
}

fn pick_kinds(kit: &UiTestKit, x: f64, y: f64) -> Vec<ItemKind> {
    let (appearance, _) = kit.shell().state.appearance_and_theme();
    let snap = kit.shell().state.snapshot.as_ref().expect("board open");
    pick(Point::mm(x, y), 50_000, &Filter::all(), &appearance, snap)
        .into_iter()
        .map(|c| c.kind)
        .collect()
}

// req: REQ_RUL_220
#[test]
fn wire_bond_class_visibility_toggle() {
    let dir = TempDir::new("visibility");
    let mut kit = open(&dir.board("board.kicad_pcb"));
    run(&mut kit, "view.zoom_fit_board", Params::new());
    for (die, finger) in [("die-pad-1", "finger-pad-1"), ("die-pad-2", "finger-pad-2")] {
        run(
            &mut kit,
            "place.wire_bond",
            Params::new().text("die_pad", die).text("finger_pad", finger),
        );
    }
    wait_bonds(&mut kit, 2);
    wait_canvas(&mut kit, "bonds shown", |a, b| a.0 > 0 && b.0 > 0);
    assert_eq!(pick_kinds(&kit, 11.0, 10.0).first(), Some(&ItemKind::WireBond));

    let show = |kit: &mut UiTestKit, visible: bool| {
        let mut params = Params::new().text("class", "wire_bond");
        params.0.insert("visible".into(), Value::Bool(visible));
        run(kit, "view.show", params);
        wait_until(kit, "the class visibility", |k| {
            k.shell().state.appearance_and_theme().0.is_class_visible(ObjectClass::WireBond) == visible
        });
    };
    show(&mut kit, false);
    wait_canvas(&mut kit, "bonds hidden", |a, b| a.0 == 0 && b.0 == 0);
    assert!(!pick_kinds(&kit, 11.0, 10.0).contains(&ItemKind::WireBond), "a hidden bond is not picked");
    // Hiding bonds hides nothing else.
    let (appearance, _) = kit.shell().state.appearance_and_theme();
    assert!(appearance.is_class_visible(ObjectClass::Track));
    assert!(appearance.is_class_visible(ObjectClass::PadFront));

    show(&mut kit, true);
    wait_canvas(&mut kit, "bonds shown again", |a, b| a.0 > 0 && b.0 > 0);

    // The Layers panel lists the class.
    assert!(kit.shell_mut().workspace.show_panel("layers"));
    kit.settle();
    wait_until(&mut kit, "the Wire Bonds checkbox", |k| k.find_by_name("Wire Bonds").is_some());
}

fn tool_preview(kit: &UiTestKit) -> Vec<OverlayPrimitive> {
    kit.shell().state.editor.preview().primitives
}

/// Whether a dashed target rectangle of the preview contains `(x, y)`.
fn highlighted(kit: &UiTestKit, x: f64, y: f64) -> bool {
    let p = Point::mm(x, y);
    tool_preview(kit).iter().any(|prim| {
        matches!(prim, OverlayPrimitive::DashedRect { a, b, .. }
            if a.x.min(b.x) <= p.x && p.x <= a.x.max(b.x) && a.y.min(b.y) <= p.y && p.y <= a.y.max(b.y))
    })
}

// req: REQ_RUL_220
#[test]
fn bonding_tool_refuses_pad_of_other_net_with_reason() {
    let dir = TempDir::new("refuse");
    let mut kit = open(&dir.board("board.kicad_pcb"));
    run(&mut kit, "view.zoom_fit_board", Params::new());
    activate_bond_tool(&mut kit);
    let history = kit.shell().state.snapshot.as_ref().unwrap().rev;

    click_board(&mut kit, 10.0, 10.0);
    assert!(highlighted(&kit, 13.0, 10.0), "the finger pad of the same net is highlighted");
    assert!(!highlighted(&kit, 13.0, 12.0), "a pad of another net is not highlighted");

    click_board(&mut kit, 13.0, 12.0);
    let reason = "Wire bond needs net SIG1, pad is on SIG2";
    let preview = tool_preview(&kit);
    assert!(
        preview.iter().any(|p| matches!(p, OverlayPrimitive::Text { text, color, cursor_anchored: true, .. }
            if text == reason && *color == OverlayColor::CANVAS_ERROR)),
        "the reason must be shown at the cursor: {preview:?}"
    );
    let hint = kit.shell().state.editor.status_hint().unwrap_or_default();
    assert!(hint.starts_with(reason), "status hint: {hint}");
    kit.shell_mut().state.poll_changes();
    assert!(bonds(&kit).is_empty());
    assert_eq!(kit.shell().state.snapshot.as_ref().unwrap().rev, history, "nothing was committed");

    // The die pad stays chosen, so a pad of the right net still completes the bond.
    click_board(&mut kit, 13.0, 10.0);
    wait_bonds(&mut kit, 1);

    // Escape cancels a chosen die pad first, then leaves the tool.
    click_board(&mut kit, 10.0, 12.0);
    press(&mut kit, egui::Key::Escape);
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("wire_bond"));
    assert!(!highlighted(&kit, 13.0, 12.0));
    press(&mut kit, egui::Key::Escape);
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("select"));
    assert_eq!(bonds(&kit).len(), 1);
}

/// Every file under `dir` by relative name, without the lines that carry the export time.
fn outputs(dir: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap())
                .lines()
                .filter(|l| !l.contains("CreationDate") && !l.contains("date"))
                .collect::<Vec<_>>()
                .join("\n");
            found.push((path.strip_prefix(dir).unwrap().display().to_string(), text));
        }
    }
    found.sort();
    found
}

// Infrastructure test, no requirement (T3.194: fabrication outputs carry no wire bonds).
#[test]
fn gerber_and_drill_outputs_do_not_contain_wire_bonds() {
    let dir = TempDir::new("fab");
    let mut kit = open(&dir.board("board.kicad_pcb"));
    let export = |kit: &mut UiTestKit, name: &str| {
        let out = dir.0.join(name);
        run(kit, "fab.export", Params::new().text("path", &out.display().to_string()));
        outputs(&out)
    };
    let without = export(&mut kit, "without");
    assert!(without.iter().any(|(name, _)| name.ends_with("F_Cu.gbr")), "{without:?}");
    run(
        &mut kit,
        "place.wire_bond",
        Params::new().text("die_pad", "die-pad-1").text("finger_pad", "finger-pad-1"),
    );
    let with = export(&mut kit, "with");
    let differing: Vec<&String> = without
        .iter()
        .zip(&with)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| &a.0)
        .collect();
    assert_eq!(without.len(), with.len());
    assert!(differing.is_empty(), "wire bonds changed {differing:?}");
}

// Infrastructure test, no requirement (T3.194: Delete is one undo step, also under a preset that
// binds the key to the delete-at-point command).
#[test]
fn delete_key_removes_selected_wire_bonds_in_one_undo_step() {
    let dir = TempDir::new("delete_several");
    let mut kit = open(&dir.board("board.kicad_pcb"));
    run(&mut kit, "view.zoom_fit_board", Params::new());
    for (die, finger) in [("die-pad-1", "finger-pad-1"), ("die-pad-2", "finger-pad-2")] {
        run(
            &mut kit,
            "place.wire_bond",
            Params::new().text("die_pad", die).text("finger_pad", finger),
        );
    }
    wait_bonds(&mut kit, 2);
    run(
        &mut kit,
        "keys.bind",
        Params::new().text("command", "edit.delete_at").text("key", "Delete"),
    );
    // Give the canvas the keyboard focus by clicking on empty board, then select both bonds.
    click_board(&mut kit, 14.0, 13.0);
    let uuids: Vec<String> = bonds(&kit).into_iter().map(|w| w.uuid).collect();
    let registry = kit.shell().state.handle.dispatcher().expect("dispatcher");
    registry
        .as_any()
        .downcast_ref::<Registry>()
        .expect("registry")
        .selection()
        .replace(uuids.clone());
    wait_until(&mut kit, "both bonds selected", |k| {
        k.shell().state.editor.selection.items() == uuids
    });
    press(&mut kit, egui::Key::Delete);
    wait_bonds(&mut kit, 0);
    run(&mut kit, "edit.undo", Params::new());
    wait_bonds(&mut kit, 2);
}
