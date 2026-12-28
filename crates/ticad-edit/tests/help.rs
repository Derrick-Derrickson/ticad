//! Help page resolver and help commands (T5.005, REQ_UI_267, ARCH_UI_015). The desktop opener is
//! a recorded fake: no test starts a browser.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_edit::help::{default_help_page, entries, HelpKind, DIALOG_IDS, PANEL_IDS};
use ticad_edit::prefs::PrefValue;
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

/// A documentation tree in a temporary directory, removed on drop.
struct Docs(PathBuf);

impl Docs {
    fn new(tag: &str, pages: &[&str]) -> Docs {
        let dir = std::env::temp_dir().join(format!("ticad_help_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("docs root");
        for page in pages {
            let file = dir.join(page);
            std::fs::create_dir_all(file.parent().unwrap()).expect("page directory");
            std::fs::write(file, "<html></html>").expect("page");
        }
        Docs(dir)
    }
}

impl Drop for Docs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Opened = Arc<Mutex<Vec<PathBuf>>>;

/// The full registry with `docs` as the documentation root and a recording opener.
fn registry(docs: &Path) -> (Registry, Opened) {
    let reg = ticad_edit::commands::registry();
    reg.prefs().set("help.docs_root", PrefValue::String(docs.display().to_string())).expect("set help.docs_root");
    let opened = Opened::default();
    let record = opened.clone();
    reg.help().set_opener(move |p: &Path| {
        record.lock().unwrap().push(p.to_path_buf());
        Ok(())
    });
    (reg, opened)
}

fn open(reg: &Registry, id: &str) -> Reply {
    reg.invoke(&mut Engine::new(), "help.open", Params::new().text("id", id))
}

fn opened_paths(opened: &Opened) -> Vec<PathBuf> {
    opened.lock().unwrap().clone()
}

// req: REQ_UI_267
#[test]
fn req_ui_267_help_open_resolves_command_page() {
    let docs = Docs::new("command", &["index.html", "reference/commands/route.begin.html"]);
    let (reg, opened) = registry(&docs.0);
    let r = open(&reg, "route.begin");
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(opened_paths(&opened), [docs.0.join("reference/commands/route.begin.html")]);
}

// req: REQ_UI_267
#[test]
fn req_ui_267_help_open_resolves_dialog_page() {
    let docs = Docs::new("dialog", &["index.html", "reference/dialogs/board_setup.html", "reference/panels/layers.html"]);
    let (reg, opened) = registry(&docs.0);
    for id in ["board_setup", "layers"] {
        let r = open(&reg, id);
        assert!(!r.is_error, "{}", r.text);
    }
    assert_eq!(
        opened_paths(&opened),
        [docs.0.join("reference/dialogs/board_setup.html"), docs.0.join("reference/panels/layers.html")]
    );
}

#[test]
fn help_missing_page_falls_back_with_message() {
    let docs = Docs::new("missing", &["index.html"]);
    let (reg, opened) = registry(&docs.0);
    let r = open(&reg, "route.begin");
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("reference/commands/route.begin.html"), "{}", r.text);
    assert!(r.text.contains("index"), "{}", r.text);
    assert_eq!(opened_paths(&opened), [docs.0.join("index.html")]);
}

#[test]
fn help_contents_and_bare_open_show_the_index() {
    let docs = Docs::new("contents", &["index.html"]);
    let (reg, opened) = registry(&docs.0);
    let mut e = Engine::new();
    for id in ["help.contents", "help.open"] {
        let r = reg.invoke(&mut e, id, Params::new());
        assert!(!r.is_error, "{id}: {}", r.text);
    }
    assert_eq!(opened_paths(&opened), [docs.0.join("index.html"), docs.0.join("index.html")]);
}

#[test]
fn help_ids_with_odd_characters_open_nothing() {
    let docs = Docs::new("odd", &["index.html"]);
    let (reg, opened) = registry(&docs.0);
    for id in ["../../etc/passwd", "..", "/etc/passwd", "route.begin/../..", "https://example.org/", "a\\..\\b", "no.such"] {
        let r = open(&reg, id);
        assert!(r.is_error, "{id}: {}", r.text);
    }
    assert!(opened_paths(&opened).is_empty());
}

#[test]
fn help_page_of_an_entry_cannot_leave_the_documentation_root() {
    let docs = Docs::new("escape", &["index.html", "guide/own.html"]);
    let (mut reg, opened) = registry(&docs.0);
    let pages = [("own", "guide/own.html"), ("up", "../secret.html"), ("abs", "/etc/passwd"), ("url", "https://example.org/x.html")];
    for (action, page) in pages {
        let mut s = CommandSpec::new(&format!("test.{action}"), "Test");
        s.help_page = Some(page.into());
        reg.register(s, Box::new(|_, _| Reply::text(""))).expect("register");
    }
    let r = open(&reg, "test.own");
    assert!(!r.is_error, "{}", r.text);
    for id in ["test.up", "test.abs", "test.url"] {
        let r = open(&reg, id);
        assert!(r.is_error, "{id}: {}", r.text);
    }
    assert_eq!(opened_paths(&opened), [docs.0.join("guide/own.html")]);
}

#[test]
fn help_reports_missing_documentation_and_opener_failures() {
    let docs = Docs::new("empty", &[]);
    let (reg, opened) = registry(&docs.0);
    let r = open(&reg, "route.begin");
    assert!(r.is_error && r.text.contains("reference/commands/route.begin.html"), "{}", r.text);
    assert!(opened_paths(&opened).is_empty());

    reg.prefs().set("help.docs_root", PrefValue::String("https://example.org/docs".into())).expect("set");
    let r = open(&reg, "route.begin");
    assert!(r.is_error && r.text.contains("help.docs_root"), "{}", r.text);
    assert!(opened_paths(&opened).is_empty());

    let docs = Docs::new("failing", &["index.html"]);
    reg.prefs().set("help.docs_root", PrefValue::String(docs.0.display().to_string())).expect("set");
    reg.help().set_opener(|_: &Path| Err("no browser".to_string()));
    let r = reg.invoke(&mut Engine::new(), "help.contents", Params::new());
    assert!(r.is_error && r.text.contains("no browser"), "{}", r.text);
}

#[test]
fn help_without_a_desktop_names_the_page() {
    let reg = ticad_edit::commands::registry();
    let r = open(&reg, "route.begin");
    assert!(!r.is_error && r.text.contains("reference/commands/route.begin.html"), "{}", r.text);
}

#[test]
fn help_opener_survives_plugin_reload() {
    let docs = Docs::new("reload", &["index.html"]);
    let (reg, opened) = registry(&docs.0);
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    let r = e.invoke("plugin.reload", Params::new());
    assert!(!r.is_error, "{}", r.text);
    // The reloaded registry has fresh preferences: name the documentation again.
    let root = docs.0.display().to_string();
    let r = e.invoke("prefs.set", Params::new().text("path", "help.docs_root").text("value", &root));
    assert!(!r.is_error, "{}", r.text);
    let r = e.invoke("help.contents", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(opened_paths(&opened).len(), 1);
}

#[test]
fn every_command_panel_and_dialog_has_a_help_page() {
    let reg = ticad_edit::commands::registry();
    let all = entries(&reg.catalog());
    let count = |kind| all.iter().filter(|e| e.kind == kind).count();
    assert_eq!(count(HelpKind::Command), reg.iter().count());
    assert_eq!(count(HelpKind::Panel), PANEL_IDS.len());
    assert_eq!(count(HelpKind::Dialog), DIALOG_IDS.len());
    for e in &all {
        assert_eq!(e.help_page, default_help_page(e.kind, &e.id), "{}", e.id);
    }
    assert_eq!(default_help_page(HelpKind::Command, "route.begin"), "reference/commands/route.begin.html");
}

/// The panel and dialog lists are copies of the UI's (this crate cannot depend on it).
#[test]
fn help_panel_and_dialog_lists_match_the_ui() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ticad-ui/src");
    let mut panels: Vec<String> = std::fs::read_dir(ui.join("panels"))
        .expect("panels directory")
        .flat_map(|f| {
            let text = std::fs::read_to_string(f.expect("entry").path()).expect("panel source");
            text.lines()
                .filter(|l| l.starts_with("pub const ") && l.contains("PANEL_ID: &str = "))
                .filter_map(|l| l.split('"').nth(1).map(String::from))
                .collect::<Vec<_>>()
        })
        .collect();
    panels.sort();
    assert_eq!(panels, PANEL_IDS);
    let app = std::fs::read_to_string(ui.join("app.rs")).expect("app.rs");
    let list = app.split("pub const DIALOG_IDS").nth(1).and_then(|s| s.split("];").next()).expect("DIALOG_IDS");
    let dialogs: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(dialogs, DIALOG_IDS);
}
