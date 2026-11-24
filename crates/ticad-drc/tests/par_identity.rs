//! T1.051: DRC runs as (check, tile) tasks; the violation list does not depend on the thread
//! count, the tile size or the CPU/GPU pair search, and it matches the DRC of the baseline.

use std::path::Path;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::Board;

/// Corpus boards (read only) with a broad mix of checks.
const BOARDS: [&str; 4] = ["interf_u/interf_u", "ecc83/ecc83-pp", "stickhub/StickHub", "openair-max/One-Air-Max"];

/// (violations, FNV-1a of the sorted violation lines) of `ticad_drc::run` with default options,
/// measured before T1.051 on the same boards.
const BASELINE: [(&str, usize, u64); 4] = [
    ("interf_u/interf_u", 2, 12091852599522636412),
    ("ecc83/ecc83-pp", 2, 13881084796043976864),
    ("stickhub/StickHub", 0, 14695981039346656037),
    ("openair-max/One-Air-Max", 449, 12993067063308343772),
];

fn load(name: &str) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(format!("{name}.kicad_pcb"));
    ticad_model::load(&p).unwrap().0
}

fn in_pool<R: Send>(threads: usize, f: impl FnOnce() -> R + Send) -> R {
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(f)
}

/// The violation list as text, in the order it is returned.
fn dump(v: &[Violation]) -> String {
    v.iter().map(|x| format!("{x:?}\n")).collect()
}

fn sorted_lines(v: &[Violation]) -> Vec<String> {
    let mut lines: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
    lines.sort();
    lines
}

fn fnv1a(lines: &[String]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for l in lines {
        for &byte in l.as_bytes().iter().chain(std::iter::once(&b'\n')) {
            h ^= byte as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

// req: REQ_UI_293
#[test]
fn drc_identical_at_1_2_8_threads() {
    let gpu = ticad_gpu::compute_device().map(|(d, q, _)| ticad_gpu::CapsuleBroadphase::new(d, q));
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let serial = dump(&in_pool(1, || ticad_drc::run(&b, &idx, &opts)));
        for threads in [2, 8] {
            let got = dump(&in_pool(threads, || ticad_drc::run(&b, &idx, &opts)));
            assert_eq!(got, serial, "{name}: CPU DRC differs at {threads} threads");
        }
        if let Some(bp) = &gpu {
            for threads in [1, 2, 8] {
                let got = dump(&in_pool(threads, || ticad_drc::run_with(&b, &idx, &opts, Some(bp))));
                assert_eq!(got, serial, "{name}: GPU broad-phase DRC differs at {threads} threads");
            }
        }
    }
}

// req: REQ_UI_293
#[test]
fn drc_parity_with_kicad_unchanged() {
    for (name, count, digest) in BASELINE {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let v = ticad_drc::run(&b, &idx, &DrcOptions::default());
        let lines = sorted_lines(&v);
        assert_eq!((lines.len(), fnv1a(&lines)), (count, digest), "{name}: DRC result changed");
    }
}

// req: REQ_UI_293
#[test]
fn drc_no_pair_missed_or_duplicated_across_tiles() {
    // Tile sizes in nm: 1 mm, an odd 3.7 mm that cuts through items, 25 mm and one tile for
    // the whole board.
    const TILES: [i64; 4] = [1_000_000, 3_700_000, 25_000_000, 10_000_000_000];
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let reference = ticad_drc::copper_clearance_with_tile(&b, &idx, &opts, TILES[3]);
        let reference_lines = sorted_lines(&reference);
        let mut dedup = reference_lines.clone();
        dedup.dedup();
        assert_eq!(dedup.len(), reference_lines.len(), "{name}: a pair is reported twice in one tile");
        for tile in TILES[..3].iter().copied() {
            let got = ticad_drc::copper_clearance_with_tile(&b, &idx, &opts, tile);
            assert_eq!(sorted_lines(&got), reference_lines, "{name}: tile {tile} nm misses or duplicates a pair");
        }
    }
}
