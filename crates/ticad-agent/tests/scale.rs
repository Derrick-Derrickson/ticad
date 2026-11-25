//! Acceptance tests for `ticad bench scale` (T1.105, REQ_UI_293).

use std::path::{Path, PathBuf};
use ticad_agent::refboard::{write, RefSpec};
use ticad_agent::scale::{analyse, measure, Scale, Row, Timing};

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
    // A small reference board: deterministic, written to a temp dir and removed afterwards.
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
}

// req: REQ_UI_293
#[test]
fn scale_report_format_stable() {
    let report = Scale {
        board: "b.kicad_pcb".into(),
        timed: true,
        load_secs: 0.5,
        index_secs: 0.25,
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
    assert_eq!(lines[3].split_whitespace().collect::<Vec<_>>(), ["operation", "threads", "time", "(s)", "speed-up", "serial", "frac", "identity"]);
    fn row(l: &str) -> Vec<&str> {
        l.split_whitespace().collect()
    }
    assert_eq!(row(lines[4]), ["drc", "1", "2.000", "1.00x", "-", "same"]);
    assert_eq!(row(lines[5]), ["drc", "8", "0.500", "4.00x", "0.143", "same"]);
    assert_eq!(lines.len(), 6);
    // Same input, same text.
    assert_eq!(text, report.to_text());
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
    let scale = Scale { board: "b".into(), timed: false, load_secs: 0.0, index_secs: 0.0, rows };
    let err = scale.check(5.0).unwrap_err();
    assert!(err.contains("zone_fill") && err.contains("8"), "{err}");

    // Identical results but a speed-up of 2 at 8 threads: a timed check fails below 5.
    let slow = analyse(&[timing("drc", 1, 2.0, 7), timing("drc", 8, 1.0, 7)]);
    let timed = Scale { board: "b".into(), timed: true, load_secs: 0.0, index_secs: 0.0, rows: slow.clone() };
    assert!(timed.check(5.0).unwrap_err().contains("drc"));
    assert!(timed.check(1.5).is_ok());
    // The same timings with identity-only do not fail on speed-up.
    let untimed = Scale { timed: false, ..timed };
    assert!(untimed.check(5.0).is_ok());
}
