//! Component classes, placement side and rotation limits (REQ_RUL_032, REQ_BRD_156, REQ_BRD_158,
//! REQ_LIB_055): a footprint carries its classes, scopes select them, and the resolver answers
//! which sides and rotations a component may take.

use ticad_model::read::read_footprint_file;
use ticad_model::*;
use ticad_rules::compclass::Side;
use ticad_rules::Resolver;

fn pad(net: NetId) -> Pad {
    Pad {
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
        uuid: "p-1".into(),
    }
}

fn footprint(reference: &str, classes: &[&str], net: NetId) -> Footprint {
    Footprint {
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos: Point::default(),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad(net)],
        graphics: vec![],
        net_tie_groups: vec![],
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
    let src = r#"(footprint "Lib:R_0603" (version 20240108) (layer "F.Cu")
        (uuid "11111111-2222-3333-4444-555555555555")
        (component_class "Power")
        (pad "1" smd rect (at 0 0) (size 0.8 0.6) (layers "F.Cu" "F.Paste" "F.Mask")))"#;
    let (fp, _) = read_footprint_file(src).unwrap();
    assert_eq!(fp.component_class, vec!["Power".to_owned()]);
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
