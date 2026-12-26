//! Opening and saving update the recent-projects list, and the `project.*` commands read it
//! (REQ_UI_239).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::Registry;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("ticad_recent_cmd_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    Scratch(dir)
}

/// A front end: an engine dispatching to a registry whose list is stored under `dir`.
fn session(dir: &Path) -> (Arc<Registry>, Engine) {
    let reg = Arc::new(registry());
    reg.recent().attach(&dir.join("state"));
    let mut engine = Engine::new();
    engine.set_dispatch(reg.clone());
    (reg, engine)
}

fn ok(e: &mut Engine, id: &str, params: Params) -> Reply {
    let r = e.invoke(id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r
}

fn path_param(p: &Path) -> Params {
    Params::new().text("path", &p.display().to_string())
}

fn number(n: i64) -> Params {
    Params::new().with("n", Value::Int(n))
}

#[test]
fn recent_commands_follow_new_open_save_and_clear() {
    let t = scratch("follow");
    let (a, b, c) = (t.0.join("a.kicad_pcb"), t.0.join("b.kicad_pcb"), t.0.join("c.kicad_pcb"));
    let (reg, mut e) = session(&t.0);
    assert_eq!(ok(&mut e, "project.recent", Params::new()).text, "no recent projects");
    ok(&mut e, "board.new", path_param(&a));
    ok(&mut e, "board.new", path_param(&b));
    ok(&mut e, "board.open", path_param(&a));
    ok(&mut e, "board.save", path_param(&c));
    let listed: Vec<PathBuf> = reg.recent().list().expect("list").into_iter().map(|r| r.path).collect();
    assert_eq!(listed, [c.clone(), a.clone(), b.clone()]);

    // A later process reads the same list and opens from it.
    let (_reg, mut later) = session(&t.0);
    let text = ok(&mut later, "project.recent", Params::new()).text;
    assert_eq!(text, format!("1  {}\n2  {}\n3  {}", c.display(), a.display(), b.display()));
    ok(&mut later, "project.open_recent", number(3));
    assert_eq!(later.board_path(), Some(b.clone()));

    std::fs::remove_file(&a).expect("remove board");
    let text = ok(&mut later, "project.recent", Params::new()).text;
    assert!(text.contains(&format!("{}  (missing)", a.display())), "{text}");
    for n in [0, 3, 4, -1] {
        let r = later.invoke("project.open_recent", number(n));
        assert!(r.is_error, "entry {n}: {}", r.text);
    }
    assert_eq!(later.board_path(), Some(b));

    ok(&mut later, "project.clear_recent", Params::new());
    assert_eq!(ok(&mut later, "project.recent", Params::new()).text, "no recent projects");
}

#[test]
fn recent_list_is_not_in_exported_preferences() {
    let t = scratch("prefs");
    let board = t.0.join("secret-name.kicad_pcb");
    let (_reg, mut e) = session(&t.0);
    ok(&mut e, "board.new", path_param(&board));
    let out = t.0.join("prefs.toml");
    ok(&mut e, "prefs.export", Params::new().text("file", &out.display().to_string()));
    let text = std::fs::read_to_string(&out).expect("exported preferences");
    assert!(!text.contains("secret-name"), "{text}");
}
