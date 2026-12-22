//! Tests for library-qualified footprint identity (T3.087, groundwork for REQ_LIB_071).
use std::path::{Path, PathBuf};
use ticad_core::Session;
use ticad_lib::{identity_of, load_stamped, stamp_identity, LibError, LibId, Library, PrettyLibrary, RevisionSource};
use ticad_model::Footprint;

const FOOTPRINT: &str = include_str!("data/R_0603_1608Metric.kicad_mod");

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "test") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "Resistor_SMD:R_0603_1608Metric" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111112")))
  (footprint "Local" (layer "F.Cu") (uuid "31111111-1111-1111-1111-111111111111") (at 20 10)
    (property "Reference" "TP1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "tp" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "41111111-1111-1111-1111-111111111112")))
)
"#;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-lib-identity-{tag}-{}", std::process::id()));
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

fn lib_fp() -> Footprint {
    ticad_model::read::read_footprint_file(FOOTPRINT).unwrap().0
}

/// A `.pretty` directory holding the footprint `R_0603_1608Metric`.
fn make_pretty(base: &Path) -> PathBuf {
    let dir = base.join("Resistor_SMD.pretty");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("R_0603_1608Metric.kicad_mod"), FOOTPRINT).unwrap();
    dir
}

/// A library that supplies a revision for every item (a stub for the managed libraries of stage 4).
struct StubLibrary {
    inner: PrettyLibrary,
    revision: Option<&'static str>,
}

impl Library<Footprint> for StubLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        self.inner.list()
    }
    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        self.inner.load(name)
    }
    fn save(&self, name: &str, item: &Footprint) -> Result<(), LibError> {
        self.inner.save(name, item)
    }
    fn delete(&self, name: &str) -> Result<(), LibError> {
        self.inner.delete(name)
    }
}

impl RevisionSource for StubLibrary {
    fn revision(&self, _name: &str) -> Option<String> {
        self.revision.map(str::to_owned)
    }
}

#[test]
fn placed_footprint_records_nickname_and_name() {
    let mut fp = lib_fp();
    assert_eq!(fp.lib_id, "R_0603_1608Metric", "a library file names the footprint without a nickname");
    assert_eq!(identity_of(&fp), None);

    stamp_identity(&mut fp, &LibId::new("Resistor_SMD", "R_0603_1608Metric"), None);
    assert_eq!(fp.lib_id, "Resistor_SMD:R_0603_1608Metric");
    let (id, revision) = identity_of(&fp).unwrap();
    assert_eq!((id.nickname.as_str(), id.name.as_str()), ("Resistor_SMD", "R_0603_1608Metric"));
    assert_eq!(revision, None);

    // Loading from a library names the item the library was asked for.
    let tmp = TmpDir::new("placed");
    let lib = StubLibrary { inner: PrettyLibrary::open(make_pretty(&tmp.0)), revision: None };
    let placed = load_stamped(&lib, &LibId::new("Resistor_SMD", "R_0603_1608Metric")).unwrap();
    assert_eq!(placed.lib_id, "Resistor_SMD:R_0603_1608Metric");
    assert!(load_stamped(&lib, &LibId::new("Resistor_SMD", "Missing")).is_err());

    // The identity is read-only in the properties panel: the property shows it and refuses a set.
    let props = <Footprint as ticad_model::Reflect>::properties();
    let p = props.iter().find(|p| p.name == "Library_Id").unwrap();
    assert!(p.set.is_none());
    assert_eq!((p.get)(&placed), ticad_model::Value::Str("Resistor_SMD:R_0603_1608Metric".into()));
}

#[test]
fn identity_round_trips_in_board_file() {
    let tmp = TmpDir::new("round");
    let src = tmp.path("in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();

    // A board read from KiCad holds the identity in the footprint name; a bare name has none.
    let (b, _) = ticad_model::load(&src).unwrap();
    let (id, rev) = identity_of(&b.footprints[0]).unwrap();
    assert_eq!(id, LibId::new("Resistor_SMD", "R_0603_1608Metric"));
    assert_eq!(rev, None);
    assert_eq!(identity_of(&b.footprints[1]), None);

    // Restamping with a revision survives a save and a reload, and the other footprint is untouched.
    let mut s = Session::open(&src).unwrap();
    stamp_identity(&mut s.board.footprints[0], &LibId::new("Resistor_SMD", "R_0603_1608Metric"), Some("3"));
    stamp_identity(&mut s.board.footprints[1], &LibId::new("Project", "Local"), None);
    let out = tmp.path("out.kicad_pcb");
    s.save(Some(&out)).unwrap();

    let (back, _) = ticad_model::load(&out).unwrap();
    assert_eq!(identity_of(&back.footprints[0]), Some((LibId::new("Resistor_SMD", "R_0603_1608Metric"), Some("3".to_owned()))));
    assert_eq!(identity_of(&back.footprints[1]), Some((LibId::new("Project", "Local"), None)));

    // A second save with the identity unchanged keeps it, and clearing the revision removes it.
    let mut s2 = Session::open(&out).unwrap();
    assert_eq!(identity_of(&s2.board.footprints[0]).unwrap().1.as_deref(), Some("3"));
    stamp_identity(&mut s2.board.footprints[0], &LibId::new("Resistor_SMD", "R_0603_1608Metric"), None);
    let cleared = tmp.path("cleared.kicad_pcb");
    s2.save(Some(&cleared)).unwrap();
    let (back, _) = ticad_model::load(&cleared).unwrap();
    assert_eq!(identity_of(&back.footprints[0]).unwrap().1, None);
    assert!(!std::fs::read_to_string(&cleared).unwrap().contains("ticad:revision"));
}

#[test]
fn revision_recorded_when_library_supplies_one() {
    let tmp = TmpDir::new("revision");
    let dir = make_pretty(&tmp.0);
    let id = LibId::new("Resistor_SMD", "R_0603_1608Metric");

    let managed = StubLibrary { inner: PrettyLibrary::open(&dir), revision: Some("A.2") };
    let fp = load_stamped(&managed, &id).unwrap();
    assert_eq!(fp.revision(), Some("A.2"));
    assert_eq!(identity_of(&fp), Some((id.clone(), Some("A.2".to_owned()))));
    let props = <Footprint as ticad_model::Reflect>::properties();
    let p = props.iter().find(|p| p.name == "Library_Revision").unwrap();
    assert_eq!((p.get)(&fp), ticad_model::Value::Str("A.2".into()));
    assert!(p.set.is_none());

    // A library with no revision leaves the field empty, and a stale revision is replaced.
    let plain = StubLibrary { inner: PrettyLibrary::open(&dir), revision: None };
    let mut fp2 = load_stamped(&plain, &id).unwrap();
    assert_eq!(fp2.revision(), None);
    stamp_identity(&mut fp2, &id, Some("B"));
    assert_eq!(fp2.revision(), Some("B"));
    stamp_identity(&mut fp2, &id, None);
    assert_eq!(fp2.revision(), None);
}
