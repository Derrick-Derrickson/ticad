//! T1.117: netlist import over a footprint with a jumper group. The netlist names only pin 1 of
//! R1; pad 2 is the group's other member, so it takes pad 1's net and is neither reported as
//! unused nor cleared. Pad 3 is in no group and is still reported.

use std::path::PathBuf;
use ticad_engine::Engine;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "9.0")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "A")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (duplicate_pad_numbers_are_jumpers no)
    (jumper_pad_groups ("1" "2"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "21111111-1111-1111-1111-111111111113"))
    (pad "3" smd rect (at 4 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111114"))))"#;

/// The symbol has one pin for the jumper, so the netlist names pin 1 only.
const NETLIST: &str = r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "L:R") (libsource (lib "lib") (part "R"))))
  (libparts (libpart (lib "lib") (part "R") (pins (pin (num "1") (name "~") (type passive)))))
  (nets (net (code 1) (name "VDD") (node (ref "R1") (pin "1")))))"#;

/// Removes its directory when dropped, also when a test panics.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_netlist_import_gives_jumper_members_the_netlisted_net() {
    let d = Scratch(std::env::temp_dir().join(format!("ticad-jumper-netlist-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    let board = d.0.join("b.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let net = d.0.join("j.net");
    std::fs::write(&net, NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    let report = e.import_netlist_with(&net, &[]).unwrap();

    let b = e.board().unwrap();
    let pads = &b.footprints[0].pads;
    assert_eq!(b.net_name(pads[0].net), "VDD");
    assert_eq!(b.net_name(pads[1].net), "VDD", "the jumper member takes its group's netlisted net");
    assert!(pads[2].net.is_none(), "pad 3 is in no group and the netlist does not connect it");
    // Pad 2 is neither reported as unused nor cleared; pad 3 still is.
    assert!(!report.contains("R1.2"), "{report}");
    assert!(report.contains("R1.3"), "{report}");
}
