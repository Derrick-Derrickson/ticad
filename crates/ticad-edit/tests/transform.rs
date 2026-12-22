//! Integration tests for `edit.move`, `edit.rotate`, and `edit.rotate_by` commands (T2.438).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_edit_transform_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_pic(tag: &str) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb"))
        .find(|p| p.is_file())
        .expect("pic_programmer corpus board not found");
    let dst = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(&src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e)
}

fn params_text(pairs: &[(&str, &str)]) -> Params {
    let mut p = Params::new();
    for &(k, v) in pairs {
        p.0.insert(k.to_string(), Value::Text(v.to_string()));
    }
    p
}

#[test]
fn edit_move_and_rotate_commands_use_selection_and_prefs() {
    let (_dir, mut e) = open_pic("cmds");
    let reg = registry();
    e.set_dispatch(Arc::new(registry()));

    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let u1_pos0 = e.board().unwrap().footprint("U1").unwrap().pos;
    let u1_ang0 = e.board().unwrap().footprint("U1").unwrap().angle;

    // Select U1 via SelectionHandle and move by +5,+10.
    reg.selection().replace(vec![u1_uuid.clone()]);
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "+5,+10")]));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        e.board().unwrap().footprint("U1").unwrap().pos,
        u1_pos0 + Point::mm(5.0, 10.0)
    );

    // Configure rotation step to 15 deg and rotate cw via edit.rotate.
    let r = reg.invoke(&mut e, "edit.rotation_step", params_text(&[("angle", "15")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "edit.rotate", params_text(&[("direction", "cw")]));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        e.board().unwrap().footprint("U1").unwrap().angle,
        ticad_core::ops::norm_angle(u1_ang0 - 15.0)
    );

    // Rotate back by +15 deg via edit.rotate_by.
    let r = reg.invoke(
        &mut e,
        "edit.rotate_by",
        params_text(&[("angle", "15"), ("about", "origin")]),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        e.board().unwrap().footprint("U1").unwrap().angle,
        ticad_core::ops::norm_angle(u1_ang0)
    );

    // place.move still works unchanged.
    let r = reg.invoke(
        &mut e,
        "place.move",
        params_text(&[("reference", "U1"), ("x", "12.5"), ("y", "30"), ("rotation", "90")]),
    );
    assert!(!r.is_error, "{}", r.text);
    let u1 = e.board().unwrap().footprint("U1").unwrap();
    assert_eq!(u1.pos, Point::mm(12.5, 30.0));
    assert_eq!(u1.angle, 90.0);
}

#[test]
fn edit_move_follows_display_units() {
    let (_dir, mut e) = open_pic("units");
    let reg = registry();
    e.set_dispatch(Arc::new(registry()));

    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let u1_pos0 = e.board().unwrap().footprint("U1").unwrap().pos;
    reg.selection().replace(vec![u1_uuid]);

    // Switch display units to mil; bare "+100,+0" should move by 100 mil (2.54 mm).
    let r = reg.invoke(&mut e, "view.units", params_text(&[("unit", "mil")]));
    assert!(!r.is_error, "{}", r.text);

    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "+100,+0")]));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        e.board().unwrap().footprint("U1").unwrap().pos,
        u1_pos0 + Point::mm(2.54, 0.0)
    );
}

#[test]
fn edit_rotate_then_field_edit_saves_rotated_field_angles() {
    let (dir, mut e) = open_pic("rotate_field_save");
    let reg = registry();
    e.set_dispatch(Arc::new(registry()));

    let (u1_uuid, ref_ang0, val_ang0) = {
        let b = e.board().unwrap();
        let u1 = b.footprint("U1").unwrap();
        (
            u1.uuid.clone(),
            u1.field("Reference").unwrap().style.angle,
            u1.field("Value").unwrap().style.angle,
        )
    };

    reg.selection().replace(vec![u1_uuid]);
    let r = reg.invoke(&mut e, "edit.rotate", params_text(&[("direction", "ccw")]));
    assert!(!r.is_error, "{}", r.text);

    // Edit a field (rename reference and change value) in the same session, then save.
    let mut u1_edited = e.board().unwrap().footprint("U1").unwrap().clone();
    u1_edited.reference = "U99".into();
    u1_edited.value = "PIC16F84A_MOD".into();
    e.apply(vec![ticad_core::Op::Replace(ticad_model::Item::Footprint(u1_edited))])
        .unwrap();

    let saved_path = dir.0.join("rotated_saved.kicad_pcb");
    e.save(Some(&saved_path)).unwrap();

    let mut reloaded = Engine::new();
    reloaded.open(&saved_path).unwrap();
    let u99 = reloaded.board().unwrap().footprint("U99").unwrap();
    assert_eq!(
        u99.field("Reference").unwrap().style.angle,
        ticad_core::ops::norm_angle(ref_ang0 + 90.0)
    );
    assert_eq!(
        u99.field("Value").unwrap().style.angle,
        ticad_core::ops::norm_angle(val_ang0 + 90.0)
    );
}

#[test]
fn edit_move_push_and_avoid_modes() {
    let dir = TmpDir::new("modes");
    let path = dir.0.join("modes.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let reg = registry();
    e.set_dispatch(Arc::new(registry()));

    let r1 = reg.invoke(&mut e, "object.add", params_text(&[("kind", "footprint"), ("props", "Reference=M1")]));
    assert!(!r1.is_error, "{}", r1.text);
    let r2 = reg.invoke(&mut e, "object.add", params_text(&[("kind", "footprint"), ("props", "Reference=M2")]));
    assert!(!r2.is_error, "{}", r2.text);

    // Move M1 to (10,10) and M2 to (14,10) in free mode.
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "10,10"), ("items", "M1"), ("mode", "free")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "14,10"), ("items", "M2"), ("mode", "free")]));
    assert!(!r.is_error, "{}", r.text);

    // Push and avoid modes are accepted by edit.move.
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "+1,+0"), ("items", "M1"), ("mode", "push")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "+1,+0"), ("items", "M1"), ("mode", "avoid")]));
    assert!(!r.is_error, "{}", r.text);
    // Invalid mode is rejected.
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "+1,+0"), ("items", "M1"), ("mode", "bogus")]));
    assert!(r.is_error);
}

#[test]
fn edit_move_tracks_leave_stretch_reroute() {
    let dir = TmpDir::new("tracks");
    let path = dir.0.join("tracks.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let reg = registry();
    e.set_dispatch(Arc::new(registry()));

    let r = reg.invoke(&mut e, "object.add", params_text(&[("kind", "footprint"), ("props", "Reference=U1")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "object.add", params_text(&[("kind", "footprint"), ("props", "Reference=U2")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "10,10"), ("items", "U1")]));
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(&mut e, "edit.move", params_text(&[("target", "20,10"), ("items", "U2")]));
    assert!(!r.is_error, "{}", r.text);

    // Add pads on U1 and U2, set net SIG1, and connect them with a track.
    let pad1 = ticad_model::Point::new(10_000_000, 10_000_000);
    let pad2 = ticad_model::Point::new(20_000_000, 10_000_000);
    let make_pad = |pos, uuid: &str| ticad_model::Pad {
        number: "1".into(),
        kind: ticad_model::PadKind::Smd,
        shape: ticad_model::PadShape::Rect,
        pos,
        angle: 0.0,
        size: (800_000, 800_000),
        drill: None,
        layers: ticad_model::LayerSet::single(ticad_model::LayerId::F_CU),
        net: ticad_model::NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: uuid.into(),
    };
    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let u2_uuid = e.board().unwrap().footprint("U2").unwrap().uuid.clone();
    e.apply(vec![
        ticad_core::Op::AddPad {
            footprint: u1_uuid,
            pad: make_pad(pad1, "pad_u1_1"),
        },
        ticad_core::Op::AddPad {
            footprint: u2_uuid,
            pad: make_pad(pad2, "pad_u2_1"),
        },
        ticad_core::Op::SetPadNet {
            reference: "U1".into(),
            pad: "1".into(),
            net: "SIG1".into(),
        },
        ticad_core::Op::SetPadNet {
            reference: "U2".into(),
            pad: "1".into(),
            net: "SIG1".into(),
        },
    ])
    .unwrap();
    let net_id = e.board().unwrap().net("SIG1").unwrap();
    e.apply(vec![ticad_core::Op::AddTrack(ticad_model::Track {
        geom: ticad_model::TrackGeom::Segment { a: pad1, b: pad2 },
        width: 250_000,
        layer: ticad_model::LayerId::F_CU,
        net: net_id,
        locked: false,
        uuid: "tr_sig1".into(),
    })])
    .unwrap();

    // 1. tracks=leave leaves the track at its original endpoints.
    let r = reg.invoke(
        &mut e,
        "edit.move",
        params_text(&[("target", "+0,+2"), ("items", "U1"), ("tracks", "leave")]),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.board().unwrap().tracks[0].endpoints(), (pad1, pad2));
    e.undo().unwrap();

    // 2. tracks=stretch moves the pad-attached endpoint with U1.
    let r = reg.invoke(
        &mut e,
        "edit.move",
        params_text(&[("target", "+0,+2"), ("items", "U1"), ("tracks", "stretch")]),
    );
    assert!(!r.is_error, "{}", r.text);
    let moved_pad1 = e.board().unwrap().footprint("U1").unwrap().pads[0].pos;
    assert_eq!(e.board().unwrap().tracks[0].endpoints(), (moved_pad1, pad2));
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().tracks[0].endpoints(), (pad1, pad2));

    // 3. tracks=reroute re-routes the attached track cleanly and undoes in one step.
    let r = reg.invoke(
        &mut e,
        "edit.move",
        params_text(&[("target", "+0,+2"), ("items", "U1"), ("tracks", "reroute")]),
    );
    assert!(!r.is_error, "{}", r.text);
    let b_after = e.board().unwrap();
    assert!(ticad_conn::ratsnest(b_after).is_empty(), "connectivity preserved");
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().tracks.len(), 1);
    assert_eq!(e.board().unwrap().tracks[0].endpoints(), (pad1, pad2));

    // 4. Invalid tracks mode is rejected.
    let r = reg.invoke(
        &mut e,
        "edit.move",
        params_text(&[("target", "+1,+0"), ("items", "U1"), ("tracks", "bogus")]),
    );
    assert!(r.is_error);
}
