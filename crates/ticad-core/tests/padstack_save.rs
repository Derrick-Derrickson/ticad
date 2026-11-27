//! Padstack save and reload through the session, in KiCad's own syntax.
use std::path::Path;
use ticad_core::*;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "") (net 1 "A")
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts") (uuid "e1"))
  (via (at 5 5) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") PADSTACK (net 1) (uuid "v1"))
)
"#;

const VIA_STACK: &str = r#"(padstack (mode front_inner_back) (layer "Inner" (size 0.4)) (layer "B.Cu" (size 0.9)))"#;

/// The files of one test, in a directory that is removed when the test ends (also on panic).
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_padstack_save_{}_{test}", std::process::id()));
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

fn move_via(s: &mut Session) {
    let mut v = s.board.vias.iter().next().unwrap().clone();
    s.apply(vec![Op::RemoveVia { uuid: v.uuid.clone() }]).unwrap();
    v.pos = Point::mm(7.0, 6.0);
    s.apply(vec![Op::AddVia(v)]).unwrap();
}

// req: REQ_LIB_005
#[test]
fn via_padstack_survives_edit_save_reload_and_kicad_loads_it() {
    let scratch = Scratch::new("via_padstack_survives_edit_save_reload_and_kicad_loads_it");
    let src = scratch.file("in.kicad_pcb");
    std::fs::write(&src, BOARD.replace("PADSTACK", VIA_STACK)).unwrap();
    let mut s = Session::open(&src).unwrap();
    move_via(&mut s);
    let out = scratch.file("out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(r#"(layer "Inner" (size 0.4))"#) || text.contains("\"Inner\""), "{text}");
    assert!(!text.contains("(shape circle)"), "{text}");
    let (b, _) = ticad_model::load(&out).unwrap();
    let v = b.vias.iter().next().unwrap();
    assert_eq!(v.pos, Point::mm(7.0, 6.0));
    assert_eq!(v.padstack, s.board.vias.iter().next().unwrap().padstack);
    assert_eq!(v.size_on(LayerId::inner(1)), 400_000);
    assert_eq!(v.size_on(LayerId::F_CU), 800_000);
    assert_eq!(v.size_on(LayerId::B_CU), 900_000);

    if std::process::Command::new("kicad-cli").arg("--version").output().is_ok() {
        let svg = scratch.file("out.svg");
        let ex = std::process::Command::new("kicad-cli")
            .args(["pcb", "export", "svg", "--layers", "F.Cu,Edge.Cuts", "--output"])
            .arg(&svg)
            .arg(&out)
            .output()
            .unwrap();
        assert!(ex.status.success(), "{}{}", String::from_utf8_lossy(&ex.stdout), String::from_utf8_lossy(&ex.stderr));
    } else {
        eprintln!("kicad-cli not found; skipping KiCad load");
    }
}

// review focus: boards without padstack nodes save byte-identically
#[test]
fn boards_without_padstack_save_unchanged() {
    let scratch = Scratch::new("boards_without_padstack_save_unchanged");
    let src = scratch.file("plain.kicad_pcb");
    let text = BOARD.replace(" PADSTACK", "");
    std::fs::write(&src, &text).unwrap();
    let mut s = Session::open(&src).unwrap();
    assert_eq!(s.to_kicad_string(), ticad_sexpr::prettify(&text, ticad_sexpr::FormatMode::Normal));
    // a regenerated via carries no padstack node either
    move_via(&mut s);
    let out = s.to_kicad_string();
    assert!(!out.contains("padstack"));
    assert!(out.contains("(at 7 6)"));

    // and the corpus boards (none has padstack nodes) are unchanged
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    if let Ok(t) = std::fs::read_to_string(&p) {
        assert!(!t.contains("(padstack"));
        let s = Session::open(&p).unwrap();
        assert_eq!(s.to_kicad_string(), ticad_sexpr::prettify(&t, ticad_sexpr::FormatMode::Normal));
    }
}
