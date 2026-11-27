//! T1.087: footprint graphics on every layer class, and private layers.
//!
//! Every reload goes through the real save path (`Session::save`) and a fresh load. The render
//! half of REQ_LIB_039 and the scene half of the private-layer check are in
//! `crates/ticad-render/tests/fp_layers.rs`, because the scene builder lives in ticad-render.

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_model::*;

/// One footprint with one graphic on each layer class, and a private layer `User.9` holding
/// one graphic and `F.Fab` holding nothing else. `private` is the `(private_layers ...)` node.
fn board_text(private: &str, extra: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user)
    (9 "F.Adhes" user) (13 "F.Paste" user) (31 "F.CrtYd" user) (35 "F.Fab" user) (39 "User.1" user) (41 "User.9" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
    {private}
    (fp_line (start 0 0) (end 1 0) (stroke (width 0.1) (type solid)) (layer "F.Cu") (uuid "33333333-3333-3333-3333-333333333301"))
    (fp_line (start 0 0) (end 1 1) (stroke (width 0.1) (type solid)) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333302"))
    (fp_line (start 0 0) (end 2 0) (stroke (width 0.1) (type solid)) (layer "F.Fab") (uuid "33333333-3333-3333-3333-333333333303"))
    (fp_line (start 0 0) (end 3 0) (stroke (width 0.1) (type solid)) (layer "F.CrtYd") (uuid "33333333-3333-3333-3333-333333333304"))
    (fp_line (start 0 0) (end 4 0) (stroke (width 0.1) (type solid)) (layer "F.Mask") (uuid "33333333-3333-3333-3333-333333333305"))
    (fp_line (start 0 0) (end 5 0) (stroke (width 0.1) (type solid)) (layer "F.Paste") (uuid "33333333-3333-3333-3333-333333333306"))
    (fp_line (start 0 0) (end 6 0) (stroke (width 0.1) (type solid)) (layer "F.Adhes") (uuid "33333333-3333-3333-3333-333333333307"))
    (fp_line (start 0 0) (end 7 0) (stroke (width 0.1) (type solid)) (layer "User.1") (uuid "33333333-3333-3333-3333-333333333308"))
    {extra}
  )
  (segment (start 1.25 2.5) (end 30 2.5) (width 0.25) (layer "F.Cu") (net 0) (uuid "22222222-2222-2222-2222-222222222222")))
"#
    )
}

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-fp-layers-{}-{name}", std::process::id()));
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

fn open_text(name: &str, text: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, text).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

/// Save through the session and load the result again.
fn reload(s: &mut Session, p: &PathBuf) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// req: REQ_LIB_039
#[test]
fn req_lib_039_footprint_graphics_on_every_layer_class() {
    let (mut s, p, _dir) = open_text("039", &board_text("", ""));
    let want = ["F.Cu", "F.SilkS", "F.Fab", "F.CrtYd", "F.Mask", "F.Paste", "F.Adhes", "User.1"];
    // The Reference and Value fields are graphics too; the lines are the ones with the test uuids.
    let lines = |fp: &Footprint| fp.graphics.iter().filter(|g| g.uuid.starts_with("3333")).cloned().collect::<Vec<_>>();
    let fp = &s.board.footprints[0];
    assert_eq!(lines(fp).len(), want.len());
    for (g, name) in lines(fp).iter().zip(want) {
        assert_eq!(g.layer.name(), name, "graphic loads on its class");
    }
    let b = reload(&mut s, &p);
    let fp = &b.footprints[0];
    let got: Vec<String> = lines(fp).iter().map(|g| g.layer.name()).collect();
    assert_eq!(got, want, "graphics round-trip on their layers");
    assert!(fp.private_layers.is_empty());
}

// req: REQ_LIB_039
#[test]
fn private_layer_graphics_not_on_board() {
    let private = r#"(private_layers "User.9")"#;
    let priv_gfx = r#"(fp_line (start 0 0) (end 9 9) (stroke (width 0.1) (type solid)) (layer "User.9") (uuid "33333333-3333-3333-3333-333333333309"))"#;
    let edge = r#"(fp_line (start 0 0) (end 9 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "33333333-3333-3333-3333-333333333310"))"#;
    let (mut s, p, _dir) = open_text("priv", &board_text(private, &format!("{priv_gfx}\n    {edge}")));

    // Present in the model: the accessor keeps the graphic, and the list is read.
    let fp = &s.board.footprints[0];
    assert_eq!(fp.private_layers, vec![LayerId::user(9)]);
    assert_eq!(fp.graphics.len(), 12);
    // The accessor excludes the private graphic and keeps the original indices: the two fields
    // are 0 and 1, the eight lines 2 to 9, the private User.9 line is 10 and Edge.Cuts is 11.
    let shown: Vec<usize> = fp.board_graphics().map(|(i, _)| i).collect();
    assert_eq!(shown, (0..10).chain([11]).collect::<Vec<_>>(), "private User.9 graphic is excluded, Edge.Cuts is not");

    // Present in the file after a save and reload.
    let b = reload(&mut s, &p);
    assert_eq!(b.footprints[0].private_layers, vec![LayerId::user(9)]);
    assert_eq!(b.footprints[0].graphics.len(), 12);
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(private_layers \"User.9\")"), "private_layers node is kept in the file");

    // Absent from DRC and Gerber: the same board without the private graphic gives the same output.
    let (without, _, _dir) = open_text("priv-none", &board_text("", edge));
    // The board edge (not private) still counts; the private graphic adds nothing to the edge.
    assert_eq!(ticad_drc::edge_prims(&s.board).len(), 1);
    assert_eq!(ticad_drc::edge_prims(&s.board), ticad_drc::edge_prims(&without.board));
    // Gerber of the private layer is the same as for the board without that graphic.
    let name = "x";
    assert_eq!(ticad_fab::gerber_layer(&s.board, LayerId::user(9), name), ticad_fab::gerber_layer(&without.board, LayerId::user(9), name));
}
