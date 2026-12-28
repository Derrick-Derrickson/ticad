//! The screen catalogue and screenshot harness (T5.018, ARCH_UI_011, ARCH_UI_002).
//!
//! `scripts/uishots.sh` writes the screenshots with the ignored test `write_screenshots`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ticad_project::{JournalFile, JournalFs, RealJournalFs};
use ticad_ui::i18n::set_locale;
use ticad_ui::testkit::catalogue::{
    capture, capture_paced, capture_with_engine, is_plugin_screen, missing_screens, pump_idle,
    registry_shell, screens,
    screens_csv, Screen, ScreenKind, SCALES, THEMES,
};
use ticad_ui::testkit::{compare_screenshots, CompareTolerance, Screenshot};
use ticad_ui::tokens::ThemeMode;
use ticad_ui::panels::Panel;

/// Captures change the working directory and the locale, which are process-wide.
static CAPTURE_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    let guard = CAPTURE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");
    guard
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A scratch directory holding the sample board, and the process's working directory while it
/// lives. The board is opened by a relative path, so no temporary path shows in a screenshot.
struct Sample {
    dir: PathBuf,
    previous: PathBuf,
}

impl Sample {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-screens-{}", std::process::id()));
        let previous = std::env::current_dir().expect("current directory");
        let sample = Self { dir, previous };
        sample.restore_board();
        sample
    }

    /// Write the sample board afresh, dropping what an earlier capture changed or left behind.
    fn restore_board(&self) {
        std::env::set_current_dir(&self.previous).expect("leave scratch directory");
        let _ = std::fs::remove_dir_all(&self.dir);
        std::fs::create_dir_all(&self.dir).expect("create scratch directory");
        std::env::set_current_dir(&self.dir).expect("enter scratch directory");
        let mut engine = ticad_testkit::boards::BoardBuilder::new()
            .layers(2)
            .outline(0.0, 0.0, 50.0, 40.0)
            .smd2("U1", 10.0, 20.0)
            .smd2("U2", 35.0, 20.0)
            .net("SIG_A", &[("U1", "1"), ("U2", "1")])
            .net("SIG_B", &[("U1", "2"), ("U2", "2")])
            .track("SIG_A", "F.Cu", 12.0, 20.0, 33.0, 20.0, 0.25)
            .track("SIG_B", "F.Cu", 12.0, 20.2, 33.0, 20.2, 0.25)
            .via("SIG_A", 22.0, 20.0, 0.6, 0.3)
            .zone("SIG_A", &["F.Cu"], Some((5.0, 5.0, 20.0, 15.0)))
            .build();
        engine
            .save(Some(Path::new("board.kicad_pcb")))
            .expect("save sample board");
        // Saving records a local version, in a directory beside the board, stamped with the time
        // of day. It would show in the Versions panel and differ from run to run.
        for entry in std::fs::read_dir(".").expect("list scratch directory").flatten() {
            if entry.path().is_dir() {
                std::fs::remove_dir_all(entry.path()).expect("remove local history");
            }
        }
    }

    fn capture(&self, screen: &Screen, theme: ThemeMode, scale: u32) -> Screenshot {
        self.restore_board();
        capture(screen, Path::new("board.kicad_pcb"), theme, scale)
            .unwrap_or_else(|e| panic!("capture {}: {e}", screen.id))
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn file_name(screen: &Screen, theme: ThemeMode, scale: u32) -> String {
    let theme = match theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    format!("{}_{theme}_{scale}.png", screen.id)
}

/// How many pixels two screenshots differ in and the box round them, for a failure that only a
/// CI log records.
fn difference(a: &Screenshot, b: &Screenshot) -> String {
    let result = compare_screenshots(a, b, &CompareTolerance::strict());
    if let Some((a, b)) = result.size_mismatch {
        return format!("sizes {a:?} and {b:?}");
    }
    let (mut min, mut max) = ([u32::MAX; 2], [0; 2]);
    for y in 0..a.height {
        for x in 0..a.width {
            if a.pixel(x, y) != b.pixel(x, y) {
                min = [min[0].min(x), min[1].min(y)];
                max = [max[0].max(x), max[1].max(y)];
            }
        }
    }
    format!(
        "{} pixels from {min:?} to {max:?}, channels by up to {}",
        result.differing_pixels, result.max_channel_delta
    )
}

/// The screens to capture: all of them, or those whose ID contains `TICAD_SHOTS_FILTER`.
fn selected_screens() -> Vec<Screen> {
    let shell = registry_shell().expect("headless shell starts on lavapipe");
    let filter = std::env::var("TICAD_SHOTS_FILTER").unwrap_or_default();
    let mut all = screens(&shell);
    all.retain(|s| s.id.contains(&filter));
    assert!(!all.is_empty(), "no screen ID contains {filter:?}");
    all
}

struct FakePanel(&'static str);

impl Panel for FakePanel {
    fn id(&self) -> &str {
        self.0
    }

    fn title(&self) -> String {
        self.0.to_owned()
    }

    fn ui(&mut self, _ui: &mut egui::Ui, _state: &mut ticad_ui::app::ShellState) {}
}

// Infrastructure test, no requirement (T5.018: every registered screen has a catalogue entry).
#[test]
fn catalogue_covers_every_registered_panel_dialog_and_tool() {
    let _guard = lock();
    let mut shell = registry_shell().expect("headless shell starts on lavapipe");
    let all = screens(&shell);
    assert_eq!(missing_screens(&shell, &all), Vec::<String>::new());
    let mut ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "screen IDs must be unique");

    // A plugin's panel is left out by rule; any other new panel without an entry is reported.
    for id in ["plugin.sample", "unlisted"] {
        shell
            .shell
            .add_panel(Box::new(FakePanel(id)), ticad_ui::app::DockSide::Trailing);
    }
    let all = screens(&shell);
    assert!(all.iter().all(|s| !is_plugin_screen(&s.id)));
    assert_eq!(missing_screens(&shell, &all), vec!["unlisted".to_owned()]);
}

// Infrastructure test, no requirement (T5.018: a screen's background work may be slow).
#[test]
fn pump_idle_waits_for_slow_background_work() {
    let _guard = lock();
    let mut shell = registry_shell().expect("headless shell starts on lavapipe");
    // Stands for an engine answer that arrives late, as on a loaded CI runner.
    let start = std::time::Instant::now();
    let answered = |_: &_| start.elapsed() >= std::time::Duration::from_secs(3);
    pump_idle(&mut shell, answered);
    assert!(answered(&shell), "pump_idle gave up after {:?}", start.elapsed());
}

// Infrastructure test, no requirement (T5.018: screens.csv matches the running application).
#[test]
fn catalogue_screens_csv_is_current() {
    let _guard = lock();
    let shell = registry_shell().expect("headless shell starts on lavapipe");
    let all = screens(&shell);
    for screen in &all {
        assert!(
            repo_root().join(screen.module).is_file(),
            "{}: source module {} does not exist",
            screen.id,
            screen.module
        );
    }
    let expected = screens_csv(&all);
    if let Ok(out) = std::env::var("TICAD_SCREENS_CSV_OUT") {
        std::fs::write(&out, &expected).unwrap_or_else(|e| panic!("write {out}: {e}"));
        return;
    }
    let path = repo_root().join("docs/release/uig/screens.csv");
    let actual = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    assert_eq!(
        actual.replace("\r\n", "\n"),
        expected,
        "screens.csv is out of date: run scripts/uishots.sh --csv"
    );
}

/// Pairs that are meant to look the same: each dialog opens on its first page, and the History
/// panel is the one the default workspace shows.
const SAME_SCREENS: [(&str, &str); 3] = [
    ("board_setup", "board_setup.layer_stack"),
    ("history", "select.idle"),
    ("preferences", "preferences.display"),
];

// Infrastructure test, no requirement (T5.018: screenshots are stable enough to diff).
#[test]
fn screenshots_are_deterministic_on_lavapipe() {
    let _guard = lock();
    let all = selected_screens();
    let sample = Sample::new();
    let mut differing = Vec::new();
    // Two screens that look the same mean one of them was not brought up.
    let mut seen: Vec<(String, Screenshot)> = Vec::new();
    // Every screen in both themes at 100 %, and in one theme at each larger scale.
    for screen in &all {
        for (theme, scale) in [
            (ThemeMode::Dark, 100),
            (ThemeMode::Light, 100),
            (ThemeMode::Dark, 150),
            (ThemeMode::Light, 200),
        ] {
            let first = sample.capture(screen, theme, scale);
            let second = sample.capture(screen, theme, scale);
            if first != second {
                differing.push(format!(
                    "{} ({})",
                    file_name(screen, theme, scale),
                    difference(&first, &second)
                ));
            }
            if (theme, scale) == (ThemeMode::Dark, 100) {
                for (other, shot) in &seen {
                    assert!(
                        *shot != first || SAME_SCREENS.contains(&(other.as_str(), screen.id.as_str())),
                        "{other} and {} look the same",
                        screen.id
                    );
                }
                seen.push((screen.id.clone(), first));
            }
        }
    }
    assert!(
        differing.is_empty(),
        "screenshots differ between two runs: {differing:?}"
    );
}

// Infrastructure test, no requirement (T5.018: a slow machine takes the same screenshot).
#[test]
fn slow_frames_do_not_change_a_screenshot() {
    let _guard = lock();
    let shell = registry_shell().expect("headless shell starts on lavapipe");
    // The pointer rests on a pad here, so a hover card is due once its delay has passed.
    let screen = screens(&shell)
        .into_iter()
        .find(|s| s.id == "route.rejected")
        .expect("route.rejected screen");
    let sample = Sample::new();
    let quick = sample.capture(&screen, ThemeMode::Light, 100);
    sample.restore_board();
    let slow = capture_paced(
        &screen,
        Path::new("board.kicad_pcb"),
        ThemeMode::Light,
        100,
        std::time::Duration::from_millis(600),
    )
    .expect("capture with slow frames");
    assert!(quick == slow, "a slow frame changed the screenshot");
}

/// The real filesystem, except that the recovery journal takes seconds to create, as on a loaded
/// disk: its writer thread is then still at work after the screen has been brought up.
struct SlowJournal;

impl JournalFs for SlowJournal {
    fn create_new(&self, path: &Path) -> std::io::Result<Box<dyn JournalFile>> {
        std::thread::sleep(Duration::from_secs(3));
        RealJournalFs.create_new(path)
    }
    fn open_append(&self, path: &Path) -> std::io::Result<Box<dyn JournalFile>> {
        RealJournalFs.open_append(path)
    }
    fn read_all(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        RealJournalFs.read_all(path)
    }
    fn exists(&self, path: &Path) -> bool {
        RealJournalFs.exists(path)
    }
    fn rename_and_sync(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        RealJournalFs.rename_and_sync(from, to)
    }
    fn sync_dir(&self, dir: &Path) -> std::io::Result<()> {
        RealJournalFs.sync_dir(dir)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        RealJournalFs.remove_file(path)
    }
    fn metadata_len(&self, path: &Path) -> std::io::Result<u64> {
        RealJournalFs.metadata_len(path)
    }
}

// Infrastructure test, no requirement (T5.018: a slow disk takes the same screenshot).
#[test]
fn slow_journal_does_not_change_a_screenshot() {
    let _guard = lock();
    let shell = registry_shell().expect("headless shell starts on lavapipe");
    let all = screens(&shell);
    let sample = Sample::new();
    let mut differing = Vec::new();
    // The route tool writes its session to the recovery journal, whose size the status bar shows.
    for id in ["route.busy", "route.rejected"] {
        let screen = all.iter().find(|s| s.id == id).expect("route screen");
        let quick = sample.capture(screen, ThemeMode::Light, 100);
        sample.restore_board();
        let mut engine = ticad_dsl::front_end_engine();
        engine.set_journal_fs(Arc::new(SlowJournal));
        let slow = capture_with_engine(
            screen,
            Path::new("board.kicad_pcb"),
            ThemeMode::Light,
            100,
            engine,
        )
        .expect("capture with a slow journal");
        if quick != slow {
            differing.push(format!("{id} ({})", difference(&quick, &slow)));
        }
    }
    assert!(
        differing.is_empty(),
        "a slow journal changed the screenshots: {differing:?}"
    );
}

#[test]
#[ignore = "writes the screenshot set; run by scripts/uishots.sh"]
fn write_screenshots() {
    let _guard = lock();
    let out = PathBuf::from(std::env::var("TICAD_SHOTS_DIR").expect("TICAD_SHOTS_DIR"));
    let out = std::path::absolute(out).expect("absolute output directory");
    std::fs::create_dir_all(&out).expect("create output directory");
    let all = selected_screens();
    let sample = Sample::new();
    for screen in &all {
        for theme in THEMES {
            for scale in SCALES {
                let png = sample.capture(screen, theme, scale).to_png();
                std::fs::write(out.join(file_name(screen, theme, scale)), png)
                    .expect("write screenshot");
            }
        }
    }
    let states = all.iter().filter(|s| s.kind == ScreenKind::Tool).count();
    println!(
        "{} screens ({states} tool states) written to {}",
        all.len(),
        out.display()
    );
}
