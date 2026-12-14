use ticad_edit::route_status::{RouteStatus, RouteViaStatus};
use ticad_edit::state::EditorState;
use ticad_edit::units::{DisplayUnits, UnitsHandle};
use ticad_engine::handle::EngineHandle;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_render::overlay::{
    LabelAnchor, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme,
};
use ticad_render::{Image, View};
use ticad_ui::overlays::{OverlayRegistry, draw_offscreen_overlays};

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

fn collect_label_texts(list: &OverlayList) -> Vec<String> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn assert_readout_never_covers_head(list: &OverlayList, view: &View, head: Point) {
    let (hx, hy) = view.mm_to_px(head.x as f64 / 1_000_000.0, head.y as f64 / 1_000_000.0);
    let mut found_label = false;
    for p in &list.primitives {
        if let OverlayPrimitive::TextLabel {
            at_mm,
            offset_px,
            text,
            scale,
            anchor,
            ..
        } = p
        {
            found_label = true;
            let (ax, ay) = view.mm_to_px(at_mm.0, at_mm.1);
            let s = (*scale).max(1) as f64;
            let lines: Vec<&str> = text.split('\n').collect();
            let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
            let width_px = max_chars * 8.0 * s;
            let height_px = if lines.is_empty() {
                0.0
            } else {
                (lines.len() as f64 - 1.0) * 12.0 * s + 8.0 * s
            };
            let base_x = match anchor {
                LabelAnchor::TopLeft | LabelAnchor::BottomLeft => ax + offset_px.0 as f64,
                LabelAnchor::TopRight | LabelAnchor::BottomRight => {
                    ax + offset_px.0 as f64 - width_px
                }
            };
            let base_y = match anchor {
                LabelAnchor::TopLeft | LabelAnchor::TopRight => ay + offset_px.1 as f64,
                LabelAnchor::BottomLeft | LabelAnchor::BottomRight => {
                    ay + offset_px.1 as f64 - height_px
                }
            };
            let x0 = base_x - 1.0;
            let y0 = base_y - 1.0;
            let x1 = base_x + width_px + 1.0;
            let y1 = base_y + height_px + 1.0;
            let covers_head = hx >= x0 && hx <= x1 && hy >= y0 && hy <= y1;
            assert!(
                !covers_head,
                "readout label '{text}' [{x0:.1}..{x1:.1}, {y0:.1}..{y1:.1}] must not cover head ({hx:.1}, {hy:.1})"
            );
        }
    }
    assert!(found_label, "expected at least one TextLabel in readout");
}

// req: REQ_RTE_043
#[test]
fn req_rte_043_routing_readout_shows_net_layer_width_via_mode_length() {
    let dir = std::env::temp_dir().join(format!("ticad-ui-route-hud-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");

    let mut engine = ticad_dsl::front_end_engine();
    engine.new_board(&pcb, 2, &[], None).expect("new board");
    let handle = EngineHandle::spawn(engine);
    let snapshot = handle.latest().expect("snapshot");
    let mut editor = EditorState::new();
    editor.set_grid_visible(false);

    let view = test_view((50.0, 50.0), (800, 800));
    let registry = OverlayRegistry::with_defaults();

    // No active route => no HUD primitives.
    let empty = registry.assemble(&snapshot, &editor, &view);
    let non_marker_prims: Vec<_> = empty
        .primitives
        .iter()
        .filter(|p| !matches!(p, OverlayPrimitive::GlyphMarker { halo: true, .. }))
        .collect();
    assert!(
        non_marker_prims.is_empty(),
        "idle editor must emit no route HUD"
    );

    // Scripted RouteStatus with all fields populated.
    let head1 = Point::mm(20.0, 20.0);
    editor.set_route_status(RouteStatus {
        head: head1,
        net: "USB_DP".to_string(),
        layer: "F.Cu".to_string(),
        width_nm: 250_000,
        via: Some(RouteViaStatus {
            kind: "Thru".to_string(),
            diameter_nm: 600_000,
            drill_nm: 300_000,
        }),
        mode: "Shove".to_string(),
        routed_length_nm: 12_345_000,
        target_length_nm: Some(25_000_000),
    });

    let list1 = registry.assemble(&snapshot, &editor, &view);
    let joined1 = collect_label_texts(&list1).join("\n");
    assert!(joined1.contains("USB_DP"), "missing net in: {joined1}");
    assert!(joined1.contains("F.Cu"), "missing layer in: {joined1}");
    assert!(joined1.contains("0.2500 mm"), "missing width in: {joined1}");
    assert!(joined1.contains("Thru"), "missing via kind in: {joined1}");
    assert!(joined1.contains("0.6000 mm"), "missing via diameter in: {joined1}");
    assert!(joined1.contains("0.3000 mm"), "missing via drill in: {joined1}");
    assert!(joined1.contains("Shove"), "missing mode in: {joined1}");
    assert!(joined1.contains("12.3450 mm"), "missing routed length in: {joined1}");
    assert!(joined1.contains("25.0000 mm"), "missing target length in: {joined1}");
    assert_readout_never_covers_head(&list1, &view, head1);

    // Offscreen render draws pixels for the HUD and leaves the head pixel untouched.
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let mut img = blank_image(800, 800, [20, 20, 24]);
    draw_offscreen_overlays(&mut img, &snapshot, &editor, &view, &registry, &palette);
    assert!(
        img.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&p| p != [20, 20, 24, 255]),
        "route HUD must draw pixels offscreen"
    );
    let (hx, hy) = view.mm_to_px(20.0, 20.0);
    let idx = ((hy.round() as usize) * 800 + (hx.round() as usize)) * 4;
    assert_eq!(
        &img.rgba[idx..idx + 4],
        &[20, 20, 24, 255],
        "head pixel itself must not be covered by the HUD"
    );

    // Update all fields and move head near bottom-right corner of viewport.
    let head2 = Point::mm(49.0, 49.0);
    editor.set_route_status(RouteStatus {
        head: head2,
        net: "GND".to_string(),
        layer: "B.Cu".to_string(),
        width_nm: 400_000,
        via: None,
        mode: "Walkaround".to_string(),
        routed_length_nm: 18_750_000,
        target_length_nm: None,
    });

    let list2 = registry.assemble(&snapshot, &editor, &view);
    let joined2 = collect_label_texts(&list2).join("\n");
    assert!(joined2.contains("GND"), "missing updated net in: {joined2}");
    assert!(joined2.contains("B.Cu"), "missing updated layer in: {joined2}");
    assert!(joined2.contains("0.4000 mm"), "missing updated width in: {joined2}");
    assert!(joined2.contains("Auto"), "missing auto via in: {joined2}");
    assert!(joined2.contains("Walkaround"), "missing updated mode in: {joined2}");
    assert!(joined2.contains("18.7500 mm"), "missing updated routed length in: {joined2}");
    assert!(!joined2.contains("25.0000 mm"), "stale target length in: {joined2}");
    assert_readout_never_covers_head(&list2, &view, head2);

    // Offscreen render near bottom-right corner also leaves the head pixel untouched.
    let mut img2 = blank_image(800, 800, [20, 20, 24]);
    draw_offscreen_overlays(&mut img2, &snapshot, &editor, &view, &registry, &palette);
    let (hx2, hy2) = view.mm_to_px(49.0, 49.0);
    let idx2 = ((hy2.round() as usize) * 800 + (hx2.round() as usize)) * 4;
    assert_eq!(
        &img2.rgba[idx2..idx2 + 4],
        &[20, 20, 24, 255],
        "bottom-right head pixel itself must not be covered by the HUD"
    );

    // Display unit change (mil: 2 decimals per UIG-126, space before unit per UIG-124).
    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mil, 2));
    editor.attach_units(units);
    editor.set_route_status(RouteStatus {
        head: Point::mm(10.0, 10.0),
        net: "VCC".to_string(),
        layer: "F.Cu".to_string(),
        width_nm: 254_000,
        via: None,
        mode: "Shove".to_string(),
        routed_length_nm: 2_540_000,
        target_length_nm: None,
    });
    let list3 = registry.assemble(&snapshot, &editor, &view);
    let joined3 = collect_label_texts(&list3).join("\n");
    assert!(joined3.contains("10.00 mil"), "expected mil width in: {joined3}");
    assert!(joined3.contains("100.00 mil"), "expected mil length in: {joined3}");

    // Clearing route status hides the HUD again.
    editor.clear_route_status();
    let cleared = registry.assemble(&snapshot, &editor, &view);
    let non_marker_cleared: Vec<_> = cleared
        .primitives
        .iter()
        .filter(|p| !matches!(p, OverlayPrimitive::GlyphMarker { halo: true, .. }))
        .collect();
    assert!(
        non_marker_cleared.is_empty(),
        "cleared route status must emit no HUD"
    );

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}
