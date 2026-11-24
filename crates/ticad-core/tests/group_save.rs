//! T1.044: groups survive a session save and reload, and unchanged groups keep their text.
use std::path::Path;
use ticad_core::*;
use ticad_model::group::Group;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (group "old" (id "g-old") (members "x1" "x2"))
)
"#;

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ticad_group_save");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn open_at(path: &Path) -> Session {
    Session::open(path).unwrap()
}

// req: REQ_BRD_160
#[test]
fn groups_survive_edit_save_reload() {
    let src = tmp("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = open_at(&src);
    assert_eq!(s.board.groups.len(), 1);
    assert_eq!(s.board.groups[0].members, vec!["x1", "x2"]);

    // Unchanged: the group node is written back as loaded.
    let out = tmp("unchanged.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(r#"(group "old""#), "{text}");

    // Changed: a new group is added, saved, and read back with the old one.
    s.board.add_group(Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] }).unwrap();
    let out2 = tmp("changed.kicad_pcb");
    s.save(Some(&out2)).unwrap();
    let back = open_at(&out2);
    assert_eq!(back.board.groups.len(), 2);
    assert_eq!(back.board.groups[0], Group { name: "old".into(), uuid: "g-old".into(), members: vec!["x1".into(), "x2".into()] });
    assert_eq!(back.board.groups[1], Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] });
}
