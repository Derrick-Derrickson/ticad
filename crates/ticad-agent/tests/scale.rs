//! Acceptance tests for `ticad bench scale` (T1.105, REQ_UI_293).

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
#[ignore = "no timed report yet: the machine was never quiet during T1.145; see bench/scale-report.txt and T1.153"]
fn scale_serial_fraction_recorded() {
    // The committed before/after report of the stage 1 serial-stretch work (T1.145), written by
    // `ticad bench scale BOARD --threads 1,8` on the 8-core machine. Each of the four operations
    // must be at least 5 times faster on 8 workers than on 1, or the report must name what remains
    // for that operation on a `remains <op>: ...` line.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/scale-report.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.first().is_some_and(|l| l.contains("(timed)")), "the report must be a timed run: {:?}", lines.first());
    let bound = lines.iter().find(|l| l.starts_with("speed-up bound applies at ")).expect("no speed-up bound line");
    let nums: Vec<usize> = bound.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
    assert_eq!(nums.first().copied(), Some(8), "the bound must be taken at 8 threads: {bound}");
    assert!(nums.get(1).is_some_and(|&c| c >= 8), "the report must come from a machine with 8 cores: {bound}");
    let rows: Vec<(String, usize, f64, bool)> = lines.iter().filter_map(|l| report_row(l)).collect();
    assert!(rows.iter().all(|r| r.3), "a row differs from the one-thread result: {rows:?}");
    let remains: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("remains ")).collect();
    for op in ticad_agent::scale::OPS {
        let (_, _, speedup, _) = rows.iter().find(|r| r.0 == op && r.1 == 8).unwrap_or_else(|| panic!("no 8-thread row for {op}"));
        if *speedup >= 5.0 {
            continue;
        }
        assert!(
            remains.iter().any(|r| r.starts_with(&format!("{op}:"))),
            "{op} is {speedup:.2}x on 8 threads (below 5) and the report does not name what remains"
        );
    }
}
