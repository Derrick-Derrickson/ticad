//! The mechanically owned flag through the commands and the Properties descriptors (T4.026).

use ticad_edit::commands::registry;
use ticad_edit::props::descriptor;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::item::ItemKind;

// req: REQ_LIB_151
#[test]
fn req_lib_151_flag_is_set_read_and_released_by_commands() {
    let reg = registry();
    let mut e = Engine::new();
    let dir = std::env::temp_dir().join(format!("ticad_mech_release_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("m.kicad_pcb");
    std::fs::write(&file, "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))\n").unwrap();
    e.open(&file).unwrap();
    let run = |e: &mut Engine, id: &str, args: &[(&str, &str)]| {
        let params = args.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
        let r = reg.invoke(e, id, params);
        (r.is_error, r.text)
    };
    for reference in ["J1", "J2"] {
        let props = format!("Reference={reference}");
        assert!(!run(&mut e, "object.add", &[("kind", "footprint"), ("props", &props)]).0);
    }

    let r = run(&mut e, "object.set", &[("target", "J1"), ("props", "Mechanical_Owner=true")]);
    assert!(!r.0, "{}", r.1);
    assert_eq!(run(&mut e, "object.get", &[("target", "J1"), ("prop", "Mechanical_Owner")]).1.trim(), "true");

    let r = run(&mut e, "edit.move", &[("target", "+5,+0"), ("items", "J1")]);
    assert!(r.0 && r.1.contains("J1") && r.1.contains("mechanically owned"), "{}", r.1);
    let r = run(&mut e, "edit.move", &[("target", "+5,+0"), ("items", "J1 J2")]);
    assert!(!r.0 && r.1.contains("mechanically owned stayed: footprint J1"), "{}", r.1);

    let r = run(&mut e, "mech.release", &[("items", "J1 J2")]);
    assert!(!r.0 && r.1.contains("released 1 object"), "{}", r.1);
    let r = run(&mut e, "mech.release", &[("items", "J1")]);
    assert!(!r.0 && r.1.contains("nothing to release"), "{}", r.1);
    assert!(!run(&mut e, "edit.move", &[("target", "+5,+0"), ("items", "J1")]).0);

    // The Properties panel edits a multi-selection with edit.set.
    let r = run(&mut e, "edit.set", &[("name", "Mechanical_Owner"), ("value", "true"), ("items", "J1 J2")]);
    assert!(!r.0, "{}", r.1);
    assert_eq!(e.board().unwrap().mechanical_owner.len(), 2);

    let r = run(&mut e, "select.query", &[("expr", "Mechanical_Owner == true")]);
    assert!(!r.0 && r.1.contains('2'), "{}", r.1);
    let d = descriptor(ItemKind::Footprint, "Mechanical_Owner").expect("shown in Properties");
    assert!(!d.read_only);
    assert!(descriptor(ItemKind::Pad, "Mechanical_Owner").is_none());
    std::fs::remove_dir_all(&dir).ok();
}
