//! Incremental update of the item index from a commit's dirty rectangles and changed ids
//! (ARCH_GEOM_002, ARCH_CORE_003): an updated index equals a full build, and the tiles a commit
//! does not touch are shared with the previous index.
use std::collections::BTreeMap;
use std::time::Instant;
use ticad_geom::{ItemIndex, ItemKind, ItemRef};
use ticad_model::read::translate_graphic;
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

/// Ids of the copper items of `item` in `idx` (a via or a pad can be several items).
fn copper_ids(idx: &ItemIndex, item: ItemRef) -> Vec<u32> {
    (0..idx.copper_count() as u32).filter(|&i| idx.copper().items[i as usize].item == item).collect()
}

/// Ids of the non-copper items of `kind` in `idx`.
fn extra_ids(idx: &ItemIndex, kind: ItemKind) -> Vec<u32> {
    (idx.copper_count() as u32..idx.len() as u32).filter(|&i| idx.kind(i) == Some(kind)).collect()
}

/// Position of a track in the board's track numbering, which is its copper item id.
fn track_pos(b: &Board, id: ticad_model::store::ItemId) -> u32 {
    b.tracks.iter_ids().position(|(i, _)| i == id).unwrap() as u32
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

/// Translate a box by `d`.
fn shifted(r: Rect, d: Point) -> Rect {
    Rect::from_points(r.min + d, r.max + d)
}

#[test]
fn index_update_equals_full_build_after_random_edits() {
    let mut b = load("pic_programmer");
    let mut idx = ItemIndex::build(&b);
    let mut rng = Lcg(20_260_611);
    for step in 0..36 {
        let mut dirty: Vec<(LayerId, Rect)> = Vec::new();
        let ids: Vec<_> = b.tracks.iter_ids().map(|(id, _)| id).collect();
        // Edits that keep the item count: their changed ids are known, and the update is incremental.
        // Edits that change it (track removal and addition) pass no ids: the update finds the range.
        let mut changed: Option<Vec<u32>> = None;
        match step % 7 {
            0 => {
                // Move one track by up to 2 mm along x.
                let id = ids[rng.below(ids.len())];
                let k = track_pos(&b, id);
                let t = b.tracks.get_mut(id).unwrap();
                dirty.push((t.layer, track_rect(t)));
                let dx = rng.below(4_000_000) as i64 - 2_000_000;
                if let TrackGeom::Segment { a, b: e } = &mut t.geom {
                    a.x += dx;
                    e.x += dx;
                }
                dirty.push((t.layer, track_rect(t)));
                changed = Some(copper_ids(&idx, ItemRef::Track(k)));
            }
            1 => {
                // Remove one track.
                let id = ids[rng.below(ids.len())];
                let t = b.tracks.remove(id).unwrap();
                dirty.push((t.layer, track_rect(&t)));
            }
            2 => {
                // Add a short track next to an existing one, on its layer and net.
                let src = b.tracks.iter_ids().nth(rng.below(ids.len())).unwrap().1;
                let (layer, net, p) = (src.layer, src.net, src.endpoints().0);
                let t = Track { geom: TrackGeom::Segment { a: p, b: Point::new(p.x + 1_500_000, p.y + 500_000) }, width: 250_000, layer, net, locked: false, uuid: String::new() };
                dirty.push((layer, track_rect(&t)));
                b.tracks.push(t);
            }
            3 => {
                // Move one via by up to 1 mm along x.
                let vids: Vec<_> = b.vias.iter_ids().map(|(id, _)| id).collect();
                let id = vids[rng.below(vids.len())];
                let k = b.vias.iter_ids().position(|(i, _)| i == id).unwrap() as u32;
                let v = b.vias.get_mut(id).unwrap();
                let r = Rect::from_points(v.pos, v.pos).inflate(v.size / 2);
                let d = Point::new(rng.below(2_000_000) as i64 - 1_000_000, 0);
                dirty.push((v.layers.0, r));
                dirty.push((v.layers.0, shifted(r, d)));
                v.pos = v.pos + d;
                changed = Some(copper_ids(&idx, ItemRef::Via(k)));
            }
            4 => {
                // Move one board graphic (copper or not) by up to 1 mm.
                let gids: Vec<_> = b.graphics.iter_ids().map(|(id, _)| id).collect();
                let id = gids[rng.below(gids.len())];
                let gi = b.graphics.iter_ids().position(|(i, _)| i == id).unwrap() as u32;
                let g = b.graphics.get_mut(id).unwrap();
                let d = Point::new(rng.below(2_000_000) as i64 - 1_000_000, rng.below(2_000_000) as i64 - 1_000_000);
                translate_graphic(g, d);
                // Dirty area: the old box and the box moved by d.
                let (layer, copper) = (g.layer, g.layer.is_copper());
                let ids_now = if copper { copper_ids(&idx, ItemRef::Graphic(gi)) } else { extra_ids(&idx, ItemKind::BoardGraphic(gi)) };
                let old = ids_now.iter().map(|&i| idx.bbox(i)).fold(Rect::EMPTY, |a, r| a.union(&r));
                dirty.push((layer, old));
                dirty.push((layer, shifted(old, d)));
                changed = Some(ids_now);
            }
            5 => {
                // Move one footprint, with its pads, by up to 1 mm.
                let fids: Vec<_> = b.footprints.iter_ids().map(|(id, _)| id).collect();
                let id = fids[rng.below(fids.len())];
                let fi = b.footprints.iter_ids().position(|(i, _)| i == id).unwrap() as u32;
                let d = Point::new(rng.below(2_000_000) as i64 - 1_000_000, rng.below(2_000_000) as i64 - 1_000_000);
                let is_fp = |idx: &ItemIndex, i: u32| match (idx.kind(i), idx.copper().items.get(i as usize).map(|c| c.item)) {
                    (Some(ItemKind::FpGraphic { fp, .. }), _) => fp == fi,
                    (_, Some(ItemRef::Pad { fp, .. })) | (_, Some(ItemRef::FpGraphic { fp, .. })) => fp == fi,
                    _ => false,
                };
                let ids_now: Vec<u32> = (0..idx.len() as u32).filter(|&i| is_fp(&idx, i)).collect();
                for &i in &ids_now {
                    for l in idx.layers(i).iter() {
                        dirty.push((l, idx.bbox(i)));
                        dirty.push((l, shifted(idx.bbox(i), d)));
                    }
                }
                let f = b.footprints.get_mut(id).unwrap();
                f.pos = f.pos + d;
                for p in &mut f.pads {
                    p.pos = p.pos + d;
                }
                changed = Some(ids_now);
            }
            _ => {
                // Move one board text by up to 1 mm.
                let tids: Vec<_> = b.texts.iter_ids().map(|(id, _)| id).collect();
                if tids.is_empty() {
                    continue;
                }
                let id = tids[rng.below(tids.len())];
                let ti = b.texts.iter_ids().position(|(i, _)| i == id).unwrap() as u32;
                let t = b.texts.get_mut(id).unwrap();
                let d = Point::new(rng.below(2_000_000) as i64 - 1_000_000, rng.below(2_000_000) as i64 - 1_000_000);
                let (layer, copper) = (t.layer, t.layer.is_copper());
                let ids_now = if copper { copper_ids(&idx, ItemRef::Text(ti)) } else { extra_ids(&idx, ItemKind::Text(ti)) };
                let old = ids_now.iter().map(|&i| idx.bbox(i)).fold(Rect::EMPTY, |a, r| a.union(&r));
                t.at = t.at + d;
                dirty.push((layer, old));
                dirty.push((layer, shifted(old, d)));
                changed = Some(ids_now);
            }
        }
        idx = idx.update(&b, Some(&dirty_map(&dirty)), Some(&changed.unwrap_or_default()));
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
    let changed = copper_ids(&before, ItemRef::Track(0));
    let after = before.update(&b, Some(&dirty_map(&dirty)), Some(&changed));
    assert_same(&after, &ItemIndex::build(&b), "moved track");
    let total = before.tile_contents().len();
    let shared = after.tiles_shared_with(&before);
    // A 2 mm move of a track touches at most a handful of 10 mm tiles on its layers.
    assert!(shared > 0, "no tile was shared");
    assert!(shared + 8 >= total, "only {shared} of {total} tiles shared");
}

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
    let changed = copper_ids(&before, ItemRef::Track(track_pos(&b, id)));
    // The session rebuilds the copper index once per commit; the item index update is what is timed.
    let copper = std::sync::Arc::new(before.copper().rebuild(&b));
    // Best of five: the update only reads `before`, so each run does the same work, and the minimum
    // filters out a cold cache or a scheduler stall on a shared CI runner.
    let mut elapsed = std::time::Duration::MAX;
    let mut after = None;
    for _ in 0..5 {
        let start = Instant::now();
        let a = before.update_with_copper(&b, copper.clone(), Some(&dirty), Some(&changed));
        elapsed = elapsed.min(start.elapsed());
        after = Some(a);
    }
    let after = after.unwrap();
    assert_same(&after, &ItemIndex::build(&b), "one track");
    // The 1 ms bound is for the optimized build; the debug profile is about 7x slower and only checks equality.
    if !cfg!(debug_assertions) {
        assert!(elapsed.as_micros() < 1000, "update took {elapsed:?}");
    }
}

#[test]
fn index_update_shares_tiles_for_via_graphic_and_text_edits() {
    let before = ItemIndex::build(&load("pic_programmer"));
    let total = before.tile_contents().len();
    let d = Point::new(1_000_000, 0);
    type MutateFn<'a> = dyn Fn(&mut Board) -> (Vec<(LayerId, Rect)>, Vec<u32>) + 'a;
    // Each case moves the first item of one kind by 1 mm, with the ids and dirty area the commit reports.
    let check = |what: &str, mutate: &MutateFn<'_>| {
        let mut b = load("pic_programmer");
        let (dirty, changed) = mutate(&mut b);
        let after = before.update(&b, Some(&dirty_map(&dirty)), Some(&changed));
        assert_same(&after, &ItemIndex::build(&b), what);
        let shared = after.tiles_shared_with(&before);
        assert!(shared > 0, "{what}: no tile shared");
        assert!(total - shared <= 16, "{what}: {} of {total} tiles rebuilt", total - shared);
    };
    check("via", &|b| {
        let id = b.vias.iter_ids().next().unwrap().0;
        let v = b.vias.get_mut(id).unwrap();
        let r = Rect::from_points(v.pos, v.pos).inflate(v.size / 2);
        v.pos = v.pos + d;
        (vec![(v.layers.0, r), (v.layers.0, shifted(r, d))], copper_ids(&before, ItemRef::Via(0)))
    });
    check("board graphic", &|b| {
        let id = b.graphics.iter_ids().next().unwrap().0;
        let g = b.graphics.get_mut(id).unwrap();
        let layer = g.layer;
        let ids = if layer.is_copper() { copper_ids(&before, ItemRef::Graphic(0)) } else { extra_ids(&before, ItemKind::BoardGraphic(0)) };
        let old = ids.iter().map(|&i| before.bbox(i)).fold(Rect::EMPTY, |a, r| a.union(&r));
        translate_graphic(g, d);
        (vec![(layer, old), (layer, shifted(old, d))], ids)
    });
    check("board text", &|b| {
        let id = b.texts.iter_ids().next().unwrap().0;
        let t = b.texts.get_mut(id).unwrap();
        let layer = t.layer;
        let ids = if layer.is_copper() { copper_ids(&before, ItemRef::Text(0)) } else { extra_ids(&before, ItemKind::Text(0)) };
        let old = ids.iter().map(|&i| before.bbox(i)).fold(Rect::EMPTY, |a, r| a.union(&r));
        t.at = t.at + d;
        (vec![(layer, old), (layer, shifted(old, d))], ids)
    });
}

/// Tiles that hold only items before the change point keep their allocation, and the result equals
/// a full build, for a track removed from and added to the end of the track list.
#[test]
fn index_update_after_track_add_and_remove_equals_full_build_and_shares_early_tiles() {
    let before = ItemIndex::build(&load("pic_programmer"));
    let total = before.tile_contents().len();
    // Remove the last track: only the items after it (vias, pads, ...) are renumbered.
    let mut b = load("pic_programmer");
    let last = b.tracks.iter_ids().last().unwrap().0;
    let t = b.tracks.remove(last).unwrap();
    let removed = before.update(&b, Some(&dirty_map(&[(t.layer, track_rect(&t))])), Some(&[]));
    assert_same(&removed, &ItemIndex::build(&b), "track removed");
    // Add it back.
    b.tracks.push(t.clone());
    let added = removed.update(&b, Some(&dirty_map(&[(t.layer, track_rect(&t))])), Some(&[]));
    assert_same(&added, &ItemIndex::build(&b), "track added");
    assert_same(&added, &before, "track removed and added again");
    // Tiles with no item at or after the change point are shared.
    let first_moved = before.copper().items.iter().position(|c| !matches!(c.item, ItemRef::Track(_))).unwrap() as u32;
    let early = before.tile_contents().iter().filter(|(_, _, _, ids)| ids.iter().all(|&i| i < first_moved - 1)).count();
    let shared = removed.tiles_shared_with(&before);
    assert!(shared + 4 >= early, "{shared} shared, {early} hold only early items, of {total}");
}

/// A commit that adds, removes or edits non-copper items under a changed-id list that does not
/// match must still give the full-build result (no panic, nothing left out).
#[test]
fn index_update_with_non_copper_count_change_equals_full_build() {
    let before = ItemIndex::build(&load("pic_programmer"));
    let noncopper = |b: &Board| b.graphics.iter_ids().find(|(_, g)| !g.layer.is_copper()).map(|(i, _)| i).unwrap();
    // Add a non-copper graphic, listing no changed ids.
    let mut b = load("pic_programmer");
    let g = b.graphics.get(noncopper(&b)).unwrap().clone();
    let layer = g.layer;
    b.graphics.push(g);
    let all = dirty_map(&[(layer, Rect::from_points(Point::new(-1_000_000_000, -1_000_000_000), Point::new(1_000_000_000, 1_000_000_000)))]);
    let added = before.update(&b, Some(&all), Some(&[]));
    assert_same(&added, &ItemIndex::build(&b), "graphic added");
    // Remove one, listing an id that is now out of range for the non-copper items.
    let mut b = load("pic_programmer");
    let id = noncopper(&b);
    b.graphics.remove(id);
    let removed = before.update(&b, Some(&all), Some(&[before.len() as u32 + 5]));
    assert_same(&removed, &ItemIndex::build(&b), "graphic removed");
}
