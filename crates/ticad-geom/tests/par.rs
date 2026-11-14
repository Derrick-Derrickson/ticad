//! Deterministic parallel helpers: same tasks at any thread count, results in task order,
//! prompt cancellation.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use ticad_geom::par::{pair_owner, par_items, par_reduce, par_tiles, tile_list, Cancelled, NoCtx, TaskCtx};
use ticad_model::{Point, Rect};

fn pool(n: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap()
}

#[test]
fn par_tiles_same_tasks_at_any_thread_count() {
    let region = Rect { min: Point::new(-5_000_000, 1_000_000), max: Point::new(97_000_000, 61_000_000) };
    let tile = 10_000_000;
    let reference = tile_list(region, tile);
    assert!(reference.len() > 20);
    for n in [1, 2, 8] {
        let got = pool(n).install(|| par_tiles(region, tile, &NoCtx, |i, t, _| (i, t)).unwrap());
        let tiles: Vec<Rect> = got.iter().map(|g| g.1).collect();
        assert_eq!(tiles, reference, "{n} threads");
        assert!(got.iter().enumerate().all(|(k, g)| g.0 == k));
    }
    // Tiles are disjoint and cover the region exactly.
    let area: i128 = reference.iter().map(|t| (t.max.x - t.min.x + 1) as i128 * (t.max.y - t.min.y + 1) as i128).sum();
    assert_eq!(area, (region.max.x - region.min.x + 1) as i128 * (region.max.y - region.min.y + 1) as i128);
}

#[test]
fn par_results_in_task_order() {
    let items: Vec<u64> = (0..16).collect();
    let r = pool(8).install(|| {
        par_items(&items, &NoCtx, |i, v, _| {
            // Later tasks finish first.
            std::thread::sleep(Duration::from_millis((16 - i as u64) * 4));
            *v * 10
        })
        .unwrap()
    });
    assert_eq!(r, (0..16).map(|v| v * 10).collect::<Vec<_>>());
    let folded = pool(8).install(|| {
        par_reduce(&items, &NoCtx, |_, v, _| format!("{v},"), String::new(), |a, s| a + &s).unwrap()
    });
    assert_eq!(folded, (0..16).map(|v| format!("{v},")).collect::<String>());
    // The lower-numbered item owns a cross-tile pair, whichever way round it is asked.
    assert_eq!(pair_owner(3, 7, 9, 2), 7);
    assert_eq!(pair_owner(9, 2, 3, 7), 7);
}

struct Stop(AtomicBool);
impl TaskCtx for Stop {
    fn cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[test]
fn par_cancel_stops_within_one_task() {
    let items: Vec<u32> = (0..1000).collect();
    let ctx = Stop(AtomicBool::new(false));
    let ran = AtomicUsize::new(0);
    let r = pool(1).install(|| {
        par_items(&items, &ctx, |i, _, _| {
            ran.fetch_add(1, Ordering::SeqCst);
            if i == 5 {
                ctx.0.store(true, Ordering::SeqCst);
            }
        })
    });
    assert_eq!(r, Err(Cancelled));
    // The task that raised the flag finishes; nothing after it starts.
    assert_eq!(ran.load(Ordering::SeqCst), 6);
}
