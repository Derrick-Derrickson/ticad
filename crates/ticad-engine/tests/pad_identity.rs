//! T1.086: pin function and electrical pin type stored on pads from the netlist.

use std::path::PathBuf;
use ticad_engine::Engine;

/// Board with R1 already placed (so the netlist import needs no footprint library).
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (property "ticad:pad_to_die.21111111-1111-1111-1111-111111111112" "1500000nm")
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
    // pad (position, size, uuid, user-set pad-to-die length) stays as it was.
    let net2 = d.join("v2.net");
    std::fs::write(&net2, netlist("VDD_IN")).unwrap();
    e.import_netlist_with(&net2, &[]).unwrap();
    let after = e.board().unwrap().footprints[0].pads.clone();
    assert_eq!(pad_pins(&e)[0], (Some("VDD_IN".to_owned()), Some("power_in".to_owned())));
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((a.pos, a.size, &a.uuid, a.net, a.pad_to_die), (b.pos, b.size, &b.uuid, b.net, b.pad_to_die));
    }
    assert_eq!(after[0].pad_to_die, Some(1_500_000));
    // The pin data survives a save and reload.
    e.save(None).unwrap();
    let mut e2 = Engine::new();
    e2.open(&board).unwrap();
    assert_eq!(pad_pins(&e2)[0], (Some("VDD_IN".to_owned()), Some("power_in".to_owned())));
    // The user-set pad-to-die length is still there after the save and reload.
    assert_eq!(e2.board().unwrap().footprints[0].pads[0].pad_to_die, Some(1_500_000));
    assert_eq!(e2.board().unwrap().footprints[0].pads[1].pad_to_die, None);
    let _ = std::fs::remove_dir_all(&d);
}

/// Two libraries that both have a part "R": R1 is from `lib1` (pin 1 "A"), R2 from `lib2` (pin 1
/// "K"). R3's node carries its own function and type, which win over its library part.
const TWO_LIBS: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "L:R") (libsource (lib "lib1") (part "R")))
    (comp (ref "R2") (value "10k") (footprint "L:R") (libsource (lib "lib2") (part "R")))
    (comp (ref "R3") (value "10k") (footprint "L:R") (libsource (lib "lib1") (part "R"))))
  (libparts
    (libpart (lib "lib1") (part "R") (pins (pin (num "1") (name "A") (type passive)) (pin (num "2") (name "~") (type passive))))
    (libpart (lib "lib2") (part "R") (pins (pin (num "1") (name "K") (type passive)) (pin (num "2") (name "~") (type no_connect)))))
  (nets
    (net (code 1) (name "N1") (node (ref "R1") (pin "1")) (node (ref "R2") (pin "1")))
    (net (code 2) (name "N3") (node (ref "R3") (pin "1") (pinfunction "P") (pintype power_out))))
)"#;

// Library parts are keyed by (lib, part): the same part name in two libraries gives each its own
// pin names and no-connect pins.
#[test]
fn libparts_with_the_same_part_name_in_two_libraries_stay_apart() {
    let d = scratch("two-libs");
    let net = d.join("two.net");
    std::fs::write(&net, TWO_LIBS).unwrap();
    let nl = ticad_engine::structure::read_netlist(&net).unwrap();
    let pin = |r: &str, p: &str| nl.pin_info.get(&(r.to_owned(), p.to_owned())).cloned();
    assert_eq!(pin("R1", "1"), Some((Some("A".to_owned()), Some("passive".to_owned()))));
    assert_eq!(pin("R2", "1"), Some((Some("K".to_owned()), Some("passive".to_owned()))));
    // The node's own values win over the library part (which names R3's pin "A").
    assert_eq!(pin("R3", "1"), Some((Some("P".to_owned()), Some("power_out".to_owned()))));
    // No-connect pins come from the library part of the component's own library.
    let nc = |r: &str| nl.no_connect.get(&(lib_of(&nl, r), "R".to_owned())).is_some_and(|s| s.contains("2"));
    assert!(!nc("R1"));
    assert!(nc("R2"));
    let _ = std::fs::remove_dir_all(&d);
}

fn lib_of(nl: &ticad_engine::structure::Netlist, r: &str) -> String {
    nl.comps.iter().find(|c| c.reference == r).map(|c| c.lib.clone()).unwrap_or_default()
}

/// Removes its directory when dropped, also when a test panics.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn guarded(tag: &str) -> Scratch {
    Scratch(scratch(tag))
}

/// R1 whose two pads share the number "1". The first already holds the netlist's pin data; the
/// second holds an old value.
const SHARED_NUMBER: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (pinfunction "VCC") (pintype "power_in") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "1" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (pinfunction "OLD") (pintype "passive") (uuid "21111111-1111-1111-1111-111111111113"))))"#;

/// R1 with pin 1 "VCC" (power_in) and pin 2 "GONE" (passive). The netlist gives pin 2 no data.
const CLEARED_PIN: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (pinfunction "VCC") (pintype "power_in") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (pinfunction "GONE") (pintype "passive") (uuid "21111111-1111-1111-1111-111111111113"))))"#;

const PIN_ONLY_NETLIST: &str = r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "L:R") (libsource (lib "lib") (part "PART"))))
  (libparts (libpart (lib "lib") (part "PART")
    (pins (pin (num "1") (name "VCC") (type power_in))))))"#;

// Every pad sharing a number is compared with the netlist, not only the first one.
#[test]
fn pin_data_set_on_every_pad_that_shares_a_number() {
    let g = guarded("shared");
    let board = g.0.join("b.kicad_pcb");
    std::fs::write(&board, SHARED_NUMBER).unwrap();
    let net = g.0.join("s.net");
    std::fs::write(&net, PIN_ONLY_NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&net, &[]).unwrap();
    assert_eq!(
        pad_pins(&e),
        vec![(Some("VCC".to_owned()), Some("power_in".to_owned())), (Some("VCC".to_owned()), Some("power_in".to_owned()))]
    );
}

// A pad whose pin data the netlist no longer gives loses its old function and type.
#[test]
fn pin_data_cleared_when_netlist_no_longer_gives_it() {
    let g = guarded("cleared");
    let board = g.0.join("c.kicad_pcb");
    std::fs::write(&board, CLEARED_PIN).unwrap();
    let net = g.0.join("c.net");
    std::fs::write(&net, PIN_ONLY_NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&net, &[]).unwrap();
    assert_eq!(pad_pins(&e), vec![(Some("VCC".to_owned()), Some("power_in".to_owned())), (None, None)]);
}

// The report counts net changes and pin-data changes on separate lines.
#[test]
fn report_counts_net_and_pin_changes_separately() {
    let g = guarded("report");
    let board = g.0.join("r.kicad_pcb");
    std::fs::write(&board, BOARD_NO_PIN_DATA).unwrap();
    let net = g.0.join("r.net");
    std::fs::write(
        &net,
        r#"(export (version "E")
  (components (comp (ref "R1") (value "10k") (footprint "L:R") (libsource (lib "lib") (part "PART"))))
  (libparts (libpart (lib "lib") (part "PART")
    (pins (pin (num "1") (name "VCC") (type power_in)) (pin (num "2") (name "~") (type passive)))))
  (nets (net (code 1) (name "VDD") (node (ref "R1") (pin "1")))))"#,
    )
    .unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    let report = e.import_netlist_with(&net, &[]).unwrap();
    assert!(report.contains("; 1 pad nets changed"), "{report}");
    assert!(report.contains("2 pad pin function/type value(s) changed"), "{report}");
}

const BOARD_NO_PIN_DATA: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111113"))))"#;
