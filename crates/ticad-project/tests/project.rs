use std::path::{Path, PathBuf};
use ticad_project::Project;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route")
}

/// A temporary directory removed when dropped.
struct Tmp(PathBuf);
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("ticad-project-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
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
        "activeLayer": 0,
        "flipBoard": false,
        "layers": [
          0,
          37
        ],
        "name": "Top",
        "renderLayers": [
          "LAYER_TRACKS",
          "LAYER_PADS"
        ]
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

/// Copy a design's project files, including `ticad.toml`, to another directory.
fn copy_all(from: &Path, to: &Path, stem: &str) {
    copy_project(from, to, stem);
    let t = from.join("ticad.toml");
    if t.exists() {
        std::fs::copy(&t, to.join("ticad.toml")).unwrap();
    }
}

fn copy_project(from: &Path, to: &Path, stem: &str) {
    for ext in ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"] {
        let f = from.join(format!("{stem}.{ext}"));
        if f.exists() {
            std::fs::copy(&f, to.join(format!("{stem}.{ext}"))).unwrap();
        }
    }
}

// `Project` has no user-configuration input at all (it takes only the design's path), so a
// design's settings cannot come from user preferences by construction; this test checks that
// a design copied to a new directory reads back identically from its own files. Layer names
// live in the `.kicad_pcb` and are checked by the ticad-model test of the same name.
// req: REQ_UI_220
#[test]
fn req_ui_220_project_settings_travel_with_design() {
    // An empty user configuration directory: nothing outside the design may supply settings.
    let cfg = tmp("travel-empty-config");
    // SAFETY: no other test in this binary reads these variables.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &*cfg);
        std::env::set_var("HOME", &*cfg);
    }
    let a = tmp("travel-orig");
    make(&a);
    let b = tmp("travel-copy");
    copy_all(&a, &b, "d");
    assert!(b.join("ticad.toml").exists() && b.join("d.kicad_dru").exists());
    let (p1, p2) = (Project::open(&*a).unwrap(), Project::open(&*b).unwrap());
    let s = p1.settings();
    // Non-trivial content, so equality below is not empty-vs-empty.
    assert_eq!(s.minimums.clearance, Some(0.15));
    assert_eq!(s.ignored_checks, vec!["silk_overlap".to_owned()]);
    assert_eq!(s.rule_severities.get("clearance").map(String::as_str), Some("error"));
    assert_eq!(s.rule_severities.get("silk_overlap").map(String::as_str), Some("ignore"));
    assert_eq!(s.net_classes[0].patterns, vec!["GND*".to_owned()]);
    assert_eq!(s.layer_presets.len(), 1);
    assert_eq!(p1.grids(), vec![0.5, 0.25, 0.1]);
    assert_eq!(p1.rules_text(), Some("(version 1)\n"));
    assert_eq!(s, p2.settings());
    assert_eq!(s.minimums, p2.settings().minimums);
    assert_eq!(s.net_classes, p2.settings().net_classes);
    assert_eq!(s.layer_presets, p2.settings().layer_presets);
    assert_eq!(p1.grids(), p2.grids());
    assert_eq!(p1.rules_text(), p2.rules_text());
    assert_eq!(p1.pro(), p2.pro());

    // A real KiCad project copied elsewhere reads the same.
    let (c, d) = (tmp("travel-kicad-a"), tmp("travel-kicad-b"));
    copy_all(&fixture_dir(), &c, "ecc83-pp");
    copy_all(&fixture_dir(), &d, "ecc83-pp");
    let (q1, q2) = (Project::open(&*c).unwrap(), Project::open(&*d).unwrap());
    assert_eq!(q1.settings(), q2.settings());
    assert_eq!(q1.settings().minimums.track_width, Some(0.2));
    assert!(!q1.settings().net_classes.is_empty());
}

#[test]
fn layer_preset_in_kicads_shape() {
    let d = tmp("preset");
    make(&d);
    let p = Project::open(&*d).unwrap();
    let pre = &p.settings().layer_presets[0];
    assert_eq!(pre.name, "Top");
    assert_eq!(pre.layers, vec![0, 37]);
    assert_eq!(pre.render_layers, vec!["LAYER_TRACKS".to_owned(), "LAYER_PADS".to_owned()]);
    assert_eq!(pre.active_layer, Some(0));
    assert!(!pre.flip_board);
}

#[test]
fn dotted_board_name_finds_its_own_files() {
    let d = tmp("dotted");
    std::fs::write(d.join("amp-v1.2.kicad_pro"), PRO).unwrap();
    std::fs::write(d.join("amp-v1.2.kicad_dru"), "(version 1)\n").unwrap();
    for open in [d.join("amp-v1.2.kicad_pcb"), d.join("amp-v1.2.kicad_pro"), d.to_path_buf()] {
        let p = Project::open(&open).unwrap();
        assert_eq!(p.pro_path(), d.join("amp-v1.2.kicad_pro"));
        assert_eq!(p.rules_path(), d.join("amp-v1.2.kicad_dru"));
        assert_eq!(p.settings().minimums.clearance, Some(0.15), "{}", open.display());
        assert_eq!(p.rules_text(), Some("(version 1)\n"));
    }
    let mut p = Project::open(d.join("amp-v1.2.kicad_pcb")).unwrap();
    p.pro_mut()["board"]["design_settings"]["rules"]["min_clearance"] = serde_json::json!(0.3);
    p.write().unwrap();
    assert!(!d.join("amp-v1.kicad_pro").exists());
    assert_eq!(Project::open(&*d).unwrap().settings().minimums.clearance, Some(0.3));
}

#[test]
fn write_skips_unchanged_files_and_leaves_no_temp_files() {
    let d = tmp("skip");
    make(&d);
    let m0 = std::fs::metadata(d.join("d.kicad_pro")).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut p = Project::open(&*d).unwrap();
    p.write().unwrap();
    assert_eq!(std::fs::metadata(d.join("d.kicad_pro")).unwrap().modified().unwrap(), m0);
    p.set_rules_text("(version 1)\n(rule x)\n".into());
    p.write().unwrap();
    assert_eq!(std::fs::read_to_string(d.join("d.kicad_dru")).unwrap(), "(version 1)\n(rule x)\n");
    let names: Vec<String> = std::fs::read_dir(&*d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.contains(".tmp")), "{names:?}");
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
    let before_mtime = std::fs::metadata(e.join("ecc83-pp.kicad_pro")).unwrap().modified().unwrap();
    let mut p = Project::open(&*e).unwrap();
    p.write().unwrap();
    assert_eq!(std::fs::metadata(e.join("ecc83-pp.kicad_pro")).unwrap().modified().unwrap(), before_mtime);
    assert_eq!(std::fs::read_to_string(e.join("ecc83-pp.kicad_pro")).unwrap(), src);
    assert_eq!(p.pro_text().unwrap(), src);
    let again = Project::open(&*e).unwrap();
    let forced = serde_json::to_string_pretty(again.pro()).unwrap() + "\n";
    assert_eq!(forced, src, "re-serialised text matches KiCad's layout");
}

#[test]
fn project_unknown_keys_preserved() {
    let d = tmp("unknown");
    make(&d);
    let mut p = Project::open(&*d).unwrap();
    p.pro_mut()["board"]["design_settings"]["rules"]["min_clearance"] = serde_json::json!(0.2);
    p.config_mut()["grid"]["sizes"] = toml::Value::Array(vec![toml::Value::Float(1.0)]);
    p.write().unwrap();
    let p2 = Project::open(&*d).unwrap();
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
    let mut p3 = Project::open(&*d).unwrap();
    p3.pro_mut();
    p3.write().unwrap();
    assert_eq!(t, std::fs::read_to_string(d.join("d.kicad_pro")).unwrap());
    assert_eq!(p2.rules_text(), Some("(version 1)\n"));
}

#[test]
fn files_fail_independently() {
    let d = tmp("independent");
    make(&d);
    std::fs::write(d.join("ticad.toml"), "this is = = not toml [").unwrap();
    assert!(Project::open(&*d).is_err());
    let p = Project::open_lenient(&*d).unwrap();
    assert_eq!(p.problems().len(), 1);
    assert!(!p.settings().net_classes.is_empty());
    assert_eq!(p.rules_text(), Some("(version 1)\n"));
    std::fs::write(d.join("ticad.toml"), "").unwrap();
    std::fs::write(d.join("d.kicad_pro"), "{ broken").unwrap();
    let p = Project::open_lenient(&*d).unwrap();
    assert_eq!(p.problems().len(), 1);
    assert_eq!(p.rules_text(), Some("(version 1)\n"));
}
