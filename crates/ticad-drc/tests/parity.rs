//! T2.524: Netlist parity (REQ_RUL_112) and footprint net check (REQ_BRD_212).

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::checks::parity::{
    AttributeMismatch, BoardComponentRef, DuplicateComponent, MissingComponent, NetlistDiff,
    NetlistParity, PadNetMismatch,
};
use ticad_drc::{DrcMode, DrcOptions, Severity};
use ticad_geom::CopperIndex;
use ticad_model::{read, Board};
use ticad_sexpr::parse;

fn sample_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 10 10)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
  )
  (footprint "TestLib:C_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 20 10)
    (property "Reference" "C1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "Value" "100n" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000205"))
  )
)
"#;
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

// req: REQ_RUL_112
#[test]
fn req_rul_112_missing_extra_duplicate_components_and_pad_net_and_attribute_mismatches_reported() {
    let b = sample_board();
    let idx = CopperIndex::build(&b);
    let diff = NetlistDiff {
        missing_components: vec![MissingComponent {
            reference: "U1".into(),
            lib_id: "Package_SO:SOIC-8".into(),
            detail: "not on board".into(),
        }],
        extra_components: vec![BoardComponentRef {
            fp_idx: 1,
            reference: "C1".into(),
        }],
        duplicate_components: vec![DuplicateComponent {
            reference: "R1".into(),
            fp_idx: Some(0),
            detail: "duplicate in netlist: R1 (2x)".into(),
        }],
        pad_net_mismatches: vec![PadNetMismatch {
            fp_idx: 0,
            pad_idx: Some(0),
            reference: "R1".into(),
            pad: "1".into(),
            board_net: "VCC".into(),
            netlist_net: "GND".into(),
        }],
        attribute_mismatches: vec![AttributeMismatch {
            fp_idx: 0,
            reference: "R1".into(),
            attribute: "Value".into(),
            board_value: "10k".into(),
            netlist_value: "4k7".into(),
        }],
        no_connect_pads: Default::default(),
    };

    let parity = NetlistParity::Compared(diff);
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts).with_parity(Some(&parity)), None);

    assert!(v.iter().any(|x| x.kind == "missing_footprint" && x.rule.contains("U1")), "expected missing U1: {v:?}");
    assert!(v.iter().any(|x| x.kind == "extra_footprint" && x.rule.contains("C1")), "expected extra C1: {v:?}");
    assert!(v.iter().any(|x| x.kind == "duplicate_footprint" && x.rule.contains("R1")), "expected duplicate R1: {v:?}");
    assert!(v.iter().any(|x| x.kind == "net_conflict" && x.rule.contains("R1.1")), "expected pad net mismatch R1.1: {v:?}");
    assert!(v.iter().any(|x| x.kind == "schematic_parity" && x.rule.contains("R1") && x.rule.contains("Value")), "expected attribute mismatch R1 Value: {v:?}");
}

// req: REQ_BRD_212
#[test]
fn req_brd_212_pad_without_net_and_pad_with_unexpected_net_reported() {
    let b = sample_board();
    let idx = CopperIndex::build(&b);
    // R1.2 has no net on the board; R1.1 has net "VCC" on the board while netlist expects "GND".
    let diff = NetlistDiff {
        pad_net_mismatches: vec![PadNetMismatch {
            fp_idx: 0,
            pad_idx: Some(0),
            reference: "R1".into(),
            pad: "1".into(),
            board_net: "VCC".into(),
            netlist_net: "GND".into(),
        }],
        ..Default::default()
    };

    let parity = NetlistParity::Compared(diff);
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts).with_parity(Some(&parity)), None);

    let fp_net: Vec<_> = v.iter().filter(|x| x.kind == "footprint_net").collect();
    assert!(
        fp_net.iter().any(|x| x.rule.contains("R1.2") && x.rule.contains("no net")),
        "expected pad without net for R1.2, got: {fp_net:?}"
    );
    assert!(
        fp_net.iter().any(|x| x.rule.contains("R1.1") && x.rule.contains("unexpected net")),
        "expected pad with unexpected net for R1.1, got: {fp_net:?}"
    );
}

#[test]
fn board_equal_to_netlist_reports_nothing() {
    let mut b = sample_board();
    // Assign a net to R1.2 so every pad has a net.
    b.footprints[0].pads[1].net = b.footprints[1].pads[1].net;
    let idx = CopperIndex::build(&b);
    let parity = NetlistParity::Compared(NetlistDiff::default());
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts).with_parity(Some(&parity)), None);

    let parity_violations: Vec<_> = v
        .iter()
        .filter(|x| {
            matches!(
                x.kind,
                "missing_footprint"
                    | "extra_footprint"
                    | "duplicate_footprint"
                    | "net_conflict"
                    | "schematic_parity"
                    | "footprint_net"
            )
        })
        .collect();
    assert!(parity_violations.is_empty(), "expected no parity violations, got: {parity_violations:?}");
}

#[test]
fn no_netlist_imported_reports_once_as_information() {
    let mut b = sample_board();
    b.footprints[0].pads[1].net = b.footprints[1].pads[1].net;
    let idx = CopperIndex::build(&b);
    let parity = NetlistParity::NoNetlist;
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts).with_parity(Some(&parity)), None);

    let info: Vec<_> = v.iter().filter(|x| x.kind == "schematic_parity").collect();
    assert_eq!(info.len(), 1, "expected exactly 1 informational violation, got: {info:?}");
    assert_eq!(info[0].severity, Severity::Warning);
    assert!(info[0].rule.contains("no netlist"), "got: {}", info[0].rule);
}

#[test]
fn footprint_net_exempts_mounting_shield_mp_pads() {
    let mut b = sample_board();
    b.footprints[0].pads[1].net = b.footprints[1].pads[1].net;
    let mut mp = b.footprints[0].pads[1].clone();
    mp.number = "MP1".into();
    mp.net = ticad_model::NetId(0);
    mp.uuid = "00000000-0000-0000-0000-000000000106".into();
    b.footprints[0].pads.push(mp);

    let idx = CopperIndex::build(&b);
    let parity = NetlistParity::Compared(NetlistDiff::default());
    let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts).with_parity(Some(&parity)), None);
    let fp_net: Vec<_> = v.iter().filter(|x| x.kind == "footprint_net").collect();
    assert!(fp_net.is_empty(), "MP1 pad should be exempted: {fp_net:?}");
}
