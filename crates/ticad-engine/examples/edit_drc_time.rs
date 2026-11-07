//! Wall time of `drc` after single edits (index rebuild included).
//! Usage: edit_drc_time BOARD [N]
use std::time::Instant;
use ticad_core::ops::Op;
use ticad_model::{LayerId, Point, Track, TrackGeom};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut e = ticad_engine::Engine::new();
    e.open(std::path::Path::new(&a[1])).unwrap();
    let t = Instant::now();
    e.drc(None, 0).unwrap();
    println!("first drc {:?}", t.elapsed());
    let mut times = Vec::new();
    for k in 0..n {
        let b = e.board().unwrap();
        let f = &b.footprints[(k * 7919) % b.footprints.len()];
        let p = f.pads[0].pos;
        let tr = Track { geom: TrackGeom::Segment { a: p, b: Point::new(p.x + 1_000_000, p.y) }, width: 200_000, layer: LayerId::F_CU, net: f.pads[0].net, locked: false, uuid: String::new() };
        e.apply(vec![Op::AddTrack(tr)]).unwrap();
        let t = Instant::now();
        let r = e.drc(None, 0).unwrap();
        times.push(t.elapsed());
        if k == 0 {
            println!("{}", r.lines().next().unwrap_or(""));
        }
    }
    times.sort();
    println!("drc after one edit: min {:?} median {:?}", times[0], times[times.len() / 2]);
}
