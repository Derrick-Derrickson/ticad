//! T3.012: the `route.break` command (REQ_RTE_083).

use std::path::{Path, PathBuf};

use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::TrackGeom;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn route_break_splits_one_track_in_one_undoable_step() {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let Some(src) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()) else {
        eprintln!("corpus board not available, skipping");
        return;
    };
    let dir = Dir(std::env::temp_dir().join(format!("ticad-route-break-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let dst = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let reg = registry();

    let b = e.board().unwrap();
    let n = b.tracks.len();
    let t = b
        .tracks
        .iter()
        .find(|t| matches!(t.geom, TrackGeom::Segment { a, b } if (a.x - b.x).abs() + (a.y - b.y).abs() > 2_000_000))
        .unwrap()
        .clone();
    let (s, end) = t.endpoints();

    // At a point: snapped onto the track.
    let x = (s.x + end.x) as f64 / 2e6 + 0.2;
    let y = (s.y + end.y) as f64 / 2e6;
    let p = Params::new().text("track", &t.uuid).text("x", &x.to_string()).text("y", &y.to_string());
    let r = reg.invoke(&mut e, "route.break", p);
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with(&format!("broke track {} at ", t.uuid)), "{}", r.text);
    let b = e.board().unwrap();
    assert_eq!(b.tracks.len(), n + 1);
    let first = b.tracks.iter().find(|x| x.uuid == t.uuid).unwrap();
    assert_eq!(first.endpoints().0, s);
    let joint = first.endpoints().1;
    assert!(b.tracks.iter().any(|x| x.uuid != t.uuid && x.endpoints() == (joint, end)));

    // One undo step restores the original.
    e.undo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.tracks.len(), n);
    assert_eq!(b.tracks.iter().find(|x| x.uuid == t.uuid).unwrap(), &t);

    // With no point it breaks at the middle; at an end, or an unknown track, it is refused.
    let r = reg.invoke(&mut e, "route.break", Params::new().text("track", &t.uuid));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.board().unwrap().tracks.len(), n + 1);
    let at_end = Params::new().text("track", &t.uuid).text("x", &(s.x as f64 / 1e6).to_string()).text("y", &(s.y as f64 / 1e6).to_string());
    let r = reg.invoke(&mut e, "route.break", at_end);
    assert!(r.is_error && r.text.contains("at an end of the track"), "{}", r.text);
    let r = reg.invoke(&mut e, "route.break", Params::new().text("track", "no-such-uuid"));
    assert!(r.is_error && r.text.contains("no track has UUID"), "{}", r.text);
    let r = reg.invoke(&mut e, "route.break", Params::new().text("track", &t.uuid).text("x", "1"));
    assert!(r.is_error && r.text.contains("both x and y"), "{}", r.text);
}
