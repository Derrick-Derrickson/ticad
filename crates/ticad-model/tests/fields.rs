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

fn open(name: &str) -> (Session, PathBuf) {
    let d = std::env::temp_dir().join(format!("ticad-fields-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("b.kicad_pcb");
    std::fs::write(&p, BOARD).unwrap();
    (Session::open(&p).unwrap(), p)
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
    let (mut s, p) = open("046");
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
    f.reference = "R7".into();
    let want = f.clone();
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
    let (s, _) = open("net");
    let f = &s.board.footprints[0];
    assert_eq!(f.prop("MPN"), Some("ABC"));
    assert_eq!(f.prop("Reference"), None, "reference and value are not user properties");
    assert_eq!((f.reference.as_str(), f.value.as_str()), ("R1", "1k"));
    assert_eq!(f.user_fields().count(), 2);
}
