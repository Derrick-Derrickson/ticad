//! Parametric padstack sizing (REQ_LIB_035): dependent dimensions as expressions over the base
//! pad size and drill.

use ticad_lib::padstack_expr::{resolve, PropertyChange, SizingError};
use ticad_lib::PadstackDef;
use ticad_model::board::{Drill, DrillInfo, NetId, PadKind, PadShape, UnusedLayers};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::{Dependent, Padstack, PadstackMode};
use ticad_model::reflect::{Reflect, Value};
use ticad_model::units::{parse_mm, Nm, Point};

fn mm(s: &str) -> Nm {
    parse_mm(s).unwrap()
}

/// A square 1 mm through-hole pad with a 0.6 mm hole.
fn pad() -> Pad {
    Pad {
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Rect,
        pos: Point::ZERO,
        angle: 0.0,
        size: (mm("1"), mm("1")),
        drill: Some(Drill { size: (mm("0.6"), mm("0.6")), offset: Point::ZERO, info: DrillInfo::default() }),
        layers: LayerSet::default(),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack { mode: PadstackMode::Custom, ..Padstack::default() },
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: "p1".into(),
    }
}

/// Set one property the way `object.set` does: the plain text goes to the pad's property table
/// and the expressions are recorded on the padstack.
fn set(p: &mut Pad, name: &str, text: &str) {
    let change = PropertyChange::parse(name, text).expect("a dimension property");
    let value = match name {
        "Anti_Pad" | "Layer_Size" => Value::Str(change.plain().to_owned()),
        _ => Value::OptLength(parse_mm(change.plain())),
    };
    Reflect::set(p, name, value).unwrap();
    change.record(&mut p.padstack);
}

fn resolved(p: &Pad) -> Pad {
    resolve(p).unwrap_or_else(|e| panic!("{e}"))
}

fn refused(p: &Pad) -> SizingError {
    match resolve(p) {
        Ok(_) => panic!("should be refused: {:?}", p.padstack.sizing),
        Err(e) => e,
    }
}

fn anti_pad(p: &Pad, layer: LayerId) -> (Nm, Nm) {
    p.padstack.anti_pad_on(layer).expect("anti-pad").size
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_mask_and_antipad_follow_base_size() {
    let inner = LayerId::inner(1);
    let mut p = pad();
    set(&mut p, "Mask_Margin", "size*0.05");
    set(&mut p, "Paste_Margin", "-size * 0.1");
    set(&mut p, "Thermal_Gap", "drill/2");
    set(&mut p, "Anti_Pad", "F.Cu:rect:size+0.4,In1.Cu:rect:layer_size+0.5");
    set(&mut p, "Layer_Size", "In1.Cu:size-0.2");
    let p = resolved(&p);
    assert_eq!(p.mask_margin, Some(mm("0.05")));
    assert_eq!(p.mask_paste.paste_margin, Some(mm("-0.1")));
    assert_eq!(p.thermal_gap, Some(mm("0.3")));
    assert_eq!(anti_pad(&p, LayerId::F_CU), (mm("1.4"), mm("1.4")));
    assert_eq!(p.size_on(inner), (mm("0.8"), mm("0.8")));
    assert_eq!(anti_pad(&p, inner), (mm("1.3"), mm("1.3")));

    // A larger, no longer square pad: each axis of a shape follows its own side, and a single
    // value follows the smaller side.
    let mut bigger = p;
    bigger.size = (mm("2"), mm("1.5"));
    bigger.drill.as_mut().unwrap().size = (mm("0.8"), mm("0.8"));
    let q = resolved(&bigger);
    assert_eq!(q.mask_margin, Some(mm("0.075")));
    assert_eq!(q.mask_paste.paste_margin, Some(mm("-0.15")));
    assert_eq!(q.thermal_gap, Some(mm("0.4")));
    assert_eq!(anti_pad(&q, LayerId::F_CU), (mm("2.4"), mm("1.9")));
    assert_eq!(q.size_on(inner), (mm("1.8"), mm("1.3")));
    assert_eq!(anti_pad(&q, inner), (mm("2.3"), mm("1.8")));
    // Width and height may each have their own expression.
    let mut sides = q.clone();
    set(&mut sides, "Anti_Pad", "F.Cu:rect:widthx2*height");
    assert_eq!(anti_pad(&resolved(&sides), LayerId::F_CU), (mm("2"), mm("3")));
    // The expression text is kept as written.
    assert_eq!(q.padstack.sizing, bigger.padstack.sizing);
    assert!(q.padstack.sizing.values().any(|e| e == "-size * 0.1"));
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_fixed_dimension_does_not_change() {
    let mut p = pad();
    set(&mut p, "Mask_Margin", "0.1");
    set(&mut p, "Thermal_Gap", "size/4");
    set(&mut p, "Anti_Pad", "F.Cu:circle:1.6,B.Cu:circle:size+0.6");
    p.size = (mm("2"), mm("2"));
    let p = resolved(&p);
    assert_eq!(p.mask_margin, Some(mm("0.1")));
    assert_eq!(anti_pad(&p, LayerId::F_CU), (mm("1.6"), mm("1.6")));
    assert_eq!(anti_pad(&p, LayerId::B_CU), (mm("2.6"), mm("2.6")));
    assert_eq!(p.thermal_gap, Some(mm("0.5")));

    // A plain number over an expression makes the dimension fixed again.
    let mut fixed = p;
    set(&mut fixed, "Thermal_Gap", "0.25");
    set(&mut fixed, "Anti_Pad", "F.Cu:circle:1.6,B.Cu:circle:2.6");
    assert!(fixed.padstack.sizing.is_empty(), "{:?}", fixed.padstack.sizing);
    fixed.size = (mm("3"), mm("3"));
    let q = resolved(&fixed);
    assert_eq!(q, fixed);
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_expression_error_reported_with_field() {
    let check = |name: &str, text: &str, field: &str, wanted: &str| {
        let mut p = pad();
        p.drill = None;
        set(&mut p, name, text);
        let e = refused(&p);
        assert_eq!(e.field, field, "{text}: {e}");
        assert!(e.message.contains(wanted), "{text}: {e}");
        assert!(e.to_string().starts_with(field), "{e}");
    };
    check("Mask_Margin", "size*size", "Mask_Margin", "cannot multiply");
    check("Paste_Margin", "size+foo", "Paste_Margin", "unknown name 'foo'");
    check("Thermal_Gap", "drill/2", "Thermal_Gap", "no hole");
    check("Thermal_Gap", "0.1-size", "Thermal_Gap", "negative");
    check("Mask_Margin", "+size", "Mask_Margin", "cannot start with");
    check("Anti_Pad", "F.Cu:rect:size-5", "Anti_Pad F.Cu", "greater than zero");
    check("Anti_Pad", "F.Cu:rect:size+(1", "Anti_Pad F.Cu", "unclosed");
    check("Mask_Margin", "paste*2", "Mask_Margin", "paste is not set");

    // A circle cannot take two different sides from a pad that is not square.
    let mut p = pad();
    set(&mut p, "Anti_Pad", "F.Cu:circle:size+0.4");
    p.size = (mm("2"), mm("1"));
    let e = refused(&p);
    assert!(e.field == "Anti_Pad F.Cu" && e.message.contains("circle"), "{e}");
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_cyclic_reference_refused() {
    let cyclic = |settings: &[(&str, &str)]| {
        let mut p = pad();
        for (name, text) in settings {
            set(&mut p, name, text);
        }
        let e = refused(&p);
        assert!(e.message.contains("cyclic"), "{e}");
    };
    cyclic(&[("Mask_Margin", "mask+0.1")]);
    cyclic(&[("Mask_Margin", "paste"), ("Paste_Margin", "thermal_gap/2"), ("Thermal_Gap", "mask*2")]);
    cyclic(&[("Anti_Pad", "In1.Cu:rect:layer_size+0.4"), ("Layer_Size", "In1.Cu:anti_pad-0.4")]);

    // A reference that is not a cycle resolves in either order.
    let mut p = pad();
    set(&mut p, "Mask_Margin", "paste*2");
    set(&mut p, "Paste_Margin", "size/10");
    let p = resolved(&p);
    assert_eq!((p.mask_margin, p.mask_paste.paste_margin), (Some(mm("0.2")), Some(mm("0.1"))));
}

// req: REQ_LIB_035
#[test]
fn req_lib_035_library_padstack_replaces_and_recomputes_expressions() {
    let size = |w: &str, h: &str| (mm(w), mm(h));
    let mut def = PadstackDef::pad("P", PadKind::Smd, PadShape::Rect, size("2", "2"), None);
    let mut source = pad();
    set(&mut source, "Mask_Margin", "size * 0.05");
    set(&mut source, "Anti_Pad", "F.Cu:rect:size+0.4");
    def.padstack = source.padstack.clone();
    def.resolve_sizing().unwrap();
    assert_eq!(def.mask_margin, Some(mm("0.1")));
    assert_eq!(def.padstack.anti_pad_on(LayerId::F_CU).unwrap().size, size("2.4", "2.4"));
    // The expressions are part of the definition's file.
    assert_eq!(PadstackDef::from_text(&def.to_text()).unwrap(), def, "{}", def.to_text());

    // Applying replaces the pad's own expressions with the definition's, for the new base size.
    let mut p = pad();
    set(&mut p, "Thermal_Gap", "size/4");
    def.apply_to_pad(&mut p, &Default::default()).unwrap();
    assert_eq!(p.padstack.sizing, def.padstack.sizing);
    assert_eq!(p.mask_margin, Some(mm("0.1")));
    assert_eq!(p.thermal_gap, None);
    assert_eq!(anti_pad(&p, LayerId::F_CU), size("2.4", "2.4"));

    // An expression the definition cannot satisfy is refused and leaves the pad alone.
    def.padstack.sizing.insert(Dependent::ThermalGap, "drill/2".to_owned());
    let before = p.clone();
    let error = def.apply_to_pad(&mut p, &Default::default()).unwrap_err().to_string();
    assert!(error.contains("`P`") && error.contains("Thermal_Gap: drill"), "{error}");
    assert_eq!(p, before);
}
