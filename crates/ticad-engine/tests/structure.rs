//! Building a board from nothing: outline, footprints from a netlist (with pin/pad checks),
//! a placement table, and repair of copied footprints that share uuids.
use std::path::{Path, PathBuf};
use ticad_engine::{Engine, Outline};

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Resistor_SMD:R_0603_1608Metric")
      (property (name "LCSC") (value "C25804")) (property (name "description") (value "x")))
    (comp (ref "R2") (value "1k") (footprint "Resistor_SMD:R_0603_1608Metric"))
    (comp (ref "C1") (value "100nF") (footprint "Capacitor_SMD:C_0603_1608Metric"))
    (comp (ref "X1") (value "?") (footprint "NoSuchLib:NoSuchFootprint")))
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")) (node (ref "C1") (pin "1")))
    (net (code "2") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))
    (net (code "3") (name "GND") (node (ref "R2") (pin "2")) (node (ref "C1") (pin "2")) (node (ref "C1") (pin "3")))))
"#;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-structure-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn have_kicad_libs() -> bool {
    Path::new("/usr/share/kicad/footprints/Resistor_SMD.pretty/R_0603_1608Metric.kicad_mod").exists()
}

#[test]
fn board_from_netlist_outline_and_table() {
    if !have_kicad_libs() {
        eprintln!("KiCad footprint libraries not installed; skipping");
        return;
    }
    let d = scratch("build");
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    std::fs::write(d.join("b.net"), NETLIST).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let r = e.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 30.0, y1: 20.0, r: 1.0 }).unwrap();
    assert!(r.contains("30x20 mm"), "{r}");
    let r = e.import_netlist_with(&d.join("b.net"), &[]).unwrap();
    eprintln!("{r}");
    assert!(r.contains("added 3 footprint(s)"), "{r}");
    assert!(r.contains("NoSuchLib:NoSuchFootprint for X1"), "{r}");
    assert!(r.contains("PIN/PAD MISMATCH") && r.contains("C1.3"), "{r}");
    let b = e.board().unwrap();
    // Distinct uuids, nets on pads, sourcing field carried over, parts beside the outline.
    let mut ids: Vec<&str> = b.footprints.iter().map(|f| f.uuid.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!(r1.lcsc(), Some("C25804"));
    assert!(r1.prop("description").is_none(), "design-level fields stay off the footprint");
    assert!(b.footprints.iter().all(|f| ticad_model::to_mm(f.pos.x) > 30.0), "new parts go beside the board");
    assert_eq!(b.net_name(r1.pads[0].net), "VCC");
    assert_eq!(ticad_engine::unrouted_count(b), 3);

    // Placement table (header, rotation, a bad row).
    std::fs::write(d.join("place.csv"), "Ref,X,Y,Rot\nR1,10,10,90\nR2,15,10\nC1,20,10,0\nQ9,1,1,0\n").unwrap();
    let r = e.place_table(&d.join("place.csv")).unwrap();
    assert!(r.contains("placed 3 footprint(s)") && r.contains("no footprint Q9"), "{r}");
    let b = e.board().unwrap();
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!((ticad_model::to_mm(r1.pos.x), ticad_model::to_mm(r1.pos.y), r1.angle), (10.0, 10.0, 90.0));

    // Saved and reopened: same nets (the numbered-net format writes pad nets with their names).
    e.save(None).unwrap();
    let text = std::fs::read_to_string(&board).unwrap();
    assert!(text.contains("(gr_arc"), "rounded outline");
    assert!(!text.contains("(net 1)\n\t\t\t(uuid") || text.contains("(net 1 \""), "pad nets carry names");
    let mut e2 = Engine::new();
    e2.open(&board).unwrap();
    let b2 = e2.board().unwrap();
    assert_eq!(ticad_engine::unrouted_count(b2), 3);
    assert_eq!(b2.footprints.iter().find(|f| f.reference == "R1").unwrap().lcsc(), Some("C25804"));
    assert!(ticad_route::board_outline(b2).is_some(), "closed outline");
    // Importing again changes nothing.
    let r = e2.import_netlist_with(&d.join("b.net"), &[]).unwrap();
    assert!(r.contains("0 pad nets changed") && !r.contains("added"), "{r}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn copied_footprints_with_shared_uuids_are_repaired() {
    if !have_kicad_libs() {
        return;
    }
    let d = scratch("dups");
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    std::fs::write(d.join("b.net"), NETLIST).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.import_netlist_with(&d.join("b.net"), &[]).unwrap();
    e.save(None).unwrap();
    // Copy R2's footprint text twice as R7 and R8, uuids and all (what a naive seed script does).
    let text = std::fs::read_to_string(&board).unwrap();
    let i = text.find("(property \"Reference\" \"R2\"").unwrap();
    let start = text[..i].rfind("\n\t(footprint ").unwrap() + 1;
    let mut depth = 0;
    let mut end = start;
    for (k, c) in text[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = start + k + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let blk = &text[start..end];
    let copies = format!("\n{}\n{}", blk.replace("\"R2\"", "\"R7\""), blk.replace("\"R2\"", "\"R8\""));
    std::fs::write(&board, format!("{}{}{}", &text[..end], copies, &text[end..])).unwrap();

    let mut e = Engine::new();
    let info = e.open(&board).unwrap();
    assert!(info.contains("duplicate uuid"), "{info}");
    let before = e.board().unwrap().footprints.iter().find(|f| f.reference == "R2").unwrap().pos;
    e.place("R7", Some(5.0), Some(5.0), None).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.footprints.iter().find(|f| f.reference == "R2").unwrap().pos, before, "moving a copy moved the original");
    e.save(None).unwrap();
    let mut e2 = Engine::new();
    let info = e2.open(&board).unwrap();
    assert!(!info.contains("duplicate uuid"), "the repair was saved: {info}");
    let _ = std::fs::remove_dir_all(&d);
}
