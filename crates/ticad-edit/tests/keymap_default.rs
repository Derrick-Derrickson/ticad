use std::path::PathBuf;
use ticad_edit::keymap::{Key, Keymap};
use ticad_edit::keymap_io::import_keymap;

fn ticad_keymap_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/keymaps/ticad.keymap")
}

#[test]
fn default_keymap_loads_without_conflicts() {
    let path = ticad_keymap_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

    let loaded = Keymap::from_text(&text)
        .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
    assert_eq!(loaded.preset_name(), "ticad");

    let mut fresh = Keymap::new();
    let report = import_keymap(&mut fresh, &path, None)
        .unwrap_or_else(|e| panic!("failed to import {}: {e}", path.display()));

    assert!(report.imported > 0, "ticad.keymap must contain at least one binding");
    assert_eq!(
        report.unchanged, 0,
        "ticad.keymap must not contain duplicate bindings"
    );
    assert!(
        report.conflicts.is_empty(),
        "ticad.keymap has conflicts: {:?}",
        report.conflicts
    );
    assert!(
        report.unknown_commands.is_empty(),
        "ticad.keymap has invalid bindings: {:?}",
        report.unknown_commands
    );

    // UIG-068: Default bindings shall not use the Meta (Super) key.
    for (ctx, seq, cmd) in loaded.effective_bindings() {
        assert!(
            !seq.uses_meta(),
            "default binding [{ctx}] {seq} -> {cmd} must not use Meta (UIG-068)"
        );
    }
}

#[test]
fn default_keymap_ids_exist() {
    let path = ticad_keymap_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let km = Keymap::from_text(&text)
        .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));

    let reg = ticad_edit::commands::registry();
    let catalog = reg.catalog();
    let mut count = 0usize;

    for (ctx, seq, cmd) in km.effective_bindings() {
        let cmd_id = cmd.split_whitespace().next().unwrap_or("");
        assert!(
            !cmd_id.is_empty() && catalog.contains(cmd_id),
            "default keymap binding [{ctx}] {seq} -> '{cmd}' references unknown command '{cmd_id}'"
        );
        count += 1;
    }

    assert!(count > 0, "ticad.keymap must bind at least one command");
}

#[test]
fn function_key_defaults_have_alternative() {
    let path = ticad_keymap_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let km = Keymap::from_text(&text)
        .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));

    // UIG-074: Every bare function-key default other than the KDE standard ones
    // (F1 Help, F2 Rename, F3 Find Next, F5 Reload) shall also have a binding
    // of a modifier with a letter or digit.
    let kde_standard_bare_f_keys = [1u8, 2, 3, 5];

    let bindings: Vec<_> = km.effective_bindings().collect();
    for &(ctx, seq, cmd) in &bindings {
        if seq.len() != 1 {
            continue;
        }
        let stroke = seq.strokes()[0];
        if let Key::F(n) = stroke.key
            && stroke.modifiers.is_empty()
            && !kde_standard_bare_f_keys.contains(&n)
        {
            let has_mod_alnum_alt = bindings.iter().any(|&(c2, s2, cmd2)| {
                c2 == ctx
                    && cmd2 == cmd
                    && s2.len() == 1
                    && {
                        let st2 = s2.strokes()[0];
                        !st2.modifiers.is_empty()
                            && !st2.modifiers.meta
                            && matches!(st2.key, Key::Char(ch) if ch.is_ascii_alphanumeric())
                    }
            });
            assert!(
                has_mod_alnum_alt,
                "bare function-key default [{ctx}] {seq} -> '{cmd}' lacks a modifier+letter/digit alternative (UIG-074)"
            );
        }
    }
}
