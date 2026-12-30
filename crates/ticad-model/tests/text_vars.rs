//! T1.091: text variables resolved for board and footprint text.

use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::board::Board;
use ticad_model::footprint::{Field, Footprint};
use ticad_model::layer::LayerId;
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;
use ticad_model::annot::vars::{resolve_text, variable_value, MAX_LEN};
use ticad_model::read::board_from_tree;
use ticad_sexpr::parse;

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
        font: None,
        frame: None,
        outline: None,
    }
}

fn footprint(reference: &str, value: &str, fields: Vec<Field>) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        lib_id: "R:0603".into(),
        reference: reference.into(),
        value: value.into(),
        pos: Point::mm(0.0, 0.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![],
        graphics: vec![],
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: "Resistor".into(),
        keywords: String::new(),
        datasheet: String::new(),
        fields,
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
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
    // Names are case-insensitive, like the built-in and footprint names.
    assert_eq!(resolve_text(&b, &item("${customer}", LayerId::F_SILKS), None), "ACME");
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

/// A KiCad board with a board text `${TITLE}` and a footprint text `${MANUFACTURER}`. The
/// `title`, `maker` arguments are the text strings, so the same source can be built with the
/// literal resolved strings for comparison.
fn kicad_src(board_text: &str, fp_text: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (title_block (title "Main board") (date "2026-11-01") (rev "B") (company "ACME") (comment 1 "Rev note"))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_text "{board_text}" (at 10 10) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (footprint "R:0603" (layer "F.Cu") (at 20 20) (uuid "fp1")
    (property "Reference" "R1") (property "Value" "10k") (property "Manufacturer" "ACME Parts")
    (fp_text user "{fp_text}" (at 0 -2) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))))
"#
    )
}

// req: REQ_BRD_080, REQ_LIB_101
#[test]
fn req_brd_080_board_and_footprint_text_resolved_in_outputs() {
    let unresolved = board_from_tree(&parse(&kicad_src("${TITLE}", "${MANUFACTURER}")).unwrap(), None).unwrap();
    let literal = board_from_tree(&parse(&kicad_src("Main board", "ACME Parts")).unwrap(), None).unwrap();
    // The stored text is unresolved.
    assert_eq!(unresolved.texts[0].text, "${TITLE}");
    assert_eq!(unresolved.footprints[0].graphics.len(), 1);
    // The plotted silkscreen is the one the resolved strings give.
    let out = ticad_fab::gerber_layer(&unresolved, LayerId::F_SILKS, "silk");
    assert_eq!(out, ticad_fab::gerber_layer(&literal, LayerId::F_SILKS, "silk"));
    // Checks see the resolved strokes too: the silk text prims match the literal board's.
    let resolved_prims = ticad_geom::index::text_prims(&resolve_item(&unresolved, 0));
    let literal_prims = ticad_geom::index::text_prims(&literal.texts[0]);
    assert_eq!(resolved_prims.len(), literal_prims.len());
    assert!(!resolved_prims.is_empty());
}

fn resolve_item(b: &Board, ti: usize) -> TextItem {
    let t = &b.texts[ti];
    let mut out = t.clone();
    out.text = resolve_text(b, t, None);
    out
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_saved_file_keeps_unresolved_text() {
    let tree = parse(&kicad_src("${TITLE}", "${MANUFACTURER}")).unwrap();
    let before = board_from_tree(&tree, None).unwrap();
    let mut after = before.clone();
    after.vars.title = "Other board".into();
    let saved = ticad_core::save::update_tree(&tree, &before, &after);
    // The title block takes the new title; the text nodes keep their variables as written.
    assert_eq!(saved.child("title_block").and_then(|t| t.child_str("title")), Some("Other board"));
    let gr = saved.children("gr_text").next().expect("gr_text node");
    assert_eq!(gr.arg(0).and_then(|a| a.as_str()), Some("${TITLE}"));
    let fp = saved.children("footprint").next().expect("footprint node");
    let fp_text = fp.children("fp_text").next().expect("fp_text node");
    assert_eq!(fp_text.arg(1).and_then(|a| a.as_str()), Some("${MANUFACTURER}"));
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_kicad_title_block_read_and_written() {
    let tree = parse(&kicad_src("${TITLE}", "x")).unwrap();
    let b = board_from_tree(&tree, None).unwrap();
    assert_eq!(b.vars.title, "Main board");
    assert_eq!(b.vars.revision, "B");
    assert_eq!(b.vars.date, "2026-11-01");
    assert_eq!(b.vars.company, "ACME");
    assert_eq!(b.vars.comments[0], "Rev note");
    // KiCad's name for the title-block date is ISSUE_DATE, and COMPANY and COMMENTn resolve.
    // An empty title-block line is defined and resolves to nothing.
    let t = item("${ISSUE_DATE} ${COMPANY} ${COMMENT1} [${COMMENT2}]", LayerId::F_SILKS);
    assert_eq!(resolve_text(&b, &t, None), "2026-11-01 ACME Rev note []");
    // Edits reach title_block, and the old extension properties are not written.
    let mut b2 = b.clone();
    b2.vars.revision = "C".into();
    b2.vars.comments[1] = "Second".into();
    let saved = ticad_core::save::update_tree(&tree, &b, &b2);
    let tb = saved.child("title_block").expect("title_block");
    assert_eq!(tb.child_str("rev"), Some("C"));
    assert!(tb.children("comment").any(|c| c.arg(0).and_then(|n| n.as_str()) == Some("2") && c.arg(1).and_then(|v| v.as_str()) == Some("Second")));
    let back = board_from_tree(&saved, None).unwrap();
    assert_eq!(back.vars, b2.vars);
}

// req: REQ_BRD_080
#[test]
fn req_brd_080_branching_self_reference_is_bounded() {
    let mut b = board();
    // Each level refers to the one below it ten times: ten to the eighth leaves unbounded.
    b.vars.user.insert("X".into(), "${X}".repeat(10));
    let started = std::time::Instant::now();
    let out = resolve_text(&b, &item("${X}", LayerId::F_SILKS), None);
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "expansion took {:?}", started.elapsed());
    // The output stays near the length limit, and the unexpanded reference stays visible.
    assert!(out.len() <= 2 * MAX_LEN, "output is {} bytes", out.len());
    assert!(out.contains("${X}"));
}

#[test]
fn variable_value_of_text_on_no_item() {
    let mut b = Board::default();
    b.vars.title = "Main board".into();
    for (k, v) in [("PART", "${TITLE} 1"), ("BROKEN", "a-${NOWHERE}"), ("SUFFIX", "x-${LAYER}"), ("WHEN", "${DATE}")] {
        b.vars.user.insert(k.into(), v.into());
    }
    let none = |_: &str| None;
    assert_eq!(variable_value(&b, "title", &none).as_deref(), Some("Main board"));
    assert_eq!(variable_value(&b, "PART", &none).as_deref(), Some("Main board 1"));
    for name in ["NOWHERE", "BROKEN", "LAYER", "SUFFIX"] {
        assert_eq!(variable_value(&b, name, &none), None, "{name}");
    }
    // The caller's names come first at every level, and their values are taken as they are.
    let given = |name: &str| match name {
        "LAYER" => Some(Some("B.Cu".to_string())),
        "DATE" => Some(Some("${TITLE}".to_string())),
        "TITLE" => Some(None),
        _ => None,
    };
    assert_eq!(variable_value(&b, "SUFFIX", &given).as_deref(), Some("x-B.Cu"));
    assert_eq!(variable_value(&b, "WHEN", &given).as_deref(), Some("${TITLE}"));
    assert_eq!(variable_value(&b, "PART", &given), None);
}
