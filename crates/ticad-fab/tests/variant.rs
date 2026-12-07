//! T2.532: Not-fitted components and variant field overrides in component-data outputs.

use std::sync::Arc;
use ticad_fab::framework::{
    run_outputs, OutputDef, Registry, Settings, Snapshot,
};
use ticad_fab::variant::{components_for_output, NotFittedMode};
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(footprint "Lib:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
		(property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(property "MPN" "RC0603-BASE" (at 0 0) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111114"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
	(footprint "Lib:R_0603" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 20 20)
		(property "Reference" "R2" (at 0 -1.5) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(property "MPN" "RC0603-1K" (at 0 0) (layer "F.Fab") (hide yes) (uuid "22222222-2222-2222-2222-222222222224"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	)
	(footprint "Lib:C_0603" (layer "B.Cu") (uuid "33333333-3333-3333-3333-333333333331") (at 30 25)
		(property "Reference" "C1" (at 0 -1.5) (layer "B.SilkS") (uuid "33333333-3333-3333-3333-333333333332"))
		(property "Value" "100n" (at 0 1.5) (layer "B.Fab") (uuid "33333333-3333-3333-3333-333333333333"))
		(attr smd dnp)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask"))
	)
)
"#;

const R1: &str = "11111111-1111-1111-1111-111111111111";
const R2: &str = "22222222-2222-2222-2222-222222222221";
const C1: &str = "33333333-3333-3333-3333-333333333331";

fn board_with_variant() -> (Board, String) {
    let tree = ticad_model::read::parse_parallel(BOARD).unwrap();
    let mut b = ticad_model::read::from_sexpr(&tree).unwrap();
    let lite = b.add_variant("Lite");
    let v = b.variant_mut(&lite).unwrap();
    v.set_fitted(R2, Some(false));
    v.set_fitted(C1, Some(true));
    v.set_field(R1, "Value", Some("10k 1%"));
    v.set_field(R1, "MPN", Some("RC0603-LITE"));
    (b, lite)
}

fn template_settings(file: &str, cols: &[(&str, &str)], variant: Option<&str>, not_fitted: Option<&str>) -> Settings {
    let mut s = Settings::new();
    s.set("file", toml::Value::String(file.into()));
    let col_vals: Vec<toml::Value> = cols
        .iter()
        .map(|(h, t)| toml::Value::Array(vec![toml::Value::String((*h).into()), toml::Value::String((*t).into())]))
        .collect();
    s.set("columns", toml::Value::Array(col_vals));
    if let Some(v) = variant {
        s.set("variant", toml::Value::String(v.into()));
    }
    if let Some(nf) = not_fitted {
        s.set("not_fitted", toml::Value::String(nf.into()));
    }
    s
}

fn run_one(snap: &Snapshot, generator: &str, settings: Settings) -> String {
    let reg = Registry::with_defaults();
    let defs = vec![OutputDef {
        generator: generator.into(),
        settings,
        name: None,
    }];
    let files = run_outputs(snap, &reg, &defs, None).unwrap();
    assert_eq!(files.len(), 1);
    String::from_utf8(files[0].bytes.clone()).unwrap()
}

#[test]
fn not_fitted_component_omitted_from_placement_and_bom() {
    let (b, _) = board_with_variant();
    let snap = Snapshot::new(Arc::new(b), "test");

    let mut pos_settings = Settings::new();
    pos_settings.set("variant", toml::Value::String("Lite".into()));
    pos_settings.set("not_fitted", toml::Value::String("omit".into()));

    let comps = components_for_output(&snap, &pos_settings).unwrap();
    let refs: Vec<&str> = comps.iter().map(|c| c.footprint.reference.as_str()).collect();
    assert_eq!(refs, ["R1", "C1"], "R2 marked not fitted in Lite must be omitted");
    assert_eq!(comps[0].fields["Value"], "10k 1%");
    assert_eq!(comps[0].fields["MPN"], "RC0603-LITE");
    assert!(comps[1].fitted, "C1 is fitted in Lite");

    let pos_csv = run_one(&snap, "position", pos_settings);
    assert!(!pos_csv.contains("\"R2\""), "R2 omitted from position CSV:\n{pos_csv}");
    assert!(pos_csv.contains("\"R1\",\"10k 1%\""), "R1 uses variant Value override:\n{pos_csv}");
    assert!(pos_csv.contains("\"C1\""), "C1 fitted in Lite appears in position CSV:\n{pos_csv}");

    let bom_settings = template_settings(
        "{board}-bom.csv",
        &[("Ref", "{ref}"), ("Qty", "{qty}"), ("Value", "{value}"), ("MPN", "{field:MPN|-}")],
        Some("Lite"),
        Some("omit"),
    );
    let bom_csv = run_one(&snap, "bom", bom_settings);
    assert!(!bom_csv.contains("R2"), "R2 omitted from BOM:\n{bom_csv}");
    assert!(bom_csv.contains("R1,1,10k 1%,RC0603-LITE"), "R1 uses variant overrides in BOM:\n{bom_csv}");
    assert!(bom_csv.contains("C1,1,100n,-"), "C1 fitted in Lite has qty 1:\n{bom_csv}");

    let place_settings = template_settings(
        "{board}-place.csv",
        &[("Ref", "{ref}"), ("Value", "{value}"), ("MPN", "{field:MPN|-}")],
        Some("Lite"),
        Some("omit"),
    );
    let place_csv = run_one(&snap, "placement", place_settings);
    assert!(!place_csv.contains("R2"), "R2 omitted from placement:\n{place_csv}");
    assert!(place_csv.contains("R1,10k 1%,RC0603-LITE"), "R1 uses variant overrides in placement:\n{place_csv}");
}

#[test]
fn not_fitted_component_flagged_when_selected() {
    let (b, _) = board_with_variant();
    let snap = Snapshot::new(Arc::new(b), "test");

    let mut pos_settings = Settings::new();
    pos_settings.set("variant", toml::Value::String("Lite".into()));
    pos_settings.set("not_fitted", toml::Value::String("flag".into()));
    assert_eq!(NotFittedMode::from_settings(&pos_settings).unwrap(), Some(NotFittedMode::Flag));

    let comps = components_for_output(&snap, &pos_settings).unwrap();
    assert_eq!(comps.len(), 3);
    assert!(comps[0].fitted);
    assert!(!comps[1].fitted);
    assert!(comps[1].footprint.attrs.dnp);
    assert!(comps[2].fitted);

    let pos_csv = run_one(&snap, "position", pos_settings);
    let lines: Vec<&str> = pos_csv.lines().collect();
    assert_eq!(lines[0], "Ref,Val,Package,PosX,PosY,Rot,Side,Fitted");
    assert!(lines.iter().any(|l| l.starts_with("\"R2\",") && l.ends_with(",no")), "{pos_csv}");
    assert!(lines.iter().any(|l| l.starts_with("\"R1\",\"10k 1%\",") && l.ends_with(",yes")), "{pos_csv}");
    assert!(lines.iter().any(|l| l.starts_with("\"C1\",") && l.ends_with(",yes")), "{pos_csv}");

    let bom_settings = template_settings(
        "{board}-bom.csv",
        &[("Ref", "{ref}"), ("Qty", "{qty}"), ("Fitted", "{fitted}"), ("DNP", "{dnp}")],
        Some("Lite"),
        Some("flag"),
    );
    let bom_csv = run_one(&snap, "bom", bom_settings);
    assert!(bom_csv.contains("R2,0,no,dnp"), "R2 flagged in BOM:\n{bom_csv}");
    assert!(bom_csv.contains("R1,1,yes,"), "R1 fitted in BOM:\n{bom_csv}");

    let place_settings = template_settings(
        "{board}-place.csv",
        &[("Ref", "{ref}"), ("Fitted", "{fitted:Yes|No}"), ("DNP", "{dnp:DNP|}")],
        Some("Lite"),
        Some("flag"),
    );
    let place_csv = run_one(&snap, "placement", place_settings);
    assert!(place_csv.contains("R2,No,DNP"), "R2 flagged in placement:\n{place_csv}");
    assert!(place_csv.contains("R1,Yes,"), "R1 fitted in placement:\n{place_csv}");
}

#[test]
fn default_variant_output_unchanged() {
    let (mut b, lite) = board_with_variant();
    let snap = Snapshot::new(Arc::new(b.clone()), "test");

    // Empty settings: no variant, no active variant -> unchanged base board output.
    let expected_pos = concat!(
        "Ref,Val,Package,PosX,PosY,Rot,Side\n",
        "\"C1\",\"100n\",\"C_0603\",30.000000,-25.000000,0.000000,bottom\n",
        "\"R1\",\"10k\",\"R_0603\",10.000000,-20.000000,0.000000,top\n",
        "\"R2\",\"1k\",\"R_0603\",20.000000,-20.000000,0.000000,top\n",
    );
    let pos_csv = run_one(&snap, "position", Settings::new());
    assert_eq!(pos_csv, expected_pos);

    // When `variant` is unset and a variant is active, `board.active_variant()` is used.
    assert!(b.set_active_variant(Some(&lite)));
    let snap_active = Snapshot::new(Arc::new(b), "test");
    let comps = components_for_output(&snap_active, &Settings::new()).unwrap();
    assert_eq!(comps.len(), 3);
    assert_eq!(comps[0].fields["Value"], "10k 1%");
    assert_eq!(comps[0].fields["MPN"], "RC0603-LITE");
    assert!(!comps[1].fitted);
    assert!(comps[2].fitted);
    let active_pos_csv = run_one(&snap_active, "position", Settings::new());
    assert!(active_pos_csv.contains("\"R1\",\"10k 1%\""), "{active_pos_csv}");

    // Invalid variant or not_fitted values are rejected.
    let mut bad_var = Settings::new();
    bad_var.set("variant", toml::Value::String("NoSuchVariant".into()));
    assert!(components_for_output(&snap, &bad_var).is_err());

    let mut bad_nf = Settings::new();
    bad_nf.set("not_fitted", toml::Value::String("invalid".into()));
    assert!(components_for_output(&snap, &bad_nf).is_err());
}
