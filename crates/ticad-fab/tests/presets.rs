//! Output preset tests (REQ_OUT_184, REQ_OUT_185, ARCH_OUT_001).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_fab::framework::{
    default_outputs, load_outputs, merge_with_defaults, run_outputs, Registry, Snapshot,
};
use ticad_fab::presets::{
    apply_preset_to_config, list_presets, preset_file_path, preset_from_config, shipped_presets,
    OutputPreset, PresetScope,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_fab_presets_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_board(rel: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(rel);
    ticad_model::load(p).unwrap().0
}

// req: REQ_OUT_184
#[test]
fn req_out_184_settings_saved_as_preset_and_loaded_give_identical_output() {
    let reg = Registry::with_defaults();
    let board = Arc::new(corpus_board("pic_programmer/pic_programmer.kicad_pcb"));
    let snap = Snapshot::new(board, "pic_programmer");

    let dir_a = TempDir::new("a");
    let dir_b = TempDir::new("b");
    let presets_dir = TempDir::new("presets");

    // Configure non-default formats, extensions, column layouts, and generator settings in project A.
    let config_a = dir_a.0.join("ticad.toml");
    let toml_a = r#"
[fields]
carry = ["mpn", "manufacturer"]
ignore = ["description"]

[[output]]
generator = "gerber"
add_to_all = ["Edge.Cuts"]
documentation = true

[[output]]
generator = "excellon"
merge_pth_npth = true
units = "inch"

[[output]]
generator = "position"
format = "fixed"
origin = "user"

[[output]]
generator = "bom"
file = "{board}-custom-bom.tsv"
group_by = ["{value}", "{footprint}"]
skip = ["dnp"]
sort = "{ref}"
separator = "\t"
quote = "needed"
columns = [["Qty", "{qty}"], ["Designators", "{refs}"], ["Val", "{value}"], ["Pkg", "{footprint}"]]

[[output]]
generator = "placement"
file = "{board}-custom-cpl.csv"
sort = "{ref}"
columns = [["Ref", "{ref}"], ["X", "{x:.3}"], ["Y", "{y_up:.3}"], ["Side", "{side:TOP|BOTTOM}"]]
"#;
    std::fs::write(&config_a, toml_a).unwrap();

    let defs_a = merge_with_defaults(load_outputs(&config_a, &reg).unwrap());
    let out_a = run_outputs(&snap, &reg, &defs_a, None).unwrap();

    // Save project A's output settings as a preset.
    let preset = preset_from_config(Some(&config_a), &reg).unwrap();
    let preset_path = preset_file_path(&presets_dir.0, "custom_fab").unwrap();
    preset.save(&preset_path).unwrap();

    // Project B starts with unrelated ticad.toml sections that must be preserved.
    let config_b = dir_b.0.join("ticad.toml");
    std::fs::write(&config_b, "[paths]\nCUSTOM = \"/tmp/custom\"\n").unwrap();

    // Load the preset into project B and verify outputs are byte-identical.
    let loaded = OutputPreset::load(&preset_path, &reg).unwrap();
    apply_preset_to_config(&loaded, &config_b).unwrap();

    let config_b_text = std::fs::read_to_string(&config_b).unwrap();
    assert!(
        config_b_text.contains("[paths]"),
        "existing non-output sections in ticad.toml must be preserved"
    );

    let defs_b = merge_with_defaults(load_outputs(&config_b, &reg).unwrap());
    let out_b = run_outputs(&snap, &reg, &defs_b, None).unwrap();

    assert_eq!(out_a, out_b);
}

// req: REQ_OUT_185
#[test]
fn req_out_185_nothing_shipped_names_a_manufacturer() {
    const MANUFACTURERS: &[&str] = &[
        "jlcpcb",
        "pcbway",
        "oshpark",
        "osh park",
        "seeed",
        "elecrow",
        "macrofab",
        "eurocircuits",
        "aisler",
        "screaming circuits",
        "sunstone",
        "4pcb",
        "advanced circuits",
        "allpcb",
        "nextpcb",
        "dirtypcbs",
        "sierra circuits",
        "bay area circuits",
        "beta layout",
        "pcbcart",
        "tempo automation",
    ];

    // 1. Shipped presets list is empty.
    assert!(
        shipped_presets().is_empty(),
        "ticad must not ship any built-in manufacturer presets: {:?}",
        shipped_presets()
    );

    // 2. Default outputs and generator schemas name no manufacturer.
    let reg = Registry::with_defaults();
    for def in default_outputs() {
        let lower_id = def.generator.to_ascii_lowercase();
        for m in MANUFACTURERS {
            assert!(
                !lower_id.contains(m),
                "default output generator `{}` names manufacturer `{m}`",
                def.generator
            );
        }
    }
    for id in reg.ids() {
        let generator = reg.get(id).unwrap();
        let schema = generator.settings();
        for field in &schema.fields {
            let text = format!("{} {}", field.name, field.description).to_ascii_lowercase();
            for m in MANUFACTURERS {
                assert!(
                    !text.contains(m),
                    "generator `{id}` setting `{}` mentions manufacturer `{m}`",
                    field.name
                );
            }
        }
    }

    // 3. Shipped source and resource dirs contain no manufacturer names (in paths or contents).
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../..");
    let mut stack = vec![
        manifest_dir.join("src"),
        repo_root.join("examples"),
        repo_root.join("crates/ticad-edit/assets"),
        repo_root.join("crates/ticad-ui/assets"),
    ];
    while let Some(dir) = stack.pop() {
        if !dir.exists() {
            continue;
        }
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                let lower_name = name.to_ascii_lowercase();
                for m in MANUFACTURERS {
                    assert!(
                        !lower_name.contains(m),
                        "shipped path {} names manufacturer `{m}`",
                        path.display()
                    );
                }
            }
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "rs" | "toml" | "md" | "txt" | "json" | "ftl" | "svg"))
            {
                let text = std::fs::read_to_string(&path).unwrap().to_ascii_lowercase();
                for m in MANUFACTURERS {
                    assert!(
                        !text.contains(m),
                        "shipped file {} mentions manufacturer `{m}`",
                        path.display()
                    );
                }
            }
        }
    }
}

#[test]
fn preset_list_and_name_validation() {
    let proj_dir = TempDir::new("list_proj");
    let user_dir = TempDir::new("list_user");

    assert!(preset_file_path(&proj_dir.0, "").is_err());
    assert!(preset_file_path(&proj_dir.0, "../escape").is_err());
    assert!(preset_file_path(&proj_dir.0, "a/b").is_err());
    assert!(preset_file_path(&proj_dir.0, ".hidden").is_err());

    let p = OutputPreset {
        fields: None,
        outputs: default_outputs(),
    };
    p.save(&preset_file_path(&proj_dir.0, "zeta").unwrap()).unwrap();
    p.save(&preset_file_path(&proj_dir.0, "alpha").unwrap()).unwrap();
    p.save(&preset_file_path(&user_dir.0, "shared").unwrap()).unwrap();

    let entries = list_presets(Some(&proj_dir.0), Some(&user_dir.0)).unwrap();
    let summary: Vec<(&str, PresetScope)> = entries.iter().map(|e| (e.name.as_str(), e.scope)).collect();
    assert_eq!(
        summary,
        vec![
            ("alpha", PresetScope::Project),
            ("zeta", PresetScope::Project),
            ("shared", PresetScope::User),
        ]
    );
}

#[test]
fn apply_preset_preserves_comments_and_removes_absent_fields() {
    let reg = Registry::with_defaults();
    let dir = TempDir::new("preserve");
    let config_path = dir.0.join("ticad.toml");

    let initial = r#"# Top-level project comment
[paths]
# Keep this path comment
Z_CUSTOM = "/tmp/z"
A_CUSTOM = "/tmp/a"

[checks]
min_track = "0.15mm" # inline comment

[fields]
carry = ["old_field"]
ignore = ["old_ignore"]

[[output]]
generator = "gerber"
"#;
    std::fs::write(&config_path, initial).unwrap();

    // Load a preset with no [fields]: existing [fields] must be removed,
    // while comments, key order, and unrelated sections remain intact.
    let preset = OutputPreset {
        fields: None,
        outputs: default_outputs(),
    };
    apply_preset_to_config(&preset, &config_path).unwrap();

    let updated = std::fs::read_to_string(&config_path).unwrap();
    assert!(updated.contains("# Top-level project comment"), "{updated}");
    assert!(updated.contains("# Keep this path comment"), "{updated}");
    assert!(updated.contains("min_track = \"0.15mm\" # inline comment"), "{updated}");
    let z_pos = updated.find("Z_CUSTOM").unwrap();
    let a_pos = updated.find("A_CUSTOM").unwrap();
    assert!(z_pos < a_pos, "key order in [paths] must be preserved:\n{updated}");
    assert!(
        !updated.contains("[fields]") && !updated.contains("old_field"),
        "existing [fields] must be removed when preset has no fields:\n{updated}"
    );

    let parsed = OutputPreset::load(&config_path, &reg).unwrap();
    assert_eq!(parsed.fields, None);
    assert_eq!(parsed.outputs, preset.outputs);
}
