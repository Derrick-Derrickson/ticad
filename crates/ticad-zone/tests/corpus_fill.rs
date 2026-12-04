//! Zone fills on corpus boards must not change when the polygon code moves (T1.012).
use std::path::PathBuf;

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

fn fill_hash(rel: &str) -> (u64, usize) {
    let path = corpus(rel).unwrap_or_else(|| panic!("corpus board {rel} not found"));
    let (b, _) = ticad_model::load(&path).unwrap();
    let (fills, _) = ticad_zone::fill_all(&b);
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

// Golden values updated for T2.457 (stub spokes that neither reach the fill nor form a mutual pad-to-pad bridge are dropped).
const GOLDEN: &[(&str, u64, usize)] = &[
    ("ecc83/ecc83-pp.kicad_pcb", 0x504059470f438959, 3390),
    ("interf_u/interf_u.kicad_pcb", 0xbe70e449068a1121, 19955),
    ("pic_programmer/pic_programmer.kicad_pcb", 0x85f925bfce1daf91, 26108),
    // T2.427: StickHub's oval NPTH mounting hole (drill oval 4 1.5) is now knocked out as a capsule.
    // T2.465: its filleted zones (smoothing fillet, r 0.1/0.5) now follow KiCad's GetSmoothedPoly.
    ("stickhub/StickHub.kicad_pcb", 0x418463db289056e8, 17729),
    ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0x4685831979b6ee5c, 52017),
];

#[test]
fn zone_fill_vertices_unchanged_on_corpus() {
    for (rel, hash, n) in GOLDEN {
        let got = fill_hash(rel);
        eprintln!("{rel} {:#x} {}", got.0, got.1);
        assert_eq!((got.0, got.1), (*hash, *n), "{rel}");
    }
}
