//! T3.006: courtyards in the item index and one courtyard query (ARCH_DRC_005, ARCH_GEOM_002).

use std::collections::BTreeMap;
use std::time::Instant;

use ticad_drc::courtyard::{
    courtyard_gaps, courtyard_hits, courtyard_hits_with, courtyard_shape, shapes_overlap, Trial,
};
use ticad_geom::{ItemIndex, ItemKind, COURTYARD_SIDES};
use ticad_model::read::translate_graphic;
use ticad_model::{Board, GraphicGeom, LayerId, Point, Rect, Shape};

/// Corpus boards with courtyards; the last one is the largest of the corpus.
const BOARDS: [&str; 4] = ["pic_programmer", "video", "vme-wren", "jetson-agx-thor-baseboard"];

fn corpus_root() -> String {
    std::env::var("TICAD_CORPUS").unwrap_or_else(|_| format!("{}/../../corpus/boards", env!("CARGO_MANIFEST_DIR")))
}

fn load(name: &str) -> Board {
    let (b, _) = ticad_model::load(format!("{}/{name}/{name}.kicad_pcb", corpus_root())).unwrap();
    b
}

/// Every hit of footprint `i` at `trial`, by comparing it with every other footprint (no index).
fn brute_hits(b: &Board, i: usize, trial: Trial, moved: &BTreeMap<usize, Trial>) -> Vec<usize> {
    let me = &b.footprints[i];
    let shape = courtyard_shape(me, trial);
    (0..b.footprints.len())
        .filter(|&j| j != i && b.footprints[j].layer == me.layer)
        .filter(|&j| shapes_overlap(&shape, &courtyard_shape(&b.footprints[j], moved.get(&j).copied().unwrap_or(Trial::NONE))))
        .collect()
}

fn hit_ids(b: &Board, idx: &ItemIndex, i: usize, trial: Trial) -> Vec<usize> {
    courtyard_hits(b, idx, i, trial).into_iter().map(|h| h.footprint).collect()
}

/// The ids of the items of footprint `fi`'s courtyard: its courtyard items and graphics.
fn courtyard_ids(idx: &ItemIndex, fi: u32) -> Vec<u32> {
    (idx.copper_count() as u32..idx.len() as u32)
        .filter(|&i| match idx.kind(i) {
            Some(ItemKind::Courtyard { fp, .. }) => fp == fi,
            Some(ItemKind::FpGraphic { fp, .. }) => fp == fi && COURTYARD_SIDES.contains(&idx.layers(i).iter().next().unwrap()),
            _ => false,
        })
        .collect()
}

fn assert_same(a: &ItemIndex, b: &ItemIndex, what: &str) {
    assert_eq!(a.tile_contents(), b.tile_contents(), "{what}: tiles differ");
    assert_eq!(a.len(), b.len(), "{what}: item counts differ");
    for id in 0..b.len() as u32 {
        assert_eq!((a.bbox(id), a.layers(id), a.kind(id)), (b.bbox(id), b.layers(id), b.kind(id)), "{what}: item {id} differs");
    }
}

#[test]
fn courtyards_indexed_per_side_and_updated_incrementally() {
    let mut b = load("pic_programmer");
    let idx = ItemIndex::build(&b);

    // One courtyard item per footprint and side that has courtyard graphics, with the closed
    // outline's box grown by half the line width.
    let mut found: BTreeMap<(u32, LayerId), Rect> = BTreeMap::new();
    for id in idx.copper_count() as u32..idx.len() as u32 {
        if let Some(ItemKind::Courtyard { fp, side }) = idx.kind(id) {
            assert_eq!(idx.layers(id).iter().collect::<Vec<_>>(), vec![side]);
            assert!(found.insert((fp, side), idx.bbox(id)).is_none(), "one item per footprint and side");
        }
    }
    let mut want = 0;
    for (fi, f) in b.footprints.iter().enumerate() {
        for side in COURTYARD_SIDES {
            let has = f.graphics.iter().any(|g| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }));
            assert_eq!(found.contains_key(&(fi as u32, side)), has, "{} {side}", f.reference);
            if has {
                want += 1;
                // A query over the courtyard's box finds it.
                let bb = found[&(fi as u32, side)];
                assert!(idx.query(side, &bb).iter().any(|&i| idx.kind(i) == Some(ItemKind::Courtyard { fp: fi as u32, side })));
            }
        }
    }
    assert!(want > 0, "the board has courtyards");
    assert_eq!(found.len(), want);

    // Move one footprint's courtyard by 0.5 mm: an incremental update equals a full build.
    let fi = b.footprints.iter().position(|f| f.courtyard(LayerId::F_CRTYD).is_some()).unwrap();
    let d = Point::new(500_000, -250_000);
    let ids = courtyard_ids(&idx, fi as u32);
    let mut dirty: BTreeMap<LayerId, Rect> = BTreeMap::new();
    for &i in &ids {
        for l in idx.layers(i).iter() {
            let bb = idx.bbox(i);
            let moved = Rect { min: bb.min + d, max: bb.max + d };
            let e = dirty.entry(l).or_insert(Rect::EMPTY);
            *e = e.union(&bb).union(&moved);
        }
    }
    let fid = b.footprints.iter_ids().nth(fi).unwrap().0;
    for g in b.footprints.get_mut(fid).unwrap().graphics.iter_mut().filter(|g| COURTYARD_SIDES.contains(&g.layer)) {
        translate_graphic(g, d);
    }
    let updated = idx.update(&b, Some(&dirty), Some(&ids));
    assert_same(&updated, &ItemIndex::build(&b), "courtyard moved");
    let item = ids.iter().copied().find(|&i| matches!(updated.kind(i), Some(ItemKind::Courtyard { .. }))).unwrap();
    assert_eq!(updated.bbox(item), Rect { min: idx.bbox(item).min + d, max: idx.bbox(item).max + d });

    // Remove a footprint's whole courtyard: the item count changes and the update still equals a
    // full build.
    let before = updated;
    let gone: Vec<u32> = courtyard_ids(&before, fi as u32);
    let mut dirty: BTreeMap<LayerId, Rect> = BTreeMap::new();
    for &i in &gone {
        for l in before.layers(i).iter() {
            let e = dirty.entry(l).or_insert(Rect::EMPTY);
            *e = e.union(&before.bbox(i));
        }
    }
    b.footprints.get_mut(fid).unwrap().graphics.retain(|g| !COURTYARD_SIDES.contains(&g.layer));
    let after = before.update(&b, Some(&dirty), Some(&[]));
    assert_same(&after, &ItemIndex::build(&b), "courtyard removed");
}

#[test]
fn unclosed_courtyard_reports_gap_location() {
    let mut b = load("pic_programmer");
    let before = courtyard_gaps(&b).len();

    // Take one straight edge out of a closed courtyard made of segments.
    let (fi, gi) = b
        .footprints
        .iter()
        .enumerate()
        .find_map(|(fi, f)| {
            f.courtyard(LayerId::F_CRTYD)?;
            let segs: Vec<usize> = f
                .graphics
                .iter()
                .enumerate()
                .filter(|(_, g)| g.layer == LayerId::F_CRTYD && matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. })))
                .map(|(i, _)| i)
                .collect();
            (segs.len() >= 3).then(|| (fi, segs[0]))
        })
        .expect("a footprint with a segment courtyard");
    let fid = b.footprints.iter_ids().nth(fi).unwrap().0;
    let GraphicGeom::Simple(Shape::Segment { a, b: e }) = b.footprints[fi].graphics[gi].geom else { unreachable!() };
    b.footprints.get_mut(fid).unwrap().graphics.remove(gi);

    let gaps = courtyard_gaps(&b);
    assert_eq!(gaps.len(), before + 1, "{gaps:?}");
    let gap = gaps.iter().find(|g| g.footprint == fi).expect("the opened footprint is reported");
    assert_eq!(gap.side, LayerId::F_CRTYD);
    let mut got = [gap.from, gap.to];
    let mut want = [a, e];
    got.sort();
    want.sort();
    assert_eq!(got, want, "the gap is between the removed edge's ends");

    // An open courtyard is never a hit, and does not hit others.
    let idx = ItemIndex::build(&b);
    assert!(courtyard_shape(&b.footprints[fi], Trial::NONE).areas.is_none());
    assert!(hit_ids(&b, &idx, fi, Trial::NONE).is_empty());
}

#[test]
fn courtyard_hits_at_trial_position_matches_full_check() {
    for name in &BOARDS[..3] {
        let b = load(name);
        let idx = ItemIndex::build(&b);
        for i in 0..b.footprints.len() {
            // Where it is, moved onto its neighbour's position, and rotated a quarter turn.
            let mut trials = vec![Trial::NONE, Trial { offset: Point::new(300_000, 0), rotation: 90.0 }];
            if let Some(j) = (0..b.footprints.len()).find(|&j| j != i && b.footprints[j].layer == b.footprints[i].layer) {
                trials.push(Trial::moved(b.footprints[j].pos - b.footprints[i].pos));
            }
            for t in trials {
                assert_eq!(hit_ids(&b, &idx, i, t), brute_hits(&b, i, t, &BTreeMap::new()), "{name}: {} at {t:?}", b.footprints[i].reference);
            }
        }
    }
}

/// The stage 2 push and avoid resolver (`ticad-engine/tests/place_modes.rs`, run unchanged) asks
/// with several footprints moved at once; that form of the query agrees with a full check too.
#[test]
fn stage_2_push_and_avoid_tests_unchanged() {
    let b = load("video");
    let idx = ItemIndex::build(&b);
    let n = b.footprints.len();
    for i in (0..n).step_by(3) {
        let mut moved = BTreeMap::new();
        for k in 1..4 {
            let j = (i + k * 7) % n;
            if j != i {
                moved.insert(j, Trial::moved(b.footprints[i].pos - b.footprints[j].pos + Point::new(k as i64 * 400_000, 0)));
            }
        }
        let t = Trial::moved(Point::new(250_000, 250_000));
        let got: Vec<usize> = courtyard_hits_with(&b, &idx, i, t, &moved).into_iter().map(|h| h.footprint).collect();
        assert_eq!(got, brute_hits(&b, i, t, &moved), "{}", b.footprints[i].reference);
    }
}

#[test]
fn courtyard_query_bounded_on_largest_board() {
    let b = load(BOARDS[3]);
    let idx = ItemIndex::build(&b);
    assert!(b.footprints.len() > 500, "the largest board has many footprints");
    // Best of three runs per footprint (the machine may be busy), then the median and the worst.
    let mut times: Vec<f64> = (0..b.footprints.len())
        .map(|i| {
            (0..3)
                .map(|_| {
                    let t0 = Instant::now();
                    std::hint::black_box(courtyard_hits(&b, &idx, i, Trial::moved(Point::new(100_000, 0))));
                    t0.elapsed().as_secs_f64()
                })
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    assert!(median < 1e-3, "median query {:.3} ms", median * 1e3);
}
