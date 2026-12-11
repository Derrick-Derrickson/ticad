//! T2.411: DRC check registry and port of the existing checks.

use std::path::Path;

use ticad_drc::check::{Ctx, Registry, Unit};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::{Board, Point, Rect};

const BOARDS: [&str; 4] = [
    "interf_u/interf_u",
    "ecc83/ecc83-pp",
    "stickhub/StickHub",
    "openair-max/One-Air-Max",
];

fn load(name: &str) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(format!("{name}.kicad_pcb"));
    ticad_model::load(&p).unwrap().0
}

fn in_pool<R: Send>(threads: usize, f: impl FnOnce() -> R + Send) -> R {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(f)
}

fn middle_region(b: &Board) -> Rect {
    let bb = b.bbox();
    let (w, h) = (bb.width(), bb.height());
    Rect::from_points(
        Point::new(bb.min.x + w / 4, bb.min.y + h / 4),
        Point::new(bb.min.x + 3 * w / 4, bb.min.y + 3 * h / 4),
    )
}

fn dump(v: &[Violation]) -> String {
    v.iter().map(|x| format!("{x:?}\n")).collect()
}

#[test]
fn registry_run_equals_previous_run() {
    let reg = Registry::default_checks();
    assert!(!reg.checks().is_empty());
    assert!(reg.checks().iter().any(|c| c.unit() == Unit::Tile));
    assert!(reg.checks().iter().any(|c| c.unit() == Unit::Net));
    assert!(reg.checks().iter().any(|c| c.unit() == Unit::Board));

    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let via_run = ticad_drc::run(&b, &idx, &opts);
        let via_registry = reg.run(&Ctx::new(&b, &idx, &opts), None);
        assert_eq!(via_registry, via_run, "{name}: registry run differs from ticad_drc::run");
    }
}

#[test]
fn drc_violation_order_identical_at_1_and_8_threads() {
    let reg = Registry::default_checks();
    let gpu = ticad_gpu::compute_device().map(|(d, q, _)| ticad_gpu::CapsuleBroadphase::new(d, q));
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let t1 = dump(&in_pool(1, || reg.run(&Ctx::new(&b, &idx, &opts), None)));
        let t8 = dump(&in_pool(8, || reg.run(&Ctx::new(&b, &idx, &opts), None)));
        assert_eq!(t8, t1, "{name}: registry DRC order differs between 1 and 8 threads");
        if let Some(bp) = &gpu {
            let g1 = dump(&in_pool(1, || reg.run(&Ctx::new(&b, &idx, &opts).with_gpu(Some(bp)), None)));
            let g8 = dump(&in_pool(8, || reg.run(&Ctx::new(&b, &idx, &opts).with_gpu(Some(bp)), None)));
            assert_eq!(g1, t1, "{name}: GPU broad-phase DRC differs at 1 thread");
            assert_eq!(g8, t1, "{name}: GPU broad-phase DRC differs at 8 threads");
        }
    }
}

#[test]
fn region_scope_returns_exactly_the_violations_of_the_full_run_inside_it() {
    let reg = Registry::default_checks();
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let region = middle_region(&b);
        let full = reg.run(&Ctx::new(&b, &idx, &opts), None);
        let expected: Vec<Violation> = full.into_iter().filter(|v| region.contains(v.pos)).collect();
        let scoped = reg.run(&Ctx::new(&b, &idx, &opts), Some(region));
        assert_eq!(scoped, expected, "{name}: region scope does not match full run inside region");
    }
}

#[test]
fn no_check_registered_twice() {
    let reg = Registry::default_checks();
    let mut seen = std::collections::HashSet::new();
    for id in reg.ids() {
        assert!(seen.insert(id), "duplicate DRC check registered: {id}");
    }
}

#[test]
fn violation_lists_identical_before_and_after_on_corpus() {
    let reg = Registry::default_checks();
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions::default();
        let via_run = ticad_drc::run(&b, &idx, &opts);
        let via_board = ticad_drc::run_board(&b, &opts);
        let via_registry = reg.run(&Ctx::new(&b, &idx, &opts), None);
        assert_eq!(via_run, via_registry, "{name}: run vs registry mismatch");
        assert_eq!(via_board, via_registry, "{name}: run_board vs registry mismatch");

        let size_ids = ["track_width", "sizes", "annular_width", "drill_out_of_range", "aspect_ratio"];
        let via_sizes = ticad_drc::sizes_with_index(&b, &idx);
        let via_selected = reg
            .run_selected_in(&size_ids, &Ctx::new(&b, &idx, &opts), None)
            .unwrap();
        assert_eq!(via_sizes, via_selected, "{name}: sizes_with_index vs registry mismatch");
    }
}
