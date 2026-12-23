//! Acceptance and unit tests for text find and replace (`find.text`, `find.next`,
//! `find.previous`, `find.replace`, `find.replace_all`, T2.434, REQ_UI_164, REQ_UI_165).

use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::find_text::{
    find_text, replace_all, replace_match, FindScope, TextMatch,
};
use ticad_engine::Engine;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::footprint::{Attrs, Field, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::LayerId;
use ticad_model::pad::MaskPaste;
use ticad_model::units::Point;
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_find_text_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3433_3400_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], None).unwrap();
        e
    });
    (dir, e)
}

fn make_footprint(reference: &str, value: &str, x: f64, y: f64, fields: Vec<(&str, &str)>) -> Footprint {
    let mut fp_fields = vec![
        Field::user("Reference", reference),
        Field::user("Value", value),
    ];
    for (name, text) in fields {
        fp_fields.push(Field::user(name, text));
    }
    Footprint {
        lib_id: "Device:R_0805".into(),
        reference: reference.into(),
        value: value.into(),
        pos: Point::mm(x, y),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: fp_fields,
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: ticad_core::new_uuid(),
    }
}

fn make_text(text: &str, x: f64, y: f64) -> TextItem {
    TextItem {
        uuid: ticad_core::new_uuid(),
        text: text.into(),
        at: Point::mm(x, y),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Center,
        v: VAlign::Center,
        style: TextStyle::default(),
        frame: None,
        font: None,
        outline: None,
    }
}

fn populate_board(e: &mut Engine) {
    with_uuid_sequence((0x7432_3433_3400_0100, 0), || {
        let r1 = make_footprint(
            "R1_TAG",
            "10k",
            30.0,
            20.0,
            vec![("MPN", "RC0805-TAG"), ("Vendor", "Acme")],
        );
        let r2 = make_footprint(
            "R2",
            "10k_TAG",
            10.0,
            20.0,
            vec![("MPN", "RC0805-22K")],
        );
        let t1 = make_text("Board Note TAG", 20.0, 10.0);
        let t2 = make_text("Other Note", 5.0, 5.0);
        e.apply(vec![
            Op::Add(Item::Footprint(r1)),
            Op::Add(Item::Footprint(r2)),
            Op::Add(Item::Text(t1)),
            Op::Add(Item::Text(t2)),
        ])
        .unwrap();
    });
}

// req: REQ_UI_164
#[test]
fn req_ui_164_find_covers_references_values_fields_and_free_text_and_steps_through_matches() {
    let (_dir, mut e) = new_engine("req164");
    populate_board(&mut e);
    let snap = e.snapshot().unwrap();

    // All scopes: should find R2 Value ("10k_TAG" at 10,20), T1 Text ("Board Note TAG" at 20,10),
    // R1_TAG Reference ("R1_TAG" at 30,20), and R1_TAG MPN ("RC0805-TAG" at 30,20).
    let all = find_text(&snap, "TAG", FindScope::All).unwrap();
    assert_eq!(all.len(), 4, "expected 4 matches across all scopes: {all:?}");

    // Deterministic order: position (x, y), then UUID, then property.
    assert_eq!(all[0].position, Point::mm(10.0, 20.0));
    assert_eq!(all[0].property, "Value");
    assert_eq!(all[1].position, Point::mm(20.0, 10.0));
    assert_eq!(all[1].property, "Text");
    assert_eq!(all[2].position, Point::mm(30.0, 20.0));
    assert_eq!(all[2].property, "Reference");
    assert_eq!(all[3].position, Point::mm(30.0, 20.0));
    assert_eq!(all[3].property, "MPN");

    // Scope: refs only
    let refs = find_text(&snap, "TAG", FindScope::Refs).unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].property, "Reference");
    assert_eq!(refs[0].text, "R1_TAG");

    // Scope: values only
    let vals = find_text(&snap, "TAG", FindScope::Values).unwrap();
    assert_eq!(vals.len(), 1);
    assert_eq!(vals[0].property, "Value");
    assert_eq!(vals[0].text, "10k_TAG");

    // Scope: fields only
    let fields = find_text(&snap, "TAG", FindScope::Fields).unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].property, "MPN");
    assert_eq!(fields[0].text, "RC0805-TAG");

    // Scope: free text only
    let texts = find_text(&snap, "TAG", FindScope::Text).unwrap();
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].property, "Text");
    assert_eq!(texts[0].text, "Board Note TAG");

    // Repeated calls give identical deterministic match lists.
    let all_again = find_text(&snap, "TAG", FindScope::All).unwrap();
    assert_eq!(all, all_again);
}

// req: REQ_UI_165
#[test]
fn req_ui_165_replace_current_match_and_all_matches() {
    let (_dir, mut e) = new_engine("req165");
    populate_board(&mut e);

    // 1. Replace a single match (the Value match on R2: "10k_TAG" -> "10k_PROD").
    let snap = e.snapshot().unwrap();
    let matches = find_text(&snap, "TAG", FindScope::Values).unwrap();
    assert_eq!(matches.len(), 1);
    let m: &TextMatch = &matches[0];
    let outcome = replace_match(&snap, m, "TAG", "PROD").unwrap();
    assert_eq!(outcome.replaced, 1);
    e.apply(outcome.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprint("R2").unwrap().value, "10k_PROD");
    // Other matches untouched.
    assert_eq!(b.footprint("R1_TAG").unwrap().field("MPN").unwrap().text, "RC0805-TAG");

    // 2. Refusing duplicate reference designator on single replace.
    let snap = e.snapshot().unwrap();
    let ref_matches = find_text(&snap, "R1_TAG", FindScope::Refs).unwrap();
    assert_eq!(ref_matches.len(), 1);
    let err = replace_match(&snap, &ref_matches[0], "R1_TAG", "R2").unwrap_err();
    assert!(
        err.0.to_lowercase().contains("duplicate") || err.0.to_lowercase().contains("reference"),
        "unexpected error: {}",
        err.0
    );

    // 3. Replace all remaining "TAG" matches across refs, fields, and free text.
    let snap = e.snapshot().unwrap();
    let all_outcome = replace_all(&snap, "TAG", FindScope::All, "FINAL").unwrap();
    assert_eq!(all_outcome.replaced, 3);
    e.apply(all_outcome.ops).unwrap();

    let b = e.board().unwrap();
    assert!(b.footprint("R1_FINAL").is_some());
    assert_eq!(b.footprint("R1_FINAL").unwrap().field("MPN").unwrap().text, "RC0805-FINAL");
    assert!(b.texts.iter().any(|t| t.text == "Board Note FINAL"));
    assert!(find_text(&e.snapshot().unwrap(), "TAG", FindScope::All).unwrap().is_empty());

    // 4. Refusing duplicate reference designator in replace_all.
    let snap = e.snapshot().unwrap();
    let err = replace_all(&snap, "R1_FINAL", FindScope::Refs, "R2").unwrap_err();
    assert!(
        err.0.to_lowercase().contains("duplicate") || err.0.to_lowercase().contains("reference"),
        "unexpected error: {}",
        err.0
    );
}

#[test]
fn replace_all_is_one_undo_step() {
    let (_dir, mut e) = new_engine("undo");
    populate_board(&mut e);
    let before = e.s().unwrap().to_kicad_string();

    let snap = e.snapshot().unwrap();
    let outcome = replace_all(&snap, "TAG", FindScope::All, "NEW").unwrap();
    assert_eq!(outcome.replaced, 4);
    e.apply(outcome.ops).unwrap();

    let after = e.s().unwrap().to_kicad_string();
    assert_ne!(before, after);

    // One undo restores all four matches across footprints and free text.
    e.undo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), before);

    // One redo re-applies all four replacements.
    e.redo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), after);
}

#[test]
fn replace_all_allows_unrelated_existing_duplicate_references() {
    let (_dir, mut e) = new_engine("dup_unrelated");
    with_uuid_sequence((0x7432_3433_3400_0200, 0), || {
        let logo1 = make_footprint("REF**", "Logo1", 1.0, 1.0, vec![]);
        let logo2 = make_footprint("REF**", "Logo2", 2.0, 2.0, vec![]);
        let mh1 = make_footprint("", "MH", 3.0, 3.0, vec![]);
        let mh2 = make_footprint("", "MH", 4.0, 4.0, vec![]);
        let r1 = make_footprint("R1_OLD", "10k", 10.0, 10.0, vec![]);
        let r2 = make_footprint("R2_OLD", "22k", 20.0, 20.0, vec![]);
        e.apply(vec![
            Op::Add(Item::Footprint(logo1)),
            Op::Add(Item::Footprint(logo2)),
            Op::Add(Item::Footprint(mh1)),
            Op::Add(Item::Footprint(mh2)),
            Op::Add(Item::Footprint(r1)),
            Op::Add(Item::Footprint(r2)),
        ])
        .unwrap();
    });

    let snap = e.snapshot().unwrap();
    let outcome = replace_all(&snap, "_OLD", FindScope::Refs, "_NEW").unwrap();
    assert_eq!(outcome.replaced, 2);
    assert_eq!(outcome.items_changed, 2);
    e.apply(outcome.ops).unwrap();

    let b = e.board().unwrap();
    assert!(b.footprint("R1_NEW").is_some());
    assert!(b.footprint("R2_NEW").is_some());
    assert_eq!(
        b.footprints.iter().filter(|fp| fp.reference == "REF**").count(),
        2
    );

    // Changing a reference to collide with an existing REF** is still refused.
    let snap = e.snapshot().unwrap();
    let err = replace_all(&snap, "R1_NEW", FindScope::Refs, "REF**").unwrap_err();
    assert!(
        err.0.to_lowercase().contains("duplicate"),
        "unexpected error: {}",
        err.0
    );
}

#[test]
fn find_replace_never_touches_the_library_revision() {
    let (_dir, mut e) = new_engine("revision");
    with_uuid_sequence((0x7432_3433_3400_0300, 0), || {
        let mut r1 = make_footprint("R1", "10k", 10.0, 10.0, vec![("MPN", "REV-ok")]);
        r1.set_revision(Some("REV-3"));
        e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();
    });
    let snap = e.snapshot().unwrap();
    let found = find_text(&snap, "REV", FindScope::All).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].property, "MPN");

    let outcome = replace_all(&snap, "REV", FindScope::All, "X").unwrap();
    assert_eq!(outcome.replaced, 1);
    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    let fp = b.footprint("R1").unwrap();
    assert_eq!(fp.revision(), Some("REV-3"));
    assert_eq!(fp.prop("MPN"), Some("X-ok"));

    // Neither property setter reaches the revision either.
    let mut fp = fp.clone();
    fp.set_prop("ticad:revision", "9");
    assert!(!fp.remove_prop("ticad:revision"));
    assert_eq!(fp.revision(), Some("REV-3"));
}
