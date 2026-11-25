//! The item index over every layer and item kind (ARCH_GEOM_002, ARCH_CORE_009): tile queries
//! equal a brute-force scan, the build does not depend on the thread count, and the copper view
//! is the copper index.
use std::collections::BTreeSet;
use ticad_geom::{CopperIndex, ItemIndex};
use ticad_model::{Board, LayerId, Point, Rect};

/// Corpus boards live outside the worktree (they are not in git). `TICAD_CORPUS` overrides the
/// default, which is the corpus of a checkout next to this crate.
fn corpus_root() -> String {
    std::env::var("TICAD_CORPUS").unwrap_or_else(|_| format!("{}/../../corpus/boards", env!("CARGO_MANIFEST_DIR")))
}

fn load(name: &str) -> Board {
    let root = corpus_root();
    let (b, _) = ticad_model::load(format!("{root}/{name}/{name}.kicad_pcb")).unwrap();
    b
}

/// Deterministic pseudo-random query windows over the union of all item boxes.
fn windows(idx: &ItemIndex, n: usize) -> Vec<Rect> {
    let mut all = Rect::EMPTY;
    for id in 0..idx.len() as u32 {
        all = all.union(&idx.bbox(id));
    }
    let mut seed = 987_654_321u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| {
            let c = Point::new(all.min.x + ((all.max.x - all.min.x) as f64 * next()) as i64, all.min.y + ((all.max.y - all.min.y) as f64 * next()) as i64);
            let half = 50_000 + ((next() * 15_000_000.0) as i64);
            Rect { min: Point::new(c.x - half, c.y - half), max: Point::new(c.x + half, c.y + half) }
        })
        .collect()
}

fn layers_present(idx: &ItemIndex) -> BTreeSet<u8> {
    let mut s = BTreeSet::new();
    for id in 0..idx.len() as u32 {
        for l in idx.layers(id).iter() {
            s.insert(l.0);
        }
    }
    s
}

fn brute(idx: &ItemIndex, layer: LayerId, r: &Rect) -> Vec<u32> {
    (0..idx.len() as u32).filter(|&id| idx.layers(id).contains(layer) && idx.bbox(id).intersects(r)).collect()
}

#[test]
fn item_index_query_equals_brute_force_on_corpus() {
    for name in ["pic_programmer", "interf_u", "video"] {
        let b = load(name);
        let idx = ItemIndex::build(&b);
        let layers = layers_present(&idx);
        assert!(!layers.is_empty(), "{name}: no items indexed");
        assert!(!idx.extra().is_empty(), "{name}: no non-copper items to query");
        for r in windows(&idx, 40) {
            for &l in &layers {
                let layer = LayerId(l);
                assert_eq!(idx.query(layer, &r), brute(&idx, layer, &r), "{name}: layer {l}");
            }
        }
    }
}

fn build_in(threads: usize, b: &Board) -> ItemIndex {
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| ItemIndex::build(b))
}

#[test]
fn item_index_build_identical_at_1_2_8_threads() {
    let b = load("pic_programmer");
    let one = build_in(1, &b);
    for threads in [2, 8] {
        let other = build_in(threads, &b);
        assert_eq!(one.tile_contents(), other.tile_contents(), "tiles differ at {threads} threads");
        assert_eq!(one.len(), other.len());
        assert_eq!(one.copper().items.len(), other.copper().items.len());
        for id in 0..one.len() as u32 {
            assert_eq!((one.bbox(id), one.layers(id)), (other.bbox(id), other.layers(id)), "item {id} differs at {threads} threads");
            assert_eq!(one.kind(id), other.kind(id), "item {id} kind differs at {threads} threads");
        }
    }
}

#[test]
fn copper_view_equals_previous_copper_index() {
    let b = load("interf_u");
    let idx = ItemIndex::build(&b);
    let old = CopperIndex::build(&b);
    // The copper items are the copper index's items, numbered the same way.
    assert_eq!(idx.copper_count(), old.items.len());
    for (x, y) in idx.copper().items.iter().zip(&old.items) {
        assert_eq!((x.item, x.net, x.layers, x.bbox, x.hole_only, x.fill.is_some()), (y.item, y.net, y.layers, y.bbox, y.hole_only, y.fill.is_some()));
    }
    let n = idx.copper_count() as u32;
    for r in windows(&idx, 40) {
        for l in layers_present(&idx) {
            let layer = LayerId(l);
            let got = idx.query_copper(layer, &r);
            let want: Vec<u32> = brute(&idx, layer, &r).into_iter().filter(|&id| id < n).collect();
            assert_eq!(got, want, "copper view on layer {l}");
            // Everything the copper index reports near the window is in the copper view.
            for id in old.query_items(layer, &r) {
                assert!(got.binary_search(&id).is_ok(), "copper index item {id} missing from the copper view");
            }
        }
    }
}
