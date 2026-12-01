//! Acceptance tests for `ticad bench scale` (T1.105, T1.153, REQ_UI_293).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use ticad_agent::refboard::{write, RefSpec};
use ticad_agent::scale::{analyse, measure, Row, Scale, Timing};
use ticad_geom::CopperIndex;

/// Removes a temporary directory tree when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-scale-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn timing(op: &'static str, threads: usize, secs: f64, hash: u64) -> Timing {
    Timing { op, threads, secs, hash }
}

// req: REQ_UI_293
#[test]
fn scale_identity_on_corpus_board_1_2_8() {
    // The name follows the plan (T1.105). No corpus/ exists in the tree, so the board is a small
    // generated refboard (zones on the plane layers, so the fill has real work). It is written to
    // a temp dir, which is removed afterwards.
    let dir = TempDir::new("identity");
    let board: &Path = &dir.0.join("small.kicad_pcb");
    let spec = RefSpec { components: 60, tracks: 400, layers: 8, seed: 7 };
    write(&spec, board).unwrap();
    let report = measure(board, &[1, 2, 8], false).unwrap();
    assert!(!report.timed);
    assert_eq!(report.rows.len(), 4 * 3, "{report:?}");
    for r in &report.rows {
        assert!(r.identical, "{} at {} threads differs from one thread", r.op, r.threads);
    }
    assert!(report.check(5.0).is_ok());

    // Identical output says nothing if the operations produced nothing. Run the engines directly
    // on the same board and check that the work was real.
    let (b, _) = ticad_model::load(board).unwrap();
    let (zones, _) = ticad_zone::fill_all(&b);
    assert!(
        zones.iter().any(|z| z.iter().any(|(_, pts)| pts.len() >= 3)),
        "zone fill is empty: the identity check would pass trivially"
    );
    let idx = CopperIndex::build(&b);
    let conn = ticad_conn::compute(&b, &idx);
    let clusters: HashSet<u32> = conn.cluster.iter().copied().collect();
    assert!(
        clusters.len() > 1 || !conn.ratsnest.is_empty(),
        "connectivity found one cluster and no ratsnest edge: nothing to compare"
    );
    let fab_dir = dir.0.join("fab");
    std::fs::create_dir_all(&fab_dir).unwrap();
    let files = ticad_fab::write_fab(&b, &fab_dir, "scale").unwrap();
    assert!(!files.is_empty(), "fabrication output is empty");
    for f in &files {
        assert!(std::fs::metadata(f).unwrap().len() > 0, "{} is empty", f.display());
    }
}

// req: REQ_UI_293
#[test]
fn scale_report_format_stable() {
    let report = Scale {
        board: "b.kicad_pcb".into(),
        timed: true,
        load_secs: 0.5,
        index_secs: 0.25,
        cores: 8,
        rows: vec![
            Row { op: "drc", threads: 1, secs: 2.0, speedup: 1.0, serial: None, identical: true },
            Row { op: "drc", threads: 8, secs: 0.5, speedup: 4.0, serial: Some(0.142857), identical: true },
        ],
    };
    let text = report.to_text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "board b.kicad_pcb (timed)");
    assert!(lines[1].starts_with("load ") && lines[1].contains("0.500 s"), "{}", lines[1]);
    assert!(lines[2].starts_with("index build ") && lines[2].contains("0.250 s"), "{}", lines[2]);
    assert_eq!(lines[3], "speed-up bound applies at 8 threads (cores available 8)");
    assert_eq!(lines[4].split_whitespace().collect::<Vec<_>>(), ["operation", "threads", "time", "(s)", "speed-up", "serial", "frac", "identity"]);
    fn row(l: &str) -> Vec<&str> {
        l.split_whitespace().collect()
    }
    assert_eq!(row(lines[5]), ["drc", "1", "2.000", "1.00x", "-", "same"]);
    assert_eq!(row(lines[6]), ["drc", "8", "0.500", "4.00x", "0.143", "same"]);
    assert_eq!(lines.len(), 7);
    // Same input, same text.
    assert_eq!(text, report.to_text());
}

// req: REQ_UI_293
#[test]
fn scale_report_flags_count_above_cores() {
    let row = |threads| Row { op: "drc", threads, secs: 1.0, speedup: 1.0, serial: None, identical: true };
    let report = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 4, rows: vec![row(1), row(8)] };
    assert_eq!(report.bound_threads(), 8);
    assert!(report.to_text().contains("WARNING: 8 threads is more than the 4 cores"), "{}", report.to_text());
    let fits = Scale { cores: 8, ..report.clone() };
    assert!(!fits.to_text().contains("WARNING"));
    // The untimed report has no bound line.
    let untimed = Scale { timed: false, ..report };
    assert!(!untimed.to_text().contains("speed-up bound"));
}

// req: REQ_UI_293
#[test]
fn scale_analyse_takes_fastest_repeat_and_flags_any_differing_repeat() {
    // Two repeats of the one-thread run and two of the eight-thread run: the fastest repeat is
    // the time, and a repeat with another hash makes the row different.
    let timings = vec![
        timing("drc", 1, 3.0, 7),
        timing("drc", 1, 2.0, 7),
        timing("drc", 8, 0.8, 7),
        timing("drc", 8, 0.5, 7),
    ];
    let rows = analyse(&timings);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].secs, 0.5);
    assert!((rows[1].speedup - 4.0).abs() < 1e-9, "{}", rows[1].speedup);
    assert!(rows.iter().all(|r| r.identical));

    // The faster eight-thread repeat is fast but its result differs once: not identical.
    let mut bad = timings.clone();
    bad[3].hash = 99;
    let rows = analyse(&bad);
    assert!(rows[0].identical);
    assert!(!rows[1].identical);
}

// req: REQ_UI_293
#[test]
fn scale_check_fails_on_injected_difference() {
    // Thread count 8 produces a different hash for the fill: identity must fail.
    let timings = vec![
        timing("drc", 1, 2.0, 7),
        timing("drc", 8, 0.4, 7),
        timing("zone_fill", 1, 2.0, 9),
        timing("zone_fill", 8, 0.4, 1234),
    ];
    let rows = analyse(&timings);
    let bad: Vec<&Row> = rows.iter().filter(|r| !r.identical).collect();
    assert_eq!(bad.len(), 1);
    assert_eq!((bad[0].op, bad[0].threads), ("zone_fill", 8));
    let scale = Scale { board: "b".into(), timed: false, load_secs: 0.0, index_secs: 0.0, cores: 8, rows };
    let err = scale.check(5.0).unwrap_err();
    assert!(err.contains("zone_fill") && err.contains("8"), "{err}");

    // Identical results but a speed-up of 2 at 8 threads: a timed check fails below 5, and the
    // message names the count the bound was applied at.
    let slow = analyse(&[timing("drc", 1, 2.0, 7), timing("drc", 8, 1.0, 7)]);
    let timed = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 8, rows: slow.clone() };
    let err = timed.check(5.0).unwrap_err();
    assert!(err.contains("drc") && err.contains("8 threads"), "{err}");
    assert!(timed.check(1.5).is_ok());
    // The same timings with identity-only do not fail on speed-up.
    let untimed = Scale { timed: false, ..timed };
    assert!(untimed.check(5.0).is_ok());
}

/// Rows for a synthetic run: one-thread time 1.0 and `T(n) = s + (1 - s) / n` for each count.
fn synthetic_rows(op: &'static str, s: f64, counts: &[usize]) -> Vec<Row> {
    counts
        .iter()
        .map(|&n| {
            let secs = s + (1.0 - s) / n as f64;
            Row { op, threads: n, secs, speedup: 1.0 / secs, serial: None, identical: true }
        })
        .collect()
}

// req: REQ_UI_293
#[test]
fn scale_amdahl_fit_recovers_synthetic_serial_fraction() {
    // Least squares over every measured count (1 to 8): s = 0, 0.1 and 0.5 are recovered to
    // within 0.01, and dropping the eight-thread point still recovers s.
    let counts = [1, 2, 3, 4, 5, 6, 7, 8];
    for s in [0.0, 0.1, 0.5] {
        let rows = synthetic_rows("drc", s, &counts);
        let scale = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 8, rows: rows.clone() };
        let fitted = scale.fitted_serial("drc").expect("a fit over eight counts");
        assert!((fitted - s).abs() < 0.01, "s = {s}: fitted {fitted}");
        let fewer: Vec<(usize, f64)> = rows[..7].iter().map(|r| (r.threads, r.secs)).collect();
        let fewer_fit = ticad_agent::scale::fit_serial(&fewer).unwrap();
        assert!((fewer_fit - s).abs() < 0.01, "s = {s}: fitted without 8 threads {fewer_fit}");
    }
    // No fit without a one-thread reference or without a count above one.
    assert_eq!(ticad_agent::scale::fit_serial(&[(2, 0.5), (4, 0.3)]), None);
    assert_eq!(ticad_agent::scale::fit_serial(&[(1, 1.0)]), None);
}

// req: REQ_UI_293
#[test]
fn scale_check_serial_fails_above_max_serial() {
    let mut rows = synthetic_rows("drc", 0.05, &[1, 2, 4, 6]);
    rows.extend(synthetic_rows("zone_fill", 0.5, &[1, 2, 4, 6]));
    let scale = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 6, rows };
    // zone_fill fits 0.5, above 0.10; the operations with no rows have no fit and fail too.
    let err = scale.check_serial(0.10).unwrap_err();
    assert!(err.contains("zone_fill serial fraction 0.500 is above 0.10"), "{err}");
    assert!(scale.fit_text().contains("fit zone_fill"), "{}", scale.fit_text());
}

// req: REQ_UI_293
#[test]
fn scale_threads_list_and_range_parse() {
    use ticad_agent::scale::parse_threads;
    assert_eq!(parse_threads("1..6"), Some(vec![1, 2, 3, 4, 5, 6]));
    assert_eq!(parse_threads("1,2,4,8"), Some(vec![1, 2, 4, 8]));
    assert_eq!(parse_threads("3"), Some(vec![3]));
    assert_eq!(parse_threads(" 2 .. 3 "), Some(vec![2, 3]));
    for bad in ["", "0..4", "4..2", "1..", "..4", "1,0", "a..b", "1;2"] {
        assert_eq!(parse_threads(bad), None, "{bad:?} must be refused");
    }
}

// req: REQ_UI_293
#[test]
fn scale_check_serial_fails_on_a_differing_result() {
    // The fit is fine (s = 0.05) but one eight-thread result differs: --max-serial must fail.
    let mut rows = synthetic_rows("drc", 0.05, &[1, 2, 4, 8]);
    rows.extend(synthetic_rows("zone_fill", 0.05, &[1, 2, 4, 8]));
    rows.extend(synthetic_rows("connectivity", 0.05, &[1, 2, 4, 8]));
    rows.extend(synthetic_rows("fab_output", 0.05, &[1, 2, 4, 8]));
    let mut scale = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 8, rows };
    assert!(scale.check_serial(0.10).is_ok());
    scale.rows[5].identical = false;
    let err = scale.check_serial(0.10).unwrap_err();
    assert!(err.contains("differs from one thread"), "{err}");
}

// req: REQ_UI_293
#[test]
fn scale_pinned_cpus_are_distinct_physical_cores() {
    // The pinning list has one logical CPU per physical core, never two siblings of one core.
    let cpus = ticad_agent::scale::physical_cpus();
    if cpus.is_empty() {
        // No readable topology (not Linux): pinning is refused, not silently skipped.
        assert!(ticad_agent::scale::pinned_cpus(1).is_err());
        return;
    }
    let mut keys = HashSet::new();
    for &c in &cpus {
        let base = format!("/sys/devices/system/cpu/cpu{c}/topology");
        let key = (
            std::fs::read_to_string(format!("{base}/physical_package_id")).unwrap(),
            std::fs::read_to_string(format!("{base}/core_id")).unwrap(),
        );
        assert!(keys.insert(key), "cpu {c} is a sibling of an earlier pinned cpu");
    }
    let two = ticad_agent::scale::pinned_cpus(2.min(cpus.len())).unwrap();
    assert_eq!(two, cpus[..two.len()]);
    assert!(ticad_agent::scale::pinned_cpus(cpus.len() + 1).is_err());
}

/// One data row of a committed `ticad bench scale` report: operation, threads, speed-up, identity.
fn report_row(line: &str) -> Option<(String, usize, f64, bool)> {
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() != 6 || !ticad_agent::scale::OPS.contains(&f[0]) {
        return None;
    }
    let threads: usize = f[1].parse().ok()?;
    let speedup: f64 = f[3].strip_suffix('x')?.parse().ok()?;
    Some((f[0].to_string(), threads, speedup, f[5] == "same"))
}

// req: REQ_UI_293
#[test]
fn scale_serial_fraction_recorded() {
    // The committed timed report (T1.153), written by `ticad bench scale REF --threads 1..P
    // --pin-physical --max-serial 0.10` on the P-physical-core machine. The bound is taken at the
    // largest count P, which is the machine's physical core count (at least 4). Every operation's
    // serial fraction, fitted by Amdahl's law over all counts, is at most 0.10, every result is
    // identical to the one-thread result, and the run was pinned, timed and not void.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/scale-report.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let lines: Vec<&str> = text.lines().collect();
    // The report holds the timed run after the change, then the timed run before it (T1.153); the
    // checks below read the first of each line, which is the run after the change.
    let after_at = lines.iter().position(|l| l.starts_with("== AFTER")).expect("no AFTER section");
    let before_at = lines.iter().position(|l| l.starts_with("== BEFORE")).expect("no BEFORE section");
    assert!(after_at < before_at, "the AFTER section must come first");
    assert!(lines[before_at..].iter().any(|l| l.contains("(timed)")), "the BEFORE run must be timed too");
    assert!(lines.iter().any(|l| l.contains("(timed)")), "the report must be a timed run");
    let phys_line = lines.iter().find(|l| l.starts_with("physical cores ")).expect("no physical core line");
    let physical: usize = phys_line.split_whitespace().nth(2).unwrap().parse().unwrap();
    assert!(physical >= 4, "the report must come from a machine with at least 4 physical cores: {phys_line}");
    assert!(phys_line.contains("one physical core each"), "the workers must be pinned: {phys_line}");
    let bound = lines.iter().find(|l| l.starts_with("speed-up bound applies at ")).expect("no speed-up bound line");
    let nums: Vec<usize> = bound.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
    assert_eq!(nums.first().copied(), Some(physical), "the bound must be taken at the physical core count: {bound}");
    // Non-void: the run recorded its load samples, and the verdict was valid.
    let load = lines.iter().find(|l| l.starts_with("load samples ")).expect("no load sample line");
    assert!(load.starts_with("load samples valid:"), "the run was void or not recorded: {load}");
    let rows: Vec<(String, usize, f64, bool)> = lines.iter().filter_map(|l| report_row(l)).collect();
    assert!(rows.iter().all(|r| r.3), "a row differs from the one-thread result: {rows:?}");
    for op in ticad_agent::scale::OPS {
        // Every count from one to the physical core count was measured, so the fit uses them all.
        let counts: Vec<usize> = rows.iter().filter(|r| r.0 == op).map(|r| r.1).collect();
        for n in 1..=physical {
            assert!(counts.contains(&n), "{op}: no {n}-thread row; the fit must use every count from 1 to {physical}");
        }
        let fit = lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("fit {op:<12}  ")).and_then(|v| v.trim().parse::<f64>().ok()))
            .unwrap_or_else(|| panic!("no fitted serial fraction recorded for {op}"));
        assert!(fit <= 0.10, "{op} fitted serial fraction {fit:.3} is above 0.10");
    }
}

// req: REQ_UI_293
#[test]
fn scale_drc_timing_includes_index_build() {
    let dir = TempDir::new("drc-index");
    let board: &Path = &dir.0.join("small.kicad_pcb");
    let spec = RefSpec { components: 40, tracks: 250, layers: 4, seed: 3 };
    write(&spec, board).unwrap();

    let (b, _) = ticad_model::load(board).unwrap();
    let idx = CopperIndex::build(&b);
    let opt = ticad_drc::DrcOptions::default();
    assert_eq!(
        ticad_drc::run_board(&b, &opt),
        ticad_drc::run(&b, &idx, &opt),
        "run_board must match run with pre-built index"
    );

    let report = measure(board, &[1], false).unwrap();
    let text = report.to_text();
    let index_line = text.lines().find(|l| l.starts_with("index build ")).expect("no index build line");
    assert!(index_line.contains("included in drc"), "expected index build to be marked as included in drc: {index_line}");
    assert!(report.rows.iter().any(|r| r.op == "drc" && r.threads == 1 && r.identical));
}

// req: REQ_UI_293
#[test]
fn scale_trend_flag() {
    // Per-count serial fraction from 2 threads to P:
    // drc rises by 0.020 (0.040 -> 0.060): not flagged.
    // zone_fill rises by 0.025 (0.040 -> 0.065): not flagged (<= 0.03).
    // connectivity rises by 0.050 (0.040 -> 0.090): flagged (> 0.03).
    // fab_output drops by 0.010 (0.050 -> 0.040): not flagged.
    let row_for = |op: &'static str, threads: usize, s: f64| {
        let secs = if threads == 1 { 1.0 } else { s + (1.0 - s) / threads as f64 };
        let speedup = 1.0 / secs;
        Row {
            op,
            threads,
            secs,
            speedup,
            serial: ticad_agent::scale::amdahl_serial(speedup, threads),
            identical: true,
        }
    };
    let rows = vec![
        row_for("drc", 1, 0.0),
        row_for("drc", 2, 0.040),
        row_for("drc", 4, 0.050),
        row_for("drc", 6, 0.060),
        row_for("zone_fill", 1, 0.0),
        row_for("zone_fill", 2, 0.040),
        row_for("zone_fill", 4, 0.055),
        row_for("zone_fill", 6, 0.065),
        row_for("connectivity", 1, 0.0),
        row_for("connectivity", 2, 0.040),
        row_for("connectivity", 4, 0.070),
        row_for("connectivity", 6, 0.090),
        row_for("fab_output", 1, 0.0),
        row_for("fab_output", 2, 0.050),
        row_for("fab_output", 4, 0.045),
        row_for("fab_output", 6, 0.040),
    ];
    let scale = Scale { board: "b.kicad_pcb".into(), timed: true, load_secs: 0.0, index_secs: 0.0, cores: 6, rows };

    let drc_trend = scale.serial_trend("drc").expect("drc trend");
    assert!((drc_trend.0 - 0.040).abs() < 1e-6);
    assert!((drc_trend.1 - 0.060).abs() < 1e-6);
    assert!(!drc_trend.2, "0.020 rise should not be flagged");

    let conn_trend = scale.serial_trend("connectivity").expect("connectivity trend");
    assert!((conn_trend.0 - 0.040).abs() < 1e-6);
    assert!((conn_trend.1 - 0.090).abs() < 1e-6);
    assert!(conn_trend.2, "0.050 rise must be flagged");

    let text = scale.fit_text();
    let conn_line = text.lines().find(|l| l.starts_with("trend connectivity")).expect("connectivity trend line");
    assert!(conn_line.contains("WARNING"), "expected WARNING on connectivity trend line: {conn_line}");
    let drc_line = text.lines().find(|l| l.starts_with("trend drc")).expect("drc trend line");
    assert!(!drc_line.contains("WARNING"), "did not expect WARNING on drc trend line: {drc_line}");
    let zone_line = text.lines().find(|l| l.starts_with("trend zone_fill")).expect("zone_fill trend line");
    assert!(!zone_line.contains("WARNING"), "did not expect WARNING on zone_fill trend line: {zone_line}");
    let fab_line = text.lines().find(|l| l.starts_with("trend fab_output")).expect("fab_output trend line");
    assert!(!fab_line.contains("WARNING"), "did not expect WARNING on fab_output trend line: {fab_line}");
}
