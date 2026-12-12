use std::path::{Path, PathBuf};
use ticad_edit::{DisplayUnits, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::numeric::LengthUnit;

/// Removes the temporary directory when the test ends, pass or fail.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn board() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route/ecc83-pp.kicad_pcb")
}

fn setup() -> (TempDir, Engine, Registry) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_cmd_units_{}_{n}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let dst = dir.0.join("ecc83-pp.kicad_pcb");
    std::fs::copy(board(), &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e, ticad_edit::commands::registry())
}

#[test]
fn one_key_cycles_unit_systems() {
    let (_guard, mut e, r) = setup();
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_toggle_units_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let (before, after) = (dir.0.join("before.kicad_pcb"), dir.0.join("after.kicad_pcb"));
    e.save(Some(&before)).unwrap();
    let rev = e.s_mut().unwrap().rev();

    // The command has a single unmodified key, and no other command in the registry uses it
    // (the ticad preset also binds Ctrl+U).
    let spec = r.get("view.toggle_units").expect("view.toggle_units is registered");
    assert_eq!(spec.bindings.first().map(String::as_str), Some("Q"));
    for other in r.iter().filter(|s| s.id != spec.id) {
        assert!(!other.bindings.iter().any(|b| b == "Q"), "{} also binds Q", other.id);
    }

    assert_eq!(r.units().get().unit, LengthUnit::Mm);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let reply = r.invoke(&mut e, "view.toggle_units", Params::new());
        assert!(!reply.is_error, "{}", reply.text);
        seen.push(r.units().get().unit);
    }
    assert_eq!(seen, [LengthUnit::Mil, LengthUnit::In, LengthUnit::Mm]);

    // Changing the display unit makes no commit: the revision and the saved board are unchanged.
    assert_eq!(e.s_mut().unwrap().rev(), rev);
    e.save(Some(&after)).unwrap();
    assert_eq!(std::fs::read(&before).unwrap(), std::fs::read(&after).unwrap());
    assert_eq!(DisplayUnits::default().unit, LengthUnit::Mm);
}

#[test]
fn view_units_sets_named_unit_and_rejects_others() {
    let (_guard, mut e, r) = setup();
    let reply = r.invoke(&mut e, "view.units", Params::new().text("unit", "mil"));
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(r.units().get().unit, LengthUnit::Mil);
    let reply = r.invoke(&mut e, "view.units", Params::new().text("unit", "furlong"));
    assert!(reply.is_error, "{}", reply.text);
    assert_eq!(r.units().get().unit, LengthUnit::Mil);
}

#[test]
fn units_commands_have_palette_text_and_menu() {
    let r = ticad_edit::commands::registry();
    for id in ["view.units", "view.toggle_units"] {
        let s = r.get(id).unwrap_or_else(|| panic!("{id} is registered"));
        assert!(!s.description.trim().is_empty(), "{id} has no tooltip text");
        assert!(s.menu.is_some(), "{id} is not in the palette menu");
        assert!(s.read_only, "{id} makes no commit");
    }
}
