//! An index rebuilt from the previous one (sharing its zone fills) must answer exactly like a
//! fresh build, and must stop sharing when the fills change.
use ticad_geom::CopperIndex;
use ticad_model::{LayerId, Point, Rect, Track, TrackGeom};

fn same(a: &CopperIndex, b: &CopperIndex, board: &ticad_model::Board) {
    assert_eq!(a.items.len(), b.items.len());
    for (x, y) in a.items.iter().zip(&b.items) {
        assert_eq!((x.item, x.net, x.layers, x.bbox, x.hole_only, x.fill.is_some()), (y.item, y.net, y.layers, y.bbox, y.hole_only, y.fill.is_some()));
    }
    // Same answers to spatial queries over a spread of windows on every copper layer.
    let bb = board.bbox();
    let mut seed = 12345u64;
    for _ in 0..300 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let fx = (seed >> 33) as f64 / (1u64 << 31) as f64;
        let fy = (seed >> 13 & 0xfffff) as f64 / (1u64 << 20) as f64;
        let c = Point::new(bb.min.x + ((bb.max.x - bb.min.x) as f64 * fx) as i64, bb.min.y + ((bb.max.y - bb.min.y) as f64 * fy) as i64);
        let r = Rect::from_points(c, c).inflate(300_000 + (seed % 3_000_000) as i64);
        for l in board.copper_stack() {
            let (mut qa, mut qb) = (Vec::new(), Vec::new());
            a.query(l, &r, &mut qa);
            b.query(l, &r, &mut qb);
            qa.sort_unstable();
            qb.sort_unstable();
            assert_eq!(qa, qb);
            let p = ticad_geom::P::from(c);
            assert_eq!(a.fills_containing(l, p), b.fills_containing(l, p));
        }
    }
}

#[test]
fn rebuild_matches_fresh_build() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/boards");
    for name in ["pic_programmer", "interf_u", "video"] {
        let (mut b, _) = ticad_model::load(format!("{root}/{name}/{name}.kicad_pcb")).unwrap();
        let first = CopperIndex::build(&b);

        // Ordinary edits: add a track, remove one, move a footprint's pads. Fills are shared.
        let p = b.footprints[0].pads[0].pos;
        b.tracks.push(Track { geom: TrackGeom::Segment { a: p, b: Point::new(p.x + 2_000_000, p.y) }, width: 250_000, layer: LayerId::F_CU, net: b.footprints[0].pads[0].net, locked: false, uuid: String::new() });
        let id = b.tracks.iter_ids().nth(b.tracks.len() / 2).unwrap().0;
        b.tracks.remove(id);
        for pad in &mut b.footprints[1].pads {
            pad.pos = Point::new(pad.pos.x + 500_000, pad.pos.y);
        }
        let re = first.rebuild(&b);
        assert!(re.shares_fills_with(&first), "{name}: fills should be shared after a track edit");
        same(&re, &CopperIndex::build(&b), &b);

        // A changed fill must not be shared.
        let zid = b.zones.iter_ids().find(|(_, z)| z.keepout.is_none() && !z.fills.is_empty()).map(|(id, _)| id);
        if let Some(zid) = zid {
            std::sync::Arc::make_mut(&mut b.zones.get_mut(zid).unwrap().fills)[0].1[0].x += 10_000;
            let re2 = re.rebuild(&b);
            assert!(!re2.shares_fills_with(&re), "{name}: changed fills must be rebuilt");
            same(&re2, &CopperIndex::build(&b), &b);
        }
    }
}
