use std::time::Instant;
use ticad_ui::latency::{LatencyProbe, LatencyReport};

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
    use ticad_ui::latency::{run_gui_latency, GuiLatencyConfig, ALL_INPUT_CLASSES};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let board = root.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let tmp = std::env::temp_dir().join(format!(
        "ticad-ui-req281-{}.kicad_pcb",
        std::process::id()
    ));
    std::fs::copy(&board, &tmp).expect("copy corpus board");

    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 2,
        ..Default::default()
    };
    let res = run_gui_latency(Some(&tmp), &cfg);
    let _ = std::fs::remove_file(&tmp);

    let res = res.expect("run_gui_latency succeeds");
    assert_eq!(
        res.classes_covered.len(),
        ALL_INPUT_CLASSES.len(),
        "all input classes must be covered"
    );
    assert!(
        res.load_tasks_completed > 0,
        "DRC and zone fill load must run during loaded phase"
    );
    assert!(res.idle.events > 0, "idle phase must record events");
    assert!(res.loaded.events > 0, "loaded phase must record events");
    assert!(res.combined.max_ns > 0, "max latency must be positive");
    // On a hardware GPU, assert the strict 5 ms maximum bound (UIG-106).
    // Lavapipe/software runs verify event coverage and load execution only.
    res.check().expect("REQ_UI_281 5 ms bound on hardware GPU");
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
}

// Infrastructure test, no requirement (T2.150 / UIG-107: instrumented UI-thread frame sections <= 1 ms on GPU).
#[test]
fn ui_thread_no_call_over_1_ms() {
    use ticad_ui::latency::{run_gui_latency, GuiLatencyConfig};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards");
    let board = root.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let tmp = std::env::temp_dir().join(format!(
        "ticad-ui-1ms-{}.kicad_pcb",
        std::process::id()
    ));
    std::fs::copy(&board, &tmp).expect("copy corpus board");

    let cfg = GuiLatencyConfig {
        threads: 2,
        rounds: 2,
        ..Default::default()
    };
    let res = run_gui_latency(Some(&tmp), &cfg);
    let _ = std::fs::remove_file(&tmp);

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
    res.check_ui_thread_1ms()
        .expect("UIG-107 UI-thread sections <= 1 ms on hardware GPU");
}
