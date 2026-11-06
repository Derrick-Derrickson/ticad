use std::path::Path;
use ticad_model::*;
use ticad_route::*;
use ticad_geom::ItemRef;

#[test]
fn route_unrouted_net_on_mixer() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let mut s = ticad_core::Session::open(&p).unwrap();
    let idx = s.index();
    let rn = ticad_conn::ratsnest(&s.board);
    assert!(!rn.is_empty());
    // A straight shot across the whole board must hit something.
    let e = &rn[0];
    let ItemRef::Pad { fp, pad } = e.a_item else { return };
    let spec = format!("{}.{}", s.board.footprints[fp as usize].reference, s.board.footprints[fp as usize].pads[pad as usize].number);
    let mut r = Route::begin(&s.board, &idx, Start::Pad(&spec), None, None).unwrap();
    let far = Point::new(r.head.x + 80_000_000, r.head.y);
    match r.to(&s.board, &idx, far) {
        Outcome::Rejected { blocker, furthest } => {
            assert!(furthest.x >= r.head.x);
            println!("blocked by {} (req {} act {}), furthest {}", blocker.what, blocker.required, blocker.actual, furthest);
        }
        o => panic!("expected rejection, got {o:?}"),
    }
    let _ = &mut s;
}
