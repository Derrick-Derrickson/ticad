use std::path::{Path, PathBuf};
use ticad_project::Project;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route")
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-project-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const PRO: &str = r#"{
  "board": {
    "design_settings": {
      "rule_severities": {
        "clearance": "error",
        "silk_overlap": "ignore"
      },
      "rules": {
        "min_clearance": 0.15,
        "min_track_width": 0.2,
        "zz_future_key": [1, 2.50, {"b": 1, "a": 2}]
      }
    },
    "layer_presets": [
      {
        "activeLayers": [
          "F.Cu",
          "F.SilkS"
        ],
        "name": "Top"
      }
    ]
  },
  "net_settings": {
    "classes": [
      {
        "clearance": 0.2,
        "diff_pair_gap": 0.25,
        "name": "Default",
        "track_width": 0.25,
        "via_diameter": 0.8,
        "via_drill": 0.4
      }
    ],
    "netclass_assignments": null,
    "netclass_patterns": [
      {
        "netclass": "Default",
        "pattern": "GND*"
      }
    ]
  },
  "z_unknown_section": {
    "keep": "me"
  }
}
"#;

const TOML: &str = "[grid]\nsizes = [0.5, 0.25, 0.1]\n\n[zzz]\nkeep = true\n";

fn make(dir: &Path) {
    std::fs::write(dir.join("d.kicad_pro"), PRO).unwrap();
    std::fs::write(dir.join("d.kicad_dru"), "(version 1)\n").unwrap();
    std::fs::write(dir.join("ticad.toml"), TOML).unwrap();
}

fn copy_project(from: &Path, to: &Path, stem: &str) {
    for ext in ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"] {
        let f = from.join(format!("{stem}.{ext}"));
        if f.exists() {
            std::fs::copy(&f, to.join(format!("{stem}.{ext}"))).unwrap();
        }
    }
}

// req: REQ_UI_220
#[test]
fn req_ui_220_design_settings_travel_with_design() {
    // Typed settings from a synthetic project with presets, grids and ignored checks.
    let d = tmp("travel");
    make(&d);
    let p = Project::open(&d).unwrap();
    let s = p.settings();
    assert_eq!(s.minimums.clearance, Some(0.15));
    assert_eq!(s.ignored_checks, vec!["silk_overlap".to_owned()]);
    assert_eq!(s.net_classes[0].name, "Default");
    assert_eq!(s.net_classes[0].patterns, vec!["GND*".to_owned()]);
    assert_eq!(s.layer_presets, vec![("Top".to_owned(), vec!["F.Cu".to_owned(), "F.SilkS".to_owned()])]);
    assert_eq!(p.grids(), vec![0.5, 0.25, 0.1]);

    // A corpus-style board copied to a new directory, with an empty user configuration
    // directory: everything the design says comes from the design's own files.
    let cfg = tmp("empty-config");
    let (a, b) = (tmp("orig"), tmp("copy"));
    copy_project(&fixture_dir(), &a, "ecc83-pp");
    copy_project(&fixture_dir(), &b, "ecc83-pp");
    let old = std::env::var_os("XDG_CONFIG_HOME");
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &cfg) };
    let (b1, _) = ticad_model::read::load(a.join("ecc83-pp.kicad_pcb")).unwrap();
    let (b2, _) = ticad_model::read::load(b.join("ecc83-pp.kicad_pcb")).unwrap();
    match old {
        Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
        None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
    }
    assert_eq!(format!("{:?}", b1.rules), format!("{:?}", b2.rules));
    assert_eq!(format!("{:?}", b1.layers), format!("{:?}", b2.layers));
    assert!(!b2.rules.netclasses.is_empty());
    let (p1, p2) = (Project::open(&a).unwrap(), Project::open(&b).unwrap());
    assert_eq!(p1.settings(), p2.settings());
    assert_eq!(p1.settings().minimums.track_width, Some(0.2));
    assert!(std::fs::read_dir(&cfg).unwrap().next().is_none(), "nothing written to user config");
}

#[test]
fn project_write_is_byte_identical_when_unchanged() {
    let d = tmp("identical");
    make(&d);
    let before: Vec<Vec<u8>> = ["d.kicad_pro", "d.kicad_dru", "ticad.toml"].iter().map(|f| std::fs::read(d.join(f)).unwrap()).collect();
    let mut p = Project::open(d.join("d.kicad_pcb")).unwrap();
    p.write().unwrap();
    let after: Vec<Vec<u8>> = ["d.kicad_pro", "d.kicad_dru", "ticad.toml"].iter().map(|f| std::fs::read(d.join(f)).unwrap()).collect();
    assert_eq!(before, after);

    // A real KiCad project, and the deterministic serialiser reproduces its layout.
    let src = std::fs::read_to_string(fixture_dir().join("ecc83-pp.kicad_pro")).unwrap();
    let e = tmp("identical-kicad");
    copy_project(&fixture_dir(), &e, "ecc83-pp");
    let mut p = Project::open(&e).unwrap();
    p.write().unwrap();
    assert_eq!(std::fs::read_to_string(e.join("ecc83-pp.kicad_pro")).unwrap(), src);
    let again = Project::open(&e).unwrap();
    let forced = serde_json::to_string_pretty(again.pro()).unwrap() + "\n";
    assert_eq!(forced, src, "re-serialised text matches KiCad's layout");
}

#[test]
fn project_unknown_keys_preserved() {
    let d = tmp("unknown");
    make(&d);
    let mut p = Project::open(&d).unwrap();
    p.pro_mut()["board"]["design_settings"]["rules"]["min_clearance"] = serde_json::json!(0.2);
    p.config_mut()["grid"]["sizes"] = toml::Value::Array(vec![toml::Value::Float(1.0)]);
    p.write().unwrap();
    let p2 = Project::open(&d).unwrap();
    assert_eq!(p2.settings().minimums.clearance, Some(0.2));
    assert_eq!(p2.grids(), vec![1.0]);
    let pro = p2.pro();
    assert_eq!(pro["z_unknown_section"]["keep"], "me");
    assert_eq!(pro["board"]["design_settings"]["rules"]["zz_future_key"].to_string(), r#"[1,2.5,{"b":1,"a":2}]"#);
    assert_eq!(p2.config()["zzz"]["keep"], toml::Value::Boolean(true));
    // Key order is the document's, and rewriting twice gives the same bytes.
    let t = std::fs::read_to_string(d.join("d.kicad_pro")).unwrap();
    assert!(t.find("\"clearance\": \"error\"").unwrap() < t.find("silk_overlap").unwrap());
    assert!(t.find("\"min_track_width\"").unwrap() < t.find("zz_future_key").unwrap());
    let mut p3 = Project::open(&d).unwrap();
    p3.pro_mut();
    p3.write().unwrap();
    assert_eq!(t, std::fs::read_to_string(d.join("d.kicad_pro")).unwrap());
    assert_eq!(p2.rules_text.as_deref(), Some("(version 1)\n"));
}
