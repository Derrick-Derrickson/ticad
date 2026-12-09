use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_core::snapshot::Part;
use ticad_edit::route_status::RouteStatus;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{Input, Overlay as ToolOverlay, OverlayColor as ToolColor, OverlayPrimitive as ToolPrimitive, Tool, ToolStep};
use ticad_geom::CopperIndex;
use ticad_model::board::{Board, DrillInfo, LayerDef, Track, TrackGeom, UnusedLayers, Via};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{LayerId, LayerSet, NetId, Nm, PadKind, PadShape, to_mm};
use ticad_render::overlay::{OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, StrokePattern, draw_overlays};
use ticad_render::{Image, View};
use ticad_ui::overlays::clearance::{
    ClearanceOutlineMode, ClearanceProvider, ClearanceSettingsHandle,
};
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};

fn mm(v: f64) -> Nm {
    (v * 1_000_000.0).round() as Nm
}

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

struct StubTool {
    id: &'static str,
    in_progress: bool,
    preview: ToolOverlay,
}

impl Tool for StubTool {
    fn id(&self) -> &str {
        self.id
    }
    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
    fn operation_in_progress(&self) -> bool {
        self.in_progress
    }
    fn preview(&self) -> ToolOverlay {
        self.preview.clone()
    }
}

fn make_pad(number: &str, pos: Point, size: (Nm, Nm), net: NetId) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size,
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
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
        fab_property: FabProperty::default(),
        uuid: format!("pad-{number}"),
    }
}

fn make_footprint(reference: &str, center_mm: (f64, f64), net: NetId) -> Footprint {
    let cx = mm(center_mm.0);
    let cy = mm(center_mm.1);
    Footprint {
        lib_id: "Test:Test".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos: Point::new(cx, cy),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![make_pad("1", Point::new(cx, cy), (mm(1.6), mm(1.6)), net)],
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
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    }
}

fn make_board_with_pad_track_via() -> (Board, NetId, NetId) {
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    board.layers.push(LayerDef {
        id: LayerId::B_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let net_a = board.intern_net("SIG_A");
    let net_b = board.intern_net("SIG_B");
    Arc::make_mut(&mut board.rules).clearance = mm(0.25);

    board.footprints.push(make_footprint("R1", (50.0, 50.0), net_b));
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(45.0), mm(55.0)),
            b: Point::new(mm(55.0), mm(55.0)),
        },
        width: mm(0.4),
        layer: LayerId::F_CU,
        net: net_b,
        locked: false,
        uuid: "trk-1".to_owned(),
    });
    board.vias.push(Via {
        pos: Point::new(mm(53.0), mm(50.0)),
        size: mm(0.8),
        drill: mm(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_b,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-1".to_owned(),
        drill_info: DrillInfo::default(),
    });
    // Far-away obstacle outside the route-head neighbourhood, but inside a wide view.
    board.vias.push(Via {
        pos: Point::new(mm(90.0), mm(90.0)),
        size: mm(0.8),
        drill: mm(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_b,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-far".to_owned(),
        drill_info: DrillInfo::default(),
    });

    (board, net_a, net_b)
}

fn snapshot_with_index(board: Board) -> Snapshot {
    let idx = Arc::new(CopperIndex::build(&board));
    Snapshot::new(1, Arc::new(board)).with_part(1, Part::Index(idx))
}

fn has_non_solid_outline(list: &OverlayList) -> bool {
    list.primitives.iter().any(|p| match p {
        OverlayPrimitive::Circle { pattern, .. }
        | OverlayPrimitive::Rect { pattern, .. }
        | OverlayPrimitive::Polyline { pattern, .. }
        | OverlayPrimitive::Line { pattern, .. } => *pattern != StrokePattern::Solid,
        _ => false,
    })
}

// req: REQ_UI_015
#[test]
fn req_ui_015_clearance_outline_modes() {
    let (board, _net_a, _net_b) = make_board_with_pad_track_via();
    let snapshot = snapshot_with_index(board);
    let view = test_view((60.0, 60.0), (100.0, 100.0), (400, 400));

    let settings = ClearanceSettingsHandle::new();
    let provider = ClearanceProvider::with_handle(settings.clone());

    let idle_editor = EditorState::with_default_tool(Box::new(StubTool {
        id: "select",
        in_progress: false,
        preview: ToolOverlay::new(),
    }));

    let editing_editor = EditorState::with_default_tool(Box::new(StubTool {
        id: "move",
        in_progress: true,
        preview: ToolOverlay::new(),
    }));

    let mut routing_editor = EditorState::with_default_tool(Box::new(StubTool {
        id: "route",
        in_progress: true,
        preview: ToolOverlay::new(),
    }));
    routing_editor.set_route_status(RouteStatus {
        head: Point::new(mm(50.0), mm(50.0)),
        net: "SIG_A".to_owned(),
        layer: "F.Cu".to_owned(),
        width_nm: mm(0.3),
        via: None,
        mode: "Shove".to_owned(),
        routed_length_nm: mm(5.0),
        target_length_nm: None,
    });

    let assemble = |ed: &EditorState| {
        let mut out = OverlayList::new();
        provider.build(&snapshot, ed, &view, &mut out);
        out
    };

    // 1. Never: empty in all tool states.
    settings.set_mode(ClearanceOutlineMode::Never);
    assert!(assemble(&idle_editor).is_empty());
    assert!(assemble(&editing_editor).is_empty());
    assert!(assemble(&routing_editor).is_empty());

    // 2. WhileRouting: only active when routing.
    settings.set_mode(ClearanceOutlineMode::WhileRouting);
    assert!(assemble(&idle_editor).is_empty());
    assert!(assemble(&editing_editor).is_empty());
    let routing_list = assemble(&routing_editor);
    assert!(!routing_list.is_empty());
    assert!(has_non_solid_outline(&routing_list));

    // 3. WhileRoutingAndEditing: active when editing or routing, empty when idle.
    settings.set_mode(ClearanceOutlineMode::WhileRoutingAndEditing);
    assert!(assemble(&idle_editor).is_empty());
    let editing_list = assemble(&editing_editor);
    assert!(
        editing_list.len() >= 4,
        "expected outlines for pad, track, and two vias, got {}",
        editing_list.len()
    );
    assert!(has_non_solid_outline(&editing_list));
    assert!(!assemble(&routing_editor).is_empty());

    // 4. Always: active even when idle.
    settings.set_mode(ClearanceOutlineMode::Always);
    let always_idle = assemble(&idle_editor);
    assert!(always_idle.len() >= 4);
    assert!(has_non_solid_outline(&always_idle));

    // Also verify default OverlayRegistry includes clearance provider and renders offscreen.
    let reg = OverlayRegistry::with_defaults();
    let reg_out = reg.assemble(&snapshot, &routing_editor, &view);
    assert!(!reg_out.is_empty());

    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let mut img = blank_image(400, 400, [20, 20, 24]);
    draw_overlays(&mut img, &view, &always_idle, &palette);
    assert!(
        img.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&p| p != [20, 20, 24, 255]),
        "clearance outlines must render pixels onto offscreen image"
    );
}

// req: REQ_RTE_042
#[test]
fn req_rte_042_clearance_envelope_while_routing() {
    let (mut board, _net_a, _net_b) = make_board_with_pad_track_via();
    // Set a distinct rule clearance of 0.5 mm so we can verify the exact envelope offset.
    let expected_clearance_nm = mm(0.5);
    Arc::make_mut(&mut board.rules).clearance = expected_clearance_nm;
    let snapshot = snapshot_with_index(board);
    let view = test_view((55.0, 55.0), (100.0, 100.0), (400, 400));

    let track_width_nm = mm(0.4);
    let seg_a = Point::new(mm(40.0), mm(50.0));
    let seg_b = Point::new(mm(50.0), mm(50.0));

    let mut preview = ToolOverlay::new();
    preview.push(ToolPrimitive::Line {
        a: seg_a,
        b: seg_b,
        width_nm: track_width_nm,
        color: ToolColor::rgb(255, 200, 0),
    });

    let mut editor = EditorState::with_default_tool(Box::new(StubTool {
        id: "route",
        in_progress: true,
        preview,
    }));
    editor.set_route_status(RouteStatus {
        head: seg_b,
        net: "SIG_A".to_owned(),
        layer: "F.Cu".to_owned(),
        width_nm: track_width_nm,
        via: None,
        mode: "Shove".to_owned(),
        routed_length_nm: mm(10.0),
        target_length_nm: None,
    });

    let settings = ClearanceSettingsHandle::new();
    settings.set_mode(ClearanceOutlineMode::WhileRouting);
    let provider = ClearanceProvider::with_handle(settings);

    let mut out = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut out);

    let expected_track_offset_mm = to_mm(track_width_nm / 2 + expected_clearance_nm);

    // Find the routed track envelope polyline: points along y = 50 +/- expected_track_offset_mm.
    let found_track_envelope = out.primitives.iter().any(|p| match p {
        OverlayPrimitive::Polyline {
            points_mm,
            closed,
            pattern,
            ..
        } => {
            *closed
                && *pattern != StrokePattern::Solid
                && points_mm.iter().any(|&(x, y)| {
                    (x - 45.0).abs() < 6.0 && (y - (50.0 + expected_track_offset_mm)).abs() < 1e-3
                })
                && points_mm.iter().any(|&(x, y)| {
                    (x - 45.0).abs() < 6.0 && (y - (50.0 - expected_track_offset_mm)).abs() < 1e-3
                })
        }
        _ => false,
    });
    assert!(
        found_track_envelope,
        "routed track clearance envelope must have offset half_width + rule_clearance ({expected_track_offset_mm} mm); primitives: {:?}",
        out.primitives
    );

    // Nearby obstacle via at (53, 50) with diameter 0.8 mm (radius 0.4 mm) must have clearance
    // circle radius 0.4 + 0.5 = 0.9 mm.
    let expected_via_radius_mm = to_mm(mm(0.8) / 2 + expected_clearance_nm);
    let found_near_via = out.primitives.iter().any(|p| match p {
        OverlayPrimitive::Circle {
            center_mm,
            radius_mm,
            pattern,
            ..
        } => {
            *pattern != StrokePattern::Solid
                && (center_mm.0 - 53.0).abs() < 1e-3
                && (center_mm.1 - 50.0).abs() < 1e-3
                && (*radius_mm - expected_via_radius_mm).abs() < 1e-3
        }
        _ => false,
    });
    assert!(
        found_near_via,
        "nearby obstacle via at (53, 50) must have clearance circle of radius {expected_via_radius_mm} mm"
    );

    // Far-away via at (90, 90) is outside the bounded head neighbourhood and must NOT be drawn.
    let found_far_via = out.primitives.iter().any(|p| match p {
        OverlayPrimitive::Circle { center_mm, .. } => {
            (center_mm.0 - 90.0).abs() < 1.0 && (center_mm.1 - 90.0).abs() < 1.0
        }
        _ => false,
    });
    assert!(
        !found_far_via,
        "far-away via at (90, 90) must not be drawn in bounded WhileRouting query"
    );
}
