//! Project template catalogue and the bundled templates (REQ_UI_269, ARCH_UI_015).

use std::path::{Path, PathBuf};

use ticad_edit::Registry;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_project::template_catalogue::{Template, TemplateCatalogue, TemplateSource, bundled_templates_dir};

const BUNDLED: [(&str, usize); 3] = [("four-layer", 4), ("six-layer", 6), ("two-layer", 2)];

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("ticad-template-catalogue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir` with its bytes, in path order.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(snapshot(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

fn user_template(user: &Path, name: &str, manifest: Option<&str>) {
    let dir = user.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.kicad_pcb")), "(kicad_pcb\n\t(version 20260206)\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t)\n)\n").unwrap();
    if let Some(m) = manifest {
        std::fs::write(dir.join("template.toml"), m).unwrap();
    }
}

fn names(list: &[Template]) -> Vec<&str> {
    list.iter().map(|t| t.name.as_str()).collect()
}

// req: REQ_UI_269
#[test]
fn req_ui_269_templates_listed_from_bundled_and_user_dirs() {
    let bundled = bundled_templates_dir().expect("bundled template directory");
    let before = snapshot(&bundled);
    let root = Scratch::new("list");
    let user = root.0.join("user");

    // A user folder that does not exist yet adds nothing.
    let list = TemplateCatalogue::new(Some(bundled.clone()), Some(user.clone())).list().unwrap();
    assert_eq!(names(&list), ["four-layer", "six-layer", "two-layer"]);
    for (t, (name, layers)) in list.iter().zip(BUNDLED) {
        assert_eq!((t.name.as_str(), t.layers, t.source), (name, Some(layers), TemplateSource::Bundled));
        assert!(!t.description.is_empty(), "{name}: no description");
        let preview = t.preview.as_ref().expect("bundled templates have a preview");
        assert!(std::fs::read(preview).unwrap().starts_with(b"\x89PNG"), "{name}: preview is not a PNG");
        assert!(t.problem.is_none() && !t.replaces_bundled);
    }

    user_template(&user, "mine", Some("description = \"My board\"\n"));
    user_template(&user, "two-layer", None);
    user_template(&user, "broken", Some("description = [\n"));
    std::fs::write(user.join("mine").join("preview.png"), b"\x89PNG").unwrap();
    // Neither a folder without a board nor a loose file is a template, so neither shadows one.
    std::fs::create_dir_all(user.join("four-layer")).unwrap();
    std::fs::write(user.join("notes.txt"), "x").unwrap();

    let cat = TemplateCatalogue::new(Some(bundled.clone()), Some(user.clone()));
    let list = cat.list().unwrap();
    assert_eq!(names(&list), ["broken", "four-layer", "mine", "six-layer", "two-layer"]);
    let mine = cat.find("mine").unwrap();
    assert_eq!((mine.description.as_str(), mine.layers, mine.source), ("My board", Some(1), TemplateSource::User));
    assert_eq!(mine.preview, Some(user.join("mine").join("preview.png")));
    // The user template replaces the bundled one of the same name as a whole: nothing is merged.
    let two = cat.find("two-layer").unwrap();
    assert_eq!((two.source, two.replaces_bundled, two.layers), (TemplateSource::User, true, Some(1)));
    assert_eq!((two.description.as_str(), &two.preview, &two.dir), ("", &None, &user.join("two-layer")));
    assert_eq!(cat.find("four-layer").unwrap().source, TemplateSource::Bundled);
    // A bad template.toml is reported on its template, and the others are still listed.
    assert!(cat.find("broken").unwrap().problem.as_deref().unwrap().contains("template.toml"));
    // A bad board and a bad template.toml are both reported.
    std::fs::write(user.join("broken").join("broken.kicad_pcb"), "(").unwrap();
    let problem = cat.find("broken").unwrap().problem.unwrap();
    assert!(problem.contains("broken.kicad_pcb") && problem.contains("template.toml"), "{problem}");
    let err = cat.find("nope").unwrap_err().to_string();
    assert!(err.contains("nope") && err.contains("two-layer"), "{err}");

    // Without a bundled directory the user templates are still listed.
    let list = TemplateCatalogue::new(None, Some(user)).list().unwrap();
    assert_eq!(names(&list), ["broken", "mine", "two-layer"]);
    assert_eq!(snapshot(&bundled), before);
}

fn invoke(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> String {
    let r = reg.invoke(e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

// req: REQ_UI_269
#[test]
fn req_ui_269_new_project_from_each_bundled_template_opens_with_zero_drc_errors() {
    let bundled = bundled_templates_dir().expect("bundled template directory");
    let before = snapshot(&bundled);
    let root = Scratch::new("new");
    // SAFETY: the other test of this binary passes its directories in, and reads the environment
    // only through `std` (`temp_dir`, the system data directories), which locks against `set_var`.
    unsafe { std::env::set_var("XDG_DATA_HOME", root.0.join("data")) };
    let reg = ticad_edit::commands::registry();
    let listed = invoke(&reg, &mut Engine::new(), "project.templates", Params::new());

    for (name, layers) in BUNDLED {
        assert!(listed.contains(&format!("{name} ({layers} layers, bundled)")), "{listed}");
        let dir = root.0.join(format!("proj-{name}"));
        let mut e = Engine::new();
        invoke(&reg, &mut e, "project.new", Params::new().text("dir", dir.to_str().unwrap()).text("template", name));
        let board = dir.join(format!("proj-{name}.kicad_pcb"));
        assert_eq!(e.board_path(), Some(board.clone()), "{name}: the new board is open");

        // The project is the board and its rules under the new name, without catalogue files.
        let mut files: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, [format!("proj-{name}.kicad_dru"), format!("proj-{name}.kicad_pcb")]);

        // Reopened from disk: the layer count, the rules file and no DRC error.
        let mut e = Engine::new();
        e.open(&board).unwrap();
        let info = invoke(&reg, &mut e, "board.info", Params::new());
        assert!(info.contains("F.Cu") && info.contains("B.Cu"), "{info}");
        let rules = e.reload_rules().unwrap();
        assert!(!rules.to_lowercase().contains("error"), "{name}: {rules}");
        let errors: Vec<_> = e.drc_violations(None).unwrap().into_iter().filter(|v| v.severity == ticad_drc::Severity::Error).collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");

        // The template's rules are in force: a track below their minimum width is reported.
        invoke(&reg, &mut e, "object.add", Params::new().text("kind", "track").text("props", "Start=120mm 100mm End=140mm 100mm Width=0.1mm Layer=F.Cu"));
        let narrow = e.drc_violations(None).unwrap();
        // The limit is the rule file's own: the violation names its rule.
        assert!(narrow.iter().any(|v| v.severity == ticad_drc::Severity::Error && v.rule.contains("Minimum track width")), "{name}: {narrow:?}");

        // A second project.new in the same folder is refused.
        assert!(reg.invoke(&mut e, "project.new", Params::new().text("dir", dir.to_str().unwrap()).text("template", name)).is_error);
    }

    // The bundled directory is never written to, not even when asked for.
    for target in [bundled.join("mine"), bundled.join("two-layer")] {
        let r = reg.invoke(&mut Engine::new(), "project.new", Params::new().text("dir", target.to_str().unwrap()).text("template", "two-layer"));
        assert!(r.is_error && r.text.contains("bundled"), "{}", r.text);
    }
    assert_eq!(snapshot(&bundled), before);
}
