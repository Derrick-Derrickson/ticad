//! T1.091: text variables resolved for board and footprint text.

use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::board::Board;
use ticad_model::footprint::{Field, Footprint};
use ticad_model::layer::LayerId;
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;
use ticad_model::annot::vars::resolve_text;

fn item(s: &str, layer: LayerId) -> TextItem {
    TextItem {
        uuid: "t".into(),
        text: s.into(),
        at: Point::mm(0.0, 0.0),
        angle: 0.0,
        layer,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle::default(),
        frame: None,
    }
}

fn footprint(reference: &str, value: &str, fields: Vec<Field>) -> Footprint {
    Footprint {
        lib_id: "R:0603".into(),
        reference: reference.into(),
        value: value.into(),
        pos: Point::mm(0.0, 0.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![],
        graphics: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        attrs: Default::default(),
        description: "Resistor".into(),
        keywords: String::new(),
        datasheet: String::new(),
        fields,
        component_class: vec![],
        uuid: format!("fp-{reference}"),
    }
}

fn board() -> Board {
    let mut b = Board::new();
    b.stack = LayerStack::default_for(&["F.Cu".to_string(), "B.Cu".to_string()], 1_600_000);
    b.vars.title = "Main board".into();
    b.vars.revision = "B".into();
    b.vars.date = "2026-11-01".into();
    b.vars.user.insert("CUSTOMER".into(), "ACME".into());
    b
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_board_text_variables_substituted() {
    let mut b = board();
    let t = item("${TITLE} ${REVISION} ${DATE} ${THICKNESS} ${LAYER} ${CUSTOMER}", LayerId::F_SILKS);
    assert_eq!(resolve_text(&b, &t, None), "Main board B 2026-11-01 1.6mm F.SilkS ACME");
    // The file keeps the unresolved text.
    assert_eq!(t.text, "${TITLE} ${REVISION} ${DATE} ${THICKNESS} ${LAYER} ${CUSTOMER}");
    // The layer name is that of the text's own layer.
    assert_eq!(resolve_text(&b, &item("${LAYER}", LayerId::B_FAB), None), "B.Fab");
    // Thickness follows a change of the layer stack.
    assert!(b.stack.set_total_thickness(2_000_000));
    assert_eq!(resolve_text(&b, &item("${THICKNESS}", LayerId::F_SILKS), None), "2mm");
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_undefined_variable_left_as_written() {
    let b = board();
    let t = item("${NOPE} ${REVISION ${TITLE}", LayerId::F_SILKS);
    assert_eq!(resolve_text(&b, &t, None), "${NOPE} ${REVISION ${TITLE}");
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_project_variable_refers_to_another_bounded() {
    let mut b = board();
    b.vars.user.insert("PART".into(), "${CUSTOMER}-100".into());
    b.vars.user.insert("LOOP".into(), "x${LOOP}".into());
    assert_eq!(resolve_text(&b, &item("${PART}", LayerId::F_SILKS), None), "ACME-100");
    // A variable that refers to itself stops at the depth limit: the text terminates and the
    // unresolved reference stays visible.
    let looped = resolve_text(&b, &item("${LOOP}", LayerId::F_SILKS), None);
    assert!(looped.starts_with('x') && looped.ends_with("${LOOP}"), "got {looped}");
}

// req: REQ_LIB_047
#[test]
fn req_lib_047_footprint_text_variables_resolved() {
    let mut b = board();
    let mut mpn = Field::user("MPN", "ABC");
    mpn.visible = true;
    b.footprints.push(footprint("R1", "10k", vec![mpn]));
    b.footprints.push(footprint("R2", "4k7", vec![]));
    let fp = b.footprint("R1").unwrap().clone();
    let t = item("${REFERENCE} ${VALUE} ${MPN} ${R2:VALUE} ${DESCRIPTION}", LayerId::F_FAB);
    assert_eq!(resolve_text(&b, &t, Some(&fp)), "R1 10k ABC 4k7 Resistor");
    // Footprint variables win over board variables of the same name.
    let t2 = item("${TITLE}", LayerId::F_FAB);
    let mut f2 = fp.clone();
    f2.fields.push(Field::user("TITLE", "part"));
    assert_eq!(resolve_text(&b, &t2, Some(&f2)), "part");
    // An unknown footprint in a cross-reference stays visible.
    assert_eq!(resolve_text(&b, &item("${R9:VALUE}", LayerId::F_FAB), Some(&fp)), "${R9:VALUE}");
}

// req: REQ_LIB_101
#[test]
fn req_lib_101_component_parameter_shown_as_text() {
    let mut b = board();
    let mut maker = Field::user("Manufacturer", "ACME Parts");
    maker.visible = true;
    b.footprints.push(footprint("U1", "MCU", vec![maker]));
    let fp = b.footprint("U1").unwrap().clone();
    // A text whose content is only the variable shows the parameter's value.
    let shown = item("${MANUFACTURER}", LayerId::F_SILKS);
    assert_eq!(resolve_text(&b, &shown, Some(&fp)), "ACME Parts");
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_board_variables_saved_with_the_design() {
    let b = board();
    let mut root = ticad_sexpr::parse("(kicad_pcb (version 20240108))").unwrap();
    ticad_model::annot::vars::write(&b, &mut root).unwrap();
    let mut back = Board::new();
    ticad_model::annot::vars::read(&mut back, &root);
    assert_eq!(back.vars, b.vars);
    assert_eq!(resolve_text(&back, &item("${TITLE} ${CUSTOMER}", LayerId::F_SILKS), None), "Main board ACME");
}
