//! T1.161: net-tie and jumper pad groups are read from the footprint node, saved back with KiCad's
//! own tokens, and editable through the reflected `Net_Tie_Groups` and `Jumper_Groups` properties.
//! Every board is saved from a temporary copy; the corpus boards are only copied.

use std::path::{Path, PathBuf};

use ticad_core::Session;
use ticad_model::reflect::{Reflect, Value};

const NET_TIE_BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "test") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "L:NT" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "v" (at 0 1) (layer "F.Fab"))
    (net_tie_pad_groups "1, 2" "3,4,5")
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113"))
    (pad "3" smd rect (at 4 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111114"))
    (pad "4" smd rect (at 6 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111115"))
    (pad "5" smd rect (at 8 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111116")))
)
"#;

const JUMPER_BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "test") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "L:JU" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "v" (at 0 1) (layer "F.Fab"))
    (duplicate_pad_numbers_are_jumpers no)
    (jumper_pad_groups ("1" "2") ("3" "4"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113"))
    (pad "3" smd rect (at 4 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111114"))
    (pad "4" smd rect (at 6 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111115")))
)
"#;

/// The jumper token as the writer lays it out (KiCad's layout), for the same groups as `JUMPER_BOARD`.
const JUMPER_TOKEN: &str = "(jumper_pad_groups\n\t\t\t(\"1\" \"2\")\n\t\t\t(\"3\" \"4\")\n\t\t)";

/// Removes its directory when dropped, so a failing test leaves nothing in /tmp.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad_net_tie_{tag}_{}", std::process::id()));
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

/// The corpus board `rel` under `corpus/boards`, searched upwards from this crate so that a
/// worktree finds the main checkout's corpus. `TICAD_CORPUS` names the boards directory instead.
fn corpus_board(rel: &str) -> PathBuf {
    if let Some(root) = std::env::var_os("TICAD_CORPUS") {
        return PathBuf::from(root).join(rel);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join("corpus/boards").join(rel)).find(|p| p.exists()).unwrap_or_else(|| panic!("corpus board {rel} not found"))
}

fn groups_of(path: &Path) -> Vec<Vec<String>> {
    let (b, _) = ticad_model::load(path).unwrap();
    b.footprints[0].net_tie_groups.clone()
}

fn jumpers_of(path: &Path) -> Vec<Vec<String>> {
    let (b, _) = ticad_model::load(path).unwrap();
    b.footprints[0].jumper_groups.clone()
}

fn strs(groups: &[&[&str]]) -> Vec<Vec<String>> {
    groups.iter().map(|g| g.iter().map(|s| s.to_string()).collect()).collect()
}

/// Opens `src`, saves it unchanged to `out` and saves that copy again to `again`; returns both
/// byte strings. An unchanged save must not change the file.
fn save_twice(tmp: &TmpDir, src: &Path, out: &str, again: &str) -> (String, String) {
    let mut s = Session::open(src).unwrap();
    let first = tmp.path(out);
    s.save(Some(&first)).unwrap();
    let mut s2 = Session::open(&first).unwrap();
    let second = tmp.path(again);
    s2.save(Some(&second)).unwrap();
    (std::fs::read_to_string(&first).unwrap(), std::fs::read_to_string(&second).unwrap())
}

// req: REQ_LIB_023
#[test]
fn req_lib_023_net_tie_groups_round_trip() {
    let tmp = TmpDir::new("net_tie");
    let src = tmp.path("nt.kicad_pcb");
    std::fs::write(&src, NET_TIE_BOARD).unwrap();
    let want = strs(&[&["1", "2"], &["3", "4", "5"]]);
    assert_eq!(groups_of(&src), want);

    // The unchanged save keeps the groups and the file's own text, and a second save is identical.
    let (first, second) = save_twice(&tmp, &src, "nt_out.kicad_pcb", "nt_again.kicad_pcb");
    assert_eq!(first, second);
    assert!(first.contains("(net_tie_pad_groups \"1, 2\" \"3,4,5\")"), "{first}");
    assert_eq!(groups_of(&tmp.path("nt_out.kicad_pcb")), want);

    // A changed group list is written as KiCad's token, one string per group.
    let mut s = Session::open(&tmp.path("nt_out.kicad_pcb")).unwrap();
    s.board.footprints[0].net_tie_groups = strs(&[&["2", "5"]]);
    let changed = tmp.path("nt_changed.kicad_pcb");
    s.save(Some(&changed)).unwrap();
    assert_eq!(groups_of(&changed), strs(&[&["2", "5"]]));

    // Cleared groups leave no token behind.
    let mut s2 = Session::open(&changed).unwrap();
    s2.board.footprints[0].net_tie_groups.clear();
    let cleared = tmp.path("nt_cleared.kicad_pcb");
    s2.save(Some(&cleared)).unwrap();
    assert!(!std::fs::read_to_string(&cleared).unwrap().contains("net_tie_pad_groups"));
    assert!(groups_of(&cleared).is_empty());
}

// req: REQ_LIB_023
#[test]
fn req_lib_023_net_tie_groups_round_trip_corpus_copy() {
    let tmp = TmpDir::new("net_tie_corpus");
    let src = tmp.path("RoyalBlue54L-Feather.kicad_pcb");
    std::fs::copy(corpus_board("royalblue54L_feather/RoyalBlue54L-Feather.kicad_pcb"), &src).unwrap();
    let (b, _) = ticad_model::load(&src).unwrap();
    let fp = b.footprints.iter().position(|f| !f.net_tie_groups.is_empty()).expect("a footprint with net-tie groups");
    let want = b.footprints[fp].net_tie_groups.clone();

    // The writer's first save is the reference: an unchanged board saved again gives the same bytes.
    let (first, second) = save_twice(&tmp, &src, "out.kicad_pcb", "again.kicad_pcb");
    assert_eq!(first, second);
    let (back, _) = ticad_model::load(&tmp.path("out.kicad_pcb")).unwrap();
    assert_eq!(back.footprints[fp].net_tie_groups, want);
    // The token line of the original board must survive the save unchanged.
    let original = std::fs::read_to_string(&src).unwrap();
    let token = original.lines().map(str::trim).find(|l| l.starts_with("(net_tie_pad_groups")).expect("the board has a net-tie token");
    assert!(first.contains(token), "the saved file keeps the original net-tie token {token}");
}

// req: REQ_LIB_023
#[test]
fn req_lib_023_jumper_groups_round_trip() {
    let tmp = TmpDir::new("jumper");
    let src = tmp.path("ju.kicad_pcb");
    std::fs::write(&src, JUMPER_BOARD).unwrap();
    let want = strs(&[&["1", "2"], &["3", "4"]]);
    assert_eq!(jumpers_of(&src), want);

    let (first, second) = save_twice(&tmp, &src, "ju_out.kicad_pcb", "ju_again.kicad_pcb");
    assert_eq!(first, second);
    // The writer lays the token out as KiCad does, one group per line; the groups are unchanged.
    assert!(first.contains(JUMPER_TOKEN), "{first}");
    assert_eq!(jumpers_of(&tmp.path("ju_out.kicad_pcb")), want);

    let mut s = Session::open(&tmp.path("ju_out.kicad_pcb")).unwrap();
    s.board.footprints[0].jumper_groups.clear();
    let cleared = tmp.path("ju_cleared.kicad_pcb");
    s.save(Some(&cleared)).unwrap();
    assert!(!std::fs::read_to_string(&cleared).unwrap().contains("jumper_pad_groups"));
    assert!(jumpers_of(&cleared).is_empty());
}

// req: REQ_LIB_023
#[test]
fn net_tie_groups_editable_by_property() {
    let tmp = TmpDir::new("prop");
    let src = tmp.path("prop.kicad_pcb");
    std::fs::write(&src, NET_TIE_BOARD).unwrap();
    let mut s = Session::open(&src).unwrap();
    let fp = &mut s.board.footprints[0];

    // Read back as text: groups by `; `, pads by `, `.
    assert_eq!(fp.get("Net_Tie_Groups").unwrap(), Value::Str("1, 2; 3, 4, 5".to_owned()));
    assert_eq!(fp.get("Jumper_Groups").unwrap(), Value::Str(String::new()));

    // Set by property, with the same spelling tolerance as the file reader; an empty group is dropped.
    fp.set("Net_Tie_Groups", Value::Str("2,5; ; 1".to_owned())).unwrap();
    fp.set("Jumper_Groups", Value::Str("1, 2".to_owned())).unwrap();
    assert_eq!(fp.net_tie_groups, strs(&[&["2", "5"], &["1"]]));
    assert_eq!(fp.jumper_groups, strs(&[&["1", "2"]]));
    assert!(fp.set("Net_Tie_Groups", Value::Int(3)).is_err());

    let out = tmp.path("prop_out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    assert_eq!(groups_of(&out), strs(&[&["2", "5"], &["1"]]));
    assert_eq!(jumpers_of(&out), strs(&[&["1", "2"]]));
}
