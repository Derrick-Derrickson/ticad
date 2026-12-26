//! Manual mapping dialog for layout reuse (T3.083, REQ_BRD_169), driven with a stub reuse
//! command: it matches R1, R2, U1 to each `;`-separated target set and copies their places
//! 20 mm down for the first set, 40 mm for the second.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use ticad_core::Op;
use ticad_edit::params::{ParamSpec, ParamType};
use ticad_edit::registry::CommandSpec;
use ticad_edit::view::ViewportSize;
use ticad_engine::command::{Params, Value};
use ticad_engine::reuse::{apply_sets, match_circuits, Mapping, PartialMapping};
use ticad_engine::{Engine, Reply};
use ticad_model::units::{mm_f64, Point};
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::testkit::UiTestKit;

const SOURCE: &str = "R1,R2,U1";
const TARGETS: &str = "R101,R102,R103,U101,J101";
const FULL_MAP: &str = "R1:R101,R2:R102,U1:U101";
const SECOND_TARGETS: &str = "R201,R202,U201";
const SECOND_MAP: &str = "R1:R201,R2:R202,U1:U201";

fn names(list: &str) -> Vec<&str> {
    list.split(',').collect()
}

fn replicate(engine: &mut Engine, params: &Params) -> Result<String, String> {
    let board = engine.board().map_err(|e| e.0)?;
    let source = names(params.str("source").unwrap_or_default());
    let mut sets = params
        .str("targets")
        .unwrap_or_default()
        .split(';')
        .map(|targets| match_circuits(board, &source, &names(targets)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    apply_sets(&mut sets, params.str("map").unwrap_or_default()).map_err(|e| e.to_string())?;
    if !sets.iter().all(Mapping::is_complete) {
        let lines: Vec<String> = sets.iter().map(|m| PartialMapping::of(m).to_line()).collect();
        return Ok(format!("mapping incomplete; nothing changed\n{}", lines.join("\n")));
    }
    let footprint = |uuid: &str| board.footprints.iter().find(|f| f.uuid == uuid).expect("footprint");
    let ops: Vec<Op> = sets
        .iter()
        .zip(1..)
        .flat_map(|(mapping, channel)| mapping.uuid_pairs().into_iter().map(move |pair| (pair, channel)))
        .map(|((s, t), channel)| {
            let (s, t) = (footprint(s), footprint(t));
            Op::PlaceFootprint {
                reference: t.reference.clone(),
                pos: Point::new(s.pos.x, s.pos.y + mm_f64(20.0 * f64::from(channel))),
                angle: s.angle,
            }
        })
        .collect();
    engine.apply(ops).map_err(|e| e.0)?;
    Ok("replicated".into())
}

/// R1 and R2 are in parallel, so automatic matching cannot tell their targets apart; R103 has
/// the same footprint on other nets and J101 another footprint.
fn engine() -> Engine {
    let mut engine = BoardBuilder::new()
        .smd2("R1", 10.0, 8.0)
        .smd2("R2", 16.0, 8.0)
        .soic("U1", 8, 26.0, 8.0)
        .smd2("R101", 42.0, 22.0)
        .smd2("R102", 50.0, 24.0)
        .soic("U101", 8, 62.0, 24.0)
        .smd2("R103", 74.0, 22.0)
        .header("J101", 2, 86.0, 22.0)
        .smd2("R201", 42.0, 40.0)
        .smd2("R202", 50.0, 42.0)
        .soic("U201", 8, 62.0, 42.0)
        .net("A", &[("R1", "1"), ("R2", "1"), ("U1", "1")])
        .net("B", &[("R1", "2"), ("R2", "2"), ("U1", "2")])
        .net("A3", &[("R201", "1"), ("R202", "1"), ("U201", "1")])
        .net("B3", &[("R201", "2"), ("R202", "2"), ("U201", "2")])
        .net("A2", &[("R101", "1"), ("R102", "1"), ("U101", "1")])
        .net("B2", &[("R101", "2"), ("R102", "2"), ("U101", "2")])
        .net("X", &[("R103", "1")])
        .net("Y", &[("R103", "2")])
        .build();

    let mut registry = ticad_edit::commands::registry();
    let mut spec = CommandSpec::new("test.replicate", "Replicate Placement");
    spec.description = "Copy the placement of one circuit onto another.".into();
    spec.params = vec![
        ParamSpec::required("source", ParamType::Text),
        ParamSpec::required("targets", ParamType::Text),
        ParamSpec::optional("map", ParamType::Text, Value::Text(String::new())),
    ];
    registry
        .register(
            spec,
            Box::new(|engine, params| match replicate(engine, params) {
                Ok(text) => Reply::text(text),
                Err(text) => Reply::error(text),
            }),
        )
        .expect("register the stub command");
    engine.set_dispatch(Arc::new(registry));
    engine
}

fn kit() -> UiTestKit {
    let mut kit = UiTestKit::with_engine(engine(), [1280, 800]).expect("headless shell starts");
    wait_for(&mut kit, "the board", |kit| kit.shell().state.snapshot.is_some());
    kit
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-reuse-mapping-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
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

/// Invoke the command the way a menu does, without a mapping, and wait for the rows.
fn open_dialog(kit: &mut UiTestKit) {
    let params = Params::new().text("source", SOURCE).text("targets", TARGETS);
    kit.shell_mut().state.send_command("test.replicate", params);
    wait_for(kit, "the mapping rows", |kit| !kit.shell().reuse_mapping.rows().is_empty());
}

fn targets(kit: &UiTestKit) -> Vec<Option<&str>> {
    kit.shell().reuse_mapping.rows().iter().map(|r| r.target.as_deref()).collect()
}

/// The drop-down entry for the candidate `reference`; all of these are SMD2 parts.
fn entry(kit: &UiTestKit, reference: &str) -> egui::Pos2 {
    let name = format!("{reference}, SMD2");
    let node = kit
        .find_all_by_name(&name)
        .into_iter()
        .rfind(|n| n.role == Role::Button)
        .unwrap_or_else(|| panic!("no drop-down entry {name}"));
    node.bounds.expect("entry bounds").center()
}

/// Open the chooser of `source`, showing `from`, and click `to`. With several target sets the
/// topmost such chooser is the one of the earliest set.
fn pick(kit: &mut UiTestKit, source: &str, from: &str, to: &str) {
    let name = format!("Target for {source}: {from}");
    let chooser = kit
        .find_all_by_name(&name)
        .into_iter()
        .filter_map(|n| n.bounds)
        .min_by(|a, b| a.min.y.total_cmp(&b.min.y))
        .unwrap_or_else(|| panic!("no chooser {name}"));
    kit.click_pos(chooser.center());
    kit.settle();
    let at = entry(kit, to);
    kit.click_pos(at);
    kit.settle();
}

/// The confirming button: it bears the command's title, as the dialog does.
fn confirm(kit: &mut UiTestKit) {
    let button = kit
        .find_all_by_name("Replicate Placement")
        .into_iter()
        .find(|n| n.role == Role::Button)
        .expect("the confirming button");
    kit.click_pos(button.bounds.expect("button bounds").center());
}

fn position(kit: &UiTestKit, reference: &str) -> Point {
    let snapshot = kit.shell().state.snapshot.as_ref().expect("board");
    snapshot.board.footprint(reference).expect("footprint").pos
}

fn uuid(kit: &UiTestKit, reference: &str) -> String {
    let snapshot = kit.shell().state.snapshot.as_ref().expect("board");
    snapshot.board.footprint(reference).expect("footprint").uuid.clone()
}

fn saved(kit: &mut UiTestKit, path: &Path) -> Vec<u8> {
    let line = format!("board.save path=\"{}\"", path.display());
    let done = ticad_dsl::exec_line(&mut &kit.shell().state.handle, &line).expect("save");
    assert!(!done.reply.is_error, "save failed: {}", done.reply.text);
    std::fs::read(path).expect("read the saved board")
}

/// The canvas pixels around a footprint.
fn footprint_pixels(kit: &UiTestKit, reference: &str) -> Vec<u8> {
    let canvas = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(f64::from(canvas.width()), f64::from(canvas.height()));
    let at = kit.shell().state.editor.view.board_to_screen(position(kit, reference), viewport);
    let centre = canvas.min + egui::vec2(at.x as f32, at.y as f32);
    kit.screenshot_region(egui::Rect::from_center_size(centre, egui::vec2(40.0, 40.0))).rgba
}

// req: REQ_BRD_169
#[test]
fn req_brd_169_dialog_opens_with_unmatched_rows() {
    let mut kit = kit();
    assert!(!kit.shell().reuse_mapping.is_open());
    let before = position(&kit, "R101");
    open_dialog(&mut kit);

    let rows = kit.shell().reuse_mapping.rows();
    let sources: Vec<&str> = rows.iter().map(|r| r.source.reference.as_str()).collect();
    assert_eq!(sources, ["R1", "R2", "U1"]);
    assert_eq!(targets(&kit), [None, None, Some("U101")]);
    for row in &rows[..2] {
        assert!(!row.fixed);
        let choices: Vec<&str> = row.choices.iter().map(|c| c.reference.as_str()).collect();
        assert_eq!(choices, ["R101", "R102", "R103"], "only compatible footprints");
        assert!(!row.source.footprint.is_empty());
        assert!(row.choices.iter().all(|c| c.footprint == row.source.footprint));
    }
    assert!(rows[2].fixed, "a matched row is filled and has no chooser");
    assert!(kit.find_by_name("Target for R1: Not mapped").is_some());
    assert!(kit.find_by_name("Target for R2: Not mapped").is_some());
    assert!(kit.find_by_name("Target for U1: U101").is_none());
    assert!(kit.find_by_name("U101").is_some(), "the matched target is shown");

    // Incomplete: the button does nothing.
    confirm(&mut kit);
    kit.settle();
    assert!(kit.shell().reuse_mapping.is_open());
    assert_eq!(position(&kit, "R101"), before);

    // The row under the cursor is marked on the canvas, source and target.
    pick(&mut kit, "R1", "Not mapped", "R101");
    let hover = |kit: &mut UiTestKit, reference: &str| {
        let cell = kit.find_by_name(reference).expect("the source cell").bounds.expect("bounds");
        kit.feed_event(egui::Event::PointerMoved(cell.center()));
        kit.settle();
    };
    hover(&mut kit, "R2");
    assert_eq!(kit.shell().state.reuse_highlight, [uuid(&kit, "R2")]);
    let plain = footprint_pixels(&kit, "R101");
    hover(&mut kit, "R1");
    assert_eq!(kit.shell().state.reuse_highlight, [uuid(&kit, "R1"), uuid(&kit, "R101")]);
    assert_ne!(footprint_pixels(&kit, "R101"), plain, "the target is outlined on the canvas");

    kit.click_by_name("Cancel").expect("cancel");
    kit.settle();
    assert!(!kit.shell().reuse_mapping.is_open());
    assert!(kit.shell().state.reuse_highlight.is_empty());
    assert_eq!(position(&kit, "R101"), before);
}

// req: REQ_BRD_169
#[test]
fn req_brd_169_manual_pairs_complete_the_replication() {
    let mut kit = kit();
    let scratch = Scratch::new("complete");
    let original = saved(&mut kit, &scratch.0.join("before.kicad_pcb"));
    open_dialog(&mut kit);
    pick(&mut kit, "R1", "Not mapped", "R101");

    pick(&mut kit, "R2", "Not mapped", "R101");
    assert_eq!(targets(&kit), [Some("R101"), None, Some("U101")]);
    assert!(kit.find_by_name("R101 is already mapped to R1.").is_some(), "the reason is shown");
    pick(&mut kit, "R2", "Not mapped", "R103");
    assert_eq!(targets(&kit), [Some("R101"), None, Some("U101")]);
    assert!(kit.find_by_name("Net A would be split over A2, X.").is_some(), "the reason is shown");

    pick(&mut kit, "R2", "Not mapped", "R102");
    assert_eq!(kit.shell().reuse_mapping.map_param(), FULL_MAP);
    confirm(&mut kit);
    wait_for(&mut kit, "the replication", |kit| position(kit, "R101").y == mm_f64(28.0));
    assert!(!kit.shell().reuse_mapping.is_open(), "a complete mapping does not ask again");
    for (source, target) in [("R1", "R101"), ("R2", "R102"), ("U1", "U101")] {
        let (s, t) = (position(&kit, source), position(&kit, target));
        assert_eq!(t, Point::new(s.x, s.y + mm_f64(20.0)), "{target}");
    }

    // One undo step.
    kit.shell_mut().state.send_command("edit.undo", Params::new());
    wait_for(&mut kit, "the undo", |kit| position(kit, "R101").y == mm_f64(22.0));
    assert_eq!(saved(&mut kit, &scratch.0.join("undone.kicad_pcb")), original);
}

// req: REQ_BRD_169
#[test]
fn req_brd_169_mapping_parameter_by_tl_gives_same_board() {
    let scratch = Scratch::new("tl");

    let mut by_dialog = kit();
    open_dialog(&mut by_dialog);
    pick(&mut by_dialog, "R1", "Not mapped", "R101");
    pick(&mut by_dialog, "R2", "Not mapped", "R102");
    confirm(&mut by_dialog);
    wait_for(&mut by_dialog, "the replication", |kit| position(kit, "R101").y == mm_f64(28.0));
    let dialog_board = saved(&mut by_dialog, &scratch.0.join("dialog.kicad_pcb"));

    let mut by_tl = kit();
    let line = format!("test.replicate source={SOURCE} targets={TARGETS} map={FULL_MAP}");
    let done = ticad_dsl::exec_line(&mut &by_tl.shell().state.handle, &line).expect("tl line");
    assert_eq!(done.reply.text, "replicated");
    wait_for(&mut by_tl, "the replication", |kit| position(kit, "R101").y == mm_f64(28.0));
    assert!(!by_tl.shell().reuse_mapping.is_open(), "tl gives the mapping; nothing is asked");
    assert_eq!(saved(&mut by_tl, &scratch.0.join("tl.kicad_pcb")), dialog_board);
}

// req: REQ_BRD_169
#[test]
fn req_brd_169_two_target_sets_complete_the_replication() {
    let scratch = Scratch::new("two-sets");
    let targets = format!("{TARGETS};{SECOND_TARGETS}");
    let full_map = format!("{FULL_MAP};{SECOND_MAP}");
    let replicated = |kit: &mut UiTestKit| {
        position(kit, "R101").y == mm_f64(28.0) && position(kit, "R201").y == mm_f64(48.0)
    };

    let mut by_dialog = kit();
    let params = Params::new().text("source", SOURCE).text("targets", &targets);
    by_dialog.shell_mut().state.send_command("test.replicate", params);
    wait_for(&mut by_dialog, "the mapping rows", |kit| !kit.shell().reuse_mapping.rows().is_empty());
    let sets: Vec<usize> = by_dialog.shell().reuse_mapping.rows().iter().map(|r| r.set).collect();
    assert_eq!(sets, [0, 0, 0, 1, 1, 1]);
    // Once a row of the first set is chosen, its name no longer says "Not mapped".
    for (source, target) in [("R1", "R101"), ("R1", "R201"), ("R2", "R102"), ("R2", "R202")] {
        pick(&mut by_dialog, source, "Not mapped", target);
    }
    assert_eq!(by_dialog.shell().reuse_mapping.map_param(), full_map);
    confirm(&mut by_dialog);
    wait_for(&mut by_dialog, "the replication", replicated);
    assert!(!by_dialog.shell().reuse_mapping.is_open(), "a complete mapping does not ask again");
    for (source, target) in [("R1", "R201"), ("R2", "R202"), ("U1", "U201")] {
        let (s, t) = (position(&by_dialog, source), position(&by_dialog, target));
        assert_eq!(t, Point::new(s.x, s.y + mm_f64(40.0)), "{target}");
    }
    let dialog_board = saved(&mut by_dialog, &scratch.0.join("dialog.kicad_pcb"));

    let mut by_tl = kit();
    let line = format!("test.replicate source={SOURCE} targets={targets} map={full_map}");
    let done = ticad_dsl::exec_line(&mut &by_tl.shell().state.handle, &line).expect("tl line");
    assert_eq!(done.reply.text, "replicated");
    wait_for(&mut by_tl, "the replication", replicated);
    assert_eq!(saved(&mut by_tl, &scratch.0.join("tl.kicad_pcb")), dialog_board);
}

// Infrastructure test, no requirement (T3.083: UIG-101 and UIG-102 for the mapping table).
#[test]
fn reuse_mapping_table_sorts_filters_and_takes_the_keyboard() {
    let mut kit = kit();
    open_dialog(&mut kit);
    let key = |kit: &mut UiTestKit, key: egui::Key| {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        kit.feed_events(vec![event(true), event(false)]);
        kit.settle();
    };

    // Down from R1's chooser to R2's, open it, move to R102 and confirm.
    let first = "Target for R1: Not mapped";
    for _ in 0..40 {
        if kit.focused_node().and_then(|n| n.name).as_deref() == Some(first) {
            break;
        }
        key(&mut kit, egui::Key::Tab);
    }
    assert_eq!(kit.focused_node().and_then(|n| n.name).as_deref(), Some(first), "Tab reaches the choosers");
    key(&mut kit, egui::Key::ArrowDown);
    key(&mut kit, egui::Key::Enter);
    for _ in 0..2 {
        key(&mut kit, egui::Key::ArrowDown);
    }
    key(&mut kit, egui::Key::Enter);
    assert_eq!(targets(&kit), [None, Some("R102"), Some("U101")]);

    kit.click_by_name("Source").expect("sort by source");
    kit.click_by_name("Source").expect("sort by source, descending");
    kit.settle();
    let order = |kit: &UiTestKit| -> Vec<String> {
        let text = kit.shell().reuse_mapping.tsv();
        text.lines().map(|l| l.split('\t').next().unwrap_or_default().to_owned()).collect()
    };
    assert_eq!(order(&kit), ["U1", "R2", "R1"]);

    kit.click_by_name("Filter components").expect("focus the filter");
    kit.feed_event(egui::Event::Text("soic".into()));
    kit.settle();
    assert_eq!(order(&kit), ["U1"]);
    kit.feed_event(egui::Event::Text("zzz".into()));
    kit.settle();
    assert!(kit.find_by_name("No components match the filter.").is_some());

    key(&mut kit, egui::Key::Escape);
    assert!(!kit.shell().reuse_mapping.is_open());
}
