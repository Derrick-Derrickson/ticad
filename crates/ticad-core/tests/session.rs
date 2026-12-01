use std::path::Path;
use ticad_core::*;
use ticad_model::*;

fn board(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name)
}

#[test]
fn unmodified_save_is_canonical() {
    let s = Session::open(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap();
    let src = std::fs::read_to_string(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap();
    assert_eq!(s.to_kicad_string(), ticad_sexpr::prettify(&src, ticad_sexpr::FormatMode::Normal));
}

/// A scratch directory, removed when the guard drops (also on panic).
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn edit_undo_redo_and_reload() {
    let mut s = Session::open(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap();
    let n0 = s.board.tracks.len();
    let net = s.board.tracks[0].net;
    let t = Track {
        geom: TrackGeom::Segment { a: Point::mm(100.0, 100.0), b: Point::mm(105.0, 100.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: String::new(),
    };
    let first = s.board.tracks[0].uuid.clone();
    s.apply(vec![Op::AddTrack(t), Op::RemoveTrack { uuid: first }]).unwrap();
    assert_eq!(s.board.tracks.len(), n0);
    s.checkpoint("a");
    let fp = s.board.footprints[0].reference.clone();
    let p0 = s.board.footprints[0].pads[0].pos;
    s.apply(vec![Op::PlaceFootprint { reference: fp.clone(), pos: Point::mm(50.0, 50.0), angle: 90.0 }]).unwrap();
    assert_ne!(s.board.footprints[0].pads[0].pos, p0);
    assert!(s.undo());
    assert_eq!(s.board.footprints[0].pads[0].pos, p0);
    assert!(s.redo());

    // Save and reload: edits survive.
    let dir = Scratch(std::env::temp_dir().join(format!("ticad_core_session_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let out = dir.0.join("edited.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let (b2, _) = ticad_model::load(&out).unwrap();
    assert_eq!(b2.tracks.len(), n0);
    let f2 = b2.footprint(&fp).unwrap();
    assert_eq!(f2.pos, Point::mm(50.0, 50.0));
    assert_eq!(f2.pads[0].pos, s.board.footprint(&fp).unwrap().pads[0].pos);
    assert!(b2.tracks.iter().any(|t| t.endpoints().0 == Point::mm(100.0, 100.0)));

    s.restore("a").unwrap();
    assert_eq!(s.board.footprint(&fp).unwrap().pads[0].pos, p0);
}
