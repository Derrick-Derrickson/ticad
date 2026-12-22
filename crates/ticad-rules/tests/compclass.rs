//! Component classes, placement side and rotation limits (REQ_RUL_032, REQ_BRD_156, REQ_BRD_158,
//! REQ_LIB_055): a footprint carries its classes, scopes select them, and the resolver answers
//! which sides and rotations a component may take.

use std::path::Path;

use ticad_model::read::read_footprint_file;
use ticad_model::*;
use ticad_rules::file::parse_rules_checked;
use ticad_rules::compclass::Side;
use ticad_rules::Resolver;

fn pad(net: NetId) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point::default(),
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::EMPTY,
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: "p-1".into(),
    }
}

fn footprint(reference: &str, classes: &[&str], net: NetId) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos: Point::default(),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad(net)],
        graphics: vec![],
        private_layers: Vec::new(),
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: classes.iter().map(|c| c.to_string()).collect(),
        uuid: format!("fp-{reference}"),
    }
}

/// Two footprints: R1 in class Power, R2 in none; both on one net.
fn board(rules: &str) -> Board {
    let mut b = Board::new();
    let net = b.intern_net("SIG");
    b.footprints.push(footprint("R1", &["Power"], net));
    b.footprints.push(footprint("R2", &[], net));
    b.custom_rules = rules.to_owned();
    b
}

// req: REQ_LIB_055
#[test]
fn req_lib_055_footprint_carries_component_class() {
    // KiCad 9 writes one `component_classes` node holding a `class` node per class.
    let src = r#"(footprint "Lib:R_0603" (version 20240108) (layer "F.Cu")
        (uuid "11111111-2222-3333-4444-555555555555")
        (component_classes (class "Power") (class "Analog"))
        (pad "1" smd rect (at 0 0) (size 0.8 0.6) (layers "F.Cu" "F.Paste" "F.Mask")))"#;
    let (fp, _) = read_footprint_file(src).unwrap();
    assert_eq!(fp.component_class, vec!["Power".to_owned(), "Analog".to_owned()]);
    // A footprint without the node has no classes.
    let bare = src.replace(r#"(component_classes (class "Power") (class "Analog"))"#, "");
    assert!(read_footprint_file(&bare).unwrap().0.component_class.is_empty());
}

// req: REQ_LIB_055
#[test]
fn req_lib_055_corpus_board_loads_component_classes() {
    // jetson-agx-thor-baseboard is a KiCad 9 board whose footprints carry component classes.
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb");
    let (b, _) = ticad_model::load(&p).unwrap();
    let classed: Vec<_> = b.footprints.iter().filter(|f| !f.component_class.is_empty()).collect();
    assert!(!classed.is_empty(), "no footprint of the board loaded a component class");
    assert!(classed.iter().any(|f| f.component_class == ["DCDC_20V".to_owned()]));
}

// req: REQ_RUL_032
#[test]
fn req_rul_032_scopes_select_component_classes() {
    let b = board(
        "(rule \"power_top\" (constraint allowed_side (allowed top)) (condition \"A.ComponentClass == 'Power'\"))\n\
         (rule \"pow_glob\" (constraint allowed_rotation (allowed 0 180)) (condition \"A.ComponentClass == 'Pow*'\"))",
    );
    let r = Resolver::new(&b);
    // The class is read from the footprint: R1 matches by exact name and by glob, R2 matches neither.
    assert!(r.placement_limits(&b, 0).side.is_some());
    assert!(r.placement_limits(&b, 0).rotation.is_some());
    assert!(r.placement_limits(&b, 1).side.is_none());
    assert!(r.placement_limits(&b, 1).rotation.is_none());
}

// req: REQ_RUL_032
#[test]
fn req_rul_032_has_component_class_function() {
    // KiCad's scope function: true when one of the footprint's classes matches.
    let b = board(
        "(rule \"analog_top\" (constraint allowed_side (allowed top)) (condition \"A.hasComponentClass('Analog')\"))\n\
         (rule \"power_bottom\" (constraint allowed_side (allowed bottom)) (condition \"A.hasComponentClass('Power')\"))",
    );
    let r = Resolver::new(&b);
    // R1 is in Power only: the later rule (bottom) applies, Analog does not hold.
    assert!(r.placement_limits(&b, 0).allows(Side::Bottom, 0.0));
    assert!(!r.placement_limits(&b, 0).allows(Side::Top, 0.0));
    // R2 has no class: unlimited.
    assert!(r.placement_limits(&b, 1).allows(Side::Top, 0.0));
}

// req: REQ_BRD_156
#[test]
fn req_brd_156_component_restricted_to_a_side() {
    let b = board("(rule \"r1_top\" (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R1'\"))");
    let r = Resolver::new(&b);
    let lim = r.placement_limits(&b, 0);
    assert!(lim.allows(Side::Top, 0.0));
    assert!(!lim.allows(Side::Bottom, 0.0));
    // R2 is not named, so it keeps both sides.
    assert!(r.placement_limits(&b, 1).allows(Side::Bottom, 0.0));
    // A later rule wins over an earlier one for the same component.
    let b = board(
        "(rule \"a\" (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R1'\"))\n\
         (rule \"b\" (constraint allowed_side (allowed bottom)) (condition \"A.Reference == 'R1'\"))",
    );
    assert!(Resolver::new(&b).placement_limits(&b, 0).allows(Side::Bottom, 0.0));
    assert!(!Resolver::new(&b).placement_limits(&b, 0).allows(Side::Top, 0.0));
    // Severity ignore switches the limit off, as for every other rule.
    let b = board("(rule \"r1_top\" (severity ignore) (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R1'\"))");
    assert!(Resolver::new(&b).placement_limits(&b, 0).allows(Side::Bottom, 0.0));
}

// req: REQ_BRD_156
#[test]
fn req_brd_156_footprint_without_pads_is_limited_by_reference() {
    // A logo has no pads; its reference still selects it.
    let mut b = board("(rule \"logo_top\" (constraint allowed_side (allowed top)) (condition \"A.Reference == 'LOGO1'\"))");
    let mut logo = footprint("LOGO1", &[], NetId::NONE);
    logo.pads.clear();
    b.footprints.push(logo);
    let r = Resolver::new(&b);
    assert!(!r.placement_limits(&b, 2).allows(Side::Bottom, 0.0));
    assert!(r.placement_limits(&b, 2).allows(Side::Top, 0.0));
}

// req: REQ_BRD_156
#[test]
fn req_brd_156_unknown_side_word_is_reported() {
    let (rules, errors) = parse_rules_checked("(rule \"left_only\" (constraint allowed_side (allowed left)) (condition \"A.Reference == 'R1'\"))");
    assert!(rules.is_empty());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("left"), "{errors:?}");
}

// req: REQ_BRD_158
#[test]
fn req_brd_158_unparseable_angle_is_reported() {
    let (rules, errors) = parse_rules_checked("(rule \"rot\" (constraint allowed_rotation (allowed 0 quarter)) (condition \"A.Reference == 'R1'\"))");
    assert!(rules.is_empty());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("quarter"), "{errors:?}");
}

// req: REQ_BRD_158
#[test]
fn req_brd_158_empty_allowed_list_is_no_limit() {
    let b = board("(rule \"none\" (constraint allowed_side (allowed)) (condition \"A.Reference == 'R1'\"))");
    assert!(Resolver::new(&b).placement_limits(&b, 0).allows(Side::Bottom, 45.0));
}

// req: REQ_BRD_158
#[test]
fn req_brd_158_class_restricted_to_rotations() {
    let b = board(
        "(rule \"power_rot\" (constraint allowed_rotation (allowed 0 90 180 270)) (condition \"A.ComponentClass == 'Power'\"))",
    );
    let r = Resolver::new(&b);
    let power = r.placement_limits(&b, 0);
    assert!(power.allows(Side::Top, 90.0));
    assert!(power.allows(Side::Top, 0.0));
    assert!(power.allows(Side::Top, -90.0)); // the same angle as 270
    assert!(power.allows(Side::Top, 360.0)); // the same angle as 0
    assert!(!power.allows(Side::Top, 45.0));
    // Footprints outside the class are not limited.
    assert!(r.placement_limits(&b, 1).allows(Side::Top, 45.0));
}
