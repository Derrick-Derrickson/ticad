//! ARCH_CORE_008: moving one footprint through the op path copies only the chunk that holds it.
//! Runs on the generated reference board (`ticad bench refboard`), not a synthetic one.
//!
//! This file is its own test binary with a single test, so the counting allocator sees only the
//! move: nothing else runs on another thread while it counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ticad_agent::refboard::{write, RefSpec};
use ticad_core::ops::{apply, Op};
use ticad_model::Point;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

fn note(size: usize) {
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            let _ = BYTES.try_with(|b| b.set(b.get() + size));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note(l.size());
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        unsafe { System.realloc(p, l, new_size) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Bytes the closure allocates on this thread.
fn allocated_by<T>(f: impl FnOnce() -> T) -> (T, usize) {
    BYTES.with(|b| b.set(0));
    COUNTING.with(|c| c.set(true));
    let out = f();
    COUNTING.with(|c| c.set(false));
    (out, BYTES.with(|b| b.get()))
}

#[test]
fn move_one_footprint_copies_few_chunks() {
    let spec = RefSpec { components: 1000, tracks: 2000, layers: 8, seed: 5 };
    let dir = std::env::temp_dir().join(format!("ticad-move-footprint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Removed when the test ends, also when it panics.
    struct RemoveDir<'a>(&'a std::path::Path);
    impl Drop for RemoveDir<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0);
        }
    }
    let _guard = RemoveDir(&dir);
    let path = dir.join("ref.kicad_pcb");
    write(&spec, &path).unwrap();
    let (a, _) = ticad_model::load(&path).unwrap();
    assert_eq!(a.footprints.len(), spec.components);

    let target = 700;
    let reference = a.footprints[target].reference.clone();
    let before = a.footprints[target].pos;
    let op = Op::PlaceFootprint { reference: reference.clone(), pos: Point { x: before.x + 1_000_000, y: before.y }, angle: a.footprints[target].angle };

    let mut b = a.clone();
    let (res, bytes) = allocated_by(|| apply(&mut b, op));
    res.expect("the move applies");

    // Only the chunk holding the footprint (and the spine) is not shared with the previous version.
    let chunks = b.footprints.chunk_count();
    assert_eq!(chunks - b.footprints.shared_chunks(&a.footprints), 1, "{chunks} chunks");
    // The bytes the move allocated (the copied chunk deep-cloned: every footprint in it with its pads,
    // graphics and strings, plus the spine) stay under 64 kB.
    eprintln!("move of one footprint allocated {bytes} bytes");
    assert!(bytes < 64 * 1024, "the move allocated {bytes} bytes");
    assert!(bytes > 0, "the move was measured");

    let id = b.footprints.by_key(&reference).expect("still indexed");
    assert_eq!(b.footprints[id].pos.x, before.x + 1_000_000);
    assert_eq!(a.footprints[target].pos, before, "the previous version is unchanged");
    // Zone fills of the unchanged zones stay shared.
    if !a.zones.is_empty() {
        assert!(std::sync::Arc::ptr_eq(&a.zones[0].fills, &b.zones[0].fills));
    }
}
