//! T1.117: jumper pad groups are KiCad's own `jumper_pad_groups` token. They load from a board,
//! save back as that token, and `duplicate_pad_numbers_are_jumpers yes` gives one group per
//! repeated pad number.

use std::path::{Path, PathBuf};

use ticad_core::*;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "test") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "L:J" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "v" (at 0 1) (layer "F.Fab"))
    (duplicate_pad_numbers_are_jumpers no)
    (jumper_pad_groups ("1" "2"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113")))
)
"#;

/// The same footprint with the duplicate-number flag set and no explicit groups: pads 3 and 3 share
/// a number and so form one implicit group.
const DUPLICATES: &str = r#"(kicad_pcb (version 20260206) (generator "test") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "L:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (duplicate_pad_numbers_are_jumpers yes)
    (pad "3" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "3" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113"))
    (pad "4" smd rect (at 4 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111114")))
)
"#;

/// Removes its directory when dropped, so a failing test leaves nothing in /tmp.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad_jumper_save_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn groups_of(path: &Path) -> Vec<Vec<String>> {
    let (b, _) = ticad_model::load(path).unwrap();
    b.footprints[0].jumper_groups.clone()
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_jumper_pad_groups_load_and_save_as_kicad_token() {
    let tmp = TmpDir::new("token");
    let src = tmp.path("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    assert_eq!(groups_of(&src), vec![vec!["1".to_owned(), "2".to_owned()]]);

    // A save that changes nothing else keeps the group; a cleared group is removed from the file.
    let mut s = Session::open(&src).unwrap();
    let out = tmp.path("out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    // The writer breaks lines between tokens, so compare the tokens without the layout.
    let flat: String = text.split_whitespace().collect();
    assert!(flat.contains("(jumper_pad_groups(\"1\"\"2\"))"), "{text}");
    assert!(!text.contains("ticad:jumper_groups"), "{text}");
    assert_eq!(groups_of(&out), vec![vec!["1".to_owned(), "2".to_owned()]]);

    let mut s2 = Session::open(&out).unwrap();
    s2.board.footprints[0].jumper_groups = vec![vec!["1".to_owned(), "2".to_owned()], vec!["5".to_owned()]];
    let changed = tmp.path("changed.kicad_pcb");
    s2.save(Some(&changed)).unwrap();
    assert_eq!(groups_of(&changed), vec![vec!["1".to_owned(), "2".to_owned()], vec!["5".to_owned()]]);

    let mut s3 = Session::open(&changed).unwrap();
    s3.board.footprints[0].jumper_groups.clear();
    let cleared = tmp.path("cleared.kicad_pcb");
    s3.save(Some(&cleared)).unwrap();
    assert!(!std::fs::read_to_string(&cleared).unwrap().contains("jumper_pad_groups"));
    assert!(groups_of(&cleared).is_empty());
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_duplicate_pad_numbers_are_jumpers_when_flag_is_yes() {
    let tmp = TmpDir::new("dup");
    let src = tmp.path("dup.kicad_pcb");
    std::fs::write(&src, DUPLICATES).unwrap();
    assert_eq!(groups_of(&src), vec![vec!["3".to_owned()]]);
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_jumper_groups_survive_save_of_a_corpus_board_copy() {
    // The corpus board is only copied; the copy is saved and then removed.
    let tmp = TmpDir::new("corpus");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let src = tmp.path("ecc83-pp.kicad_pcb");
    std::fs::copy(&root, &src).unwrap();
    let mut s = Session::open(&src).unwrap();
    let fp = s.board.footprints.iter().position(|f| f.pads.len() >= 2).expect("a footprint with two pads");
    let numbers = [s.board.footprints[fp].pads[0].number.clone(), s.board.footprints[fp].pads[1].number.clone()];
    s.board.footprints[fp].jumper_groups = vec![numbers.to_vec()];
    let out = tmp.path("out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let (back, _) = ticad_model::load(&out).unwrap();
    assert_eq!(back.footprints[fp].jumper_groups, vec![numbers.to_vec()]);
    assert_eq!(back.footprints.iter().filter(|f| !f.jumper_groups.is_empty()).count(), 1);
}
