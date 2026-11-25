//! `check.integrity` and `check.repair` through the command registry (T1.100). The board is a
//! small temporary file, never a corpus board, and its directory is removed by a drop guard.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::{check, history};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::netgroup::{Member, NetGroup};
use ticad_model::*;

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (39 "F.Fab" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2"))))
"#;

/// A directory under the temp dir, removed when the guard drops.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn engine(name: &str) -> (Engine, TempDir) {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-check-integrity-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path: PathBuf = dir.0.join("t.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut r = ticad_edit::Registry::new();
    check::register(&mut r).unwrap();
    history::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(r));
    e.open(Path::new(&path)).unwrap();
    // A track on a layer the board does not define, and a group naming a net that is not there.
    let mut faulty = e.board().unwrap().clone();
    faulty.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(5.0, 0.0) },
        width: 250_000,
        layer: LayerId::from_name("F.Mask").unwrap(),
        net: NetId(1),
        locked: false,
        uuid: "trk-mask".into(),
    });
    faulty.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("N1".into()), Member::Net("GONE".into())] });
    e.s_mut().unwrap().replace_board(faulty);
    (e, dir)
}

fn layer(name: &str) -> Params {
    Params::new().text("layer", name)
}

// req: REQ_UI_188
#[test]
fn check_integrity_and_repair_through_the_registry() {
    let (mut e, _dir) = engine("registry");

    // The list numbers every finding, and check.repair with no layer refuses to guess one.
    let list = e.invoke("check.integrity", Params::new());
    assert!(!list.is_error, "{}", list.text);
    assert!(list.text.contains("1. ItemLayerMissing trk-mask"), "{}", list.text);
    assert!(list.text.contains("2. GroupMemberMissing BUS"), "{}", list.text);
    let refused = e.invoke("check.repair", Params::new());
    assert!(refused.is_error && refused.text.contains("layer=<name>"), "{}", refused.text);
    assert_eq!(e.invoke("check.integrity", Params::new()).text, list.text, "a refused repair changes nothing");

    // An unknown layer is named in the error and changes nothing.
    let bad = e.invoke("check.repair", layer("Nope.Cu"));
    assert!(bad.is_error && bad.text.contains("Nope.Cu is not on the board"), "{}", bad.text);
    assert_eq!(e.invoke("check.integrity", Params::new()).text, list.text);

    // A picked finding that does not exist is an error too.
    let no_such = e.invoke("check.repair", Params::new().text("findings", "9").text("layer", "F.Cu"));
    assert!(no_such.is_error && no_such.text.contains("no such finding"), "{}", no_such.text);

    // A repair with a layer: every change is in the reply, and it is one named commit.
    let rep = e.invoke("check.repair", layer("F.Cu"));
    assert!(!rep.is_error, "{}", rep.text);
    assert!(rep.text.contains("moved track trk-mask from F.Mask to F.Cu"), "{}", rep.text);
    assert!(rep.text.contains("removed a missing member from group BUS: net `GONE` is not on the board"), "{}", rep.text);
    assert!(rep.text.contains("2 change(s) made as one commit"), "{}", rep.text);
    // The entry is titled with the command and its tl line.
    let last = e.s_mut().unwrap().history().last().map(String::from).unwrap_or_default();
    assert!(last.contains("check.repair"), "{last}");
    assert_eq!(e.invoke("check.integrity", Params::new()).text, "no integrity findings\n");

    // One undo brings every finding back.
    assert_eq!(e.invoke("undo", Params::new()).text, "undone");
    assert_eq!(e.invoke("check.integrity", Params::new()).text, list.text);
}

#[test]
fn check_repair_with_only_non_layer_findings_needs_no_layer() {
    let (mut e, _dir) = engine("no-layer");
    // Fix the layer fault first so the group finding alone is left.
    assert!(!e.invoke("check.repair", Params::new().text("findings", "1").text("layer", "F.Cu")).is_error);
    let rep = e.invoke("check.repair", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(rep.text.contains("removed a missing member from group BUS"), "{}", rep.text);
    assert_eq!(e.invoke("check.integrity", Params::new()).text, "no integrity findings\n");
}
