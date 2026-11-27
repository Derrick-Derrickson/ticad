//! T1.018: layer names, user layers, pairing and the absolute origin.
//!
//! Every reload goes through the real save path (`Session::save`) and a fresh load.
//! The pair and origin acceptance tests (REQ_BRD_056, REQ_BRD_063) are in
//! `crates/ticad-edit/tests/layer_origin_commands.rs`, where the commands are.
//! Deferred to later stage 1 tasks: `layer.rename`, and the engine replies and fab outputs
//! printing user names (`LayerId`'s `Display` still prints the canonical name). This task
//! provides the lookup they will call: `Board::layer_name` and `LayerDef`'s `Display`.

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_model::layerdefs::LayerError;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "Top Silk") (7 "B.SilkS" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10.5 20.25 90)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
    (property "Value" "1k" (at 0 0) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113")))
  (segment (start 1.25 2.5) (end 30 2.5) (width 0.25) (layer "F.Cu") (net 0) (uuid "22222222-2222-2222-2222-222222222222")))
"#;

/// A directory for one test's board, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-layers-{}-{name}", std::process::id()));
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

/// A session on a fresh copy of `BOARD`; the guard keeps the directory until the test ends.
fn open(name: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, BOARD).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

/// Save through the session and load the result again.
fn reload(s: &mut Session, p: &PathBuf) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// The board side of "user names in replies and outputs": `Board::layer_name` and `LayerDef`
// Display give the user name, and the canonical name still parses. Wiring the replies and fab
// outputs to it is a later stage 1 task (with `layer.rename`).
// req: REQ_BRD_031
#[test]
fn req_brd_031_user_layer_names_available_for_replies_and_outputs() {
    let (mut s, p, _dir) = open("031");
    let b = &mut s.board;
    assert_eq!(b.layer_name(LayerId::F_SILKS), "Top Silk");
    b.set_layer_name(LayerId::F_CU, "Signal Top").unwrap();
    let d = b.layers.iter().find(|d| d.id == LayerId::F_CU).unwrap();
    assert_eq!(d.to_string(), "Signal Top");
    assert_eq!(b.layer_name(LayerId::B_CU), "B.Cu");
    assert_eq!(b.layer_by_name("F.Cu"), Some(LayerId::F_CU));
    assert_eq!(b.layer_by_name("Signal Top"), Some(LayerId::F_CU));
    assert_eq!(b.set_layer_name(LayerId::B_CU, "Signal Top"), Err(LayerError::NameInUse("Signal Top".into())));
    let b2 = reload(&mut s, &p);
    assert_eq!(b2.layer_name(LayerId::F_CU), "Signal Top");
    assert_eq!(b2.layer_name(LayerId::F_SILKS), "Top Silk");
    // The name is in KiCad's own (layers) entry, so a rename made in KiCad wins, and a clear stays cleared.
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#"(0 "F.Cu" signal "Signal Top")"#), "{text}");
    let dir2 = Tmp::new("031b");
    let p2 = dir2.board();
    let mut s2 = Session::open(&p).unwrap();
    s2.board.set_layer_name(LayerId::F_SILKS, "").unwrap();
    let b3 = reload(&mut s2, &p2);
    assert_eq!(b3.layer_name(LayerId::F_SILKS), "F.SilkS");
    let renamed = std::fs::read_to_string(&p).unwrap().replace("Signal Top", "Renamed In KiCad");
    std::fs::write(&p, renamed).unwrap();
    assert_eq!(Session::open(&p).unwrap().board.layer_name(LayerId::F_CU), "Renamed In KiCad");
}

// req: REQ_BRD_055
#[test]
fn req_brd_055_user_layers_with_function() {
    let (mut s, p, _dir) = open("055");
    let m1 = s.board.add_user_layer("Assembly", "assembly drawing").unwrap();
    let m2 = s.board.add_user_layer("Keepout Note", "mechanical note").unwrap();
    assert_ne!(m1, m2);
    let b2 = reload(&mut s, &p);
    for (id, name, f) in [(m1, "Assembly", "assembly drawing"), (m2, "Keepout Note", "mechanical note")] {
        let d = b2.layers.iter().find(|d| d.id == id).unwrap();
        assert_eq!((d.name().as_str(), d.function.as_deref()), (name, Some(f)));
    }
    assert_eq!(b2.layer_by_name("Assembly"), Some(m1));
    // KiCad must know the layers: they are in the (layers) list under their canonical names.
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(&format!("({} \"{}\" user \"Assembly\")", m1.0, m1.name())), "{text}");
}
