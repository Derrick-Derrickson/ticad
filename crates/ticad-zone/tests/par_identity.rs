//! Zone fill as (zone, layer) tasks in priority waves must give the same vertices at every thread
//! count, and the same vertices as before the change on the corpus boards (REQ_UI_293, ARCH_CORE_009).
use std::path::PathBuf;

use ticad_geom::poly::{self, Polys};
use ticad_geom::prim::P;
use ticad_model::Rect;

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
    let path = corpus(rel).unwrap_or_else(|| panic!("corpus board {rel} not found"));
    let (b, _) = ticad_model::load(&path).unwrap();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    let (fills, _) = pool.install(|| ticad_zone::fill_all(&b));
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

// Golden values from before the (zone, layer) task split; the same as corpus_fill.rs.
const GOLDEN: &[(&str, u64, usize)] = &[
    ("ecc83/ecc83-pp.kicad_pcb", 0x504059470f438959, 3390),
    ("interf_u/interf_u.kicad_pcb", 0x139a1147cbe1c01c, 20200),
    ("pic_programmer/pic_programmer.kicad_pcb", 0xdfbb587a87c95158, 26231),
    ("stickhub/StickHub.kicad_pcb", 0xdfe58cf54603e929, 17679),
    ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0xbd14a0a34633428f, 52035),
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
    let mm = 1_000_000i64;
    let mut k = Polys::new();
    for i in 0..10 {
        for j in 0..10 {
            let x = i * 97 * mm / 10;
            let y = j * 89 * mm / 10;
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
