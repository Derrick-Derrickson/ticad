//! Parallel board load (T1.054): the loaded board, the kept tree and the re-saved file must not
//! depend on the number of threads.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ticad_model::read::load_with_notes;
use ticad_model::Board;
use ticad_sexpr::Sexpr;

fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(&root).expect("run scripts/make-corpus.sh") {
        for f in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) == Some("kicad_pcb") {
                out.push(p);
            }
        }
    }
    out.sort();
    assert!(!out.is_empty());
    out
}

/// Load `path` on a pool of exactly `threads` workers.
fn load_at(path: &Path, threads: usize) -> (Board, Sexpr, Vec<String>) {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    pool.install(|| load_with_notes(path)).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The file a save of `(board, tree)` writes.
fn resaved(board: &Board, tree: &Sexpr) -> String {
    let t = ticad_core::save::update_tree(tree, board, board);
    ticad_sexpr::to_kicad_string(&t, ticad_sexpr::FormatMode::Normal)
}

fn assert_same_board(a: &Board, b: &Board, what: &str) {
    assert_eq!(a.nets, b.nets, "{what}: nets");
    assert_eq!(a.net_index, b.net_index, "{what}: net index");
    assert_eq!(a.footprints, b.footprints, "{what}: footprints");
    assert_eq!(a.tracks, b.tracks, "{what}: tracks");
    assert_eq!(a.vias, b.vias, "{what}: vias");
    assert_eq!(a.zones, b.zones, "{what}: zones");
    assert_eq!(a.graphics, b.graphics, "{what}: graphics");
}

// req: REQ_UI_293
#[test]
fn load_identical_at_1_2_8_threads() {
    for p in corpus_boards() {
        let what = p.display().to_string();
        let (b1, t1, n1) = load_at(&p, 1);
        let save1 = resaved(&b1, &t1);
        for threads in [2, 8] {
            let (b, t, n) = load_at(&p, threads);
            assert_same_board(&b1, &b, &format!("{what} at {threads} threads"));
            assert_eq!(t1, t, "{what} at {threads} threads: tree");
            assert_eq!(n1, n, "{what} at {threads} threads: notes");
            assert_eq!(save1, resaved(&b, &t), "{what} at {threads} threads: re-saved file");
        }
    }
}

// req: REQ_UI_293
#[test]
fn load_reference_board_speedup_reported() {
    // The largest corpus board stands in for the reference board. The speed-up is reported,
    // not bounded: the bound is checked by `ticad bench scale` on the performance machine.
    let big = corpus_boards().into_iter().max_by_key(|p| std::fs::metadata(p).map_or(0, |m| m.len())).unwrap();
    let best = |threads: usize| -> Duration {
        (0..3)
            .map(|_| {
                let t0 = Instant::now();
                let _ = load_at(&big, threads);
                t0.elapsed()
            })
            .min()
            .unwrap()
    };
    let t1 = best(1);
    let t8 = best(8);
    println!(
        "load {}: 1 thread {:.1} ms, 8 threads {:.1} ms, speed-up {:.2}x (not measured on a quiet machine)",
        big.display(),
        t1.as_secs_f64() * 1e3,
        t8.as_secs_f64() * 1e3,
        t1.as_secs_f64() / t8.as_secs_f64().max(1e-9)
    );
    let (b1, _, _) = load_at(&big, 1);
    let (b8, _, _) = load_at(&big, 8);
    assert_same_board(&b1, &b8, "reference board at 8 threads");
}

#[test]
fn parse_parallel_matches_parse_including_errors() {
    let cases = [
        "(kicad_pcb (a \"x)\\\"y\" (b c)) (d (e)) f)\n",
        "(kicad_pcb)",
        "(kicad_pcb (a (b)",
        "(kicad_pcb (a) (b \"oops) )",
        "(kicad_pcb (a)) trailing",
        "(kicad_pcb (a) ))",
        "kicad_pcb",
        "",
    ];
    for src in cases {
        assert_eq!(ticad_model::read::parse_parallel(src), ticad_sexpr::parse(src), "{src:?}");
    }
}
