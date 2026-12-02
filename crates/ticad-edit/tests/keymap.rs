use std::path::PathBuf;
use std::time::{Duration, Instant};
use ticad_edit::keymap::{
    BindError, Context, Key, KeyEvent, KeySequence, KeyStroke, Keymap, Modifiers, Resolve, MAX_SEQUENCE_LEN,
};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_keymap_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_201
#[test]
fn req_ui_201_bind_any_command_to_any_key() {
    let mut km = Keymap::new();

    // Sample of commands bound to single keys, modified combinations, and multi-key sequences.
    let samples = [
        ("view.toggle_units", "Q"),
        ("edit.undo", "Ctrl+Z"),
        ("edit.redo", "Ctrl+Shift+Z"),
        ("board.info", "F1"),
        ("route.autoroute", "G, R"),
        ("view.zoom_fit", "Home"),
    ];
    for (cmd, keys) in samples {
        let seq = KeySequence::parse(keys).unwrap();
        km.bind(Context::Canvas, seq, cmd).unwrap();
    }

    // Multiple bindings per command (UIG-069).
    km.bind(Context::Canvas, KeySequence::parse("Ctrl+Y").unwrap(), "edit.redo").unwrap();
    assert_eq!(km.bindings_for(Context::Canvas, "edit.redo").len(), 2);

    // Resolve each binding.
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.toggle_units"));
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('z'), Modifiers::CTRL), Context::Canvas),
        Resolve::Command("edit.undo")
    );
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('z'), Modifiers::CTRL_SHIFT), Context::Canvas),
        Resolve::Command("edit.redo")
    );
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('y'), Modifiers::CTRL), Context::Canvas),
        Resolve::Command("edit.redo")
    );
    assert_eq!(km.resolve(KeyEvent::new(Key::F(1), Modifiers::NONE), Context::Canvas), Resolve::Command("board.info"));
    assert_eq!(km.resolve(KeyEvent::new(Key::Home, Modifiers::NONE), Context::Canvas), Resolve::Command("view.zoom_fit"));

    // Keyboard-layout character matching (UIG-073): physical key 'y' producing 'z' triggers 'z' binding.
    let qwertz_z = KeyEvent::with_text(Key::Char('y'), Modifiers::CTRL, Some('z'));
    assert_eq!(km.resolve(qwertz_z, Context::Canvas), Resolve::Command("edit.undo"));

    // Meta (Super) is accepted (UIG-068) and flagged as using Meta.
    let meta_seq = KeySequence::parse("Meta+K").unwrap();
    assert!(meta_seq.uses_meta());
    km.bind(Context::Canvas, meta_seq, "view.grid").unwrap();
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('k'), Modifiers::META), Context::Canvas),
        Resolve::Command("view.grid")
    );

    // Rebind replaces an existing key sequence's command.
    km.rebind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.units").unwrap();
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.units"));

    // Unbind removes the binding.
    assert!(km.unbind(Context::Canvas, KeySequence::parse("Q").unwrap()));
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Nothing);

    // Named preset + user overrides survive text save/load round-trip.
    let preset_bindings = vec![(Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap(), "edit.undo".to_string())];
    let mut with_preset = Keymap::with_preset("ticad", preset_bindings);
    with_preset.bind(Context::Canvas, KeySequence::parse("U").unwrap(), "view.toggle_units").unwrap();
    with_preset.unbind(Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap());

    let dir = TempDir::new("roundtrip");
    let path = dir.0.join("keys.keymap");
    with_preset.save(&path).unwrap();
    let mut loaded = Keymap::load(&path).unwrap();
    assert_eq!(loaded.preset_name(), "ticad");
    assert_eq!(loaded.resolve(KeyEvent::char('u'), Context::Canvas), Resolve::Command("view.toggle_units"));
    assert_eq!(
        loaded.resolve(KeyEvent::new(Key::Char('z'), Modifiers::CTRL), Context::Canvas),
        Resolve::Nothing
    );

    // Registry commands keys.bind and keys.unbind mutate the registry's keymap.
    let reg: Registry = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    let r = reg.invoke(&mut engine, "keys.bind", Params::new().text("command", "board.info").text("key", "I"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.keymap().lock().resolve(KeyEvent::char('i'), Context::Canvas), Resolve::Command("board.info"));

    let r = reg.invoke(&mut engine, "keys.unbind", Params::new().text("key", "I"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.keymap().lock().resolve(KeyEvent::char('i'), Context::Canvas), Resolve::Nothing);
}

// req: REQ_UI_206
#[test]
fn req_ui_206_single_unmodified_key() {
    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("q").unwrap(), "view.toggle_units").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("+").unwrap(), "view.zoom_in").unwrap();
    km.bind(Context::Panel, KeySequence::parse("r").unwrap(), "panel.refresh").unwrap();
    km.bind(Context::TextField, KeySequence::parse("Ctrl+A").unwrap(), "edit.select_all").unwrap();

    // Unmodified keys act in Canvas and Panel.
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::Canvas), Resolve::Command("view.toggle_units"));
    assert_eq!(km.resolve(KeyEvent::char('+'), Context::Canvas), Resolve::Command("view.zoom_in"));
    assert_eq!(km.resolve(KeyEvent::char('r'), Context::Panel), Resolve::Command("panel.refresh"));

    // Unmodified keys (and Shift+char typing) never act in TextField (UIG-072).
    assert_eq!(km.resolve(KeyEvent::char('q'), Context::TextField), Resolve::Nothing);
    assert_eq!(
        km.resolve(KeyEvent::with_text(Key::Char('q'), Modifiers::SHIFT, Some('Q')), Context::TextField),
        Resolve::Nothing
    );
    // Binding an unmodified key directly or anywhere in a sequence in TextField is refused.
    assert!(km.bind(Context::TextField, KeySequence::parse("q").unwrap(), "view.toggle_units").is_err());
    assert!(matches!(
        km.bind(Context::TextField, KeySequence::parse("Ctrl+K, A").unwrap(), "edit.copy"),
        Err(BindError::BareKeyInTextField { .. })
    ));

    // Modified multi-key sequences still act in TextField, and typing a bare key clears pending.
    km.bind(Context::TextField, KeySequence::parse("Ctrl+K, Ctrl+L").unwrap(), "edit.clear").unwrap();
    assert!(matches!(
        km.resolve(KeyEvent::new(Key::Char('k'), Modifiers::CTRL), Context::TextField),
        Resolve::Pending(_)
    ));
    assert_eq!(km.resolve(KeyEvent::char('a'), Context::TextField), Resolve::Nothing);
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('l'), Modifiers::CTRL), Context::TextField),
        Resolve::Nothing
    );
    assert!(matches!(
        km.resolve(KeyEvent::new(Key::Char('k'), Modifiers::CTRL), Context::TextField),
        Resolve::Pending(_)
    ));
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('l'), Modifiers::CTRL), Context::TextField),
        Resolve::Command("edit.clear")
    );

    // Modified shortcuts still act in TextField when bound there.
    assert_eq!(
        km.resolve(KeyEvent::new(Key::Char('a'), Modifiers::CTRL), Context::TextField),
        Resolve::Command("edit.select_all")
    );
}

// req: REQ_UI_207
#[test]
fn req_ui_207_multi_key_sequence() {
    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("J, L").unwrap(), "jump.layer").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("J, N").unwrap(), "jump.net").unwrap();
    km.bind(Context::Canvas, KeySequence::parse("A, B, C, D").unwrap(), "four.step").unwrap();

    // Sequences longer than MAX_SEQUENCE_LEN (4) are refused.
    assert_eq!(MAX_SEQUENCE_LEN, 4);
    assert!(KeySequence::parse("A, B, C, D, E").is_err());

    // First key returns Pending with prefix and possible next keys.
    let res = km.resolve(KeyEvent::char('j'), Context::Canvas);
    match res {
        Resolve::Pending(pending) => {
            assert_eq!(pending.prefix(), KeySequence::parse("J").unwrap());
            let next: Vec<(KeyStroke, &str)> = pending.next_keys().collect();
            assert_eq!(next.len(), 2);
            assert!(next.contains(&(KeyStroke::parse("L").unwrap(), "jump.layer")));
            assert!(next.contains(&(KeyStroke::parse("N").unwrap(), "jump.net")));
        }
        other => panic!("expected Pending, got {other:?}"),
    }

    // Second key completes the sequence.
    assert_eq!(km.resolve(KeyEvent::char('l'), Context::Canvas), Resolve::Command("jump.layer"));

    // Four-key sequence: 3 pending steps then command.
    assert!(matches!(km.resolve(KeyEvent::char('a'), Context::Canvas), Resolve::Pending(_)));
    assert!(matches!(km.resolve(KeyEvent::char('b'), Context::Canvas), Resolve::Pending(_)));
    assert!(matches!(km.resolve(KeyEvent::char('c'), Context::Canvas), Resolve::Pending(_)));
    assert_eq!(km.resolve(KeyEvent::char('d'), Context::Canvas), Resolve::Command("four.step"));

    // Escape cancels a pending sequence.
    assert!(matches!(km.resolve(KeyEvent::char('j'), Context::Canvas), Resolve::Pending(_)));
    assert_eq!(km.resolve(KeyEvent::new(Key::Escape, Modifiers::NONE), Context::Canvas), Resolve::Nothing);
    // Subsequent 'l' is not treated as part of 'J, L'.
    assert_eq!(km.resolve(KeyEvent::char('l'), Context::Canvas), Resolve::Nothing);

    // Timeout (when configured) clears a pending sequence.
    km.set_timeout(Some(Duration::from_millis(500)));
    let t0 = Instant::now();
    assert!(matches!(km.resolve_at(KeyEvent::char('j'), Context::Canvas, t0), Resolve::Pending(_)));
    let t_expired = t0 + Duration::from_secs(1);
    assert_eq!(km.resolve_at(KeyEvent::char('l'), Context::Canvas, t_expired), Resolve::Nothing);
}

#[test]
fn prefix_conflict_refused() {
    let mut km = Keymap::new();
    km.bind(Context::Canvas, KeySequence::parse("G").unwrap(), "place.move").unwrap();

    // Longer sequence starting with an already-complete binding is refused and names the conflict.
    let err = km.bind(Context::Canvas, KeySequence::parse("G, L").unwrap(), "view.grid").unwrap_err();
    assert!(matches!(err, BindError::PrefixConflict { .. }), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("place.move"), "{msg}");

    // Conversely, binding a prefix of an existing longer sequence is refused and names the conflict.
    km.bind(Context::Canvas, KeySequence::parse("J, L").unwrap(), "jump.layer").unwrap();
    let err = km.bind(Context::Canvas, KeySequence::parse("J").unwrap(), "jump.menu").unwrap_err();
    assert!(matches!(err, BindError::PrefixConflict { .. }), "{err:?}");
    let msg = err.to_string();
    assert!(msg.contains("jump.layer"), "{msg}");

    // Duplicate binding is refused and names the conflict.
    let err = km.bind(Context::Canvas, KeySequence::parse("G").unwrap(), "other.cmd").unwrap_err();
    assert!(matches!(err, BindError::Duplicate { .. }), "{err:?}");
    assert!(err.to_string().contains("place.move"));

    // Rebind also refuses prefix conflicts (UIG-070).
    assert!(km.rebind(Context::Canvas, KeySequence::parse("J").unwrap(), "jump.menu").is_err());
}

#[test]
fn preset_plus_overrides_round_trip_with_prefix_replacement() {
    let preset = vec![
        (Context::Canvas, KeySequence::parse("G").unwrap(), "place.move".to_string()),
        (Context::Canvas, KeySequence::parse("Ctrl+Z").unwrap(), "edit.undo".to_string()),
    ];
    let mut km = Keymap::with_preset("ticad", preset.clone());
    // User unbinds preset 'G' and binds 'G, X' (would prefix-conflict if binds ran before unbinds).
    assert!(km.unbind(Context::Canvas, KeySequence::parse("G").unwrap()));
    km.bind(Context::Canvas, KeySequence::parse("G, X").unwrap(), "view.grid").unwrap();

    let saved = km.to_text();
    let mut reloaded = Keymap::from_text_with_preset(&saved, |name| {
        assert_eq!(name, "ticad");
        preset.clone()
    })
    .unwrap();

    assert_eq!(reloaded.preset_name(), "ticad");
    assert_eq!(reloaded.resolve(KeyEvent::new(Key::Char('z'), Modifiers::CTRL), Context::Canvas), Resolve::Command("edit.undo"));
    assert!(matches!(reloaded.resolve(KeyEvent::char('g'), Context::Canvas), Resolve::Pending(_)));
    assert_eq!(reloaded.resolve(KeyEvent::char('x'), Context::Canvas), Resolve::Command("view.grid"));

    // Even if a file lists bind before unbind, from_text_with_preset applies unbinds first.
    let bind_first = "preset ticad\nbind canvas \"G, X\" view.grid\nunbind canvas \"G\"\n";
    let mut reloaded_legacy = Keymap::from_text_with_preset(bind_first, |_| preset.clone()).unwrap();
    assert!(matches!(reloaded_legacy.resolve(KeyEvent::char('g'), Context::Canvas), Resolve::Pending(_)));
    assert_eq!(reloaded_legacy.resolve(KeyEvent::char('x'), Context::Canvas), Resolve::Command("view.grid"));
}
