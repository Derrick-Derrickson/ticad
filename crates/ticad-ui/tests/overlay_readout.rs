use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::appearance::Appearance;
use ticad_edit::commands::registry;
use ticad_edit::grid::Grid;
use ticad_edit::prefs::PrefValue;
use ticad_edit::state::EditorState;
use ticad_engine::Engine;
use ticad_engine::command::{Params, Value};
use ticad_model::board::{Board, LayerDef, Track, TrackGeom, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{LayerId, LayerSet, PadKind, PadShape};
use ticad_render::View;
use ticad_render::overlay::{OverlayList, OverlayPrimitive};
use ticad_ui::overlays::readout::{
    CursorReadoutHandle, CursorReadoutProvider, CursorReadoutSettings, PREF_CURSOR_READOUT,
};
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn make_board_with_track_and_pad() -> Board {
    let mut board = Board::new();
    board.layers = vec![
        LayerDef {
            id: LayerId::F_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::B_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
    ];
    let gnd = board.intern_net("GND");
    board.grids.grids = vec![Grid {
        name: "0.5 mm".to_owned(),
        spacing_x: 500_000,
        spacing_y: 500_000,
        origin: Point::ZERO,
        kind: Default::default(),
    }];
    board.grids.active = 0;

    board.tracks.push(Track {
        net: gnd,
        layer: LayerId::F_CU,
        width: 250_000,
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 20.0),
            b: Point::mm(30.0, 20.0),
        },
        locked: false,
        uuid: "trk-1".to_owned(),
    });

    let pad = Pad {
        number: "1".to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point::mm(50.0, 50.0),
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net: gnd,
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
        fab_property: FabProperty::default(),
        uuid: "pad-1".to_owned(),
    };

    board.footprints.push(Footprint {
        lib_id: "Test:R_0603".to_owned(),
        reference: "R1".to_owned(),
        value: "10k".to_owned(),
        pos: Point::mm(50.0, 50.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        overrides: FootprintOverrides::default(),
        heights: Heights::default(),
        fields: Vec::new(),
        component_class: Vec::new(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-1".to_owned(),
    });

    board
}

fn collect_label_texts(list: &OverlayList) -> Vec<String> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// req: REQ_UI_075
#[test]
fn req_ui_075_cursor_readout_toggle_and_content() {
    let board = make_board_with_track_and_pad();
    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    editor.relative_origin().set(Point::mm(5.0, 10.0));

    let view = test_view((25.0, 25.0), (100.0, 100.0), (800, 800));
    let reg = registry();
    let mut eng = Engine::new();

    // Off by default: registry command switches it on and off.
    assert_eq!(
        reg.prefs().get(PREF_CURSOR_READOUT),
        Some(PrefValue::Bool(false))
    );

    let handle = CursorReadoutHandle::new(CursorReadoutSettings {
        enabled: false,
        cursor: Some(Point::mm(20.0, 20.0)),
        appearance: Appearance::default(),
        ..CursorReadoutSettings::default()
    });
    let provider = CursorReadoutProvider::with_handle(handle.clone());

    // When off, no primitives are emitted.
    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(
        list.is_empty(),
        "disabled cursor readout should emit no primitives"
    );

    // Toggle on via `view.cursor_readout on`.
    let mut p_on = Params::new();
    p_on.0
        .insert("state".to_owned(), Value::Text("on".to_owned()));
    let reply = reg.invoke(&mut eng, "view.cursor_readout", p_on);
    assert!(
        !reply.is_error && reply.text.contains("on"),
        "expected 'on' reply, got {:?}",
        reply.text
    );
    assert!(handle.sync_from_prefs(&reg.prefs()));
    assert!(handle.get().enabled);

    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(
        !list.is_empty(),
        "enabled cursor readout should emit primitives"
    );

    let texts = collect_label_texts(&list);
    let joined = texts.join("\n");

    // Position: 20.000 mm, 20.000 mm
    assert!(
        joined.contains("20.000") && joined.contains("mm"),
        "readout should contain cursor position, got:\n{joined}"
    );
    // Delta from relative origin (5, 10) -> (15.000, 10.000)
    assert!(
        joined.contains("15.000") && joined.contains("10.000"),
        "readout should contain delta from relative origin, got:\n{joined}"
    );
    // Active layer: F.Cu
    assert!(
        joined.contains("F.Cu"),
        "readout should contain active layer F.Cu, got:\n{joined}"
    );
    // Active grid: 0.500 mm
    assert!(
        joined.contains("0.500"),
        "readout should contain active grid 0.500 mm, got:\n{joined}"
    );
    // Object under cursor: Track on F.Cu with net GND
    assert!(
        joined.contains("GND") && (joined.to_ascii_lowercase().contains("track")),
        "readout should describe track under cursor, got:\n{joined}"
    );

    // Every TextLabel must have a non-zero offset_px so it never covers the cursor (UIG-054).
    for prim in &list.primitives {
        if let OverlayPrimitive::TextLabel { offset_px, .. } = prim {
            assert!(
                offset_px.0 != 0 || offset_px.1 != 0,
                "cursor readout label must be offset from cursor: {offset_px:?}"
            );
        }
    }

    // Move cursor near bottom-right corner of viewport: offset flips negative so it stays in view
    // and still never covers the cursor.
    handle.set_cursor(Some(Point::mm(74.0, 74.0)));
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    for prim in &list.primitives {
        if let OverlayPrimitive::TextLabel { offset_px, .. } = prim {
            assert!(
                offset_px.0 < 0 && offset_px.1 < 0,
                "near bottom-right edge, offset should flip negative: {offset_px:?}"
            );
        }
    }

    // Move cursor over pad R1.1 at (50, 50).
    handle.set_cursor(Some(Point::mm(50.0, 50.0)));
    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    let pad_joined = collect_label_texts(&list).join("\n");
    assert!(
        pad_joined.contains("R1") && pad_joined.contains("GND"),
        "readout over pad should describe pad R1.1 [GND], got:\n{pad_joined}"
    );

    // Toggle off via `view.cursor_readout off`.
    let mut p_off = Params::new();
    p_off
        .0
        .insert("state".to_owned(), Value::Text("off".to_owned()));
    let reply_off = reg.invoke(&mut eng, "view.cursor_readout", p_off);
    assert!(
        !reply_off.is_error && reply_off.text.contains("off"),
        "expected 'off' reply, got {:?}",
        reply_off.text
    );
    assert!(handle.sync_from_prefs(&reg.prefs()));
    assert!(!handle.get().enabled);

    list.clear();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(
        list.is_empty(),
        "toggled-off cursor readout should emit no primitives"
    );

    // Also verify OverlayRegistry::with_defaults includes the cursor_readout provider.
    let default_reg = OverlayRegistry::with_defaults();
    assert!(
        default_reg.provider_names().contains(&"cursor_readout"),
        "default OverlayRegistry should register cursor_readout"
    );
}

// req: REQ_UI_075
#[test]
fn req_ui_075_flipped_long_net_and_hidpi_scale_clear_cursor() {
    let mut board = make_board_with_track_and_pad();
    let long_net_name = "/CPU/DDR4_CHANNEL_A/DQ_BYTE_0/BIT_07_LONG_HIERARCHICAL_NET_NAME";
    let long_net = board.intern_net(long_net_name);
    board.tracks.push(Track {
        net: long_net,
        layer: LayerId::F_CU,
        width: 250_000,
        geom: TrackGeom::Segment {
            a: Point::mm(70.0, 74.0),
            b: Point::mm(74.9, 74.0),
        },
        locked: false,
        uuid: "trk-long-net".to_owned(),
    });
    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();

    // 800x800 logical-pt viewport at 2x canvas scale -> 1600x1600 target pixels.
    let canvas_scale = 2.0_f32;
    let view = test_view((25.0, 25.0), (100.0, 100.0), (1600, 1600));
    let handle = CursorReadoutHandle::new(CursorReadoutSettings {
        enabled: true,
        cursor: Some(Point::mm(74.0, 74.0)),
        appearance: Appearance::default(),
        canvas_scale,
        ..CursorReadoutSettings::default()
    });
    let provider = CursorReadoutProvider::with_handle(handle);

    let mut list = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut list);
    assert!(!list.is_empty());

    let texts = collect_label_texts(&list);
    assert!(
        texts.iter().any(|t| t.contains(long_net_name)),
        "readout should include the long hierarchical net name, got:\n{}",
        texts.join("\n")
    );

    // Measure actual egui 12pt monospace galley sizes and verify every painted box
    // (including the 2pt background expand) keeps strictly clear of the cursor at (0, 0)
    // and that stacked lines do not overlap vertically.
    let ctx = egui::Context::default();
    let mut line_rects: Vec<egui::Rect> = Vec::new();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.painter();
        for prim in &list.primitives {
            if let OverlayPrimitive::TextLabel {
                offset_px,
                text,
                scale,
                ..
            } = prim
            {
                let font_pt = ((*scale.max(&1) as f32) * 8.0).max(12.0);
                let galley = painter.layout_no_wrap(
                    text.clone(),
                    egui::FontId::monospace(font_pt),
                    egui::Color32::WHITE,
                );
                let min_pt = egui::pos2(
                    offset_px.0 as f32 / canvas_scale,
                    offset_px.1 as f32 / canvas_scale,
                );
                let bg_rect = egui::Rect::from_min_size(min_pt, galley.size()).expand(2.0);
                line_rects.push(bg_rect);
            }
        }
    });
    out.textures_delta.clear();

    assert_eq!(line_rects.len(), 4);
    for (idx, r) in line_rects.iter().enumerate() {
        assert!(
            r.max.x < 0.0 && r.max.y < 0.0,
            "flipped readout line {idx} ({:?}) must stay strictly left/above cursor (0, 0) at scale {canvas_scale}",
            r
        );
    }
    for pair in line_rects.windows(2) {
        assert!(
            pair[0].max.y <= pair[1].min.y,
            "stacked readout lines must not overlap vertically at scale {canvas_scale}: {:?} vs {:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn readout_does_not_overlap_cursor_glyph() {
    use ticad_edit::snap::SnapKind;
    use ticad_edit::state::CursorState;
    use ticad_edit::tool::{
        Input as ToolInput, Overlay as ToolOverlay, OverlayColor as ToolColor,
        OverlayPrimitive as ToolPrimitive, Tool, ToolStep,
    };
    use ticad_ui::overlays::clearance::ClearanceSettingsHandle;
    use ticad_ui::overlays::cursor::{CursorSettings, CursorSettingsHandle};
    use ticad_ui::overlays::grid::GridSettingsHandle;
    use ticad_ui::overlays::labels::LabelSettingsHandle;
    use ticad_ui::scale::MAX_SCALE_FACTOR;

    struct ReadoutTool(Point);
    impl Tool for ReadoutTool {
        fn id(&self) -> &str {
            "test.readout"
        }
        fn on_input(&mut self, _input: &ToolInput, _snap: &Snapshot) -> ToolStep {
            ToolStep::cont()
        }
        fn preview(&self) -> ToolOverlay {
            let mut ov = ToolOverlay::new();
            ov.push(ToolPrimitive::Text {
                at: self.0,
                text: "ΔX 0.0000 mm, ΔY +5.0000 mm".to_owned(),
                color: ToolColor::rgba(240, 240, 245, 240),
                cursor_anchored: true,
            });
            ov
        }
    }

    let board = make_board_with_track_and_pad();
    let snap = Snapshot::new(1, Arc::new(board));

    let cursor_pt = Point::mm(20.0, 20.0);
    let mut editor = EditorState::with_default_tool(Box::new(ReadoutTool(cursor_pt)));
    editor.set_cursor(CursorState {
        raw: Point::mm(20.1, 20.1),
        snapped: cursor_pt,
        snap_kind: SnapKind::Grid,
        snap_target: Some("Grid".to_owned()),
    });

    let cursor_settings = CursorSettingsHandle::new(CursorSettings {
        always_visible: true,
        ..CursorSettings::default()
    });

    for canvas_scale in [1.0_f32, 2.0_f32, MAX_SCALE_FACTOR] {
        let px = (
            (1000.0 * canvas_scale).round() as u32,
            (1000.0 * canvas_scale).round() as u32,
        );
        let view = test_view((25.0, 25.0), (100.0, 100.0), px);
        let readout_handle = CursorReadoutHandle::new(CursorReadoutSettings {
            canvas_scale,
            ..CursorReadoutSettings::default()
        });
        let registry = OverlayRegistry::with_all_settings_and_readout(
            LabelSettingsHandle::default(),
            cursor_settings.clone(),
            ClearanceSettingsHandle::default(),
            GridSettingsHandle::default(),
            readout_handle,
        );
        let list = registry.assemble(&snap, &editor, &view);

        let (glyph_mm, glyph_sz, snap_label) = list
            .primitives
            .iter()
            .find_map(|p| match p {
                OverlayPrimitive::GlyphMarker {
                    at_mm,
                    size_px,
                    label: Some(lbl),
                    ..
                } => Some((*at_mm, *size_px, lbl.clone())),
                _ => None,
            })
            .expect("cursor snap glyph with label");

        let (label_mm, label_offset, label_text, label_scale) = list
            .primitives
            .iter()
            .find_map(|p| match p {
                OverlayPrimitive::TextLabel {
                    at_mm,
                    offset_px,
                    text,
                    scale,
                    ..
                } if text.contains("ΔX") => Some((*at_mm, *offset_px, text.clone(), *scale)),
                _ => None,
            })
            .expect("tool readout TextLabel");

        let (gx_px, gy_px) = view.mm_to_px(glyph_mm.0, glyph_mm.1);
        let gx = gx_px as f32 / canvas_scale;
        let gy = gy_px as f32 / canvas_scale;
        let half = glyph_sz * 0.5;
        let stroke_half = 0.75_f32;
        let glyph_rect = egui::Rect::from_min_max(
            egui::pos2(gx - half - stroke_half, gy - half - stroke_half),
            egui::pos2(gx + half + stroke_half, gy + half + stroke_half),
        );

        let (lx_px, ly_px) = view.mm_to_px(label_mm.0, label_mm.1);
        let ctx = egui::Context::default();
        let mut snap_label_rect = egui::Rect::NOTHING;
        let mut readout_rect = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let snap_galley = ui.painter().layout_no_wrap(
                snap_label.clone(),
                egui::FontId::proportional(11.0),
                egui::Color32::WHITE,
            );
            let snap_bottom_left = egui::pos2(gx + half + 3.0, gy - 4.0);
            snap_label_rect = egui::Rect::from_min_max(
                egui::pos2(snap_bottom_left.x, snap_bottom_left.y - snap_galley.size().y),
                egui::pos2(snap_bottom_left.x + snap_galley.size().x, snap_bottom_left.y),
            );

            let font_pt = ((label_scale.max(1) as f32) * 8.0).max(12.0);
            let galley = ui.painter().layout_no_wrap(
                label_text.clone(),
                egui::FontId::monospace(font_pt),
                egui::Color32::WHITE,
            );
            let min_pt = egui::pos2(
                lx_px as f32 / canvas_scale + label_offset.0 as f32 / canvas_scale,
                ly_px as f32 / canvas_scale + label_offset.1 as f32 / canvas_scale,
            );
            readout_rect = egui::Rect::from_min_size(min_pt, galley.size()).expand(2.0);
        });
        out.textures_delta.clear();

        assert!(
            !readout_rect.intersects(glyph_rect),
            "readout {readout_rect:?} must not overlap cursor glyph {glyph_rect:?} at scale {canvas_scale}"
        );
        assert!(
            !readout_rect.intersects(snap_label_rect),
            "readout {readout_rect:?} must not overlap snap label {snap_label_rect:?} at scale {canvas_scale}"
        );
    }
}
