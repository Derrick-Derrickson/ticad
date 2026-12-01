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

/// The files of one test, in a directory that is removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_group_save_{}_{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A corpus test that found no corpus board (or no pcbnew): fails, unless `TICAD_NO_CORPUS=1`
/// is set, in which case the skip is printed. A test never passes silently without its input.
fn skip_or_fail(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

fn open_at(path: &Path) -> Session {
    Session::open(path).unwrap()
}

// req: REQ_BRD_160
#[test]
fn groups_survive_edit_save_reload() {
    let dir = Scratch::new("survive");
    let src = dir.file("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let mut s = open_at(&src);
    assert_eq!(s.board.groups.len(), 1);
    assert_eq!(s.board.groups[0].members, vec!["x1", "x2"]);

    // Unchanged: the group node is written back as loaded.
    let out = dir.file("unchanged.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(r#"(group "old""#), "{text}");

    // Changed: a new group is added, saved, and read back with the old one.
    s.board.add_group(Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] }).unwrap();
    let out2 = dir.file("changed.kicad_pcb");
    s.save(Some(&out2)).unwrap();
    let back = open_at(&out2);
    assert_eq!(back.board.groups.len(), 2);
    assert_eq!(back.board.groups[0], Group { name: "old".into(), uuid: "g-old".into(), members: vec!["x1".into(), "x2".into()] });
    assert_eq!(back.board.groups[1], Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] });
}

/// Corpus board with a group in KiCad 8 `(uuid ..)` form: edit one group, save, reload.
// req: REQ_BRD_160
#[test]
fn corpus_group_edit_save_reload_keeps_uuid_form() {
    let dir = Scratch::new("corpus_edit");
    let rel = "corpus/boards/stickhub/StickHub.kicad_pcb";
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some(src) = [root.join("../..").join(rel), root.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()) else {
        skip_or_fail("corpus_group_edit_save_reload_keeps_uuid_form", "corpus board not available");
        return;
    };
    let work = dir.file("stickhub.kicad_pcb");
    // A copy of a corpus board keeps the corpus file's read-only mode, so a copy left by an earlier run is removed first.
    let _ = std::fs::remove_file(&work);
    std::fs::copy(&src, &work).unwrap();
    let mut s = open_at(&work);
    let before = s.board.groups.clone();
    assert!(!before.is_empty());
    let text0 = std::fs::read_to_string(&work).unwrap();
    assert!(text0.contains("(group \"\"\n\t\t(uuid \""), "corpus group form changed");

    // Edit the first group: drop its last member.
    let mut members = before[0].members.clone();
    let dropped = members.pop().expect("group has members");
    s.board.set_group_members(0, members.clone()).unwrap();
    let out = dir.file("stickhub-edited.kicad_pcb");
    s.save(Some(&out)).unwrap();

    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(&format!("(uuid \"{}\")", before[0].uuid)), "edited group must keep KiCad's uuid token");
    assert!(!text.contains(&format!("(id \"{}\")", before[0].uuid)));
    let back = open_at(&out);
    assert_eq!(back.board.groups.len(), before.len());
    assert_eq!(back.board.groups[0].members, members);
    assert!(!back.board.groups[0].members.contains(&dropped));
    assert!(back.board.groups.iter().skip(1).eq(before.iter().skip(1)));
    assert_eq!(back.board.check_groups(), Ok(()));
}
