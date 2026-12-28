//! T1.051: DRC runs as (check, tile) tasks; the violation list does not depend on the thread
//! count, the tile size, the region of an incremental run or the CPU/GPU pair search, and the
//! primed area table gives the same clearances as the lookup it replaces.
//!
//! `drc_parity_with_kicad_unchanged` pins the result against the baseline recorded before T1.051
//! (the output of `main` at that point). The comparison with KiCad itself is `scripts/compare-drc.py`
//! and is the parity evidence; this test only guards against a change of that result.

use std::path::Path;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::{Board, LayerId, Point, Rect};
use ticad_rules::resolver::copper_subject;
use ticad_rules::Resolver;

/// Corpus boards (read only) with a broad mix of checks.
const BOARDS: [&str; 4] = ["interf_u/interf_u", "ecc83/ecc83-pp", "stickhub/StickHub", "openair-max/One-Air-Max"];

/// Every corpus board (read only): the four first were measured before T1.051, the others at
/// T1.154 after the silkscreen outline fix. All match KiCad under `scripts/compare-drc.py`
/// (0 missed, 0 false positives).
/// (violations, FNV-1a of the sorted violation lines) of `ticad_drc::run` with default options.
const BASELINE: [(&str, usize, u64); 19] = [
    ("RoyalBlue54L-NFC-Antenna/RoyalBlue54L-NFC-Antenna", 2, 1621978438029057241),
    ("cm5_minima/CM5_MINIMA_3", 68, 5035796352999244457),
    ("complex_hierarchy/complex_hierarchy", 5, 12595199455413183586),
    ("ecc83/ecc83-pp", 2, 13881084796043976864),
    ("ecc83/ecc83-pp_v2", 0, 14695981039346656037),
    ("interf_u/interf_u", 2, 12091852599522636412),
    ("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard", 373, 16626390585871854056),
    ("kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213", 0, 14695981039346656037),
    ("microwave/microwave", 8, 4496032253123373756),
    // T2.517 text-mirroring check adds 1 violation (nonmirrored_text_on_back_layer on R3 Reference); matches KiCad.
    // Tracks that end at one point are told apart by their geometry: four unconnected_items lines
    // name another of the tracks there, at the same places and lengths.
    ("multichannel/multichannel_mixer-unrouted", 363, 3623165775208466816),
    ("multichannel/multichannel_mixer", 30, 13718704242308060182),
    ("openair-max/One-Air-Max", 479, 3919272411335225695),
    ("pic_programmer/pic_programmer", 0, 14695981039346656037),
    ("sonde_xilinx/sonde xilinx", 0, 14695981039346656037),
    ("stickhub/StickHub", 0, 14695981039346656037),
    // Ratsnest ties are broken by position: one unconnected_items line names another of two equally
    // long connections.
    ("tiny_tapeout/tinytapeout-demo", 462, 4077405680370758201),
    ("video/video", 0, 14695981039346656037),
    // T2.517 text-mirroring check adds 10 violations; matches KiCad.
    ("vme-wren/vme-wren", 556, 3476477710820702186),
    ("royalblue54L_feather/RoyalBlue54L-Feather", 227, 4434735565866903323),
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

/// A corpus board with a custom rule whose condition tests an area (`intersectsArea`), the area
/// being the board's own first zone renamed, so the area table is in use. Read only: the board is
/// loaded here and changed in memory.
fn load_with_area_rule(name: &str) -> Board {
    let mut b = load(name);
    let zone = &mut b.zones[0];
    zone.name = "zz_area".to_owned();
    b.custom_rules = "(rule \"area_clearance\" (constraint clearance (min 0.5mm)) (condition \"A.intersectsArea('zz_area') || B.intersectsArea('zz_area')\"))".to_owned();
    b
}

/// A rectangle covering the middle half of the board in each direction.
fn middle_region(b: &Board) -> Rect {
    let bb = b.bbox();
    let (w, h) = (bb.width(), bb.height());
    Rect::from_points(
        Point::new(bb.min.x + w / 4, bb.min.y + h / 4),
        Point::new(bb.min.x + 3 * w / 4, bb.min.y + 3 * h / 4),
    )
}

fn sorted_lines(v: &[Violation]) -> Vec<String> {
    let mut lines: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
    lines.sort();
    lines
}

/// Format only the original six `Violation` fields (`kind`, `items`, `pos`, `layer`, `required`,
/// `actual`) in the legacy `#[derive(Debug)]` layout so `drc_parity_with_kicad_unchanged` keeps
/// its pre-T2.412 KiCad-parity baseline meaning. Excludes post-baseline checks (`mask_web`,
/// `solder_mask_bridge`, `missing_mask_opening`, `missing_paste_opening`, `through_hole_paste`, the `component_*` placement checks,
/// `footprint_definition`).
fn legacy_sorted_lines(v: &[Violation]) -> Vec<String> {
    let mut lines: Vec<String> = v
        .iter()
        .filter(|x| {
            !matches!(
                x.kind,
                "mask_web"
                    | "solder_mask_bridge"
                    | "missing_mask_opening"
                    | "missing_paste_opening"
                    | "through_hole_paste"
                    | "component_outside_board"
                    | "component_over_cutout"
                    | "component_in_keepout"
                    | "component_outside_keepin"
                    | "component_outside_room"
                    | "footprint_definition"
            )
        })
        .map(|x| {
            format!(
                "Violation {{ kind: {:?}, items: {:?}, pos: {:?}, layer: {:?}, required: {:?}, actual: {:?} }}",
                x.kind, x.items, x.pos, x.layer, x.required, x.actual
            )
        })
        .collect();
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
    if gpu.is_none() {
        eprintln!("drc_identical_at_1_2_8_threads: no compute device, the GPU broad-phase half is skipped");
    }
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
fn drc_identical_with_area_rules_at_1_2_8_threads() {
    // The area table is the path these rules take; the board has no area rules in the list above.
    let gpu = ticad_gpu::compute_device().map(|(d, q, _)| ticad_gpu::CapsuleBroadphase::new(d, q));
    let b = load_with_area_rule("stickhub/StickHub");
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let serial = dump(&in_pool(1, || ticad_drc::run(&b, &idx, &opts)));
    for threads in [2, 8] {
        let got = dump(&in_pool(threads, || ticad_drc::run(&b, &idx, &opts)));
        assert_eq!(got, serial, "area rules: CPU DRC differs at {threads} threads");
    }
    if let Some(bp) = &gpu {
        let got = dump(&in_pool(8, || ticad_drc::run_with(&b, &idx, &opts, Some(bp))));
        assert_eq!(got, serial, "area rules: GPU broad-phase DRC differs");
    }
}

// req: REQ_UI_293
#[test]
fn primed_area_table_gives_the_lookup_clearances() {
    // The table primed before a fan-out must answer every clearance the same as the lookup
    // that computes the membership on the spot, for the first items against all others.
    let b = load_with_area_rule("stickhub/StickHub");
    let idx = CopperIndex::build(&b);
    let subs: Vec<_> = idx.items.iter().map(copper_subject).collect();
    let mut primed = Resolver::new(&b);
    primed.prime_areas(&b, &subs);
    let plain = Resolver::new(&b);
    let n = idx.items.len().min(40);
    let mut checked = 0usize;
    for i in 0..n {
        for j in 0..idx.items.len() {
            for layer in [LayerId::F_CU, LayerId::B_CU] {
                let (a, c) = (copper_subject(&idx.items[i]), copper_subject(&idx.items[j]));
                assert_eq!(primed.clearance(&b, a, c, Some(layer)), plain.clearance(&b, a, c, Some(layer)), "pair {i},{j}");
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

// req: REQ_UI_293
#[test]
fn drc_region_identical_across_tiles_and_threads() {
    // Incremental DRC (a region) must give the same list at any tile size and thread count.
    const TILES: [i64; 3] = [1_000_000, 3_700_000, 10_000_000_000];
    let gpu = ticad_gpu::compute_device().map(|(d, q, _)| ticad_gpu::CapsuleBroadphase::new(d, q));
    for name in BOARDS {
        let b = load(name);
        let idx = CopperIndex::build(&b);
        let opts = DrcOptions { region: Some(middle_region(&b)), ..DrcOptions::default() };
        let reference = sorted_lines(&ticad_drc::copper_clearance_with_tile(&b, &idx, &opts, TILES[2]));
        for tile in TILES[..2].iter().copied() {
            let got = sorted_lines(&ticad_drc::copper_clearance_with_tile(&b, &idx, &opts, tile));
            assert_eq!(got, reference, "{name}: region run differs at tile {tile} nm");
        }
        let serial = dump(&in_pool(1, || ticad_drc::run(&b, &idx, &opts)));
        for threads in [2, 8] {
            let got = dump(&in_pool(threads, || ticad_drc::run(&b, &idx, &opts)));
            assert_eq!(got, serial, "{name}: region DRC differs at {threads} threads");
        }
        if let Some(bp) = &gpu {
            let got = dump(&in_pool(8, || ticad_drc::run_with(&b, &idx, &opts, Some(bp))));
            assert_eq!(got, serial, "{name}: region GPU broad-phase DRC differs");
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
        let lines = legacy_sorted_lines(&v);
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
