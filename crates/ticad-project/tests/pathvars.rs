//! Path variables (REQ_UI_223, ARCH_IO_002): `${NAME}` in library and model paths, resolved from
//! the project, the user configuration, then the environment, and written back in variable form.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_project::{PathVarError, PathVars, Project};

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
    let d = std::env::temp_dir().join(format!("ticad-pathvars-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// A design in `dir`: an empty `.kicad_pro` and a `ticad.toml` with the given `[paths]` lines.
fn make_project(dir: &Path, paths: &str) {
    std::fs::write(dir.join("d.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("ticad.toml"), format!("[paths]\n{paths}")).unwrap();
}

// req: REQ_UI_223
#[test]
fn req_ui_223_project_portable_between_machines() {
    // The same design, copied to two roots. Only the user configuration differs: it says where
    // the shared footprint library lives on each machine.
    let (root_a, root_b) = (tmp("portable-a"), tmp("portable-b"));
    for root in [&*root_a, &*root_b] {
        let lib = root.join("parts/Lib.pretty");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("R_0603.kicad_mod"), "(footprint \"R_0603\")\n").unwrap();
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        make_project(&proj, "");
    }
    let design_a = std::fs::read(root_a.join("proj/ticad.toml")).unwrap();
    assert_eq!(design_a, std::fs::read(root_b.join("proj/ticad.toml")).unwrap());

    for root in [&*root_a, &*root_b] {
        let user = vars(&[("PARTS", root.join("parts").to_str().unwrap())]);
        let p = Project::open(root.join("proj")).unwrap();
        let pv = PathVars::for_project(&p, user);
        let found = pv.resolve_path("${PARTS}/Lib.pretty/R_0603.kicad_mod").unwrap();
        assert!(found.is_file(), "library not found under {}", root.display());
        assert_eq!(found, root.join("parts/Lib.pretty/R_0603.kicad_mod"));
        // What gets saved names the variable, never this machine's root.
        let saved = pv.unresolve_path(&found);
        assert_eq!(saved, "${PARTS}/Lib.pretty/R_0603.kicad_mod");
        assert!(!saved.contains(root.to_str().unwrap()));
        // A file of the project itself is written relative to ${KIPRJMOD}.
        assert_eq!(pv.unresolve_path(&root.join("proj/ticad.toml")), "${KIPRJMOD}/ticad.toml");
    }
}

// req: REQ_UI_223
#[test]
fn pathvars_precedence() {
    let d = tmp("precedence");
    make_project(&d, "X = \"/project/x\"\nY = \"/project/y\"\nKIPRJMOD = \"/not/allowed\"\n");
    let p = Project::open(&*d).unwrap();
    let user = vars(&[("X", "/user/x"), ("Z", "/user/z")]);
    let pv = PathVars::for_project(&p, user);
    let env = |n: &str| match n {
        "Z" => Some("/env/z".to_string()),
        "W" => Some("/env/w".to_string()),
        _ => None,
    };
    let r = |s: &str| pv.resolve_path_with_env(s, env).unwrap();
    // Project over user over environment.
    assert_eq!(r("${X}"), PathBuf::from("/project/x"));
    assert_eq!(r("${Y}"), PathBuf::from("/project/y"));
    // User over environment.
    assert_eq!(r("${Z}"), PathBuf::from("/user/z"));
    // Environment when nothing else defines it.
    assert_eq!(r("${W}"), PathBuf::from("/env/w"));
    // ${KIPRJMOD} is the project directory, whatever the project file says.
    assert_eq!(r("${KIPRJMOD}/lib"), d.join("lib"));
    // Text without variables is kept as given.
    assert_eq!(r("/abs/plain"), PathBuf::from("/abs/plain"));
}

// req: REQ_UI_223
#[test]
fn pathvars_undefined_is_reported() {
    let d = tmp("undefined");
    make_project(&d, "");
    let p = Project::open(&*d).unwrap();
    let pv = PathVars::for_project(&p, BTreeMap::new());
    let err = pv.resolve_path_with_env("${T1048_NO_SUCH_VAR}/lib.pretty", |_| None).unwrap_err();
    assert_eq!(err, PathVarError::Undefined { name: "T1048_NO_SUCH_VAR".into(), path: "${T1048_NO_SUCH_VAR}/lib.pretty".into() });
    assert!(err.to_string().contains("T1048_NO_SUCH_VAR"));
    // A variable that refers to itself is reported too, not expanded forever.
    let pv = PathVars::new(&*d, vars(&[("LOOP", "${LOOP}/x")]), BTreeMap::new());
    assert!(pv.resolve_path_with_env("${LOOP}", |_| None).is_err());
}

// req: REQ_UI_223
#[test]
fn unresolve_ignores_kiprjmod_and_hidden_entries_in_tables() {
    let d = tmp("anchors");
    make_project(&d, "KIPRJMOD = \"/libs\"\nX = \"/project/x\"\n");
    let p = Project::open(&*d).unwrap();
    // A user KIPRJMOD and a user X that the project's X hides: neither may become an anchor.
    let user = vars(&[("KIPRJMOD", "/user/libs"), ("X", "/user/x")]);
    let pv = PathVars::for_project(&p, user);
    let no_env = |_: &str| None;
    // Under the table's KIPRJMOD value, the path is saved absolute, and it resolves back to itself.
    for path in [PathBuf::from("/libs/A.pretty"), PathBuf::from("/user/libs/A.pretty"), PathBuf::from("/user/x/F.pretty")] {
        let saved = pv.unresolve_path(&path);
        assert!(!saved.contains("${"), "{path:?} saved as {saved}");
        assert_eq!(pv.resolve_path_with_env(&saved, no_env).unwrap(), path);
    }
    // The real project directory still anchors ${KIPRJMOD}.
    let inside = d.join("A.pretty");
    let saved = pv.unresolve_path(&inside);
    assert_eq!(saved, "${KIPRJMOD}/A.pretty");
    assert_eq!(pv.resolve_path_with_env(&saved, no_env).unwrap(), inside);
    // The project's X is the one that counts.
    assert_eq!(pv.unresolve_path(&PathBuf::from("/project/x/F.pretty")), "${X}/F.pretty");
}
