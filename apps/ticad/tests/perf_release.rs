//! The release performance harness (T5.019): `scripts/perf_release.sh` and
//! `scripts/perf_report.py`. The report tests run on fabricated run directories; the dry run
//! drives the script with the built `ticad` on a small board and a stand-in for cargo.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> TmpDir {
        let p = std::env::temp_dir().join(format!("ticad-perf-release-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TmpDir(p)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const CLASSES: [&str; 8] = ["PointerMove", "Click", "Drag", "Wheel", "Key", "PaletteKeystroke", "PanelEdit", "CommandStart"];

/// A complete run directory holding one GUI latency measurement on a hardware GPU.
fn latency_run(dir: &Path, max_ns: u64, quiet: &str, exit: u32) {
    write(&dir.join("run.txt"), "dry_run 0\ncomplete yes\n");
    let m = dir.join("latency-ref-gpu");
    write(&m.join("meta.txt"), &format!("kind latency\nboard ref.kicad_pcb\nexit {exit}\n"));
    write(&m.join("report.txt"), &format!("ticad-report 1 latency\nevents 1000\nmax_ns {max_ns}\ndropped 0\nhistogram 999 1\n"));
    write(
        &m.join("output.log"),
        "RTX (Hardware) | ref.kicad_pcb | 1000 events | idle max 1.00 ms | loaded max 5.00 ms | max 5.00 ms | ui-section x 0.10 ms | load tasks 9 (overlapped 3)\n",
    );
    let mut log = std::fs::read_to_string(m.join("output.log")).unwrap();
    for class in CLASSES {
        // The wheel is the slowest class under load: it alone carries the run's maximum.
        let loaded = if class == "Wheel" { max_ns } else { 1_000_000 };
        log += &format!("class-max {class} idle_ns 900000 loaded_ns {loaded}\n");
    }
    write(&m.join("output.log"), &log);
    write(&m.join("quiet/quiet.json"), quiet);
}

fn report(run: &Path, extra: &[&str]) -> Output {
    Command::new("python3").arg(root().join("scripts/perf_report.py")).arg(run).args(extra).output().expect("python3")
}

fn row<'a>(text: &'a str, what: &str) -> &'a str {
    text.lines().find(|l| l.contains(what)).unwrap_or_else(|| panic!("no `{what}` row in:\n{text}"))
}

#[test]
fn perf_report_flags_single_event_over_5ms() {
    let tmp = TmpDir::new("flags");
    // 999 quick events and one a nanosecond over the limit: the maximum decides.
    latency_run(&tmp.0, 5_000_001, r#"{"status":"valid","attempts":[]}"#, 1);
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(row(&text, "input latency").contains("| FAIL |"), "{text}");
    // Each event class is judged by itself.
    assert!(row(&text, ": Wheel, maximum").contains("| FAIL |"), "{text}");
    for class in CLASSES.iter().filter(|c| **c != "Wheel") {
        assert!(row(&text, &format!(": {class}, maximum")).contains("| pass |"), "{text}");
    }

    latency_run(&tmp.0, 5_000_000, r#"{"status":"valid","attempts":[]}"#, 0);
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(row(&text, "input latency").contains("| pass |"), "{text}");

    // The limit is read from the requirement, not held by the script.
    let reqs = std::fs::read_to_string(root().join("docs/requirements/source/ui.md")).unwrap();
    let stricter = tmp.0.join("ui.md");
    write(&stricter, &reqs.replace("within 5 milliseconds on any board", "within 4 milliseconds on any board"));
    let out = report(&tmp.0, &["--requirements", stricter.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn perf_report_requires_a_maximum_for_every_event_class() {
    let tmp = TmpDir::new("classes");
    latency_run(&tmp.0, 1_000_000, r#"{"status":"valid","attempts":[]}"#, 0);
    let log = tmp.0.join("latency-ref-gpu/output.log");
    let text = std::fs::read_to_string(&log).unwrap().replace("class-max Drag", "class-max Other");
    write(&log, &text);
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(row(&text, ": Drag, maximum").contains("| no report |"), "{text}");
}

#[test]
fn perf_report_says_when_gpu_load_was_not_guarded() {
    let tmp = TmpDir::new("unguarded");
    latency_run(&tmp.0, 1_000_000, r#"{"status":"valid","attempts":[]}"#, 0);
    write(&tmp.0.join("run.txt"), "dry_run 0\ngpu_load unguarded\ncomplete yes\n");
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(row(&text, "input latency").contains("GPU load not guarded"), "{text}");
}

#[test]
fn perf_report_voids_run_under_foreign_load() {
    let tmp = TmpDir::new("voids");
    let void = r#"{"status":"not measured","attempts":[{"attempt":1,"run":{"status":"void"}}]}"#;
    latency_run(&tmp.0, 50_000_000, void, 3);
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(77), "{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(row(&text, "input latency").contains("| void |"), "{text}");

    // A wait that timed out is "not measured", which is neither a pass nor a fail.
    latency_run(&tmp.0, 50_000_000, r#"{"status":"not measured","attempts":[{"attempt":1,"run":null}]}"#, 3);
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(77), "{text}");
    assert!(row(&text, "input latency").contains("| not measured |"), "{text}");
}

#[test]
fn perf_report_flags_slow_frames_slow_scaling_and_differences() {
    let tmp = TmpDir::new("others");
    write(&tmp.0.join("run.txt"), "dry_run 0\ncomplete yes\n");
    write(&tmp.0.join("machine.txt"), "physical_cores 8\n");
    let measurement = |name: &str, kind: &str, report: &str, log: &str| {
        let m = tmp.0.join(name);
        write(&m.join("meta.txt"), &format!("kind {kind}\nboard ref.kicad_pcb\nexit 0\n"));
        write(&m.join("report.txt"), report);
        write(&m.join("output.log"), log);
        write(&m.join("quiet/quiet.json"), r#"{"status":"valid","attempts":[]}"#);
    };
    // One frame over 1/30 s, although the 99th percentile is well inside it.
    measurement(
        "fps-ref-gpu",
        "fps",
        "ticad-report 1 fps\nkind hardware\ncomponents 20000\ntracks 200000\nlayers 50\np99_ms 10.000\nmax_ms 33.400\n",
        "",
    );
    // DRC halves its time at 8 threads only (serial fraction far above 10 per cent); zone fill
    // scales but differs.
    let mut scale = String::new();
    for op in ["drc", "zone_fill", "connectivity", "fab_output"] {
        for n in [1u32, 2, 4, 8] {
            let secs = if op == "drc" { 0.5 + 0.5 / f64::from(n) } else { 1.0 / f64::from(n) };
            let same = if op == "zone_fill" && n == 8 { "DIFFERENT" } else { "same" };
            scale.push_str(&format!("{op}  {n}  {secs:.3}  {:.2}x  -  {same}\n", 1.0 / secs));
        }
        // The fit lines of `ticad bench scale`: the report judges these and fits nothing itself.
        scale.push_str(&format!("fit {op:<12}  {}\n", if op == "drc" { "0.500" } else { "0.000" }));
    }
    measurement("scale-ref", "scale", &scale, "");
    measurement("gpu-drc.clearance", "gpu", "", "x: identical: true | gpu-caps identical: false\n");
    measurement("gpu-conn.touch", "gpu", "", "test result: ok. 0 passed; 0 failed\n");

    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}{}", String::from_utf8_lossy(&out.stderr));
    for what in ["slowest frame", "drc serial fraction", "zone_fill identical", "gpu-drc.clearance", "gpu-conn.touch"] {
        assert!(row(&text, what).contains("| FAIL |"), "{what}:\n{text}");
    }
    assert!(row(&text, "zone_fill serial fraction").contains("| pass |"), "{text}");

    // A dry run judges no timing, but a measurement that left no report still fails it.
    write(&tmp.0.join("run.txt"), "dry_run 1\ncomplete yes\n");
    std::fs::remove_file(tmp.0.join("fps-ref-gpu/report.txt")).unwrap();
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(row(&text, "slowest frame").contains("| FAIL |"), "{text}");
    assert!(row(&text, "drc serial fraction").contains("| not measured |"), "{text}");
}

#[test]
fn perf_report_does_not_count_a_software_stage_as_measured() {
    let tmp = TmpDir::new("adapters");
    write(&tmp.0.join("run.txt"), "dry_run 0\ncomplete yes\n");
    let stage = |adapter: &str| {
        let m = tmp.0.join("gpu-drc.clearance-ref-default");
        write(&m.join("meta.txt"), "kind gpu\nboard ref.kicad_pcb\nexit 0\n");
        write(
            &m.join("output.log"),
            &format!("stage adapter: {adapter}\n{adapter}: cpu 1ms (7), gpu-all 2ms (7) identical: true | gpu-caps 1ms identical: true\n"),
        );
    };
    stage("llvmpipe (LLVM 20.1, 256 bits)");
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(77), "{text}");
    assert!(row(&text, "gpu-drc.clearance").contains("| not measured |"), "{text}");

    stage("AMD Radeon Graphics (RADV)");
    let out = report(&tmp.0, &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(row(&text, "gpu-drc.clearance").contains("same, 7 violations on AMD Radeon Graphics (RADV) | identical | pass |"), "{text}");
}

#[test]
fn perf_release_dry_run_on_lavapipe() {
    let tmp = TmpDir::new("dry-run");
    // Stands in for cargo: the GPU stage tests are built and run by their own test targets, and a
    // cargo started from inside `cargo test` would build them a second time.
    let cargo = tmp.0.join("cargo.sh");
    write(
        &cargo,
        "#!/bin/sh\necho \"$TICAD_STAGE_GPU: $*\" >> \"$(dirname \"$0\")/cargo.log\"\necho 'identical: true | gpu-caps identical: true'\necho 'test result: ok. 3 passed; 0 failed'\n",
    );
    let out = Command::new("sh")
        .arg("-c")
        .arg("chmod +x \"$PERF_CARGO\" && exec sh scripts/perf_release.sh --dry-run --out-root \"$0\"")
        .arg(tmp.0.join("release"))
        .current_dir(root())
        .env("PERF_CARGO", &cargo)
        .env("TICAD", env!("CARGO_BIN_EXE_ticad"))
        .output()
        .expect("sh");
    let log = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // Without an adapter the GUI measurements leave no report, which fails the run.
    let adapter = std::env::var("TICAD_ALLOW_NO_ADAPTER").is_err();
    if adapter {
        assert_eq!(out.status.code(), Some(0), "{log}");
    }
    let runs: Vec<PathBuf> = std::fs::read_dir(tmp.0.join("release")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(runs.len(), 1, "one dated directory: {runs:?}");
    let run = &runs[0];
    assert!(std::fs::read_to_string(run.join("machine.txt")).unwrap().contains("kernel "));
    let table = std::fs::read_to_string(run.join("report.txt")).unwrap();
    assert!(!adapter || !table.contains("| FAIL |"), "{table}\n{log}");
    let mut measured = vec!["scale-board"];
    if adapter {
        measured.extend(["latency-board-software", "fps-board-software"]);
    }
    for m in measured {
        for f in ["report.txt", "quiet/quiet.json", "before/quiet.json", "after/quiet.json"] {
            assert!(run.join(m).join(f).is_file(), "{m}/{f} is missing\n{log}");
        }
    }
    for op in ["drc", "zone_fill", "connectivity", "fab_output"] {
        assert!(row(&table, &format!("{op} identical at 1,2,4,8 threads")).contains("| pass |"), "{table}");
    }
    let calls = std::fs::read_to_string(tmp.0.join("cargo.log")).unwrap();
    for stage in ["req_gpu_conn", "req_gpu_zone", "req_gpu_route", "req_gpu_place", "req_gpu_output", "gpu_drc"] {
        let line = calls.lines().find(|l| l.contains(stage)).unwrap_or_else(|| panic!("{stage} was not run:\n{calls}"));
        assert!(line.starts_with("software: "), "{stage} was not given the adapter:\n{calls}");
    }
}
