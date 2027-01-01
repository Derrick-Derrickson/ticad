use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use ticad_agent::quiet::{self, QuietSpec};
use ticad_agent::refboard::{self, RefSpec};
use ticad_render::gpu::{hardware_adapters, DeviceKind};
use ticad_ui::latency::{
    run_gui_latency, FrameTimings, GuiLatencyConfig, GuiLatencyResult, LatencyProbe, LatencyReport,
};

static MEASURE: Mutex<()> = Mutex::new(());

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-lat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn collect_pcb_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_pcb_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("kicad_pcb") {
            out.push(path);
        }
    }
}

fn all_required_boards(scratch: &Scratch) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let mut corpus = Vec::new();
    collect_pcb_files(&root.join("corpus/boards"), &mut corpus);
    corpus.sort();
    assert!(!corpus.is_empty(), "corpus/boards must contain boards");

    let mut boards = Vec::with_capacity(corpus.len() + 1);
    for (idx, src) in corpus.iter().enumerate() {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("board-{idx}.kicad_pcb"));
        let dst = scratch.path(&format!("{idx:02}-{name}"));
        std::fs::copy(src, &dst).expect("copy corpus board");
        boards.push(dst);
    }

    let ref_path = scratch.path("refboard.kicad_pcb");
    refboard::write(&RefSpec::default(), &ref_path).expect("write stage 1 reference board");
    boards.push(ref_path);
    boards
}

fn quiet_spec() -> QuietSpec {
    QuietSpec {
        cpu_busy_max: 0.20,
        run_queue_max: 6,
        settle: Duration::from_secs(2),
        timeout: Duration::from_secs(10),
        interval: Duration::from_millis(500),
        span: Duration::from_secs(3),
        ..QuietSpec::default()
    }
}

fn run_guarded_if_gpu<T>(mut f: impl FnMut() -> T) -> (bool, T) {
    if hardware_adapters().is_empty() {
        return (true, f());
    }
    let spec = quiet_spec();
    let mut last = None;
    for _attempt in 1..=3 {
        if !quiet::wait(&spec).is_quiet() {
            eprintln!("not measured: machine busy");
            return (false, last.unwrap_or_else(&mut f));
        }
        let guard = quiet::guard(&spec);
        let res = f();
        if !guard.finish().is_void() {
            return (true, res);
        }
        last = Some(res);
        eprintln!("void run: foreign load rose during measurement, retrying");
    }
    eprintln!("not measured: every attempt voided by foreign load");
    (false, last.unwrap_or_else(f))
}

// Infrastructure test, no requirement (UIG-106 headline figure).
#[test]
fn latency_probe_records_max_not_percentile() {
    let mut p = LatencyProbe::new(1024);
    // 99 fast events and one slow one: the maximum must be the slow one.
    for id in 0..100u64 {
        let t = id * 10_000_000;
        p.input_at(id, t);
        p.presented_at(id, t + if id == 57 { 40_000_000 } else { 1_000_000 });
    }
    let r = p.report();
    assert_eq!(r.events, 100);
    assert_eq!(r.max_ns, 40_000_000);
    assert_eq!(r.histogram.iter().sum::<u64>(), 100);
    assert_eq!(p.latencies().len(), 100);
    // Unmatched or repeated presents are ignored.
    p.presented_at(57, 1);
    p.presented_at(9999, 1);
    assert_eq!(p.report().events, 100);
}

// Infrastructure test, no requirement.
#[test]
fn latency_report_format_round_trips() {
    let mut p = LatencyProbe::new(16);
    for (id, ns) in [(1u64, 700u64), (2, 1_500_000), (3, 4_900_000)] {
        p.input_at(id, 100);
        p.presented_at(id, 100 + ns);
    }
    let r = p.report();
    let text = r.to_text();
    assert!(text.starts_with("ticad-report 1 latency\n"));
    let back = LatencyReport::parse(&text).expect("parse");
    assert_eq!(back, r);
    assert_eq!(back.to_text(), text);
    assert!(LatencyReport::parse("garbage").is_none());
}

// Infrastructure test, no requirement.
#[test]
fn latency_probe_overhead_below_one_microsecond_per_event() {
    const N: u64 = 100_000;
    let mut p = LatencyProbe::new(N as usize);
    let t0 = Instant::now();
    for id in 0..N {
        p.input(id);
        p.presented(id);
    }
    let per_event = t0.elapsed().as_nanos() as u64 / N;
    assert!(per_event < 1000, "{per_event} ns per event");
    assert_eq!(p.report().events, N);
}

// Infrastructure test, no requirement: the maximum survives more than SLOTS pending events.
#[test]
fn latency_probe_keeps_maximum_when_slots_overflow() {
    let mut p = LatencyProbe::new(1024);
    for id in 0..300u64 {
        p.input_at(id, (id + 1) * 1_000_000);
    }
    for id in 0..300u64 {
        p.presented_at(id, 301_000_000);
    }
    let r = p.report();
    assert_eq!(r.max_ns, 300_000_000);
    assert_eq!(r.dropped, 44);
    assert_eq!(r.events, 256);
}

// Infrastructure test, no requirement: the free-slot sentinel id is never recorded.
#[test]
fn latency_probe_ignores_sentinel_id() {
    let mut p = LatencyProbe::new(4);
    p.presented_at(u64::MAX, 5_000_000_000);
    assert_eq!(p.report().events, 0);
    assert_eq!(p.report().max_ns, 0);
}

// req: REQ_UI_281
#[test]
fn req_ui_281_visible_response_within_5_ms() {
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("req281");
    let boards = all_required_boards(&scratch);
    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 1,
        ..Default::default()
    };

    let (measured, results) = run_guarded_if_gpu(|| {
        boards
            .iter()
            .map(|b| {
                run_gui_latency(Some(b), &cfg)
                    .unwrap_or_else(|e| panic!("run_gui_latency failed on {}: {e}", b.display()))
            })
            .collect::<Vec<GuiLatencyResult>>()
    });

    let mut max_ns = 0u64;
    let mut max_board = String::new();
    let mut saw_hw = false;
    for res in &results {
        let missing = res.missing_classes();
        assert!(
            missing.is_empty(),
            "all input classes must be covered on {} (missing: {missing:?})",
            res.board
        );
        assert!(
            res.load_tasks_overlapped > 0,
            "DRC and zone fill load must overlap input injection on {}",
            res.board
        );
        assert!(res.idle.events > 0, "idle phase must record events on {}", res.board);
        assert!(
            res.loaded.events > 0,
            "loaded phase must record events on {}",
            res.board
        );
        assert!(
            res.combined.max_ns > 0,
            "max latency must be positive on {}",
            res.board
        );
        res.check_non_timing()
            .unwrap_or_else(|e| panic!("REQ_UI_281 non-timing check failed on {}: {e}", res.board));
        if measured {
            res.check_timing()
                .unwrap_or_else(|e| panic!("REQ_UI_281 bound missed on {}: {e}", res.board));
        }
        if res.kind != DeviceKind::Software {
            saw_hw = true;
        }
        if res.combined.max_ns > max_ns {
            max_ns = res.combined.max_ns;
            max_board = res.board.clone();
        }
    }
    if measured && saw_hw {
        assert!(
            max_ns <= 5_000_000,
            "REQ_UI_281 max across {} boards was {:.3} ms on {max_board} (bound 5.000 ms)",
            results.len(),
            max_ns as f64 / 1e6
        );
    }
}

// Infrastructure test, no requirement (T2.150: all 8 input classes covered and recorded).
#[test]
fn latency_events_all_classes_covered() {
    use ticad_ui::latency::{run_gui_latency, GuiLatencyConfig, InputClass, ALL_INPUT_CLASSES};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let board = root.join("corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let tmp = std::env::temp_dir().join(format!(
        "ticad-ui-classes-{}.kicad_pcb",
        std::process::id()
    ));
    std::fs::copy(&board, &tmp).expect("copy corpus board");

    let cfg = GuiLatencyConfig {
        threads: 1,
        rounds: 1,
        ..Default::default()
    };
    let res = run_gui_latency(Some(&tmp), &cfg);
    let _ = std::fs::remove_file(&tmp);

    let res = res.expect("run_gui_latency succeeds");
    for class in ALL_INPUT_CLASSES {
        assert!(
            res.classes_covered.contains(&class),
            "missing input class {class:?} in {:?}",
            res.classes_covered
        );
    }
    assert!(
        res.classes_covered.contains(&InputClass::PointerMove)
            && res.classes_covered.contains(&InputClass::Click)
            && res.classes_covered.contains(&InputClass::Drag)
            && res.classes_covered.contains(&InputClass::Wheel)
            && res.classes_covered.contains(&InputClass::Key)
            && res.classes_covered.contains(&InputClass::PaletteKeystroke)
            && res.classes_covered.contains(&InputClass::PanelEdit)
            && res.classes_covered.contains(&InputClass::CommandStart)
    );
    assert!(res.idle.events >= ALL_INPUT_CLASSES.len() as u64);
    assert!(res.loaded.events >= ALL_INPUT_CLASSES.len() as u64);

    // Every class has its own maximum in both phases, and together they hold the phase's maximum.
    for (classes, phase) in [(res.idle_class_max_ns, &res.idle), (res.loaded_class_max_ns, &res.loaded)] {
        assert!(classes.iter().all(Option::is_some), "{classes:?}");
        assert_eq!(classes.iter().flatten().copied().max(), Some(phase.max_ns), "{classes:?}");
    }
    assert_eq!(res.class_lines().lines().count(), ALL_INPUT_CLASSES.len());
}

// Infrastructure test, no requirement (T2.150 / UIG-107: instrumented UI-thread frame sections <= 1 ms on GPU).
#[test]
fn ui_thread_no_call_over_1_ms() {
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("1ms");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let board = root.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let tmp = scratch.path("pic_programmer.kicad_pcb");
    std::fs::copy(&board, &tmp).expect("copy corpus board");

    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 2,
        ..Default::default()
    };
    let (measured, res) = run_guarded_if_gpu(|| run_gui_latency(Some(&tmp), &cfg));

    let res = res.expect("run_gui_latency succeeds");
    let sections = res.max_frame_timings.sections();
    assert_eq!(sections.len(), 7);
    assert!(
        res.max_frame_timings.total_ns > 0,
        "instrumented frame timings must be recorded"
    );
    assert!(
        sections.iter().any(|(_, ns)| *ns > 0),
        "at least one instrumented frame section must be non-zero"
    );
    let _ = FrameTimings::UI_SECTION_BUDGET_NS;
    if measured {
        res.check_ui_thread_1ms()
            .expect("UIG-107 UI-thread sections <= 1 ms on hardware GPU");
    }
}

// Infrastructure test, no requirement (T3.195: per-phase latency breakdown in report).
#[test]
fn latency_report_has_phase_breakdown() {
    use ticad_ui::latency::PhaseTimings;

    let scratch = Scratch::new("phases");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let board = root.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let tmp = scratch.path("pic_programmer.kicad_pcb");
    std::fs::copy(&board, &tmp).expect("copy corpus board");

    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 1,
        ..Default::default()
    };
    let res = run_gui_latency(Some(&tmp), &cfg).expect("run_gui_latency succeeds");

    let phases = res.max_frame_timings.phases.phases();
    assert_eq!(phases.len(), 6);
    for (name, ns) in phases {
        assert!(ns > 0, "phase `{name}` must be recorded and non-zero");
    }

    let report_text = res.to_report_text();
    let parsed_report = LatencyReport::parse(&report_text).expect("stage-1 report still parses");
    assert_eq!(parsed_report, res.combined);

    let parsed_phases =
        PhaseTimings::parse_from_report(&report_text).expect("phase breakdown parses from report");
    assert_eq!(parsed_phases, res.max_frame_timings.phases);
}

// Infrastructure test, no requirement (T3.195: reference board input latency <= 5 ms on hardware GPU).
// The bound is not shown to be met: there is no quiet run since T3.195, and the non-quiet runs
// after T3.201 have worst cases of 7-13 ms and one 197 ms frame (see
// bench/t3201-latency-2026-12-28.txt, which also records a marker overlay cost this test does not
// reach). The bound stays.
#[test]
fn refboard_input_latency_within_bound() {
    if hardware_adapters().is_empty() {
        eprintln!(
            "SKIPPED refboard_input_latency_within_bound: no hardware GPU adapter available (lavapipe only)"
        );
        return;
    }
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("refboard-lat");
    let ref_path = scratch.path("refboard.kicad_pcb");
    refboard::write(&RefSpec::default(), &ref_path).expect("write reference board");

    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 1,
        ..Default::default()
    };
    let (measured, res) = run_guarded_if_gpu(|| run_gui_latency(Some(&ref_path), &cfg));
    let res = res.expect("run_gui_latency succeeds on reference board");
    eprintln!("{}", res.summary());
    if res.kind == DeviceKind::Software {
        eprintln!(
            "SKIPPED refboard_input_latency_within_bound: selected adapter is software ({})",
            res.adapter
        );
        return;
    }
    res.check_non_timing().expect("non-timing invariants");
    if measured {
        res.check_timing()
            .expect("REQ_UI_281 refboard max input-to-present latency <= 5 ms");
    }
}

/// A board with `n` short horizontal tracks on one net, 500 to a row at 0.2 mm pitch.
fn dense_track_board(n: i64) -> ticad_model::Board {
    use ticad_model::{Board, LayerDef, LayerId, NetId, Point, Track, TrackGeom};

    let mut board = Board::new();
    board.layers = vec![LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    }];
    board.nets = vec![String::new(), "NET1".to_owned()].into();
    for i in 0..n {
        let x = (i % 500) * 200_000;
        let y = (i / 500) * 200_000;
        board.tracks.push(Track {
            uuid: format!("t-{i}"),
            layer: LayerId::F_CU,
            width: 150_000,
            net: NetId(1),
            locked: false,
            geom: TrackGeom::Segment {
                a: Point::new(x, y),
                b: Point::new(x + 100_000, y),
            },
        });
    }
    board
}

fn engine_with(board: ticad_model::Board) -> ticad_engine::Engine {
    let mut engine = ticad_dsl::front_end_engine();
    let mut session = ticad_core::Session::from_board(board);
    let _ = session.index();
    engine.session = Some(session);
    engine
}

// Infrastructure test, no requirement (T3.200 / UIG-108: the first frame of a new view does not
// build overlays on the UI thread).
#[test]
fn overlay_first_frame_does_not_build_on_ui_thread() {
    use ticad_edit::state::EditorState;
    use ticad_render::overlay::{OverlayList, OverlayPrimitive};
    use ticad_render::View;
    use ticad_ui::app::HeadlessShell;
    use ticad_ui::latency::{reset_ui_item_visits, ui_item_visits};
    use ticad_ui::overlays::labels::{LabelSettings, LabelsProvider};
    use ticad_ui::overlays::OverlayProvider;

    const BOUND: usize = 16_384;
    let mut shell = HeadlessShell::new_with_engine(engine_with(dense_track_board(200_000)), [1024, 720])
        .expect("shell starts");
    shell.render_initial();
    let snapshot = shell.shell.state.snapshot.clone().expect("snapshot");
    assert!(snapshot.index().is_some(), "the zoomed-in label path needs the copper index");

    let canvas = shell.regions().canvas.expect("canvas");
    let mut t_ms = 100u64;
    shell.step_input(
        egui::Event::PointerMoved(canvas.center()),
        Duration::from_millis(t_ms),
    );

    // Zoom in until the view is at most 50 mm wide: every frame on the way is the first of a new
    // view.
    let view_width_mm = |shell: &HeadlessShell| {
        shell.shell.state.editor.view.nm_per_px * f64::from(canvas.width()) / 1e6
    };
    let mut frames_within_50_mm = 0;
    for _ in 0..80 {
        t_ms += 16;
        reset_ui_item_visits();
        assert!(shell.step_input(
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
            Duration::from_millis(t_ms),
        ));
        let visited = ui_item_visits();
        let width = view_width_mm(&shell);
        assert!(
            visited <= BOUND,
            "first frame at {width:.1} mm visited {visited} board items on the UI thread"
        );
        if width <= 50.0 {
            frames_within_50_mm += 1;
            if frames_within_50_mm == 4 {
                break;
            }
        }
    }
    assert_eq!(frames_within_50_mm, 4, "zoom did not reach 50 mm: {}", view_width_mm(&shell));

    // The deferred result is not held back: the provider shows nothing on the first frame of a
    // view, wakes the UI when the worker is done, and shows the labels on the next frame.
    let view = View {
        center_mm: (10.0, 10.0),
        size_mm: (1.0, 1.0),
        px: (1000, 1000),
        layers: Vec::new(),
        background: [0.0; 3],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    };
    let provider = LabelsProvider::new(LabelSettings::default());
    let (tx, rx) = std::sync::mpsc::channel();
    provider.set_wake(std::sync::Arc::new(move || {
        let _ = tx.send(());
    }));
    let editor = EditorState::new();
    let mut first = OverlayList::new();
    reset_ui_item_visits();
    provider.build(&snapshot, &editor, &view, &mut first);
    assert_eq!(ui_item_visits(), 0, "labels built on the UI thread");
    assert!(first.is_empty(), "no previous result, so nothing is shown");
    rx.recv_timeout(Duration::from_secs(30))
        .expect("label worker wakes the UI");
    let mut second = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut second);
    assert!(second
        .primitives
        .iter()
        .any(|p| matches!(p, OverlayPrimitive::TextLabel { text, .. } if text == "NET1")));

    // A further view change shows the previous labels, not nothing, while the worker builds.
    let panned = View {
        center_mm: (10.2, 10.0),
        ..view
    };
    let mut third = OverlayList::new();
    provider.build(&snapshot, &editor, &panned, &mut third);
    assert_eq!(third.primitives.len(), second.primitives.len());
}

/// Add `uuid` to the selection, through the handle the shell takes its selection from.
fn select(state: &ticad_ui::app::ShellState, uuid: &str) {
    let shared = state.editor.shared_selection().expect("shared selection");
    assert!(shared.add(uuid.to_owned()), "{uuid} already selected");
}

/// Render frames until the palette's start-up match list is ready for the current state.
fn wait_for_palette_list(shell: &mut ticad_ui::app::HeadlessShell, t_ms: &mut u64) {
    for _ in 0..600 {
        *t_ms += 16;
        shell.render_frame(Duration::from_millis(*t_ms));
        let s = &mut shell.shell;
        if s.palette.is_list_ready(&s.state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the palette match list was never built off the UI thread");
}

// Infrastructure test, no requirement (T3.200: the first Command Palette open builds no match
// list on the UI thread and uploads no glyph texture).
#[test]
fn palette_first_open_within_frame_budget() {
    use ticad_ui::app::HeadlessShell;
    use ticad_ui::latency::{font_texture_uploads, reset_font_texture_uploads};

    let mut shell = HeadlessShell::new_with_engine(engine_with(dense_track_board(2_000)), [1280, 720])
        .expect("shell starts");
    shell.render_initial();
    let mut t_ms = 100u64;
    wait_for_palette_list(&mut shell, &mut t_ms);

    // A selection change before the first open makes the list be rebuilt, again off the UI
    // thread.
    select(&shell.shell.state, "t-1");
    t_ms += 16;
    shell.render_frame(Duration::from_millis(t_ms));
    wait_for_palette_list(&mut shell, &mut t_ms);
    assert_eq!(shell.shell.state.editor.selection.items(), ["t-1"]);

    let builds = shell.shell.palette.ui_list_builds();
    reset_font_texture_uploads();
    t_ms += 16;
    assert!(shell.step_input(
        egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        },
        Duration::from_millis(t_ms),
    ));
    // The palette's first frame is egui's sizing pass; the next one paints it.
    for _ in 0..2 {
        t_ms += 16;
        shell.render_frame(Duration::from_millis(t_ms));
    }
    assert!(shell.shell.palette.is_open());
    assert_eq!(
        shell.shell.palette.ui_list_builds(),
        builds,
        "the first open built the match list on the UI thread"
    );
    assert_eq!(
        font_texture_uploads(),
        0,
        "the first open uploaded new glyphs to the font texture"
    );

    // The list shown is the one a synchronous build gives.
    let shown = shell.shell.palette.matches().to_vec();
    assert!(shown.len() > 300, "only {} rows", shown.len());
    let s = &mut shell.shell;
    s.palette.refresh_matches(&s.state);
    assert_eq!(s.palette.matches(), shown.as_slice());
}

/// Draw some frames, each caused by an unbound key, which changes nothing: a selection set
/// directly on the state does not itself ask for a redraw.
fn draw_frames(kit: &mut ticad_ui::testkit::UiTestKit) {
    for _ in 0..3 {
        assert!(kit.feed_event(egui::Event::Key {
            key: egui::Key::F13,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }));
    }
}

// Infrastructure test, no requirement (T3.200: a selection change re-evaluates only the commands
// on show, not the whole registry).
#[test]
fn menus_refresh_bounded_per_selection_change() {
    use ticad_edit::Registry;
    use ticad_ui::menus::command_tooltip;
    use ticad_ui::testkit::UiTestKit;

    let mut kit = UiTestKit::with_engine(engine_with(dense_track_board(100)), UiTestKit::DEFAULT_SIZE)
        .expect("shell starts");
    kit.settle();

    let registry_len = kit
        .shell()
        .state
        .handle
        .read(|e| {
            e.dispatcher()
                .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.iter().count()))
        })
        .expect("registry");
    let toolbar = kit.shell().menus.toolbar_commands();
    assert!(!toolbar.is_empty());
    assert!(toolbar.len() * 4 < registry_len, "bound is meaningless");

    let before = kit.shell().menus.command_states_evaluated();
    select(&kit.shell().state, "t-1");
    draw_frames(&mut kit);
    let delta = kit.shell().menus.command_states_evaluated() - before;
    assert!(
        delta >= 1 && delta <= toolbar.len() as u64,
        "a selection change evaluated {delta} commands with the menus closed ({} on the toolbar, {registry_len} registered)",
        toolbar.len()
    );

    // An open menu adds its own commands, and nothing else.
    kit.click_by_name("Place").expect("open the Place menu");
    kit.settle();
    let submenu = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref().is_some_and(|n| n.starts_with("Guides")))
        .and_then(|n| n.bounds)
        .expect("the Guides submenu");
    kit.click_pos(submenu.center());
    kit.settle();
    let mut open = kit.shell().menus.menu_commands_in("Place");
    open.extend(kit.shell().menus.menu_commands_in("Place/Guides"));
    assert!(open.len() > 5, "Place and Guides have {} commands", open.len());
    let on_show = (toolbar.len() + open.len()) as u64;
    let before = kit.shell().menus.command_states_evaluated();
    select(&kit.shell().state, "t-2");
    draw_frames(&mut kit);
    let delta = kit.shell().menus.command_states_evaluated() - before;
    assert!(
        delta >= open.len() as u64 && delta <= on_show,
        "a selection change evaluated {delta} commands with Place open ({on_show} on show)"
    );

    // Frames without a change evaluate nothing.
    let before = kit.shell().menus.command_states_evaluated();
    draw_frames(&mut kit);
    assert_eq!(kit.shell().menus.command_states_evaluated(), before);

    // What the open menu shows is the current state of each of its commands.
    let shell = kit.shell();
    for id in open.iter().chain(toolbar.iter()) {
        let shown = shell.menus.command_tooltip_shown(id).expect("evaluated");
        let fresh = shell.state.handle.read(|engine| {
            let d = engine.dispatcher().expect("dispatcher");
            let reg = d.as_any().downcast_ref::<Registry>().expect("registry");
            command_tooltip(reg, engine, id).expect("tooltip")
        });
        assert_eq!(shown, &fresh, "stale menu state for {id}");
    }
}

/// A board with `n` footprints `R0..Rn`, each with one pad on a net of its own.
fn footprint_board(n: i64) -> ticad_model::Board {
    use ticad_model::footprint::{Attrs, FootprintOverrides, Heights};
    use ticad_model::pad::{FabProperty, MaskPaste};
    use ticad_model::padstack::Padstack;
    use ticad_model::{
        Board, Footprint, LayerId, LayerSet, Pad, PadKind, PadShape, Point, UnusedLayers,
    };

    let mut board = Board::new();
    for i in 0..n {
        let pos = Point::new((i % 200) * 2_000_000, (i / 200) * 2_000_000);
        let net = board.intern_net(&format!("N{i}"));
        board.footprints.push(Footprint {
            lib_id: "Resistor_SMD:R_0402".to_owned(),
            reference: format!("R{i}"),
            value: "10k".to_owned(),
            pos,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![Pad {
                number: "1".to_owned(),
                kind: PadKind::Smd,
                shape: PadShape::Rect,
                pos,
                angle: 0.0,
                size: (500_000, 500_000),
                drill: None,
                layers: LayerSet::single(LayerId::F_CU),
                net,
                clearance: None,
                mask_margin: None,
                mask_paste: MaskPaste::default(),
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                zone_connect: None,
                thermal_gap: None,
                thermal_bridge_width: None,
                thermal_bridge_angle: None,
                pin_function: None,
                pin_type: None,
                pad_to_die: None,
                pad_to_die_delay: None,
                fab_property: FabProperty::None,
                uuid: format!("pad-{i}"),
            }],
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: format!("fp-{i}"),
        });
    }
    board
}

// Infrastructure test, no requirement (T3.201 / UIG-108: a Search filter keystroke filters the
// table off the UI thread, and the previous rows stay until the new ones arrive).
#[test]
fn search_filter_keystroke_off_ui_thread() {
    use ticad_ui::latency::{reset_ui_item_visits, ui_item_visits};
    use ticad_ui::panels::search::{SearchPanel, PANEL_ID};
    use ticad_ui::testkit::UiTestKit;

    const ROWS: usize = 20_000;
    const BOUND: usize = 4_000;

    fn panel(kit: &UiTestKit) -> &SearchPanel {
        kit.shell().workspace.panel::<SearchPanel>(PANEL_ID).expect("Search panel")
    }
    fn top_row(kit: &UiTestKit) -> String {
        kit.widget_tree()
            .into_iter()
            .filter(|n| n.name.as_deref().is_some_and(|s| s.contains(" | ")))
            .filter_map(|n| Some((n.bounds?.min.y, n.name?)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("a table row")
            .1
    }

    let mut kit = UiTestKit::with_engine(
        engine_with(footprint_board(ROWS as i64)),
        UiTestKit::DEFAULT_SIZE,
    )
    .expect("shell starts");
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(1.0, 1.0)));
        kit.settle();
        if panel(&kit).shown_rows() == ROWS {
            break;
        }
        assert!(Instant::now() < deadline, "the Search table never loaded");
    }

    kit.click_by_name(&ticad_ui::tr!("table-filter-hint"))
        .expect("click the table filter box");

    let backspace = egui::Event::Key {
        key: egui::Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Each keystroke: the event, the filter it leaves, the rows before and the rows after.
    let keystrokes = [
        // R1234 and R12340..R12349.
        (egui::Event::Text("R1234".to_owned()), "R1234", ROWS, 11),
        // R123, R1230..R1239 and R12300..R12399.
        (backspace, "R123", 11, 111),
    ];
    for (event, text, before, after) in keystrokes {
        reset_ui_item_visits();
        assert!(kit.feed_event(event));
        let visited = ui_item_visits();
        assert_eq!(panel(&kit).active_filter(), text);
        assert!(
            visited <= BOUND,
            "the `{text}` keystroke visited {visited} items on the UI thread"
        );
        assert_eq!(panel(&kit).shown_rows(), before, "the previous rows stay");

        // Idle frames only, as the app draws them: the worker's wake must bring the result in.
        let deadline = Instant::now() + Duration::from_secs(60);
        while panel(&kit).shown_rows() != after {
            assert!(
                Instant::now() < deadline,
                "`{text}` still shows {} rows",
                panel(&kit).shown_rows()
            );
            std::thread::sleep(Duration::from_millis(2));
            reset_ui_item_visits();
            kit.step_frame();
            let visited = ui_item_visits();
            assert!(visited <= BOUND, "a frame visited {visited} items on the UI thread");
        }
        assert!(!panel(&kit).is_pending());
    }

    // A header click sorts on the worker too, and `settle` waits for it.
    kit.settle();
    assert!(top_row(&kit).starts_with("R123 |"), "{}", top_row(&kit));
    for header in ["Reference", "Reference (ascending)"] {
        reset_ui_item_visits();
        kit.click_by_name(header).expect("click the Reference header");
        let visited = ui_item_visits();
        assert!(visited <= BOUND, "sorting visited {visited} items on the UI thread");
    }
    assert!(top_row(&kit).starts_with("R12399 |"), "{}", top_row(&kit));
}

// Infrastructure test, no requirement (T3.201: with any docked panel open on a large board, a
// frame lays out and visits only the rows on show, so the baseline frame does not grow with the
// board).
#[test]
fn baseline_frame_lays_out_visible_rows_only() {
    use ticad_ui::latency::{reset_ui_item_visits, ui_item_visits};
    use ticad_ui::testkit::UiTestKit;

    const BOARD_ROWS: usize = 20_000;
    const VISIT_BOUND: usize = 4_000;
    const WIDGET_BOUND: usize = 1_000;

    let mut kit = UiTestKit::with_engine(
        engine_with(footprint_board(BOARD_ROWS as i64)),
        UiTestKit::DEFAULT_SIZE,
    )
    .expect("shell starts");
    kit.settle();

    let panels: Vec<String> = kit
        .shell()
        .workspace
        .panel_toggles()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert!(panels.len() >= 16, "only {panels:?}");

    for id in &panels {
        kit.shell_mut().workspace.reset();
        assert!(kit.shell_mut().workspace.show_panel(id), "{id} cannot be shown");
        // Give the panel's worker time to deliver its table; the tables list the whole board.
        let lists_rows = matches!(id.as_str(), "object_list" | "search" | "nets");
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut frames = 0;
        loop {
            kit.feed_event(egui::Event::PointerMoved(egui::pos2(1.0, 1.0)));
            kit.settle();
            frames += 1;
            let has_rows = kit
                .widget_tree()
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains(" | ")));
            if frames >= 5 && (!lists_rows || has_rows) {
                break;
            }
            assert!(Instant::now() < deadline, "{id} never listed its rows");
            std::thread::sleep(Duration::from_millis(20));
        }

        reset_ui_item_visits();
        assert!(kit.feed_event(egui::Event::PointerMoved(egui::pos2(2.0, 2.0))));
        let visited = ui_item_visits();
        let widgets = kit.widget_tree().len();
        assert!(
            visited <= VISIT_BOUND,
            "a frame with `{id}` open visited {visited} items on the UI thread"
        );
        assert!(
            widgets <= WIDGET_BOUND,
            "a frame with `{id}` open laid out {widgets} widgets"
        );
    }
}
