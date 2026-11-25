//! T1.086: pin function and electrical pin type stored on pads from the netlist.

use std::path::PathBuf;
use ticad_engine::Engine;

/// Board with R1 already placed (so the netlist import needs no footprint library).
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113"))))"#;

fn netlist(pin1_name: &str) -> String {
    format!(
        r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "L:R") (libsource (lib "lib") (part "PART"))))
  (libparts (libpart (lib "lib") (part "PART")
    (pins (pin (num "1") (name "{pin1_name}") (type power_in)) (pin (num "2") (name "~") (type passive)))))
  (nets (net (code 1) (name "VDD") (node (ref "R1") (pin "1")))))"#
    )
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-pad-identity-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn pad_pins(e: &Engine) -> Vec<(Option<String>, Option<String>)> {
    e.board().unwrap().footprints[0].pads.iter().map(|p| (p.pin_function.clone(), p.pin_type.clone())).collect()
}

// req: REQ_LIB_021
#[test]
fn req_lib_021_pin_function_and_type_from_netlist() {
    let d = scratch("pins");
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let net1 = d.join("v1.net");
    std::fs::write(&net1, netlist("VCC")).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&net1, &[]).unwrap();
    let before = e.board().unwrap().footprints[0].pads.clone();
    // Pin 1 takes its function and type; pin 2's "~" name is no function.
    assert_eq!(
        pad_pins(&e),
        vec![(Some("VCC".to_owned()), Some("power_in".to_owned())), (None, Some("passive".to_owned()))]
    );
    // Re-import with a new function name: the function follows the netlist and the rest of the
    // pad (position, size, uuid) stays as it was.
    let net2 = d.join("v2.net");
    std::fs::write(&net2, netlist("VDD_IN")).unwrap();
    e.import_netlist_with(&net2, &[]).unwrap();
    let after = e.board().unwrap().footprints[0].pads.clone();
    assert_eq!(pad_pins(&e)[0], (Some("VDD_IN".to_owned()), Some("power_in".to_owned())));
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((a.pos, a.size, &a.uuid, a.net), (b.pos, b.size, &b.uuid, b.net));
    }
    // The pin data survives a save and reload.
    e.save(None).unwrap();
    let mut e2 = Engine::new();
    e2.open(&board).unwrap();
    assert_eq!(pad_pins(&e2)[0], (Some("VDD_IN".to_owned()), Some("power_in".to_owned())));
    let _ = std::fs::remove_dir_all(&d);
}
