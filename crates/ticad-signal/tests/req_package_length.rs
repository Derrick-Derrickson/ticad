//! Pad package (pad-to-die) length and delay in net and path totals (REQ_RTE_072, T3.043).

use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_model::Board;
use ticad_signal::package::package_velocity;
use ticad_signal::{NetMetrics, PinId};

/// Three pads U1.1, U2.1 and U3.1 on net SIG, 10 mm apart, joined by two F.Cu tracks. `{U1}`,
/// `{U2}` and `{U3}` take the package nodes of each pad.
fn text(u1: &str, u2: &str, u3: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-1") (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") {u1} (uuid "pad-1")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-2") (at 10 0)
    (property "Reference" "U2" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") {u2} (uuid "pad-2")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-3") (at 20 0)
    (property "Reference" "U3" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") {u3} (uuid "pad-3")))
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "t-1"))
  (segment (start 10 0) (end 20 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "t-2"))
)
"#
    )
}

fn load(body: &str, tag: &str) -> Board {
    let dir = std::env::temp_dir().join(format!("ticad-sig-package-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("package.kicad_pcb");
    std::fs::write(&p, body).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap().0
}

fn metrics(board: &Board) -> NetMetrics {
    let net = board.net("SIG").unwrap();
    NetMetrics::of(&Snapshot::new(1, Arc::new(board.clone())), net)
}

fn pin(board: &Board, r: &str) -> PinId {
    PinId::from_ref(board, r, "1").unwrap()
}

const NONE: &str = "";

// req: REQ_RTE_072
#[test]
fn req_rte_072_pad_die_length_added_to_net_total() {
    let bare = metrics(&load(&text(NONE, NONE, NONE), "len-bare"));
    assert_eq!(bare.total_length, 20_000_000);

    let board = load(&text("(die_length 1.5)", NONE, "(die_length 0.25)"), "len");
    let m = metrics(&board);
    // The routed part is untouched; the package part is reported separately and added to totals.
    assert_eq!(m.total_length, 20_000_000);
    assert_eq!(m.package.length, 1_750_000);
    assert_eq!(m.total(), 21_750_000);
    // The package delay comes from the board package velocity where no pad delay is given.
    let v = package_velocity(&board.stack);
    assert_eq!(m.package.delay_fs, v.delay_fs(1_500_000) + v.delay_fs(250_000));
    assert!(m.package.delay_fs > 0);
    assert_eq!(m.total_delay_fs(), m.routed_delay_fs + m.package.delay_fs);
    // The via and package terms are separate.
    assert_eq!(m.via_length, 0);

    // The board setting changes the delay of a length-only package, not its length.
    let mut slow = board.clone();
    slow.stack.package_er_eff = Some(1.0);
    let m2 = metrics(&slow);
    assert_eq!(m2.package.length, 1_750_000);
    assert!(m2.package.delay_fs < m.package.delay_fs);
}

// req: REQ_RTE_072
#[test]
fn req_rte_072_pad_delay_used_when_given() {
    // U1 has a delay of 12.5 ps and a length; the delay wins over one derived from the length.
    // U3 has a length only, so its delay is derived.
    let board = load(&text("(die_length 2) (die_delay 12.5)", NONE, "(die_length 1)"), "delay");
    let m = metrics(&board);
    let derived = package_velocity(&board.stack).delay_fs(1_000_000);
    assert_eq!(m.pad_package(pin(&board, "U1")).delay_fs, 12_500);
    assert_eq!(m.pad_package(pin(&board, "U1")).length, 2_000_000);
    assert_eq!(m.pad_package(pin(&board, "U3")).delay_fs, derived);
    assert_eq!(m.package.delay_fs, 12_500 + derived);

    // A delay with no length counts as delay only.
    let board = load(&text("(die_delay 3)", NONE, NONE), "delay-only");
    let m = metrics(&board);
    assert_eq!(m.package.length, 0);
    assert_eq!(m.package.delay_fs, 3_000);
}

// req: REQ_RTE_072
#[test]
fn req_rte_072_path_between_pins_counts_only_its_two_pads() {
    let board = load(&text("(die_length 1) (die_delay 10)", "(die_length 4) (die_delay 40)", "(die_length 0.5)"), "path");
    let m = metrics(&board);
    let (u1, u2, u3) = (pin(&board, "U1"), pin(&board, "U2"), pin(&board, "U3"));

    let p12 = m.path_package(u1, u2).unwrap();
    assert_eq!(p12.length, 5_000_000);
    assert_eq!(p12.delay_fs, 50_000);
    assert_eq!(m.path(u1, u2), Some(10_000_000));
    assert_eq!(m.path_total(u1, u2), Some(15_000_000));
    assert_eq!(m.path_package_delay_fs(u1, u2), Some(50_000));

    // U3 is on the net but not on this path; U1 to U3 does not count U2's package.
    let p13 = m.path_package(u1, u3).unwrap();
    assert_eq!(p13.length, 1_500_000);
    assert_eq!(m.path_total(u1, u3), Some(21_500_000));
    // The order of the two pins does not matter.
    assert_eq!(m.path_package(u3, u1), Some(p13));
    // The whole net counts every pad.
    assert_eq!(m.package.length, 5_500_000);
    // A pad paired with itself counts once.
    assert_eq!(m.path_package(u2, u2).unwrap().length, 4_000_000);
}

// req: REQ_RTE_072
#[test]
fn req_rte_072_term_is_zero_when_properties_are_absent() {
    let board = load(&text(NONE, NONE, NONE), "absent");
    let m = metrics(&board);
    assert_eq!(m.package, Default::default());
    assert_eq!(m.total(), m.total_length + m.via_length);
    assert_eq!(m.total_delay_fs(), m.routed_delay_fs + m.via_delay_fs);
    let (u1, u2) = (pin(&board, "U1"), pin(&board, "U2"));
    assert_eq!(m.path_package(u1, u2), Some(Default::default()));
    assert_eq!(m.path_total(u1, u2), m.path(u1, u2));
}

// req: REQ_RTE_072
#[test]
fn req_rte_072_kicad_die_fields_round_trip_unchanged() {
    let dir = std::env::temp_dir().join(format!("ticad-sig-package-round-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = || -> Result<(), String> {
        let src = dir.join("in.kicad_pcb");
        std::fs::write(&src, text("(die_length 1.5) (die_delay 12.5)", NONE, NONE)).unwrap();
        let mut s = ticad_core::Session::open(&src).map_err(|e| format!("{e:?}"))?;
        // The model reads the fields in KiCad's units.
        let p = &s.board.footprints[0].pads[0];
        assert_eq!((p.pad_to_die, p.pad_to_die_delay), (Some(1_500_000), Some(12_500)));
        let q = &s.board.footprints[1].pads[0];
        assert_eq!((q.pad_to_die, q.pad_to_die_delay), (None, None));

        // Saved without a change, the fields are in the file as they were.
        let same = dir.join("same.kicad_pcb");
        s.save(Some(&same)).map_err(|e| format!("{e:?}"))?;
        let t = std::fs::read_to_string(&same).unwrap();
        assert!(t.contains("(die_length 1.5)") && t.contains("(die_delay 12.5)"), "{t}");

        // A changed value is written to the same fields; a cleared one is removed.
        s.board.footprints[0].pads[0].pad_to_die = Some(2_250_000);
        s.board.footprints[0].pads[0].pad_to_die_delay = None;
        s.board.footprints[2].pads[0].pad_to_die_delay = Some(7_125);
        let changed = dir.join("changed.kicad_pcb");
        s.save(Some(&changed)).map_err(|e| format!("{e:?}"))?;
        let t = std::fs::read_to_string(&changed).unwrap();
        assert!(t.contains("(die_length 2.25)") && !t.contains("(die_delay 12.5)") && t.contains("(die_delay 7.125)"), "{t}");
        let (b, _) = ticad_model::load(&changed).unwrap();
        assert_eq!(b.footprints[0].pads[0].pad_to_die, Some(2_250_000));
        assert_eq!(b.footprints[0].pads[0].pad_to_die_delay, None);
        assert_eq!(b.footprints[2].pads[0].pad_to_die_delay, Some(7_125));
        Ok(())
    };
    let r = run();
    std::fs::remove_dir_all(&dir).ok();
    r.unwrap();
}
