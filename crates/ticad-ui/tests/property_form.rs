use std::collections::BTreeMap;
use ticad_edit::prefs::{PrefType, PrefValue, SettingDef};
use ticad_edit::props::descriptors;
use ticad_model::item::ItemKind;
use ticad_model::numeric::LengthUnit;
use ticad_ui::tokens::Tokens;
use ticad_ui::widgets::{
    FieldKind, FieldValue, FormEdit, FormField, FormSection, PropertyForm, PropertyFormOptions,
};

fn run_form_frame(
    ctx: &egui::Context,
    raw: egui::RawInput,
    form: &mut PropertyForm,
    sections: &[FormSection],
    tokens: &Tokens,
    opts: &PropertyFormOptions,
) -> (Vec<FormEdit>, Vec<egui::epaint::ClippedShape>) {
    let mut edits = Vec::new();
    let mut out = ctx.run_ui(raw, |root| {
        egui::CentralPanel::default().show(root, |ui| {
            edits = form.show(ui, sections, tokens, opts);
        });
    });
    out.textures_delta.clear();
    (edits, out.shapes)
}

fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut out = Vec::new();
    fn visit(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    visit(s, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        visit(&cs.shape, &mut out);
    }
    out
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn click_at(pos: egui::Pos2) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

// Infrastructure test, no requirement (T2.071: PropertyForm generates sections and typed fields from descriptors).
#[test]
fn form_generates_fields_from_descriptors() {
    let descs = descriptors(ItemKind::Track);
    let mut values = BTreeMap::new();
    values.insert("Width".to_owned(), FieldValue::Length(250_000));
    values.insert("Length".to_owned(), FieldValue::Length(12_345_600));
    values.insert("Layer".to_owned(), FieldValue::Layer("F.Cu".to_owned()));
    values.insert("Net".to_owned(), FieldValue::Net("GND".to_owned()));
    values.insert("Locked".to_owned(), FieldValue::Bool(true));

    let layers = vec!["F.Cu".to_owned(), "B.Cu".to_owned()];
    let nets = vec!["GND".to_owned(), "VCC".to_owned()];
    let sections = FormSection::from_property_descriptors(
        &descs,
        &values,
        LengthUnit::Mm,
        &layers,
        &nets,
    );

    assert!(
        sections.len() >= 3,
        "Track descriptors should produce multiple sections (General, Geometry, Layers, Electrical)"
    );
    // UIG-096: first two sections expanded by default, later sections collapsed.
    assert!(sections[0].default_open);
    assert!(sections[1].default_open);
    assert!(!sections[2].default_open);

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("track_props");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let (edits, shapes) = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    assert!(edits.is_empty());

    let texts = collect_texts(&shapes);
    let joined = texts.join("\n");

    // UIG-095: labels end with ':'
    assert!(joined.contains("Width:"), "expected Width: label in {joined}");
    assert!(joined.contains("Length:"), "expected Length: label in {joined}");
    assert!(joined.contains("Locked:"), "expected Locked: label in {joined}");
    // UIG-124 & UIG-126: editable field shows shortest round-trip ("0.25 mm"), readout shows 4 decimals ("12.3456 mm").
    assert!(joined.contains("0.25 mm"), "expected '0.25 mm' in {joined}");
    assert!(joined.contains("12.3456 mm"), "expected '12.3456 mm' in {joined}");
}

// Infrastructure test, no requirement (T2.071: numeric field accepts units and expressions, applies on Enter).
#[test]
fn numeric_field_accepts_units_and_expressions() {
    let sections = vec![FormSection::new(
        "Geometry",
        vec![FormField::new(
            "Width",
            "Width",
            FieldKind::Length {
                unit: LengthUnit::Mm,
                optional: false,
            },
            FieldValue::Length(250_000),
        )],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("num_expr");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    // Frame 1: lay out and discover the field's screen rect.
    let _ = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    let rect = form.field_rect("Width").expect("Width field rect recorded");

    // Frame 2: click the field, select all / replace text with "10mil + 0.1mm", press Enter.
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    form.set_draft_for_test("Width", "10mil + 0.1mm");
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    assert_eq!(edits.len(), 1, "expected 1 committed edit on Enter");
    assert_eq!(edits[0].name, "Width");
    // 10 mil = 0.254 mm; 0.254 mm + 0.1 mm = 0.354 mm.
    assert_eq!(edits[0].value, "0.354mm");
    assert!(form.field_error("Width").is_none());

    // Relative expression: "+0.5" from 354_000 nm (0.354 mm) -> 0.854 mm.
    let sections_updated = vec![FormSection::new(
        "Geometry",
        vec![FormField::new(
            "Width",
            "Width",
            FieldKind::Length {
                unit: LengthUnit::Mm,
                optional: false,
            },
            FieldValue::Length(854_000 - 500_000),
        )],
    )];
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections_updated, &tokens, &opts);
    form.set_draft_for_test("Width", "+0.5");
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections_updated, &tokens, &opts);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].value, "0.854mm");
}

// Infrastructure test, no requirement (T2.071: mixed selection displays "(mixed)" placeholder and emits edit when set).
#[test]
fn mixed_value_placeholder() {
    let sections = vec![
        FormSection::new(
            "Geometry",
            vec![
                FormField::new(
                    "Width",
                    "Width",
                    FieldKind::Length {
                        unit: LengthUnit::Mm,
                        optional: false,
                    },
                    FieldValue::Mixed,
                ),
                FormField::new("Reference", "Reference", FieldKind::Text, FieldValue::Mixed),
            ],
        ),
    ];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("mixed_form");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let (edits, shapes) = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    assert!(edits.is_empty());

    let texts = collect_texts(&shapes);
    let mixed_count = texts.iter().filter(|t| t.as_str() == "(mixed)").count();
    assert!(
        mixed_count >= 2,
        "expected '(mixed)' placeholder for both mixed fields, got {texts:?}"
    );

    // Editing a mixed field and pressing Enter emits an edit for the caller to apply to all selected items.
    let rect = form.field_rect("Width").expect("Width rect");
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    form.set_draft_for_test("Width", "0.5 mm");
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert_eq!(edits, vec![FormEdit::new("Width", "0.5mm")]);
}

// Infrastructure test, no requirement (T2.071: invalid value shows inline error message and does not emit edit).
#[test]
fn invalid_value_shows_inline_message() {
    let sections = vec![FormSection::new(
        "Geometry",
        vec![FormField::new(
            "Width",
            "Width",
            FieldKind::Length {
                unit: LengthUnit::Mm,
                optional: false,
            },
            FieldValue::Length(250_000),
        )],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("invalid_form");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let _ = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    let rect = form.field_rect("Width").expect("Width rect");

    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    form.set_draft_for_test("Width", "12parsecs");
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, shapes) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    assert!(edits.is_empty(), "invalid value must not emit an edit");
    let err = form.field_error("Width").expect("expected inline error message");
    assert!(!err.is_empty());

    let texts = collect_texts(&shapes);
    assert!(
        texts.iter().any(|t| t.contains(err)),
        "expected inline error '{err}' in rendered text {texts:?}"
    );
}

// Infrastructure test, no requirement (T2.071: Escape reverts draft and clears error; focus loss commits valid edit).
#[test]
fn escape_reverts_and_focus_loss_commits() {
    let sections = vec![FormSection::new(
        "Geometry",
        vec![
            FormField::new(
                "Width",
                "Width",
                FieldKind::Length {
                    unit: LengthUnit::Mm,
                    optional: false,
                },
                FieldValue::Length(250_000),
            ),
            FormField::new(
                "Reference",
                "Reference",
                FieldKind::Text,
                FieldValue::Text("R1".to_owned()),
            ),
        ],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("esc_focus");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let _ = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    let width_rect = form.field_rect("Width").unwrap();
    let ref_rect = form.field_rect("Reference").unwrap();

    // Focus Width, type invalid value, press Enter -> error appears.
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(width_rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    form.set_draft_for_test("Width", "bad");
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert!(edits.is_empty());
    assert!(form.field_error("Width").is_some());

    // Press Escape -> reverts to "0.25 mm" and clears error without committing.
    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Escape));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert!(edits.is_empty());
    assert!(form.field_error("Width").is_none());
    assert_eq!(form.field_draft("Width"), Some("0.25 mm"));

    // Focus Width, change to "0.4 mm", then click Reference (focus loss) -> Width commits!
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(width_rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    form.set_draft_for_test("Width", "0.4 mm");
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(ref_rect.center()));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert_eq!(edits, vec![FormEdit::new("Width", "0.4mm")]);
}

// Infrastructure test, no requirement (T2.071: settings descriptors and all field kinds render cleanly).
#[test]
fn settings_descriptors_and_all_field_types() {
    let s_bool = SettingDef::new("edit.snap", "Editing", "Snap to grid", "Enable grid snap", PrefValue::Bool(true));
    let s_enum = SettingDef::new(
        "ui.theme",
        "Display",
        "Theme",
        "Color theme",
        PrefValue::String("dark".into()),
    )
    .with_type(PrefType::Enum(vec!["system".into(), "light".into(), "dark".into()]));

    let mut pref_vals = BTreeMap::new();
    pref_vals.insert("edit.snap".into(), PrefValue::Bool(true));
    pref_vals.insert("ui.theme".into(), PrefValue::String("dark".into()));

    let pref_sections = FormSection::from_settings(&[&s_bool, &s_enum], &pref_vals);
    assert_eq!(pref_sections.len(), 2);

    let custom = vec![FormSection::new(
        "All Fields",
        vec![
            FormField::new("check", "Check", FieldKind::Check, FieldValue::Bool(false)),
            FormField::new(
                "choice",
                "Choice",
                FieldKind::Choice {
                    options: vec!["A".into(), "B".into()],
                },
                FieldValue::Text("A".into()),
            ),
            FormField::new(
                "colour",
                "Colour",
                FieldKind::Colour,
                FieldValue::Colour([0x3D, 0xAE, 0xE9, 0xFF]),
            ),
            FormField::new(
                "layer",
                "Layer",
                FieldKind::Layer {
                    options: vec!["F.Cu".into(), "B.Cu".into()],
                },
                FieldValue::Layer("F.Cu".into()),
            ),
            FormField::new(
                "net",
                "Net",
                FieldKind::Net {
                    options: vec!["GND".into(), "VCC".into()],
                },
                FieldValue::Net("GND".into()),
            ),
            FormField::new(
                "angle",
                "Orientation",
                FieldKind::Angle { optional: false },
                FieldValue::Angle(90_000_000),
            ),
        ],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("all_types");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let (edits, shapes) = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &custom, &tokens, &opts);
    assert!(edits.is_empty());
    let texts = collect_texts(&shapes).join("\n");
    assert!(texts.contains("90°"), "expected '90°' in {texts}");
    assert!(texts.contains("#3DAEE9"), "expected '#3DAEE9' in {texts}");
}

// Infrastructure test, no requirement (T2.071: focusing a Mixed field and pressing Enter without typing produces no edits).
#[test]
fn mixed_text_enter_without_typing_produces_no_edits() {
    let sections = vec![FormSection::new(
        "General",
        vec![
            FormField::new("Reference", "Reference", FieldKind::Text, FieldValue::Mixed),
            FormField::new(
                "Width",
                "Width",
                FieldKind::Length {
                    unit: LengthUnit::Mm,
                    optional: false,
                },
                FieldValue::Mixed,
            ),
        ],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("mixed_enter_noop");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let _ = run_form_frame(&ctx, egui::RawInput::default(), &mut form, &sections, &tokens, &opts);
    let ref_rect = form.field_rect("Reference").expect("Reference rect");

    // Focus the Mixed Text field, then press Enter without typing.
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(ref_rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert!(
        edits.is_empty(),
        "pressing Enter on an untouched Mixed Text field must produce no edits, got {edits:?}"
    );
    assert!(form.field_error("Reference").is_none());

    // Same for an untouched Mixed Length field: no edits and no spurious inline error.
    let width_rect = form.field_rect("Width").expect("Width rect");
    let mut raw = egui::RawInput::default();
    raw.events.extend(click_at(width_rect.center()));
    let _ = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    let mut raw = egui::RawInput::default();
    raw.events.push(key_event(egui::Key::Enter));
    let (edits, _) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);
    assert!(edits.is_empty());
    assert!(form.field_error("Width").is_none());
}

// Infrastructure test, no requirement (T2.071: read-only Size readout uses fixed readout precision per unit).
#[test]
fn size_readout_uses_fixed_precision() {
    assert_eq!(
        ticad_ui::widgets::format_size_readout(50_000_000, 30_000_000, LengthUnit::Mm),
        "50.0000 × 30.0000 mm"
    );
}

// Infrastructure test, no requirement (T2.586: UIG-095 property form labels have colon and gap before value).
#[test]
fn property_form_labels_have_colon_and_gap() {
    let sections = vec![FormSection::new(
        "Board statistics",
        vec![
            FormField::new(
                "stat.footprints",
                "Footprints",
                FieldKind::Int,
                FieldValue::Int(0),
            )
            .read_only(true),
            FormField::new(
                "stat.tracks",
                "Tracks",
                FieldKind::Int,
                FieldValue::Int(12),
            )
            .read_only(true),
            FormField::new(
                "board.units",
                "Units",
                FieldKind::Text,
                FieldValue::Text("mm".into()),
            ),
        ],
    )];

    let ctx = egui::Context::default();
    let tokens = Tokens::dark();
    tokens.apply(&ctx);
    let mut form = PropertyForm::new("colon_and_gap");
    let opts = PropertyFormOptions::panel(LengthUnit::Mm);

    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(280.0, 400.0),
        )),
        ..Default::default()
    };
    let (_, shapes) = run_form_frame(&ctx, raw, &mut form, &sections, &tokens, &opts);

    let mut text_rects: Vec<(String, egui::Rect)> = Vec::new();
    fn visit(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    visit(s, out);
                }
            }
            _ => {}
        }
    }
    for cs in &shapes {
        visit(&cs.shape, &mut text_rects);
    }

    for (label, value) in [("Footprints:", "0"), ("Tracks:", "12"), ("Units:", "mm")] {
        let lbl_rect = text_rects
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("missing label {label:?} in {text_rects:?}"))
            .1;
        let val_rect = text_rects
            .iter()
            .find(|(t, _)| t == value)
            .unwrap_or_else(|| panic!("missing value {value:?} in {text_rects:?}"))
            .1;
        assert!(
            val_rect.min.x >= lbl_rect.max.x + tokens.space_s - 0.5,
            "label {label:?} ({lbl_rect:?}) and value {value:?} ({val_rect:?}) must have at least space_s ({}) gap",
            tokens.space_s
        );
    }
}
