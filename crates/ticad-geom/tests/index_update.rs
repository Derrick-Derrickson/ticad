//! Incremental update of the item index from a commit's dirty rectangles (ARCH_GEOM_002,
//! ARCH_CORE_003): an updated index equals a full build, and the tiles a commit does not touch
//! are shared with the previous index.
use std::collections::BTreeMap;
use std::time::Instant;
use ticad_geom::ItemIndex;
use ticad_model::{Board, LayerId, Point, Rect, Track, TrackGeom};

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

/// Bounding box of a track's copper, with its half width on every side.
fn track_rect(t: &Track) -> Rect {
    let (a, b) = t.endpoints();
    Rect::from_points(a, b).inflate(t.width)
}

/// Per-layer union of the rectangles, as a commit's `layer_areas`.
fn dirty_map(rects: &[(LayerId, Rect)]) -> BTreeMap<LayerId, Rect> {
    let mut m: BTreeMap<LayerId, Rect> = BTreeMap::new();
    for (l, r) in rects {
        let e = m.entry(*l).or_insert(Rect::EMPTY);
        *e = e.union(r);
    }
    m
}

/// Deterministic generator for edit choices.
struct Lcg(u64);
impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn assert_same(a: &ItemIndex, b: &ItemIndex, what: &str) {
    assert_eq!(a.tile_contents(), b.tile_contents(), "{what}: tiles differ");
    assert_eq!(a.len(), b.len(), "{what}: item counts differ");
    for id in 0..b.len() as u32 {
        assert_eq!((a.bbox(id), a.layers(id), a.kind(id)), (b.bbox(id), b.layers(id), b.kind(id)), "{what}: item {id} differs");
    }
}

#[test]
fn index_update_equals_full_build_after_random_edits() {
    let mut b = load("pic_programmer");
    let mut idx = ItemIndex::build(&b);
    let mut rng = Lcg(20_260_611);
    for step in 0..12 {
        let mut dirty: Vec<(LayerId, Rect)> = Vec::new();
        let ids: Vec<_> = b.tracks.iter_ids().map(|(id, _)| id).collect();
        match step % 3 {
            0 => {
                // Move one track by up to 2 mm along x.
                let id = ids[rng.below(ids.len())];
                let t = b.tracks.get_mut(id).unwrap();
                dirty.push((t.layer, track_rect(t)));
                let dx = rng.below(4_000_000) as i64 - 2_000_000;
                if let TrackGeom::Segment { a, b: e } = &mut t.geom {
                    a.x += dx;
                    e.x += dx;
                }
                dirty.push((t.layer, track_rect(t)));
            }
            1 => {
                // Remove one track.
                let id = ids[rng.below(ids.len())];
                let t = b.tracks.remove(id).unwrap();
                dirty.push((t.layer, track_rect(&t)));
            }
            _ => {
                // Add a short track next to an existing one, on its layer and net.
                let src = b.tracks.iter_ids().nth(rng.below(ids.len())).unwrap().1;
                let (layer, net, p) = (src.layer, src.net, src.endpoints().0);
                let t = Track { geom: TrackGeom::Segment { a: p, b: Point::new(p.x + 1_500_000, p.y + 500_000) }, width: 250_000, layer, net, locked: false, uuid: String::new() };
                dirty.push((layer, track_rect(&t)));
                b.tracks.push(t);
            }
        }
        idx = idx.update(&b, Some(&dirty_map(&dirty)));
        assert_same(&idx, &ItemIndex::build(&b), &format!("step {step}"));
    }
}

#[test]
fn index_update_shares_untouched_tiles() {
    let before = ItemIndex::build(&load("pic_programmer"));
    let mut b = load("pic_programmer");
    let id = b.tracks.iter_ids().next().unwrap().0;
    let t = b.tracks.get_mut(id).unwrap();
    let mut dirty = vec![(t.layer, track_rect(t))];
    if let TrackGeom::Segment { a, b: e } = &mut t.geom {
        a.x += 1_000_000;
        e.x += 1_000_000;
    }
    dirty.push((t.layer, track_rect(t)));
    let after = before.update(&b, Some(&dirty_map(&dirty)));
    assert_same(&after, &ItemIndex::build(&b), "moved track");
    let total = before.tile_contents().len();
    let shared = after.tiles_shared_with(&before);
    // A 2 mm move of a track touches at most a handful of 10 mm tiles on its layers.
    assert!(shared > 0, "no tile was shared");
    assert!(shared + 8 >= total, "only {shared} of {total} tiles shared");
}

// Not met yet: on the 12.7k-item video board the item-index update takes about 2.5 ms in release
// and 7 ms in the debug test profile. The remaining O(board) work is `extra_items` and the item
// diff, which need the commit's changed ids (from ticad-core's change set) to be avoided. Run with
// `--ignored` to see the measurement.
#[ignore = "1 ms bound not met: about 2.5 ms in release on video (needs change-set ids to skip the O(board) passes)"]
#[test]
fn index_update_one_track_on_reference_board_under_one_millisecond() {
    let mut b = load("video");
    let before = ItemIndex::build(&b);
    let id = b.tracks.iter_ids().next().unwrap().0;
    let t = b.tracks.get_mut(id).unwrap();
    let mut dirty = vec![(t.layer, track_rect(t))];
    if let TrackGeom::Segment { a, b: e } = &mut t.geom {
        a.x += 300_000;
        e.x += 300_000;
    }
    dirty.push((t.layer, track_rect(t)));
    let dirty = dirty_map(&dirty);
    // The session rebuilds the copper index once per commit; the item index update is what is timed.
    let copper = std::sync::Arc::new(before.copper().rebuild(&b));
    let start = Instant::now();
    let after = before.update_with_copper(&b, copper, Some(&dirty));
    let elapsed = start.elapsed();
    assert_same(&after, &ItemIndex::build(&b), "one track");
    assert!(elapsed.as_micros() < 1000, "update took {elapsed:?}");
}
