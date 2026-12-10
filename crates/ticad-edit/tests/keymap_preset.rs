use std::path::PathBuf;
use ticad_edit::keymap::{Context, KeyEvent, KeySequence, Keymap, Resolve};
use ticad_edit::keymap_preset::{discover_presets, switch_preset, switch_preset_bindings};
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_keymap_preset_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn switch_preset_keeps_user_bindings() {
    let dir = TempDir::new("switch");

    // Two test presets in a temporary assets directory.
    let preset_alpha = dir.0.join("alpha.keymap");
    std::fs::write(
        &preset_alpha,
        "\
preset alpha
bind canvas \"Ctrl+Z\" edit.undo
bind canvas \"X\" route.begin
bind canvas \"M\" edit.move
",
    )
    .unwrap();

    let preset_beta = dir.0.join("beta.keymap");
    std::fs::write(
        &preset_beta,
        "\
preset beta
bind canvas \"Ctrl+Z\" edit.undo
bind canvas \"P\" route.begin
bind canvas \"Q\" edit.move
",
    )
    .unwrap();

    // Presets are discovered from the directory.
    let discovered = discover_presets(&dir.0).unwrap();
    let names: Vec<&str> = discovered.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta"]);

    // Configure a registry pointing at the test presets directory and activate `alpha`.
    let reg = ticad_edit::commands::registry();
    reg.keymap_presets().set_dir(dir.0.clone());
    let mut engine = Engine::new();

    let reply = reg.invoke(&mut engine, "keys.preset", Params::new().text("name", "alpha"));
    assert!(!reply.is_error, "keys.preset alpha failed: {}", reply.text);
    assert_eq!(reg.keymap().lock().preset_name(), "alpha");

    // User adds two custom overrides:
    // - W -> route.begin (no conflict with beta)
    // - Q -> view.toggle_units (will collide with beta's Q -> edit.move)
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        km.bind(Context::Canvas, KeySequence::parse("W").unwrap(), "route.begin")
            .unwrap();
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units")
            .unwrap();
    }

    // Switch to `beta` via `keys.preset`: user overrides are kept and collisions are listed.
    let reply = reg.invoke(&mut engine, "keys.preset", Params::new().text("name", "beta"));
    assert!(!reply.is_error, "keys.preset beta failed: {}", reply.text);
    assert!(
        reply.text.contains("Q") && reply.text.contains("view.toggle_units") && reply.text.contains("edit.move"),
        "reply should list collision on Q (view.toggle_units vs edit.move), got: {}",
        reply.text
    );

    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        assert_eq!(km.preset_name(), "beta");
        // Beta's non-colliding bindings are active.
        assert_eq!(
            km.resolve(KeyEvent::char('p'), Context::Canvas),
            Resolve::Command("route.begin")
        );
        // Alpha's old binding X is gone.
        assert_eq!(km.resolve(KeyEvent::char('x'), Context::Canvas), Resolve::Nothing);
        // User overrides W and Q are kept.
        assert_eq!(
            km.resolve(KeyEvent::char('w'), Context::Canvas),
            Resolve::Command("route.begin")
        );
        assert_eq!(
            km.resolve(KeyEvent::char('q'), Context::Canvas),
            Resolve::Command("view.toggle_units")
        );

        // Reset a single command (`route.begin`) to beta's binding: removes user override W,
        // keeps beta's P, and leaves the user's other override Q untouched.
        let cleared = km.reset_command("route.begin");
        assert_eq!(cleared, 1);
        assert_eq!(km.resolve(KeyEvent::char('w'), Context::Canvas), Resolve::Nothing);
        assert_eq!(
            km.resolve(KeyEvent::char('p'), Context::Canvas),
            Resolve::Command("route.begin")
        );
        assert_eq!(
            km.resolve(KeyEvent::char('q'), Context::Canvas),
            Resolve::Command("view.toggle_units")
        );

        // Also verify direct `switch_preset` report structure when switching back to `alpha`.
        let report = switch_preset(&mut km, "alpha", &dir.0).unwrap();
        assert_eq!(report.preset_name, "alpha");
        assert!(report.collisions.is_empty());
        assert_eq!(report.kept_overrides, 1);
        assert_eq!(
            km.resolve(KeyEvent::char('q'), Context::Canvas),
            Resolve::Command("view.toggle_units")
        );
        assert_eq!(
            km.resolve(KeyEvent::char('x'), Context::Canvas),
            Resolve::Command("route.begin")
        );

        // Switching back to `beta` again keeps `Q -> view.toggle_units` colliding with `edit.move`.
        // Resetting the displaced preset command (`edit.move`) clears the colliding user override
        // on `Q` and restores `Q -> edit.move`.
        let report = switch_preset(&mut km, "beta", &dir.0).unwrap();
        assert_eq!(report.collisions.len(), 1);
        assert_eq!(km.reset_command("edit.move"), 1);
        assert_eq!(
            km.resolve(KeyEvent::char('q'), Context::Canvas),
            Resolve::Command("edit.move")
        );
    }
}

#[test]
fn switch_preset_prefix_conflict_and_reset() {
    let mut km = Keymap::with_preset(
        "alpha",
        vec![(
            Context::Canvas,
            KeySequence::parse("Ctrl+Z").unwrap(),
            "edit.undo".to_string(),
        )],
    );
    // User binds a 1-key sequence `G` that will prefix-conflict with beta's `G M`.
    km.bind(Context::Canvas, KeySequence::parse("G").unwrap(), "view.toggle_units")
        .unwrap();

    let beta_base = vec![(
        Context::Canvas,
        KeySequence::parse("G, M").unwrap(),
        "edit.move".to_string(),
    )];
    let report = switch_preset_bindings(&mut km, "beta", beta_base);
    assert_eq!(report.kept_overrides, 1);
    assert_eq!(report.collisions.len(), 1);
    assert!(report.collisions[0].is_prefix_conflict);
    assert_eq!(report.collisions[0].preset_command, "edit.move");
    assert!(report.dropped_overrides.is_empty());

    // User's `G` wins over beta's `G M`.
    assert_eq!(
        km.resolve(KeyEvent::char('g'), Context::Canvas),
        Resolve::Command("view.toggle_units")
    );

    // Resetting `edit.move` clears both the unbind on `G M` and the conflicting user override `G`,
    // restoring the `G M` chord.
    let cleared = km.reset_command("edit.move");
    assert_eq!(cleared, 2);
    assert!(matches!(
        km.resolve(KeyEvent::char('g'), Context::Canvas),
        Resolve::Pending(_)
    ));
    assert_eq!(
        km.resolve(KeyEvent::char('m'), Context::Canvas),
        Resolve::Command("edit.move")
    );
}

#[test]
fn switch_preset_matching_override_not_counted_as_kept_override() {
    let mut km = Keymap::with_preset(
        "alpha",
        vec![(
            Context::Canvas,
            KeySequence::parse("X").unwrap(),
            "route.begin".to_string(),
        )],
    );
    km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "edit.move")
        .unwrap();

    // Beta already binds `Q -> edit.move`, so `apply_bind` removes it from overrides.
    let beta_base = vec![(
        Context::Canvas,
        KeySequence::parse("Q").unwrap(),
        "edit.move".to_string(),
    )];
    let report = switch_preset_bindings(&mut km, "beta", beta_base);
    assert_eq!(report.kept_overrides, 0);
    assert!(report.collisions.is_empty());
    assert!(report.dropped_overrides.is_empty());
    assert_eq!(
        km.resolve(KeyEvent::char('q'), Context::Canvas),
        Resolve::Command("edit.move")
    );
}
