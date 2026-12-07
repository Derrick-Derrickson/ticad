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

/// A temporary directory, removed when the guard is dropped (also on a failing assertion).
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    let d = std::env::temp_dir().join(format!("ticad-structure-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Scratch(d)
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
    assert_eq!(r1.prop("lcsc"), Some("C25804"));
    assert_eq!(r1.prop("description"), Some("x"), "netlist fields are carried by default");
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
    assert_eq!(b2.footprints.iter().find(|f| f.reference == "R1").unwrap().prop("lcsc"), Some("C25804"));
    assert!(ticad_route::board_outline(b2).is_some(), "closed outline");
    // Importing again changes nothing.
    let r = e2.import_netlist_with(&d.join("b.net"), &[]).unwrap();
    assert!(r.contains("0 pad nets changed") && !r.contains("added"), "{r}");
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
}

const BLANK4: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(4 "In1.Cu" power)
		(6 "In2.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
)
"#;

/// Two resistors with walls of another net between them on F.Cu and B.Cu: the only way across
/// is an inner layer. In1 is a `power` plane, so auto-routing must use In2 (and never In1); a
/// rule area on In2 that bans tracks but allows vias must still let vias through.
#[test]
fn auto_routing_keeps_off_planes_and_honours_rule_areas() {
    if !have_kicad_libs() {
        return;
    }
    let d = scratch("planes");
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK4).unwrap();
    std::fs::write(
        d.join("b.net"),
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "1k") (footprint "Resistor_SMD:R_0603_1608Metric"))
    (comp (ref "R2") (value "1k") (footprint "Resistor_SMD:R_0603_1608Metric"))
    (comp (ref "R3") (value "1k") (footprint "Resistor_SMD:R_0603_1608Metric")))
  (nets (net (code "1") (name "SIG") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))
        (net (code "2") (name "WALL") (node (ref "R3") (pin "1")))))
"#,
    )
    .unwrap();
    std::fs::write(d.join("p.csv"), "ref,x,y\nR1,5,10\nR2,25,10\nR3,40,40\n").unwrap();
    let setup = |extra: &str| -> Engine {
        let mut e = Engine::new();
        e.open(&board).unwrap();
        e.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: 30.0, y1: 20.0, r: 0.0 }).unwrap();
        e.import_netlist_with(&d.join("b.net"), &[]).unwrap();
        e.place_table(&d.join("p.csv")).unwrap();
        // Walls across the board on both outer layers.
        for l in ["F.Cu", "B.Cu"] {
            e.route_begin("15,1", Some(l), Some(0.5), Some("WALL")).unwrap();
            let w = e.route_to(15.0, 19.0).unwrap();
            assert!(!w.is_error, "{}", w.text);
            e.route_commit().unwrap();
        }
        if !extra.is_empty() {
            e.save(None).unwrap();
            let t = std::fs::read_to_string(&board).unwrap();
            let i = t.rfind(')').unwrap();
            std::fs::write(&board, format!("{}{extra}\n{}", &t[..i], &t[i..])).unwrap();
            e.open(&board).unwrap();
        }
        e
    };
    let sig_unrouted = |e: &Engine| {
        let b = e.board().unwrap();
        ticad_engine::ratsnest_nets(b).iter().filter(|n| b.net_name(**n) == "SIG").count()
    };
    let tracks_on = |e: &Engine, l: &str| e.board().unwrap().tracks.iter().filter(|t| t.layer.name() == l && e.board().unwrap().net_name(t.net) == "SIG").count();

    // 1. In1 is `power`: fin must cross on In2.
    let mut e = setup("");
    std::fs::copy(&board, d.join("base.kicad_pcb")).unwrap();
    let r = e.finish(60.0, false).unwrap();
    eprintln!("{r}");
    assert_eq!(sig_unrouted(&e), 0, "{r}");
    assert_eq!(tracks_on(&e, "In1.Cu"), 0, "routed on the power plane");
    assert!(tracks_on(&e, "In2.Cu") > 0);

    // 2. The same with In2 banned for tracks by a rule area that allows vias: nothing can
    // cross, and nothing lands on In1 or In2. A via inside the area is still accepted.
    std::fs::copy(d.join("base.kicad_pcb"), &board).unwrap();
    let area = r#"	(zone (net 0) (net_name "") (layers "In2.Cu") (uuid "0a0a0a0a-0000-4000-8000-000000000001") (name "noTracks")
		(hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
		(polygon (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20))))"#;
    let mut e = setup(area);
    let r = e.finish(30.0, false).unwrap();
    eprintln!("{r}");
    assert_eq!(tracks_on(&e, "In1.Cu") + tracks_on(&e, "In2.Cu"), 0, "{r}");
    assert_eq!(sig_unrouted(&e), 1);
    e.route_begin("R1.2", Some("F.Cu"), None, None).unwrap();
    assert!(!e.route_to(8.0, 10.0).unwrap().is_error);
    let v = e.route_via(Some("B.Cu")).unwrap();
    assert!(!v.is_error, "a via in a rule area that allows vias: {}", v.text);
    let _ = e.route_abort();
}

/// `netclass B nets=GND` after `netclass A nets=GND` moves GND to B (its values apply); `also=`
/// adds a net to a class while it stays in its others, and the reply says which class applies.
#[test]
fn netclass_reassign_moves_the_net_and_also_adds() {
    let d = scratch("netclass");
    let board = d.join("b.kicad_pcb");
    std::fs::write(&board, BLANK.replace("(net 0 \"\")", "(net 0 \"\")\n\t(net 1 \"GND\")\n\t(net 2 \"/I2C_SDA\")")).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let set = |e: &mut Engine, name: &str, s: &str| {
        let words: Vec<&str> = s.split_whitespace().collect();
        e.set_netclass(name, &ticad_engine::structure::NetclassSettings::parse(&words).unwrap()).unwrap()
    };
    let r = set(&mut e, "A", "clearance=0.3 nets=GND");
    assert!(r.contains("1 net(s) in it, 1 with it as their first class"), "{r}");
    let r = set(&mut e, "B", "clearance=0.5 nets=GND");
    assert!(r.contains("1 net(s) in it, 1 with it as their first class"), "{r}");
    let n = e.net("GND").unwrap();
    assert!(n.starts_with("net GND: class B, Default clearance 0.5"), "{n}");
    // A keeps no pattern for GND.
    let r = set(&mut e, "A", "");
    assert!(r.contains("0 net(s) in it"), "{r}");
    // also=: the net is in both; A (priority 0) is first, so its clearance applies.
    let r = set(&mut e, "B", r"also=/I2C_S[DC]A");
    assert!(r.contains("2 net(s) in it, 2 with it as their first class"), "{r}");
    let r = set(&mut e, "A", "also=/I2C_.*");
    assert!(r.contains("1 net(s) in it, 1 with it as their first class"), "{r}");
    let n = e.net("/I2C_SDA").unwrap();
    assert!(n.starts_with("net /I2C_SDA: class A, B, Default clearance 0.3"), "{n}");
    // The project keeps both entries for the shared net, one for the moved one. The project file
    // is written by the save.
    e.save(None).unwrap();
    let pro = std::fs::read_to_string(board.with_extension("kicad_pro")).unwrap();
    assert_eq!(pro.matches("\"GND\"").count(), 1, "{pro}");
}

// req: REQ_LIB_061
#[test]
fn board_only_footprints_are_kept_and_not_reported_as_extra() {
    let d = scratch("boardonly");
    let board = d.join("b.kicad_pcb");
    let fp = |r: &str, attr: &str| {
        format!(
            "(footprint \"Lib:{r}\" (layer \"F.Cu\") (at 5 5) (uuid \"u-{r}\") {attr}\n(property \"Reference\" \"{r}\") (property \"Value\" \"v\")\n(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"VCC\")))\n"
        )
    };
    let text = BLANK.replacen("(net 0 \"\")", &format!("(net 0 \"\")\n(net 1 \"VCC\")\n{}{}{}", fp("R1", ""), fp("H1", "(attr board_only exclude_from_bom)"), fp("R9", "")), 1);
    std::fs::write(&board, text).unwrap();
    let net = r#"(export (version "E") (components (comp (ref "R1") (value "10k") (footprint "Lib:R1"))) (nets (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))))"#;
    std::fs::write(d.join("b.net"), net).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let r = e.import_netlist_with(&d.join("b.net"), &[]).unwrap();
    let extra_line = r.lines().find(|l| l.contains("on the board but not in the netlist")).unwrap_or_else(|| panic!("{r}"));
    assert!(extra_line.contains("R9") && !extra_line.contains("H1"), "{r}");
    let b = e.board().unwrap();
    let h1 = b.footprints.iter().find(|f| f.reference == "H1").expect("board-only footprint kept");
    assert!(h1.is_board_only() && h1.pads.len() == 1);
    assert_eq!(b.net_name(h1.pads[0].net), "VCC", "pads and nets untouched");
}

// req: REQ_LIB_051
#[test]
fn footprint_attributes_survive_save_and_reload() {
    let d = scratch("attrs");
    let board = d.join("b.kicad_pcb");
    let text = BLANK.replacen(
        "(net 0 \"\")",
        "(net 0 \"\")\n(footprint \"Lib:X\" (layer \"F.Cu\") (at 5 5) (uuid \"u1\") (attr smd board_only exclude_from_pos_files exclude_from_bom dnp allow_missing_courtyard allow_soldermask_bridges future_word)\n(property \"Reference\" \"H1\") (property \"Value\" \"v\"))\n",
        1,
    );
    std::fs::write(&board, text).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let before = e.board().unwrap().footprints[0].attrs.clone();
    assert_eq!(before.unknown, vec!["future_word".to_owned()]);
    assert!(before.board_only && before.dnp && before.exclude_from_pos_files);
    e.save(None).unwrap();
    let mut e2 = Engine::new();
    e2.open(&board).unwrap();
    assert_eq!(e2.board().unwrap().footprints[0].attrs, before);
}
