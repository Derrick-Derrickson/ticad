use std::path::PathBuf;
use ticad_edit::keymap::{Context, KeyEvent, KeySequence, Keymap, Resolve};
use ticad_edit::keymap_io::{
    export_keymap, format_shortcut_list_html, format_shortcut_list_text, import_keymap, write_shortcut_list,
};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_keymap_io_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_204
#[test]
fn req_ui_204_shortcut_import_export_round_trip() {
    let dir = TempDir::new("roundtrip");
    let export_path = dir.0.join("shortcuts.keymap");

    // Build a keymap with a preset base plus user overrides, bind via registry, and export.
    let reg = ticad_edit::commands::registry();
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        *km = Keymap::with_preset(
            "ticad",
            vec![
                (Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap(), "edit.undo".into()),
                (Context::Canvas, KeySequence::parse("G, R").unwrap(), "route.auto".into()),
            ],
        );
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units").unwrap();
        km.bind(Context::Panel, KeySequence::parse("F5").unwrap(), "board.info").unwrap();
    }

    let mut engine = Engine::new();
    let reply = reg.invoke(
        &mut engine,
        "keys.export",
        Params::new().text("file", export_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "keys.export failed: {}", reply.text);
    assert!(export_path.exists());

    // Clear the keymap and import back via keys.import.
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        *km = Keymap::new();
    }
    let reply = reg.invoke(
        &mut engine,
        "keys.import",
        Params::new().text("file", export_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "keys.import failed: {}", reply.text);

    // Every exported binding (both preset base and user overrides) must resolve identically.
    let km_handle = reg.keymap();
    let mut km = km_handle.lock();
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.toggle_units"));
    assert_eq!(
        km.resolve(
            KeyEvent::new(ticad_edit::keymap::Key::Char('z'), ticad_edit::keymap::Modifiers::CTRL),
            Context::Canvas
        ),
        Resolve::Command("edit.undo")
    );
    assert_eq!(
        km.resolve(KeyEvent::new(ticad_edit::keymap::Key::F(5), ticad_edit::keymap::Modifiers::NONE), Context::Panel),
        Resolve::Command("board.info")
    );
    assert!(matches!(km.resolve(KeyEvent::char('g'), Context::Canvas), Resolve::Pending(_)));
    assert_eq!(km.resolve(KeyEvent::char('r'), Context::Canvas), Resolve::Command("route.auto"));
}

#[test]
fn import_reports_conflicts_and_unknown_commands_without_overwriting() {
    let dir = TempDir::new("conflicts");
    let import_path = dir.0.join("incoming.keymap");

    // Existing keymap has Q -> view.toggle_units and G, R -> route.autoroute.
    let reg = ticad_edit::commands::registry();
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units").unwrap();
        km.bind(Context::Canvas, KeySequence::parse("G, R").unwrap(), "route.auto").unwrap();
    }

    // Incoming file has:
    // 1. A duplicate conflict on Q (different command)
    // 2. A prefix conflict on G (prefix of G, R)
    // 3. An unknown command on U
    // 4. A valid non-conflicting binding on I -> board.info
    let content = "\
# ticad keymap
preset custom
bind canvas \"Q\" board.info
bind canvas \"G\" view.zoom_in
bind canvas \"U\" nonexistent.command
bind canvas \"I\" board.info
";
    std::fs::write(&import_path, content).unwrap();

    let mut engine = Engine::new();
    let reply = reg.invoke(
        &mut engine,
        "keys.import",
        Params::new().text("file", import_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "keys.import failed: {}", reply.text);
    assert!(reply.text.contains("conflict") || reply.text.contains("Conflict"), "{}", reply.text);
    assert!(reply.text.contains("nonexistent.command"), "{}", reply.text);

    // Verify existing bindings were NOT overwritten, unknown was NOT bound, and valid non-conflicting WAS bound.
    let km_handle = reg.keymap();
    let mut km = km_handle.lock();
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.toggle_units"));
    assert_eq!(km.resolve(KeyEvent::char('u'), Context::Canvas), Resolve::Nothing);
    assert_eq!(km.resolve(KeyEvent::char('i'), Context::Canvas), Resolve::Command("board.info"));

    // Also verify the structured ImportReport API directly.
    let mut direct_km = Keymap::new();
    direct_km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units").unwrap();
    let report = import_keymap(&mut direct_km, &import_path, Some(&reg.catalog())).unwrap();
    assert_eq!(report.imported, 2); // G and I
    assert_eq!(report.conflicts.len(), 1); // Q
    assert_eq!(report.unknown_commands.len(), 1); // nonexistent.command
    assert_eq!(report.unknown_commands[0].command, "nonexistent.command");
    assert_eq!(direct_km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.toggle_units"));
}

#[test]
fn export_and_import_direct_api_round_trip() {
    let dir = TempDir::new("direct");
    let path = dir.0.join("direct.keymap");

    let mut src = Keymap::new();
    src.bind(Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap(), "edit.undo").unwrap();
    src.bind(Context::Canvas, KeySequence::parse(",").unwrap(), "view.grid").unwrap();
    export_keymap(&src, &path).unwrap();

    let mut dst = Keymap::new();
    let report = import_keymap(&mut dst, &path, None).unwrap();
    assert_eq!(report.imported, 2);
    assert!(report.conflicts.is_empty());
    assert!(report.unknown_commands.is_empty());
    assert_eq!(dst.bindings_for(Context::Canvas, "edit.undo").len(), 1);
    assert_eq!(dst.bindings_for(Context::Canvas, "view.grid").len(), 1);
}

// req: REQ_UI_205
#[test]
fn req_ui_205_printable_shortcut_list() {
    let dir = TempDir::new("list");
    let html_path = dir.0.join("shortcuts.html");
    let txt_path = dir.0.join("shortcuts.txt");

    let reg = ticad_edit::commands::registry();
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units").unwrap();
        km.bind(Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap(), "edit.undo").unwrap();
        km.bind(Context::Canvas, KeySequence::parse("Ctrl+Y").unwrap(), "edit.redo").unwrap();
        km.bind(Context::Canvas, KeySequence::parse("Ctrl+Shift+Z").unwrap(), "edit.redo").unwrap();
        km.bind(Context::Canvas, KeySequence::parse("F1").unwrap(), "board.info").unwrap();
    }

    let mut engine = Engine::new();
    let reply = reg.invoke(
        &mut engine,
        "keys.list",
        Params::new().text("file", html_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "keys.list failed: {}", reply.text);
    assert!(html_path.exists(), "HTML file was not created");
    assert!(txt_path.exists(), "plain text file was not created");

    let html = std::fs::read_to_string(&html_path).unwrap();
    let txt = std::fs::read_to_string(&txt_path).unwrap();

    // Every binding is present exactly once in both HTML and plain text.
    assert!(html.contains("<table") && html.contains("</table>"));
    for (seq, cmd) in [
        ("Q", "view.toggle_units"),
        ("Ctrl+Z", "edit.undo"),
        ("Ctrl+Y", "edit.redo"),
        ("Ctrl+Shift+Z", "edit.redo"),
        ("F1", "board.info"),
    ] {
        assert_eq!(
            txt.matches(seq).count(),
            1,
            "expected '{seq}' once in text output:\n{txt}"
        );
        assert!(txt.contains(cmd), "expected '{cmd}' in text output:\n{txt}");
        assert_eq!(
            html.matches(&format!("<td>{seq}</td>")).count(),
            1,
            "expected '{seq}' once in HTML output:\n{html}"
        );
        assert!(html.contains(cmd), "expected '{cmd}' in HTML output:\n{html}");
    }

    // Verify sorting by menu: Edit/... comes before File/... or View/...
    let edit_pos = txt.find("edit.undo").unwrap();
    let view_pos = txt.find("view.toggle_units").unwrap();
    assert!(edit_pos < view_pos, "expected Edit menu before View menu in:\n{txt}");

    // Also test direct formatting helpers with a custom Registry.
    let mut custom_reg = Registry::new();
    let mut s1 = ticad_edit::CommandSpec::new("z.cmd", "Z Command");
    s1.menu = Some("Alpha/First".into());
    custom_reg.register(s1, Box::new(|_, _| ticad_engine::Reply::text(""))).unwrap();
    let mut s2 = ticad_edit::CommandSpec::new("a.cmd", "A Command");
    s2.menu = Some("Beta/Second".into());
    custom_reg.register(s2, Box::new(|_, _| ticad_engine::Reply::text(""))).unwrap();

    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("Z").unwrap(), "z.cmd").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("A").unwrap(), "a.cmd").unwrap();

    let direct_txt = format_shortcut_list_text(&km, Some(&custom_reg.catalog()));
    let direct_html = format_shortcut_list_html(&km, Some(&custom_reg.catalog()));
    assert!(direct_txt.find("z.cmd").unwrap() < direct_txt.find("a.cmd").unwrap());
    assert!(direct_html.find("z.cmd").unwrap() < direct_html.find("a.cmd").unwrap());

    let out_base = dir.0.join("both");
    let (h, t) = write_shortcut_list(&km, Some(&custom_reg.catalog()), &out_base).unwrap();
    assert!(h.exists() && t.exists());
}

#[test]
fn gesture_bindings_round_trip_through_keymap_text_and_import() {
    use ticad_edit::gesture::StrokePattern;
    use ticad_edit::keymap_io::import_keymap_from_str;

    let mut km = Keymap::new();
    let pat_e = StrokePattern::parse("E").unwrap();
    let pat_es = StrokePattern::parse("E-S").unwrap();
    km.bind_gesture(Context::Canvas, pat_e.clone(), "view.fit")
        .unwrap();
    km.bind_gesture(Context::Canvas, pat_es.clone(), "view.toggle_units")
        .unwrap();

    let text = km.to_text();
    assert!(text.contains("bind_gesture canvas \"E\" view.fit"), "{text}");
    assert!(
        text.contains("bind_gesture canvas \"E-S\" view.toggle_units"),
        "{text}"
    );

    let parsed = Keymap::from_text(&text).expect("from_text with gesture bindings");
    assert_eq!(
        parsed.resolve_gesture(&pat_e, Context::Canvas),
        Some("view.fit")
    );
    assert_eq!(
        parsed.resolve_gesture(&pat_es, Context::Canvas),
        Some("view.toggle_units")
    );

    // import_keymap_from_str also accepts keymap text containing gesture directives.
    let mut dst = Keymap::new();
    let report = import_keymap_from_str(&mut dst, &text, None).expect("import_keymap_from_str");
    assert!(report.conflicts.is_empty());
    assert!(report.unknown_commands.is_empty());
}
