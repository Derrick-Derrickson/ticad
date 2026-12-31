//! The Output Jobs panel (T4.144, REQ_OUT_152, REQ_OUT_153): running a job in one action, the
//! status of each step, running one step, step settings in the Properties panel, the
//! desktop notification (UIG-112) and the freshness of the outputs.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::UiTestKit;
use ticad_ui::panels::jobs::{JobsPanel, PANEL_ID};
use ticad_ui::panels::properties::PANEL_ID as PROPERTIES;
use ticad_ui::widgets::{CellMark, CellValue};

const BOARD: &str = "(kicad_pcb (version 20240108) (generator \"pcbnew\") (generator_version \"8.0\")\n\
  (general (thickness 1.6)) (paper \"A4\")\n\
  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user)) (net 0 \"\")\n\
  (gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\") (uuid \"e1\"))\n\
  (via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 0) (uuid \"v1\")))\n";

/// Column positions of the step table.
const GENERATOR: usize = 1;
const STATUS: usize = 5;
const FRESHNESS: usize = 6;
const MESSAGE: usize = 7;

const DONE: &str = "Succeeded";
const FAILED: &str = "Failed";

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-ui-jobs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        std::fs::write(dir.join("demo.kicad_pcb"), BOARD).expect("write board");
        TempDir(dir)
    }

    fn job(&self, steps: &[(&str, &str)]) {
        let mut text = "version = 1\n".to_owned();
        for (generator, source) in steps {
            text.push_str(&format!("\n[[step]]\ngenerator = \"{generator}\"\nsource = \"{source}\"\n"));
        }
        std::fs::write(self.0.join("release.ticad_job"), text).expect("write job");
    }

    fn board(&self) -> PathBuf {
        self.0.join("demo.kicad_pcb")
    }

    fn outputs(&self) -> PathBuf {
        self.0.join("outputs/release")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The notifications a test run asked the desktop for.
type Notes = Arc<Mutex<Vec<String>>>;

fn wait(kit: &mut UiTestKit, what: &str, mut done: impl FnMut(&mut UiTestKit) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    let mut x = 1.0;
    while !done(kit) {
        assert!(Instant::now() < end, "timed out waiting for {what}: {:?}", rows(kit));
        // Input brings the frame that a timer alone would bring later.
        x = 3.0 - x;
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(x, 1.0)));
        std::thread::sleep(Duration::from_millis(10));
    }
    kit.settle();
}

fn panel(kit: &UiTestKit) -> &JobsPanel {
    kit.shell().workspace.panel::<JobsPanel>(PANEL_ID).expect("Output Jobs panel")
}

fn rows(kit: &UiTestKit) -> Vec<Vec<String>> {
    panel(kit).rows()
}

fn column(kit: &UiTestKit, col: usize) -> Vec<String> {
    rows(kit).into_iter().map(|r| r[col].clone()).collect()
}

/// The panel on `dir`'s board, with the desktop notifications and folder openings recorded.
/// The window is tall enough for the Properties panel's fields above the bottom dock.
fn open(dir: &TempDir, steps: usize) -> (UiTestKit, Notes, Arc<Mutex<Vec<PathBuf>>>) {
    let mut kit = UiTestKit::new(Some(&dir.board()), [1600, 1200]).expect("kit");
    let notes = Notes::default();
    let opened = Arc::new(Mutex::new(Vec::new()));
    let panel = kit.shell_mut().workspace.panel_mut::<JobsPanel>(PANEL_ID).expect("Output Jobs panel");
    let sink = Arc::clone(&notes);
    panel.set_notifier(Box::new(move |_, body| {
        sink.lock().unwrap().push(body.to_owned());
        Ok(())
    }));
    let sink = Arc::clone(&opened);
    panel.set_opener(Box::new(move |path: &Path| {
        sink.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }));
    kit.render_initial();
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait(&mut kit, "the job to be read", |kit| rows(kit).len() == steps);
    (kit, notes, opened)
}

fn click(kit: &mut UiTestKit, name: &str) {
    kit.click_by_name(name).unwrap_or_else(|e| panic!("click {name:?}: {e}"));
}

/// Click the table row of step `n`, counting from 1.
fn click_step(kit: &mut UiTestKit, n: usize) {
    let label = rows(kit)[n - 1].join(" | ");
    click(kit, &label);
}

// req: REQ_OUT_152
#[test]
fn req_out_152_run_job_from_panel_in_one_action() {
    let dir = TempDir::new("run");
    dir.job(&[("gerber", "board"), ("excellon", "board"), ("position", "board")]);
    let (mut kit, _, opened) = open(&dir, 3);
    assert_eq!(column(&kit, GENERATOR), ["gerber", "excellon", "position"]);
    assert_eq!(column(&kit, FRESHNESS), ["Not generated"; 3]);
    assert!(!dir.outputs().exists());

    click(&mut kit, "Run Job");
    wait(&mut kit, "all steps to succeed", |kit| column(kit, STATUS) == [DONE; 3]);
    wait(&mut kit, "the outputs to be current", |kit| column(kit, FRESHNESS) == ["Up to date"; 3]);
    let records = ticad_project::read_lock(&dir.outputs()).expect("outputs.lock");
    for generator in ["gerber", "excellon", "position"] {
        let mut mine = records.iter().filter(|r| r.generator == generator).peekable();
        assert!(mine.peek().is_some(), "no {generator} output: {records:?}");
        assert!(mine.all(|r| dir.outputs().join(&r.path).is_file()), "{records:?}");
    }

    click(&mut kit, "Open Folder");
    assert_eq!(*opened.lock().unwrap(), [dir.outputs()]);
}

// req: REQ_OUT_153
#[test]
fn req_out_153_per_output_status_shown_in_panel() {
    let dir = TempDir::new("status");
    // There is no panel data, so the second step fails.
    dir.job(&[("gerber", "board"), ("excellon", "panel"), ("position", "board")]);
    let (mut kit, _, _) = open(&dir, 3);

    click(&mut kit, "Run Job");
    wait(&mut kit, "the run to end", |kit| column(kit, STATUS) == [DONE, FAILED, DONE]);
    let messages = column(&kit, MESSAGE);
    assert!(messages[1].contains("there is no panel data"), "{messages:?}");
    assert!(messages[0].contains(".g"), "the files of a step are named: {messages:?}");

    // The status is on the screen as a mark and a word, with its message (UIG-133).
    let marks: Vec<CellMark> = panel(&kit)
        .table()
        .rows
        .iter()
        .map(|r| match &r.cells[STATUS] {
            CellValue::Marked { mark, .. } => *mark,
            other => panic!("a status without a mark: {other:?}"),
        })
        .collect();
    assert_eq!(marks, [CellMark::Ok, CellMark::Error, CellMark::Ok]);
    for (n, status) in [(1, DONE), (2, FAILED), (3, DONE)] {
        let label = rows(&kit)[n - 1].join(" | ");
        assert!(label.contains(status), "{label}");
        assert!(kit.find_by_name(&label).is_some(), "no row on screen: {label}");
    }
    assert!(kit.find_by_name("2 of 3 steps succeeded").is_some());
}

#[test]
fn run_step_runs_only_the_selected_step() {
    let dir = TempDir::new("step");
    dir.job(&[("gerber", "board"), ("excellon", "board")]);
    let (mut kit, _, _) = open(&dir, 2);

    click_step(&mut kit, 2);
    click(&mut kit, "Run Step");
    wait(&mut kit, "the step to succeed", |kit| column(kit, STATUS)[1] == DONE);
    assert_eq!(column(&kit, STATUS)[0], "Not run");
    let records = ticad_project::read_lock(&dir.outputs()).expect("outputs.lock");
    assert!(records.iter().all(|r| r.generator == "excellon"), "{records:?}");
}

#[test]
fn steps_of_one_generator_each_have_their_own_freshness() {
    let dir = TempDir::new("twins");
    let file = dir.0.join("release.ticad_job");
    let job = "version = 1\n\n[[step]]\ngenerator = \"position\"\noutput_path = \"a\"\n\n\
        [[step]]\ngenerator = \"position\"\noutput_path = \"b\"\n";
    std::fs::write(&file, job).expect("write job");
    let (mut kit, _, _) = open(&dir, 2);

    click_step(&mut kit, 1);
    click(&mut kit, "Run Step");
    wait(&mut kit, "the step to succeed", |kit| column(kit, STATUS)[0] == DONE);
    wait(&mut kit, "only step 1 current", |kit| column(kit, FRESHNESS) == ["Up to date", "Not generated"]);
    assert_eq!(column(&kit, STATUS)[1], "Not run");

    // Changed settings make what the step wrote out of date.
    std::fs::write(&file, job.replacen("output_path = \"a\"", "output_path = \"c\"", 1)).expect("write job");
    wait(&mut kit, "step 1 out of date", |kit| column(kit, FRESHNESS) == ["Out of date", "Not generated"]);
    std::fs::write(&file, job).expect("write job");
    wait(&mut kit, "step 1 current again", |kit| column(kit, FRESHNESS) == ["Up to date", "Not generated"]);

    let records = ticad_project::read_lock(&dir.outputs()).expect("outputs.lock");
    std::fs::remove_file(dir.outputs().join(&records[0].path)).expect("remove output");
    wait(&mut kit, "a missing file of step 1", |kit| column(kit, FRESHNESS) == ["Missing", "Not generated"]);

    // A record that names no step could be of either.
    let lock = dir.outputs().join("outputs.lock");
    let text = std::fs::read_to_string(&lock).expect("read record");
    let older: String = text
        .lines()
        .filter(|l| !l.starts_with("step = ") && !l.starts_with("definition = "))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&lock, older).expect("write record");
    wait(&mut kit, "no step claimed", |kit| column(kit, FRESHNESS) == ["Unknown"; 2]);
}

#[test]
fn step_settings_are_edited_in_the_properties_panel() {
    let dir = TempDir::new("props");
    dir.job(&[("gerber", "board"), ("excellon", "board")]);
    let (mut kit, _, _) = open(&dir, 2);
    assert!(kit.shell_mut().workspace.show_panel(PROPERTIES));
    kit.settle();

    click_step(&mut kit, 2);
    wait(&mut kit, "the settings of step 2", |kit| kit.find_by_name("Step 2: excellon").is_some());
    // The fields come from the generator's schema.
    wait(&mut kit, "the units field", |kit| kit.find_by_name("Units").is_some());
    click(&mut kit, "Units");
    kit.feed_event(egui::Event::Text("inch".to_owned()));
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    let file = dir.0.join("release.ticad_job");
    wait(&mut kit, "the job file to change", |_| {
        std::fs::read_to_string(&file).is_ok_and(|t| t.contains("units = \"inch\""))
    });
}

// UIG-112: one notification when a run ends unnoticed, none when the user is looking.
#[test]
fn a_run_that_ends_while_unfocused_sends_one_notification() {
    let dir = TempDir::new("notify");
    dir.job(&[("excellon", "board")]);
    let (mut kit, notes, _) = open(&dir, 1);

    kit.feed_event(egui::Event::WindowFocused(false));
    click(&mut kit, "Run Job");
    wait(&mut kit, "the run to end", |kit| column(kit, STATUS) == [DONE]);
    wait(&mut kit, "the notification", |_| !notes.lock().unwrap().is_empty());
    assert_eq!(notes.lock().unwrap().len(), 1, "{:?}", notes.lock().unwrap());

    kit.feed_event(egui::Event::WindowFocused(true));
    std::fs::remove_dir_all(dir.outputs()).expect("remove outputs");
    click(&mut kit, "Run Job");
    wait(&mut kit, "the second run", |_| dir.outputs().join("outputs.lock").is_file());
    kit.settle();
    assert_eq!(notes.lock().unwrap().len(), 1, "{:?}", notes.lock().unwrap());
}

#[test]
fn outputs_of_an_edited_board_or_file_are_marked() {
    let dir = TempDir::new("fresh");
    dir.job(&[("excellon", "board")]);
    let (mut kit, _, _) = open(&dir, 1);
    click(&mut kit, "Run Job");
    wait(&mut kit, "current outputs", |kit| column(kit, FRESHNESS) == ["Up to date"]);

    let record = ticad_project::read_lock(&dir.outputs()).expect("outputs.lock").remove(0);
    let file = dir.outputs().join(&record.path);
    let original = std::fs::read(&file).expect("read output");
    std::fs::write(&file, "edited by hand\n").expect("edit output");
    wait(&mut kit, "a changed file", |kit| column(kit, FRESHNESS) == ["Changed"]);
    std::fs::remove_file(&file).expect("remove output");
    wait(&mut kit, "a missing file", |kit| column(kit, FRESHNESS) == ["Missing"]);
    std::fs::write(&file, original).expect("restore output");

    let r = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "via.place 8,5").expect("exec");
    assert!(!r.reply.is_error, "{}", r.reply.text);
    wait(&mut kit, "stale outputs", |kit| column(kit, FRESHNESS) == ["Out of date"]);
}
