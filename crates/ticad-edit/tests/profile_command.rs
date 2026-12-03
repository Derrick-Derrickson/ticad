//! T1.079: `rules.load_profile FILE` loads a capability profile into the board's design rules as
//! one undoable commit, and DRC enforces the limits it sets (REQ_RUL_023).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::{commands, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;

const PROFILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/profiles/generic-class2.toml");

const USER_RULE: &str = "(rule \"my-clearance\" (constraint clearance (min 0.3mm)))\n";

/// Two tracks 0.05 mm apart (under the 0.127 mm profile space), a 0.1 mm track (under the 0.127 mm
/// profile width), a via with a 0.05 mm annular ring, and a via with a 0.1 mm drill.
const BAD_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A") (net 2 "B")
  (segment (start 0 0) (end 10 0) (width 0.1) (layer "F.Cu") (net 1) (uuid "t1"))
  (segment (start 0 0.2) (end 10 0.2) (width 0.2) (layer "F.Cu") (net 2) (uuid "t2"))
  (via (at 20 0) (size 0.4) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))
  (via (at 30 0) (size 0.6) (drill 0.1) (layers "F.Cu" "B.Cu") (net 2) (uuid "v2")))
"#;

/// Items that meet the board's default limits (0.2 mm clearance, 0.3 mm drill, 0.1 mm ring): two
/// 0.25 mm tracks 0.25 mm apart and a via with a 0.3 mm drill and a 0.15 mm ring.
const MEETS_DEFAULTS: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A") (net 2 "B")
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "t1"))
  (segment (start 0 0.5) (end 10 0.5) (width 0.25) (layer "F.Cu") (net 2) (uuid "t2"))
  (via (at 20 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1")))
"#;

/// The same items, each meeting the profile: 0.2 mm tracks 0.15 mm apart, a via with a 0.15 mm ring
/// and a 0.3 mm drill.
const GOOD_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A") (net 2 "B")
  (segment (start 0 0) (end 10 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "t1"))
  (segment (start 0 0.35) (end 10 0.35) (width 0.2) (layer "F.Cu") (net 2) (uuid "t2"))
  (via (at 20 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1")))
"#;

fn registry() -> Arc<Registry> {
    Arc::new(commands::registry())
}

/// A scratch directory, removed when the guard drops (also on panic).
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

/// A scratch directory with the board file (and an optional sibling `.kicad_dru`), opened. The
/// guard keeps the directory until the test ends.
fn open(tag: &str, board: &str, dru: Option<&str>) -> (Engine, Scratch) {
    let dir = Scratch(std::env::temp_dir().join(format!("ticad-profile-{}-{tag}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.join("p.kicad_pcb");
    std::fs::write(&path, board).unwrap();
    if let Some(d) = dru {
        std::fs::write(dir.join("p.kicad_dru"), d).unwrap();
    }
    let mut e = Engine::new();
    e.set_dispatch(registry());
    e.open(&path).unwrap();
    (e, dir)
}

/// A profile file in `dir` with `name` and the given limits.
fn profile_file(dir: &Path, name: &str, track: &str) -> PathBuf {
    let p = dir.join(format!("{name}.toml"));
    std::fs::write(&p, format!("name = \"{name}\"\n[limits]\nmin_track = \"{track}\"\n")).unwrap();
    p
}

fn load(e: &mut Engine, file: &Path) -> (String, bool) {
    let r = e.invoke("rules.load_profile", Params::new().text("file", &file.display().to_string()));
    (r.text, r.is_error)
}

/// The kinds of the DRC violations on the board, each once.
fn kinds(e: &mut Engine) -> Vec<String> {
    let mut k: Vec<String> = e.drc_keys(false).unwrap().iter().map(|k| k.split('|').next().unwrap_or("").to_owned()).collect();
    k.sort();
    k.dedup();
    k
}

fn profile_rules(text: &str) -> usize {
    text.matches("\"profile:generic-class2:").count()
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_loaded_profile_limits_are_enforced_by_drc() {
    // A board that meets every default limit, loaded with a stricter profile it breaks.
    let (mut e, dir) = open("strict", MEETS_DEFAULTS, None);
    let strict = dir.join("strict.toml");
    std::fs::write(
        &strict,
        "name = \"strict\"\n[limits]\nmin_track = \"0.3mm\"\nmin_space = \"0.3mm\"\nmin_drill = \"0.4mm\"\nmin_annular_ring = \"0.2mm\"\n",
    )
    .unwrap();
    let kinds_checked = ["track_width", "clearance", "drill_out_of_range", "annular_width"];
    let before = kinds(&mut e);
    for not in kinds_checked {
        assert!(!before.iter().any(|x| x == not), "{not} reported before the profile is loaded: {before:?}");
    }
    let (text, err) = load(&mut e, &strict);
    assert!(!err, "{text}");

    // Track width, space (clearance), drill and annular ring limits are each broken and reported
    // only because of the profile.
    let k = kinds(&mut e);
    for want in kinds_checked {
        assert!(k.iter().any(|x| x == want), "{want} not reported after the load: {k:?}");
    }

    // The generic profile loads on the bad board and its track limit is enforced.
    let (mut b, _dir) = open("bad", BAD_BOARD, None);
    let (text, err) = load(&mut b, &PathBuf::from(PROFILE));
    assert!(!err, "{text}");
    assert!(text.contains("generic-class2"), "{text}");
    let k = kinds(&mut b);
    assert!(k.iter().any(|x| x == "track_width"), "{k:?}");
    assert!(k.iter().any(|x| x == "aspect_ratio"), "{k:?}");
    // Mask web is loaded as a rule, but DRC does not check it yet.
    assert!(!k.iter().any(|x| x == "mask_web"), "{k:?}");

    // A board that meets every limit passes.
    let (mut g, _dir) = open("good", GOOD_BOARD, None);
    assert!(!load(&mut g, &PathBuf::from(PROFILE)).1);
    let k = kinds(&mut g);
    for not in kinds_checked {
        assert!(!k.iter().any(|x| x == not), "{not} reported on a board that meets the profile: {k:?}");
    }
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_profile_load_is_one_undoable_commit_and_twice_is_one_copy() {
    let (mut e, _dir) = open("twice", BAD_BOARD, Some(USER_RULE));
    let before = e.board().unwrap().custom_rules.clone();
    assert_eq!(before, USER_RULE, "the sibling .kicad_dru is the board's own rules");
    let profile = PathBuf::from(PROFILE);

    let rev0 = e.s().unwrap().rev();
    assert!(!load(&mut e, &profile).1);
    let once = e.board().unwrap().custom_rules.clone();
    assert_eq!(profile_rules(&once), 6, "one rule per limit");
    assert!(once.starts_with(USER_RULE), "the user's own rule is kept first");
    let rev1 = e.s().unwrap().rev();
    assert_eq!(rev1, rev0 + 1, "the load is one commit");

    // Loading the same profile again adds nothing: the rule text holds one copy of each rule.
    let (msg, err) = load(&mut e, &profile);
    assert!(!err, "{msg}");
    assert!(msg.contains("already loaded"), "{msg}");
    assert_eq!(e.board().unwrap().custom_rules, once);
    assert_eq!(e.s().unwrap().rev(), rev1, "a reload that changes nothing is not a commit");

    // One undo removes the whole load and leaves the user's rules as they were.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().custom_rules, before);
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_second_profile_sits_beside_the_first() {
    let (mut e, dir) = open("beside", GOOD_BOARD, None);
    let first = PathBuf::from(PROFILE);
    let other = profile_file(&dir, "shop-limits", "0.25mm");
    assert!(!load(&mut e, &first).1);
    let both = e.board().unwrap().custom_rules.clone();
    assert!(!load(&mut e, &other).1);
    let with_other = e.board().unwrap().custom_rules.clone();
    assert_eq!(profile_rules(&with_other), 6);
    assert_eq!(with_other.matches("\"profile:shop-limits:").count(), 1);

    // Reloading the first replaces only its own rules. They move after the second profile's, so
    // the text changes and this load is its own commit; one undo takes it back.
    assert!(!load(&mut e, &first).1);
    assert_eq!(profile_rules(&e.board().unwrap().custom_rules), 6);
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().custom_rules, with_other, "undo takes back only the reload");
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().custom_rules, both, "and the next undo takes back the second load");
}

#[test]
fn rules_load_profile_reports_a_bad_file_without_a_commit() {
    let (mut e, dir) = open("bad-file", GOOD_BOARD, None);
    let rev = e.s().unwrap().rev();
    let bad = dir.join("bad.toml");
    std::fs::write(&bad, "name = \"x\"\n[limits]\nmin_trak = \"0.1mm\"\n").unwrap();
    let (msg, err) = load(&mut e, &bad);
    assert!(err, "{msg}");
    assert_eq!(e.s().unwrap().rev(), rev);
}
