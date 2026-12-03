//! T1.041: footprint fields with layer, position, size, style and visibility.

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user) (36 "B.Fab" user))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "R1" (at 0 -1.5 90) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112")
      (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113")
      (effects (font (size 1 1) (thickness 0.15))))
    (property "MPN" "ABC" (at 1 2) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111114")
      (effects (font (size 0.8 0.9) (thickness 0.1))))
    (property "Maker" "ACME" (at 0 0) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111115")
      (effects (font (size 1 1) (thickness 0.15)))))
)
"#;

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-fields-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

fn reload(s: &mut Session, p: &PathBuf) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

fn names(f: &Footprint) -> Vec<&str> {
    f.fields.iter().map(|f| f.name.as_str()).collect()
}

// req: REQ_LIB_046
#[test]
fn req_lib_046_fields_with_layer_position_size_visibility() {
    let (mut s, p, _dir) = open("046");
    {
        let f = &s.board.footprints[0];
        assert_eq!(names(f), ["Reference", "Value", "MPN", "Maker"]);
        let m = f.field("MPN").unwrap();
        assert!(!m.visible, "hidden fields are kept");
        assert_eq!(m.position, Point::mm(1.0, 2.0));
        assert_eq!(m.size, (800_000, 900_000));
        assert_eq!(f.field("Reference").unwrap().style.angle, 90.0);
        assert!(f.field("Maker").unwrap().visible);
    }
    let f = &mut s.board.footprints[0];
    let m = f.field_mut("Maker").unwrap();
    m.text = "Other".into();
    m.layer = LayerId::B_FAB;
    m.position = Point::mm(-2.5, 3.25);
    m.size = (1_200_000, 1_100_000);
    m.style.thickness = 200_000;
    m.style.bold = true;
    m.style.italic = true;
    m.style.mirror = true;
    m.style.justify = "left bottom".into();
    m.style.angle = 45.0;
    m.visible = false;
    f.field_mut("MPN").unwrap().visible = true;
    f.field_mut("Reference").unwrap().layer = LayerId::F_FAB;
    let mut renamed = f.clone();
    renamed.reference = "R7".into();
    let id = s.board.footprints.id_at(0).unwrap();
    s.board.footprints.replace(id, renamed);
    let want = s.board.footprints[0].clone();
    let b = reload(&mut s, &p);
    let g = &b.footprints[0];
    assert_eq!(g.fields, want.fields_for_save());
    assert_eq!(g.reference, "R7");
    assert_eq!(names(g), ["Reference", "Value", "MPN", "Maker"], "field order is preserved");
    assert_eq!(g.prop("maker"), Some("Other"));
    // Unmodelled children survive.
    let txt = std::fs::read_to_string(&p).unwrap();
    assert!(txt.contains("11111111-1111-1111-1111-111111111115"));
    // A new field is added and also round-trips; removing one drops its node.
    let (mut s2, p2) = (Session::open(&p).unwrap(), p.clone());
    s2.board.footprints[0].set_prop("Rating", "0.1W");
    s2.board.footprints[0].fields.retain(|f| f.name != "MPN");
    let b2 = reload(&mut s2, &p2);
    assert_eq!(names(&b2.footprints[0]), ["Reference", "Value", "Maker", "Rating"]);
    assert_eq!(b2.footprints[0].prop("Rating"), Some("0.1W"));
    assert!(!b2.footprints[0].field("Rating").unwrap().visible);
}

// req: REQ_LIB_046
#[test]
fn fields_carried_from_netlist_still_work() {
    let (s, _, _dir) = open("net");
    let f = &s.board.footprints[0];
    assert_eq!(f.prop("MPN"), Some("ABC"));
    assert_eq!(f.prop("Reference"), None, "reference and value are not user properties");
    assert_eq!((f.reference.as_str(), f.value.as_str()), ("R1", "1k"));
    assert_eq!(f.user_fields().count(), 2);
}

const BOARD2: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user))
  (net 0 "")
  (footprint "Lib:C" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 10 20)
    (property "Reference" "C1" (at 0 -1.5 90) (layer "F.SilkS" knockout) (uuid "22222222-2222-2222-2222-222222222222")
      (effects (font (face "Arial") (size 1 1) (color 255 0 0 1) (line_spacing 1.2)) (justify left)))
    (property "Value" "1u" (at 0 0 0) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223")
      (effects (font (size 1 1) (thickness 0.15))))
    (property ki_fp_filters "CP_*")
    (property "Legacy" "x" (at 0 0) (layer "F.Fab") hide (uuid "22222222-2222-2222-2222-222222222224")
      (effects (font (size 1 1) (thickness 0.15))))
    (property "MPN" "ABC" (at 1 2 90) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222225")
      (effects (font (size 1 1) (thickness 0.15)))))
)
"#;

fn open2(name: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, BOARD2).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

/// Whitespace-insensitive form (the writer pretty-prints).
fn squash(txt: &str) -> String {
    txt.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(" )", ")")
}

// req: REQ_LIB_046
#[test]
fn bare_property_and_unmodelled_children_survive_an_edit() {
    let (mut s, p, _dir) = open2("bare");
    assert!(s.board.footprints[0].field("Legacy").is_some_and(|f| !f.visible), "legacy hide atom");
    s.board.footprints[0].set_prop("MPN", "XYZ");
    let id = s.board.footprints.id_at(0).unwrap();
    let mut renamed = s.board.footprints[0].clone();
    renamed.reference = "C9".into();
    s.board.footprints.replace(id, renamed);
    s.save(Some(&p)).unwrap();
    let txt = std::fs::read_to_string(&p).unwrap();
    // Untouched nodes are byte-identical, including the bare one and the legacy hide atom.
    let sq = squash(&txt);
    assert!(sq.contains("(property ki_fp_filters \"CP_*\")"), "{txt}");
    for want in [
        "(property \"Value\" \"1u\" (at 0 0 0) (layer \"F.Fab\") (uuid \"22222222-2222-2222-2222-222222222223\") (effects (font (size 1 1) (thickness 0.15))))",
        "(property \"Legacy\" \"x\" (at 0 0) (layer \"F.Fab\") hide (uuid \"22222222-2222-2222-2222-222222222224\") (effects (font (size 1 1) (thickness 0.15))))",
    ] {
        assert!(sq.contains(want), "missing {want}\n{txt}");
    }
    // Face, color, line spacing, knockout and justify survive on the edited reference.
    for k in ["(face \"Arial\")", "(color 255 0 0 1)", "(line_spacing 1.2)", "(layer \"F.SilkS\" knockout)", "(justify left)", "(at 0 -1.5 90)"] {
        assert!(sq.contains(k), "missing {k}\n{txt}");
    }
    let r = &sq[sq.find("(property \"Reference\"").unwrap()..sq.find("(property \"Value\"").unwrap()];
    assert!(!r.contains("thickness"), "no thickness added to the reference: {r}");
    let b = Session::open(&p).unwrap().board;
    let f = &b.footprints[0];
    assert_eq!(f.reference, "C9");
    assert_eq!(f.prop("MPN"), Some("XYZ"));
    assert_eq!(f.prop("ki_fp_filters"), Some("CP_*"));
    assert_eq!(f.graphics.len(), s.board.footprints[0].graphics.len());
    assert!(!f.field("Legacy").unwrap().visible);
}

// req: REQ_LIB_046
#[test]
fn rotation_with_field_edit_rotates_field_text_alike() {
    let rot = |edit: bool, name: &str| {
        let (mut s, p, _dir) = open2(name);
        let (reference, pos, angle) = {
            let f = &s.board.footprints[0];
            (f.reference.clone(), f.pos, f.angle + 90.0)
        };
        s.apply(vec![ticad_core::Op::PlaceFootprint { reference, pos, angle }]).unwrap();
        if edit {
            let id = s.board.footprints.id_at(0).unwrap();
            let mut renamed = s.board.footprints[0].clone();
            renamed.reference = "C2".into();
            s.board.footprints.replace(id, renamed);
        }
        s.save(Some(&p)).unwrap();
        let b = Session::open(&p).unwrap().board;
        let f = &b.footprints[0];
        (f.field("Reference").unwrap().style.angle, f.field("MPN").unwrap().style.angle)
    };
    assert_eq!(rot(false, "rot-a"), (180.0, 180.0));
    assert_eq!(rot(true, "rot-b"), (180.0, 180.0));
}

// req: REQ_LIB_046
#[test]
fn corpus_board_field_edit_leaves_the_rest_alone() {
    // The corpus is not checked out inside linked worktrees; look in the main checkout too.
    let rel = "corpus/boards/ecc83/ecc83-pp.kicad_pcb";
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some(src) = [root.join("../..").join(rel), root.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()) else {
        eprintln!("corpus board not available, skipping");
        return;
    };
    let dir = Tmp::new("corpus");
    let p = dir.board();
    std::fs::copy(&src, &p).unwrap();
    let mut s = Session::open(&p).unwrap();
    let before = s.board.clone();
    for f in s.board.footprints.iter_mut() {
        f.set_prop("ZZ", "1");
    }
    s.save(Some(&p)).unwrap();
    let after = Session::open(&p).unwrap().board;
    assert_eq!(before.footprints.len(), after.footprints.len());
    for (b, a) in before.footprints.iter().zip(&after.footprints) {
        assert_eq!(b.graphics, a.graphics, "{}", b.reference);
        assert_eq!(b.pads.len(), a.pads.len());
        assert_eq!(a.prop("ZZ"), Some("1"));
        for f in &b.fields {
            assert_eq!(a.field(&f.name), Some(f), "{} {}", b.reference, f.name);
        }
    }
}

// The netlist import path (ticad-engine `set_props` on the tree, read back via `prop()`) is
// covered in ticad-engine; here only the model side is checked.
