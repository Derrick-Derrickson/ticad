//! Acceptance test for density and congestion overlay with legend (T3.025, REQ_BRD_137).

use std::path::PathBuf;
use ticad_core::{new_uuid, Op};
use ticad_edit::commands::registry;
use ticad_edit::state::EditorState;
use ticad_engine::command::Params;
use ticad_engine::place_auto::density::DensityMode;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::Item;
use ticad_render::overlay::{OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme};
use ticad_render::{Image, View};
use ticad_ui::overlays::{draw_offscreen_overlays, OverlayRegistry};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("ticad-ui-density-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

fn test_view(size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm: (size_mm.0 * 0.5, size_mm.1 * 0.5),
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn make_engine(dir: &TempDir) -> Engine {
    let mut eng = Engine::new();
    eng.new_board(
        &dir.0.join("overlay.kicad_pcb"),
        2,
        &[],
        Some(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
            r: 0.0,
        }),
    )
    .unwrap();
    let mut ops = Vec::new();
    for k in 0..4 {
        let pos = Point::mm(40.0 + k as f64, 40.0);
        ops.push(Op::Add(Item::Footprint(Footprint {
            lib_id: "Device:R_0805".to_owned(),
            reference: format!("R{k}"),
            value: "10k".to_owned(),
            pos,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![Pad {
                number: "1".to_owned(),
                kind: PadKind::Smd,
                shape: PadShape::Rect,
                pos,
                angle: 0.0,
                size: (600_000, 600_000),
                drill: None,
                layers: LayerSet::single(LayerId::F_CU),
                net: NetId::NONE,
                clearance: None,
                mask_margin: None,
                mask_paste: MaskPaste::default(),
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                zone_connect: None,
                thermal_gap: None,
                thermal_bridge_width: None,
                thermal_bridge_angle: None,
                pin_function: None,
                pin_type: None,
                pad_to_die: None,
                pad_to_die_delay: None,
                fab_property: FabProperty::None,
                uuid: new_uuid(),
            }],
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs {
                mount: MountType::Smd,
                ..Attrs::default()
            },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: format!("fp-R{k}"),
        })));
        ops.push(Op::SetPadNet {
            reference: format!("R{k}"),
            pad: "1".to_string(),
            net: "SIG1".to_string(),
        });
    }
    eng.apply(ops).unwrap();
    eng
}

// req: REQ_BRD_137
#[test]
fn req_brd_137_overlay_screenshot_has_legend() {
    let dir = temp_dir("legend");
    let mut eng = make_engine(&dir);
    // Wait for pipeline density stage to attach to snapshot.
    let _ = eng.density_map().expect("density pipeline stage");
    let snap = eng.snapshot().expect("snapshot");

    let mut editor = EditorState::new();
    editor.set_density_mode(DensityMode::Placement);

    let view = test_view((100.0, 100.0), (640, 480));
    let reg = OverlayRegistry::with_defaults();
    let list: OverlayList = reg.assemble(&snap, &editor, &view);

    let labels: Vec<String> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();

    assert!(
        labels.iter().any(|t| t.to_ascii_lowercase().contains("density")),
        "expected legend title mentioning density, got labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|t| t.to_ascii_lowercase().contains("low")
            || t.to_ascii_lowercase().contains("high")),
        "expected legend band labels (Low/High), got labels: {labels:?}"
    );

    // Render offscreen screenshot and confirm pixels changed where the legend and cells are drawn.
    let base = blank_image(640, 480, [20, 22, 26]);
    let mut rendered = base.clone();
    draw_offscreen_overlays(
        &mut rendered,
        &snap,
        &editor,
        &view,
        &reg,
        &OverlayPalette::for_theme(OverlayTheme::Dark),
    );
    assert_ne!(
        rendered.rgba, base.rgba,
        "overlay screenshot must draw density cells and legend"
    );
    let legend_changed = (14..96).any(|y| {
        (14..210).any(|x| {
            let idx = ((y * 640 + x) * 4) as usize;
            rendered.rgba[idx..idx + 4] != base.rgba[idx..idx + 4]
        })
    });
    assert!(
        legend_changed,
        "overlay screenshot must draw pixels inside the legend box (14..210, 14..96)"
    );

    // Verify view.density_map and place.density_map commands via registry.
    let cmd_reg = registry();
    let r1 = cmd_reg.invoke(&mut eng, "view.density_map", Params::new().text("mode", "congestion"));
    assert!(!r1.is_error, "view.density_map failed: {}", r1.text);
    assert_eq!(cmd_reg.view().density_map(), DensityMode::Congestion);

    let r2 = cmd_reg.invoke(&mut eng, "place.density_map", Params::new().text("mode", "placement"));
    assert!(!r2.is_error, "place.density_map failed: {}", r2.text);
    assert!(r2.text.contains("density_map mode=placement"));
}
