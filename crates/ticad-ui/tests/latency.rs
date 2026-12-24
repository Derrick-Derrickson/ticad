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
// Expected to fail on a quiet hardware-GPU run until the follow-ups T3.200 and T3.201 land (idle
// worst case 13-15 ms after T3.195; see bench/t3195-latency-2026-12-22.txt). The bound stays.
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
