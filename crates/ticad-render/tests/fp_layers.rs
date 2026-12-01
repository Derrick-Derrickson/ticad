//! T1.087: the scene half of footprint layers and private layers.
//!
//! The model half (loading, the file round trip, DRC and Gerber) is in
//! `crates/ticad-model/tests/fp_layers.rs`.

use std::path::PathBuf;
use ticad_model::*;
use ticad_render::{Scene, SceneLayer};

/// A footprint with one line on each layer class, plus `extra` (a private graphic or nothing).
fn board_text(private: &str, extra: &str) -> String {
    let line = |n: u32, layer: &str| {
        format!(r#"(fp_line (start 0 0) (end {n} 0) (stroke (width 0.1) (type solid)) (layer "{layer}") (uuid "33333333-3333-3333-3333-33333333330{n}"))"#)
    };
    let classes = ["F.Cu", "F.SilkS", "F.Fab", "F.CrtYd", "F.Mask", "F.Paste", "F.Adhes", "User.1"];
    let lines: Vec<String> = classes.iter().enumerate().map(|(i, c)| line(i as u32 + 1, c)).collect();
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (5 "F.SilkS" user) (9 "F.Adhes" user) (13 "F.Paste" user)
    (31 "F.CrtYd" user) (35 "F.Fab" user) (39 "User.1" user) (41 "User.9" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
    {private}
    {lines}
    {extra}
  ))
"#,
        lines = lines.join("\n    ")
    )
}

fn load_text(name: &str, text: &str) -> Board {
    let d = std::env::temp_dir().join(format!("ticad-render-fp-layers-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p: PathBuf = d.join("b.kicad_pcb");
    std::fs::write(&p, text).unwrap();
    let r = ticad_model::read::load(&p);
    let _ = std::fs::remove_dir_all(&d);
    r.unwrap().0
}

// req: REQ_LIB_039
#[test]
fn req_lib_039_footprint_graphics_render_on_every_layer() {
    let b = load_text("render", &board_text("", ""));
    let s = Scene::build(&b, &ticad_model::font::FontDb::none());
    for l in ["F.Cu", "F.SilkS", "F.Fab", "F.CrtYd", "F.Mask", "F.Paste", "F.Adhes", "User.1"] {
        let id = LayerId::from_name(l).unwrap();
        let g = s.layers.get(&SceneLayer::Board(id)).unwrap_or_else(|| panic!("no scene layer for {l}"));
        assert!(!g.caps.is_empty() || !g.tris.is_empty(), "{l} has geometry");
    }
}

// req: REQ_LIB_039
#[test]
fn private_layer_graphics_not_on_board_scene() {
    let priv_gfx = r#"(fp_line (start 0 0) (end 9 9) (stroke (width 0.1) (type solid)) (layer "User.9") (uuid "33333333-3333-3333-3333-333333333309"))"#;
    let with = load_text("priv", &board_text(r#"(private_layers "User.9")"#, priv_gfx));
    assert_eq!(with.footprints[0].private_layers, vec![LayerId::user(9)]);
    let s = Scene::build(&with, &ticad_model::font::FontDb::none());
    assert!(!s.layers.contains_key(&SceneLayer::Board(LayerId::user(9))), "private graphic not in the scene");
    // The same board without the private graphic has the same scene for every visible layer.
    let without = Scene::build(&load_text("priv-none", &board_text("", "")), &ticad_model::font::FontDb::none());
    for (k, v) in &without.layers {
        assert_eq!(s.layers.get(k).map(|g| g.caps.len()), Some(v.caps.len()), "{k:?} unchanged");
    }
}
