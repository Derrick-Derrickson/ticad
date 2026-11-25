//! Template lookup through path variables and the user's template folder (REQ_BRD_082,
//! REQ_UI_223). One test only: it sets the XDG directories, which are process-wide.
use std::path::{Path, PathBuf};
use ticad_engine::Engine;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BOARD: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"ticad\")\n\t(general (thickness 1.6))\n\t(paper \"A4\")\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t)\n\t(title_block (title \"Searched\"))\n\t(setup (pad_to_mask_clearance 0))\n)\n";

fn make_template(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{name}.kicad_pcb")), BOARD).unwrap();
}

#[test]
fn template_paths_use_user_variables_and_the_template_folder() {
    let root = Scratch(std::env::temp_dir().join(format!("ticad-engine-template-search-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    let (cfg, data, lib) = (root.0.join("cfg"), root.0.join("data"), root.0.join("lib"));
    // A user paths.toml defines MY_TEMPLATES; a template named "shelf" lives in the template folder.
    std::fs::create_dir_all(cfg.join("ticad")).unwrap();
    std::fs::write(cfg.join("ticad").join("paths.toml"), format!("[paths]\nMY_TEMPLATES = \"{}\"\n", lib.display())).unwrap();
    make_template(&lib.join("mine"), "mine");
    make_template(&data.join("ticad").join("templates").join("shelf"), "shelf");
    // SAFETY: this binary has no other test, so no other thread reads the environment concurrently.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &cfg);
        std::env::set_var("XDG_DATA_HOME", &data);
    }

    let mut e = Engine::new();
    // A variable from the user's [paths] resolves in the template path.
    let dest = root.0.join("out1").join("a.kicad_pcb");
    e.new_board_from(&dest, Some(Path::new("${MY_TEMPLATES}/mine")), None, 2, &[], None).unwrap();
    assert!(std::fs::read_to_string(&dest).unwrap().contains("Searched"));
    // A bare name is looked up in the template folder.
    let dest = root.0.join("out2").join("b.kicad_pcb");
    e.new_board_from(&dest, Some(Path::new("shelf")), None, 2, &[], None).unwrap();
    assert!(dest.exists());
    // An unknown bare name is an error that names the folder searched; nothing is written.
    let dest = root.0.join("out3").join("c.kicad_pcb");
    let err = e.new_board_from(&dest, Some(Path::new("nope")), None, 2, &[], None).unwrap_err();
    assert!(err.0.contains("templates"), "{}", err.0);
    assert!(!dest.exists());
    // The rules= path resolves through the same variables.
    let rules_dir = lib.join("rules");
    std::fs::create_dir_all(&rules_dir).unwrap();
    std::fs::write(rules_dir.join("wide.kicad_dru"), "(version 1)\n").unwrap();
    let dest = root.0.join("out4").join("d.kicad_pcb");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    e.new_board_from(&dest, None, Some(Path::new("${MY_TEMPLATES}/rules/wide.kicad_dru")), 2, &[], None).unwrap();
    assert!(dest.with_extension("kicad_dru").exists());
}
