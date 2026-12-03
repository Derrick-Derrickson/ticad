use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route")
}

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_220
#[test]
fn req_ui_220_design_settings_travel_with_design() {
    // The original is loaded in place; the copy lives in a new directory. Rules, net classes
    // and layer names (which come from the .kicad_pcb) are the same. Nothing in the loader
    // takes a user-configuration path, so the copy has only its own files to go on.
    let d = Tmp(std::env::temp_dir().join(format!("ticad-model-travel-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    for ext in ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"] {
        let f = fixture_dir().join(format!("ecc83-pp.{ext}"));
        if f.exists() {
            std::fs::copy(&f, d.0.join(format!("ecc83-pp.{ext}"))).unwrap();
        }
    }
    let (a, _) = ticad_model::read::load(fixture_dir().join("ecc83-pp.kicad_pcb")).unwrap();
    let (b, _) = ticad_model::read::load(d.0.join("ecc83-pp.kicad_pcb")).unwrap();
    assert!(!b.rules.netclasses().is_empty());
    assert_eq!(format!("{:?}", a.rules), format!("{:?}", b.rules));
    assert_eq!(format!("{:?}", a.layers), format!("{:?}", b.layers));
    assert_eq!(a.custom_rules, b.custom_rules);
}

#[test]
fn broken_project_files_fail_independently() {
    let d = Tmp(std::env::temp_dir().join(format!("ticad-model-indep-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    for ext in ["kicad_pcb", "kicad_pro", "kicad_dru"] {
        let f = fixture_dir().join(format!("ecc83-pp.{ext}"));
        if f.exists() {
            std::fs::copy(&f, d.0.join(format!("ecc83-pp.{ext}"))).unwrap();
        }
    }
    std::fs::write(d.0.join("ecc83-pp.kicad_dru"), "(version 1)\n").unwrap();
    let pcb = d.0.join("ecc83-pp.kicad_pcb");
    let (a, _) = ticad_model::read::load(&pcb).unwrap();
    assert!(!a.rules.netclasses().is_empty());
    // A broken ticad.toml changes nothing.
    std::fs::write(d.0.join("ticad.toml"), "= broken [").unwrap();
    let (b, _) = ticad_model::read::load(&pcb).unwrap();
    assert_eq!(format!("{:?}", a.rules), format!("{:?}", b.rules));
    assert_eq!(a.custom_rules, b.custom_rules);
    // A broken .kicad_pro still leaves the .kicad_dru rules.
    std::fs::write(d.0.join("ecc83-pp.kicad_pro"), "{ broken").unwrap();
    let (c, _) = ticad_model::read::load(&pcb).unwrap();
    assert_eq!(a.custom_rules, c.custom_rules);
    assert_eq!(c.custom_rules, "(version 1)\n");
}

#[test]
fn dimension_units_automatic_and_variable_precision() {
    let d = Tmp(std::env::temp_dir().join(format!("ticad-model-dimunits-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    let pcb = d.0.join("board.kicad_pcb");
    let pro = d.0.join("board.kicad_pro");
    std::fs::write(&pcb, "(kicad_pcb (version 20240108) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal)))\n").unwrap();

    // KiCad DIM_UNITS_MODE: 3 = AUTOMATIC (default in KiCad), 7 = variable precision (3 decimals).
    std::fs::write(
        &pro,
        r#"{"board":{"design_settings":{"defaults":{"dimension_units":3,"dimension_precision":7}}}}"#,
    )
    .unwrap();
    let (b, _) = ticad_model::read::load(&pcb).unwrap();
    assert_eq!(b.dim_defaults.unit, ticad_model::numeric::LengthUnit::Mm);
    assert_eq!(b.dim_defaults.precision, Some(3));

    // Precision 6 is variable-precision (2 decimals), not 6 digits.
    std::fs::write(
        &pro,
        r#"{"board":{"design_settings":{"defaults":{"dimension_units":3,"dimension_precision":6}}}}"#,
    )
    .unwrap();
    let (b2, _) = ticad_model::read::load(&pcb).unwrap();
    assert_eq!(b2.dim_defaults.unit, ticad_model::numeric::LengthUnit::Mm);
    assert_eq!(b2.dim_defaults.precision, Some(2));
}
