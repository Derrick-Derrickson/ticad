//! Zone fill as (zone, layer) tasks in priority waves must give the same vertices at every thread
//! count, and the same vertices as before the change on the corpus boards (REQ_UI_293, ARCH_CORE_009).
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::{LayerId, Rect};
use ticad_zone::STRIP_SPAN;

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        let c = d.join("corpus/boards").join(rel);
        if c.exists() {
            return Some(c);
        }
        if !d.pop() {
            return None;
        }
    }
}

fn fnv(h: &mut u64, v: i64) {
    for b in v.to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

/// Hash of every fill vertex, in zone, layer and vertex order.
fn fill_hash(rel: &str, threads: usize) -> (u64, usize) {
    fill_hash_span(rel, threads, STRIP_SPAN)
}

/// `fill_hash` with the strip span given.
fn fill_hash_span(rel: &str, threads: usize, span: i64) -> (u64, usize) {
    let path = corpus(rel).unwrap_or_else(|| panic!("corpus board {rel} not found"));
    let (b, _) = ticad_model::load(&path).unwrap();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    let (fills, _) = pool.install(|| ticad_zone::fill_all_with_span(&b, span));
    let mut h = 0xcbf29ce484222325u64;
    let mut n = 0;
    for (zi, z) in fills.iter().enumerate() {
        fnv(&mut h, zi as i64);
        for (l, pts) in z {
            fnv(&mut h, l.0 as i64);
            fnv(&mut h, pts.len() as i64);
            n += pts.len();
            for p in pts {
                fnv(&mut h, p.x);
                fnv(&mut h, p.y);
            }
        }
    }
    (h, n)
}

const CORPUS: &[&str] = &[
    "ecc83/ecc83-pp.kicad_pcb",
    "interf_u/interf_u.kicad_pcb",
    "pic_programmer/pic_programmer.kicad_pcb",
    "stickhub/StickHub.kicad_pcb",
    "multichannel/multichannel_mixer-unrouted.kicad_pcb",
];

// Golden values updated for T2.457 (stub spokes that do not reach the fill are now dropped);
// the same as corpus_fill.rs.
const GOLDEN: &[(&str, u64, usize)] = &[
    ("ecc83/ecc83-pp.kicad_pcb", 0x504059470f438959, 3390),
    ("interf_u/interf_u.kicad_pcb", 0xbe70e449068a1121, 19955),
    ("pic_programmer/pic_programmer.kicad_pcb", 0x85f925bfce1daf91, 26108),
    // T2.465 (fe563d8d): fillet arc segment count fix in smooth.rs adds 4 vertices on StickHub's filleted zones (17725 -> 17729).
    ("stickhub/StickHub.kicad_pcb", 0x418463db289056e8, 17729),
    ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0x4685831979b6ee5c, 52017),
];

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_fill_identical_at_1_2_8_threads() {
    for rel in CORPUS {
        let one = fill_hash(rel, 1);
        for threads in [2, 8] {
            assert_eq!(fill_hash(rel, threads), one, "{rel} at {threads} threads");
        }
    }
}

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_fill_matches_previous_result_on_corpus() {
    for (rel, hash, n) in GOLDEN {
        assert_eq!(fill_hash(rel, 8), (*hash, *n), "{rel}");
    }
}

/// Rectangle ring for a box.
fn box_ring(r: Rect) -> Vec<P> {
    vec![
        P::new(r.min.x as f64, r.min.y as f64),
        P::new(r.max.x as f64, r.min.y as f64),
        P::new(r.max.x as f64, r.max.y as f64),
        P::new(r.min.x as f64, r.max.y as f64),
    ]
}

/// Signed area of all rings (outer positive, holes negative, as Clipper writes them).
fn total_area(p: &Polys) -> f64 {
    p.rings().iter().map(|r| poly::ring_area(r)).sum()
}

/// Knockouts that cross strip boundaries: a grid of overlapping squares over a 1000 x 1000 mm area.
fn knock_grid() -> Polys {
    knock_grid_n(10)
}

/// `n` x `n` overlapping 130 x 120 mm squares over a 1000 x 1000 mm area (n * n rings).
fn knock_grid_n(n: i64) -> Polys {
    let mm = 1_000_000i64;
    let mut k = Polys::new();
    for i in 0..n {
        for j in 0..n {
            let x = i * 97 * mm / n;
            let y = j * 89 * mm / n;
            k.push_ring(&box_ring(Rect {
                min: ticad_model::Point::new(x, y),
                max: ticad_model::Point::new(x + 130 * mm, y + 120 * mm),
            }));
        }
    }
    k
}

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_strip_union_order_fixed() {
    let mm = 1_000_000i64;
    let full = Rect { min: ticad_model::Point::new(0, 0), max: ticad_model::Point::new(1000 * mm, 1000 * mm) };
    // Strips are a fixed partition of the zone bounding box, in the same order every time.
    let strips = ticad_zone::strip_rects(full, 150 * mm);
    assert!(strips.len() > 1);
    let whole = total_area(&poly::union_all(knock_grid()));
    let first = ticad_zone::union_in_strips(knock_grid(), &strips).rings();
    for threads in [1, 2, 8] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let again = pool.install(|| ticad_zone::union_in_strips(knock_grid(), &strips).rings());
        assert_eq!(again, first, "strip union differs at {threads} threads");
    }
    let got = total_area(&ticad_zone::union_in_strips(knock_grid(), &strips));
    assert!((got - whole).abs() <= whole.abs() * 1e-9, "strip union area {got} != {whole}");
}

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_strip_work_is_bounded() {
    let mm = 1_000_000i64;
    let full = Rect { min: ticad_model::Point::new(0, 0), max: ticad_model::Point::new(1000 * mm, 1000 * mm) };
    let strips = ticad_zone::strip_rects(full, 150 * mm);
    let n = 100;
    let (_, work) = ticad_zone::union_in_strips_counted(knock_grid_n(10), &strips);
    // Every ring is 120 mm tall, less than a strip, so it meets at most two strips. The work is
    // then at most 2 * n, not n per strip as when each strip clipped the whole set.
    assert!(work <= 2 * n, "strips were given {work} rings for {n} knockouts");
    assert!(work < strips.len() * n, "strips were given every ring");
}

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_strip_union_not_slower_than_union_all() {
    let mm = 1_000_000i64;
    let full = Rect { min: ticad_model::Point::new(0, 0), max: ticad_model::Point::new(1000 * mm, 1000 * mm) };
    let strips = ticad_zone::strip_rects(full, 150 * mm);
    let knock = knock_grid_n(30); // 900 rings on a large zone
    // Best of three runs each, to keep scheduling noise out of the comparison.
    let best = |f: &dyn Fn() -> Polys| {
        (0..3)
            .map(|_| {
                let t = Instant::now();
                let out = f();
                let d = t.elapsed();
                std::hint::black_box(out);
                d
            })
            .min()
            .unwrap()
    };
    let t_whole = best(&|| poly::union_all(knock.clone()));
    let t_strips = best(&|| ticad_zone::union_in_strips(knock.clone(), &strips));
    assert!(
        t_strips <= t_whole * 2 + Duration::from_millis(5),
        "strip union took {t_strips:?}, union_all took {t_whole:?}"
    );
}

/// Each zone's fill as (layer, polygon set), matched by layer.
fn fill_sets(fills: &[Vec<(LayerId, Vec<ticad_model::Point>)>]) -> Vec<Vec<(LayerId, Polys)>> {
    fills
        .iter()
        .map(|z| {
            let mut out: Vec<(LayerId, Polys)> = Vec::new();
            for (l, pts) in z {
                let ring: Vec<P> = pts.iter().map(|p| P::new(p.x as f64, p.y as f64)).collect();
                match out.iter_mut().find(|(ol, _)| ol == l) {
                    Some((_, ps)) => ps.push_ring(&ring),
                    None => out.push((*l, Polys::ring(&ring))),
                }
            }
            out
        })
        .collect()
}

/// Area (nm²) of the symmetric difference of `a` and `b`: where they cover different area.
/// Clipper works on integer nanometres, so two equal fills can differ by slivers of about a
/// nanometre along their edges; the caller allows a relative tolerance for those.
fn sym_diff_area(a: &Polys, b: &Polys) -> f64 {
    let only_a = poly::difference(a.clone(), b.clone(), Rule::NonZero);
    let only_b = poly::difference(b.clone(), a.clone(), Rule::NonZero);
    let x = poly::union(only_a, only_b, Rule::NonZero);
    x.rings().iter().map(|r| poly::ring_area(r).abs()).sum()
}

// req: REQ_UI_293
#[test]
fn req_ui_293_zone_strip_fill_equals_unsplit_fill() {
    // Every corpus zone is shorter than STRIP_SPAN, so a 5 mm span forces the strip path on all of
    // them. The fill must be the same at 1, 2 and 8 threads, and equal as a set to the unsplit fill.
    for rel in CORPUS {
        let path = corpus(rel).unwrap_or_else(|| panic!("corpus board {rel} not found"));
        let (b, _) = ticad_model::load(&path).unwrap();
        let (unsplit, _) = ticad_zone::fill_all_with_span(&b, i64::MAX);
        let unsplit = fill_sets(&unsplit);
        let one = fill_hash_span(rel, 1, 5_000_000);
        for threads in [2, 8] {
            assert_eq!(fill_hash_span(rel, threads, 5_000_000), one, "{rel} strips at {threads} threads");
        }
        let (split, _) = ticad_zone::fill_all_with_span(&b, 5_000_000);
        let split = fill_sets(&split);
        assert_eq!(split.len(), unsplit.len(), "{rel}");
        for (zi, (s, u)) in split.iter().zip(&unsplit).enumerate() {
            assert_eq!(s.len(), u.len(), "{rel} zone {zi} layer count");
            for (l, us) in u {
                let (_, ss) = s.iter().find(|(sl, _)| sl == l).unwrap_or_else(|| panic!("{rel} zone {zi} {l:?} missing"));
                let (xor, area) = (sym_diff_area(ss, us), total_area(us).abs());
                assert!(xor <= area * 1e-7,"{rel} zone {zi} {l:?}: strip fill differs from unsplit fill by {xor} nm2 of {area}");
            }
        }
    }
}
