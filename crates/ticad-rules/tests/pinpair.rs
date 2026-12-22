//! Pin pairs (T1.074): REQ_RUL_039 and REQ_RTE_075. A pin pair is a rule target: length and delay
//! rules whose condition is `A.inPinPair('name')` apply between its two pads.
use std::path::PathBuf;

use ticad_core::Session;
use ticad_geom::ItemRef;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::Pad;
use ticad_model::padstack::Padstack;
use ticad_model::board::{NetId, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint};
use ticad_model::units::Point;
use ticad_model::Board;
use ticad_rules::pinpair::{current, define, pads, pairs_on_net, PinPairError};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind};

fn pad(number: &str, uuid: &str, net: NetId) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: uuid.into(),
    }
}

fn footprint(reference: &str, uuid: &str, pads: Vec<Pad>) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "X:Y".into(),
        reference: reference.into(),
        value: String::new(),
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        uuid: uuid.into(),
    }
}

/// U1 (pads 1 on SIG, 2 on OTHER); R1, R2 (pad 1 on SIG); R3 (pad 1 on OTHER); R4 (pad 1 on SIG,
/// with no UUID).
fn board() -> Board {
    let mut b = Board::new();
    let sig = b.intern_net("SIG");
    let other = b.intern_net("OTHER");
    b.footprints.push(footprint("U1", "fu", vec![pad("1", "u1-1", sig), pad("2", "u1-2", other)]));
    b.footprints.push(footprint("R1", "fr1", vec![pad("1", "r1-1", sig)]));
    b.footprints.push(footprint("R2", "fr2", vec![pad("1", "r2-1", sig)]));
    b.footprints.push(footprint("R3", "fr3", vec![pad("1", "r3-1", other)]));
    b.footprints.push(footprint("R4", "fr4", vec![pad("1", "", sig)]));
    b
}

/// A subject that is the net `n` (a stand-in item with no geometry).
fn net_subject(n: NetId) -> Subject<'static> {
    Subject { item: ItemRef::Track(u32::MAX), net: n, prims: &[] }
}

/// Two pin pairs on SIG and a rule for each. `near` (U1.1 to R1.1) has a length and a delay limit;
/// `far` (U1.1 to R2.1) has a length limit only. A disabled rule and a later enabled one for `far`
/// check that enable and priority apply.
const PAIR_RULES: &str = "\
(rule \"near-len\" (constraint length (max 20mm)) (condition \"A.inPinPair('near')\"))
(rule \"near-dly\" (constraint delay (min 1000ps) (max 2000ps)) (condition \"A.inPinPair('near')\") (severity warning))
(rule \"far-len\" (constraint length (max 50mm)) (condition \"A.inPinPair('far')\"))
(rule \"far-off\" (constraint length (max 99mm)) (condition \"A.inPinPair('far')\") (enabled no))
(rule \"far-len2\" (constraint length (max 60mm)) (condition \"A.inPinPair('far') && A.NetName == 'SIG'\"))";

fn two_pairs(b: &mut Board) {
    define(b, "near", "SIG", ("U1", "1"), ("R1", "1")).unwrap();
    define(b, "far", "SIG", ("U1", "1"), ("R2", "1")).unwrap();
    b.custom_rules = PAIR_RULES.to_owned();
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_rule_targets_pin_pair_within_net() {
    let mut b = board();
    define(&mut b, "u1_r1", "SIG", ("U1", "1"), ("R1", "1")).unwrap();
    b.custom_rules = "(rule \"u1-r1\" (constraint length (max 20mm)) (condition \"A.inPinPair('u1_r1')\"))".to_owned();
    // The pair resolves to the two pads it names, not to the whole net.
    let (from, to) = pads(&b, &b.pin_pairs[0]).expect("pads resolve");
    assert_eq!(b.footprints[from.0].reference, "U1");
    assert_eq!(b.footprints[from.0].pads[from.1].uuid, "u1-1");
    assert_eq!(b.footprints[to.0].reference, "R1");
    assert_eq!(b.footprints[to.0].pads[to.1].uuid, "r1-1");
    // R2 is on the same net but is not in the pair, so the pair's rule does not reach it.
    assert_eq!(pairs_on_net(&b, "SIG").len(), 1);
    assert!(pairs_on_net(&b, "OTHER").is_empty());
    // The rule resolves for the pair...
    let r = Resolver::new(&b);
    let lim = r.pin_pair_limits(&b, "u1_r1").unwrap();
    assert_eq!(lim.length.as_ref().unwrap().rule, "u1-r1");
    assert_eq!(lim.length.as_ref().unwrap().values.max, Some(20_000_000));
    assert!(lim.delay.is_none());
    assert!(r.pin_pair_limits(&b, "missing").is_none());
    // ...and not for the net: the rule is not a whole-net limit.
    let sig = b.net("SIG").unwrap();
    assert_eq!(r.value(&b, &RuleKind::Length, net_subject(sig), None).max, None);
    // Definition errors: a pad not on the net, a missing pad, the same pad twice, a pad with no
    // UUID, a taken name, an unknown net. Nothing is stored for any of them.
    assert_eq!(
        define(&mut b, "bad", "SIG", ("U1", "2"), ("R1", "1")),
        Err(PinPairError::PadNotOnNet { reference: "U1".into(), number: "2".into(), net: "SIG".into() })
    );
    assert_eq!(define(&mut b, "bad", "SIG", ("R9", "1"), ("R1", "1")), Err(PinPairError::NoPad { reference: "R9".into(), number: "1".into() }));
    assert_eq!(define(&mut b, "bad", "SIG", ("R1", "1"), ("R1", "1")), Err(PinPairError::SamePad));
    assert_eq!(
        define(&mut b, "bad", "SIG", ("R4", "1"), ("R1", "1")),
        Err(PinPairError::NoUuid { reference: "R4".into(), number: "1".into() })
    );
    assert_eq!(define(&mut b, "u1_r1", "SIG", ("R1", "1"), ("R2", "1")), Err(PinPairError::NameTaken("u1_r1".into())));
    assert_eq!(define(&mut b, "x", "NOPE", ("R1", "1"), ("R2", "1")), Err(PinPairError::UnknownNet("NOPE".into())));
    assert_eq!(b.pin_pairs.len(), 1);
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_pin_pair_follows_reannotation_by_uuid() {
    let mut b = board();
    define(&mut b, "u1_r1", "SIG", ("U1", "1"), ("R1", "1")).unwrap();
    // The user renames R1 to R7 and the footprint keeps its UUID: the pair still finds the pad,
    // and its stored name follows the board.
    b.footprints[1].reference = "R7".into();
    let (_, to) = pads(&b, &b.pin_pairs[0]).expect("pair still resolves");
    assert_eq!(b.footprints[to.0].reference, "R7");
    assert_eq!(b.footprints[to.0].pads[to.1].uuid, "r1-1");
    assert_eq!(current(&b, &b.pin_pairs[0]).to.reference, "R7");
    assert_eq!(current(&b, &b.pin_pairs[0]).to.number, "1");
    // A pad whose UUID is gone no longer resolves, rather than matching a different pad.
    b.footprints[1].pads[0].uuid = "gone".into();
    assert!(pads(&b, &b.pin_pairs[0]).is_none());
}

// req: REQ_RTE_075
#[test]
fn req_rte_075_length_and_delay_rules_between_pin_pair() {
    let mut b = board();
    two_pairs(&mut b);
    let r = Resolver::new(&b);
    // Two pin pairs of the same net carry different limits.
    let near = r.pin_pair_limits(&b, "near").unwrap();
    let far = r.pin_pair_limits(&b, "far").unwrap();
    assert_eq!(near.length.as_ref().unwrap().values.max, Some(20_000_000));
    assert_eq!(near.length.as_ref().unwrap().rule, "near-len");
    let dly = near.delay.as_ref().unwrap();
    assert_eq!(dly.values.min, Some(1000));
    assert_eq!(dly.values.max, Some(2000));
    assert_eq!(dly.severity, ticad_rules::Severity::Warning);
    assert!(far.delay.is_none());
    // The last enabled length rule for `far` wins: the disabled one is skipped, and the
    // later one with `A.NetName` on SIG takes over from the earlier one.
    assert_eq!(far.length.as_ref().unwrap().rule, "far-len2");
    assert_eq!(far.length.as_ref().unwrap().values.max, Some(60_000_000));
    // The pair's pads are the ones named by the definition.
    let (_, to) = pads(&b, &far.pair).unwrap();
    assert_eq!(b.footprints[to.0].reference, "R2");
}

// req: REQ_RTE_075
#[test]
fn req_rte_075_pin_pair_limits_saved_and_reloaded_through_board_file() {
    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("ticad_pinpair_rules-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = Guard(dir.clone());
    let src = dir.join("in.kicad_pcb");
    std::fs::write(&src, BOARD_FILE).unwrap();

    let mut s = Session::open(&src).unwrap();
    define(&mut s.board, "near", "SIG", ("U1", "1"), ("R1", "1")).unwrap();
    define(&mut s.board, "far", "SIG", ("U1", "1"), ("R2", "1")).unwrap();
    s.board.custom_rules = PAIR_RULES.to_owned();
    let before = Resolver::new(&s.board).pin_pair_limits(&s.board, "far").unwrap();

    // Saved through the board writer and reloaded through the board reader: the pairs and their
    // pads come back, and the rules (which live in the rules file) resolve the same way.
    let out = dir.join("out.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("pin_pairs"), "{text}");
    let mut back = Session::open(&out).unwrap();
    assert_eq!(back.board.pin_pairs, s.board.pin_pairs);
    back.board.custom_rules = PAIR_RULES.to_owned();
    let (_, to) = pads(&back.board, &back.board.pin_pairs[1]).expect("reloaded pads resolve");
    assert_eq!(back.board.footprints[to.0].reference, "R2");
    assert_eq!(Resolver::new(&back.board).pin_pair_limits(&back.board, "far").unwrap(), before);

    // Saving again without changes writes the same pin pairs.
    let out2 = dir.join("out2.kicad_pcb");
    back.save(Some(&out2)).unwrap();
    assert_eq!(Session::open(&out2).unwrap().board.pin_pairs, s.board.pin_pairs);
}

const BOARD_FILE: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "OTHER")
  (footprint "X:Y" (layer "F.Cu") (uuid "fu")
    (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 0.8 0.6) (layers "F.Cu") (net 1 "SIG") (uuid "u1-1"))
    (pad "2" smd rect (at 1 0) (size 0.8 0.6) (layers "F.Cu") (net 2 "OTHER") (uuid "u1-2"))
  )
  (footprint "X:Y" (layer "F.Cu") (uuid "fr1")
    (at 5 0)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 0.8 0.6) (layers "F.Cu") (net 1 "SIG") (uuid "r1-1"))
  )
  (footprint "X:Y" (layer "F.Cu") (uuid "fr2")
    (at 10 0)
    (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 0.8 0.6) (layers "F.Cu") (net 1 "SIG") (uuid "r2-1"))
  )
)
"#;
