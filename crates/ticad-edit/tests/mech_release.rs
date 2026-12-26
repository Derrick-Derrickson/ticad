//! The mechanically owned flag through the commands and the Properties descriptors (T4.026).

use ticad_edit::commands::registry;
use ticad_edit::props::descriptor;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::item::ItemKind;
use ticad_model::units::Point;

/// Removes the temporary directory, also when the test fails.
struct Temp(std::path::PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// req: REQ_LIB_151
#[test]
fn req_lib_151_flag_is_set_read_and_released_by_commands() {
    let reg = registry();
    let mut e = Engine::new();
    let dir = std::env::temp_dir().join(format!("ticad_mech_release_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _temp = Temp(dir.clone());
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

    // group.move and edit.move_each leave the owned one in place too.
    let at = |e: &Engine, r: &str| e.board().unwrap().footprint(r).unwrap().pos;
    let uuid = |e: &Engine, r: &str| e.board().unwrap().footprint(r).unwrap().uuid.clone();
    let (j1, j2) = (uuid(&e, "J1"), uuid(&e, "J2"));
    let members = format!("{j1} {j2}");
    assert!(!run(&mut e, "group.create", &[("name", "pair"), ("items", &members)]).0);
    let before = (at(&e, "J1"), at(&e, "J2"));
    let r = run(&mut e, "group.move", &[("target", "pair"), ("dx", "1"), ("dy", "0")]);
    assert!(!r.0 && r.1.contains("mechanically owned stayed: footprint J1"), "{}", r.1);
    assert_eq!(at(&e, "J1"), before.0);
    assert_eq!(at(&e, "J2"), before.1 + Point::mm(1.0, 0.0));
    let r = run(&mut e, "edit.move_each", &[("targets", "+1,+0 +1,+0"), ("items", "J1 J2")]);
    assert!(!r.0 && r.1.contains("mechanically owned stayed: footprint J1"), "{}", r.1);
    assert_eq!(at(&e, "J1"), before.0);
    assert_eq!(at(&e, "J2"), before.1 + Point::mm(2.0, 0.0));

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
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_cleanup_and_teardrop_removal_leave_owned_copper() {
    let reg = registry();
    let mut e = Engine::new();
    let dir = std::env::temp_dir().join(format!("ticad_mech_cleanup_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _temp = Temp(dir.clone());
    let file = dir.join("c.kicad_pcb");
    // Two dangling tracks, and a track ending on a pad much wider than itself, for a teardrop.
    let segment = |n: u32, from: &str, to: &str| {
        format!("(segment (start {from}) (end {to}) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"00000000-0000-0000-0000-00000000000{n}\"))\n")
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\") (net 1 \"SIG\")\n\
         (footprint \"l:p\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-000000000010\") (at 10 10)\n\
         (property \"Reference\" \"J1\" (at 0 -2) (layer \"F.SilkS\"))\n\
         (pad \"1\" smd rect (at 0 0) (size 1.5 1.5) (layers \"F.Cu\") (net 1 \"SIG\") (uuid \"00000000-0000-0000-0000-000000000011\")))\n\
         {}{}{})\n",
        segment(1, "30 30", "35 30"),
        segment(2, "30 40", "35 40"),
        segment(3, "10 10", "20 10"),
    );
    std::fs::write(&file, text).unwrap();
    e.open(&file).unwrap();
    let run = |e: &mut Engine, id: &str, args: &[(&str, &str)]| {
        let params = args.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
        let r = reg.invoke(e, id, params);
        (r.is_error, r.text)
    };

    let r = run(&mut e, "route.teardrops_add", &[("scope", "board")]);
    assert!(!r.0, "{}", r.1);
    let zone = e.board().unwrap().zones.iter().find(|z| z.teardrop).expect("teardrop").uuid.clone();
    let owned_track = "00000000-0000-0000-0000-000000000001";
    for target in [owned_track, zone.as_str()] {
        let r = run(&mut e, "object.set", &[("target", target), ("props", "Mechanical_Owner=true")]);
        assert!(!r.0, "{}", r.1);
    }

    let r = run(&mut e, "route.teardrops_remove", &[("scope", "board")]);
    assert!(!r.0 && r.1.contains("removed 0 teardrop(s); mechanically owned and left: zone"), "{}", r.1);
    assert!(e.board().unwrap().zones.iter().any(|z| z.uuid == zone));

    let r = run(&mut e, "route.cleanup", &[]);
    assert!(!r.0 && r.1.contains("mechanically owned and left: track"), "{}", r.1);
    let has = |e: &Engine, uuid: &str| e.board().unwrap().tracks.iter().any(|t| t.uuid == uuid);
    assert!(has(&e, owned_track), "the owned dangling track stays");
    assert!(!has(&e, "00000000-0000-0000-0000-000000000002"), "the other dangling track goes");
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_unroute_leaves_owned_copper() {
    let reg = registry();
    let mut e = Engine::new();
    let dir = std::env::temp_dir().join(format!("ticad_mech_unroute_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _temp = Temp(dir.clone());
    let file = dir.join("u.kicad_pcb");
    let id = |n: u32| format!("00000000-0000-0000-0000-00000000000{n}");
    let segment = |n: u32, from: &str, to: &str| {
        format!("(segment (start {from}) (end {to}) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{}\"))\n", id(n))
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\") (net 1 \"SIG\")\n\
         {}{}(via (at 30 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"{}\")))\n",
        segment(1, "10 10", "20 10"),
        segment(2, "20 10", "30 10"),
        id(3),
    );
    std::fs::write(&file, text).unwrap();
    e.open(&file).unwrap();
    let run = |e: &mut Engine, command: &str, args: &[(&str, &str)]| {
        let params = args.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
        let r = reg.invoke(e, command, params);
        (r.is_error, r.text)
    };
    for target in [id(1), id(3)] {
        let r = run(&mut e, "object.set", &[("target", &target), ("props", "Mechanical_Owner=true")]);
        assert!(!r.0, "{}", r.1);
    }
    let left = |e: &Engine| {
        let b = e.board().unwrap();
        (b.tracks.iter().map(|t| t.uuid.clone()).collect::<Vec<_>>(), b.vias.len())
    };

    // The walk from the free segment stops at owned copper; a whole-net unroute steps over it.
    for (scope, target) in [("connection", id(2)), ("net", "SIG".to_owned())] {
        let r = run(&mut e, "route.unroute", &[("scope", scope), ("target", &target)]);
        assert!(!r.0, "{scope}: {}", r.1);
        assert!(r.1.starts_with("unrouted 1 track(s) and 0 via(s); mechanically owned and left: "), "{scope}: {}", r.1);
        assert!(r.1.contains("track"), "{scope}: {}", r.1);
        assert_eq!(left(&e), (vec![id(1)], 1), "{scope}");
        e.undo().unwrap();
    }
}
