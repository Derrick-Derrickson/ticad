//! Acceptance and integration tests for component alignment guides during move (T2.133).

use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::grid_types::GridObjectType;
use ticad_edit::snap::{SnapContext, SnapKind, Snapper};
use ticad_edit::snap_align::AlignmentGuideSource;
use ticad_edit::tool::Modifiers;
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, UnusedLayers};

fn make_pad(number: &str, pos: Point, size: (Nm, Nm)) -> Pad {
    Pad {
        number: number.to_string(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size,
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
        uuid: ticad_model::uuids::new_uuid(),
    }
}

fn make_two_pad_component(
    reference: &str,
    pos: Point,
    pad_offset_x: Nm,
    pad_size: (Nm, Nm),
) -> Footprint {
    Footprint {
        lib_id: format!("Test:{reference}"),
        reference: reference.to_string(),
        value: "VAL".to_string(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            make_pad("1", Point::new(pos.x - pad_offset_x, pos.y), pad_size),
            make_pad("2", Point::new(pos.x + pad_offset_x, pos.y), pad_size),
        ],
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
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: ticad_model::uuids::new_uuid(),
    }
}

// req: REQ_BRD_098
#[test]
fn req_brd_098_alignment_guides_and_snap_for_moved_component() {
    let mut board = Board::new();
    // Stationary component R1 at (20mm, 30mm):
    // pads at x = 18.5mm and 21.5mm, pad size 2mm x 2mm => bbox [17.5mm..22.5mm, 29mm..31mm], centre (20mm, 30mm).
    let r1 = make_two_pad_component("R1", Point::mm(20.0, 30.0), 1_500_000, (2_000_000, 2_000_000));

    // Stationary component R2 at (50mm, 10mm):
    // pads at x = 48.0mm and 52.0mm, pad size 1mm x 1mm => bbox [47.5mm..52.5mm, 9.5mm..10.5mm], centre (50mm, 10mm).
    let r2 = make_two_pad_component("R2", Point::mm(50.0, 10.0), 2_000_000, (1_000_000, 1_000_000));

    // Moved component R3 initially at (10mm, 10mm):
    // pads at x = 9.0mm and 11.0mm, pad size 1mm x 1mm => bbox [8.5mm..11.5mm, 9.5mm..10.5mm], centre (10mm, 10mm).
    // Half-width = 1.5mm, half-height = 0.5mm.
    let r3 = make_two_pad_component("R3", Point::mm(10.0, 10.0), 1_000_000, (1_000_000, 1_000_000));

    board.footprints.push(r1);
    board.footprints.push(r2);
    board.footprints.push(r3);

    let snapshot = Snapshot::new(0, Arc::new(board));
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(AlignmentGuideSource::new()));

    let anchor = Point::mm(10.0, 10.0);
    let move_ctx = SnapContext::for_move(Some(GridObjectType::Components), anchor, Modifiers::NONE);

    // 1. Edge alignment: move R3 so its left edge (x - 1.5mm) is near R1's left edge (17.5mm).
    // Target anchor.x = 17.5mm + 1.5mm = 19.0mm. Move raw_delta to (9.15mm, 40.0mm) => raw = (19.15mm, 50.0mm).
    // R3 left edge at raw is 17.65mm (0.15mm from R1 left edge 17.5mm).
    // R3 pad 1 is at 18.15mm (0.35mm from R1 pad 1 at 18.5mm), so left-edge alignment (0.15mm) wins!
    let edge_res = snapper.snap_moved(
        anchor,
        Point::mm(9.15, 40.0),
        &move_ctx,
        &snapshot,
    );
    assert_eq!(edge_res.kind, SnapKind::AlignmentGuide);
    assert_eq!(edge_res.point, Point::mm(19.0, 50.0));
    assert!(
        edge_res
            .guides
            .iter()
            .any(|g| g.a.x == g.b.x && g.a.x == 17_500_000),
        "expected vertical alignment guide at left edge x = 17.5mm, got {:?}",
        edge_res.guides
    );

    // 2. Centre alignment: move R3 so its centre X is near R1's centre X (20.0mm),
    // and Y is away from any other component's Y.
    // Raw = (20.12mm, 50.0mm). Centre X is 0.12mm from R1 centre (20.0mm).
    let center_res = snapper.snap_moved(
        anchor,
        Point::mm(10.12, 40.0),
        &move_ctx,
        &snapshot,
    );
    assert_eq!(center_res.kind, SnapKind::AlignmentGuide);
    assert_eq!(center_res.point, Point::mm(20.0, 50.0));
    assert!(
        center_res
            .guides
            .iter()
            .any(|g| g.a.x == g.b.x && g.a.x == 20_000_000),
        "expected vertical alignment guide at centre x = 20mm, got {:?}",
        center_res.guides
    );

    // 3. Pad-centre alignment: move R3 so its pad 2 (anchor.x + 1.0mm) aligns with R2's pad 1 (48.0mm).
    // Target anchor.x = 47.0mm. Put Y = 25.0mm (away from R1/R2 Y).
    // Raw = (47.18mm, 25.0mm) => pad 2 at 48.18mm, 0.18mm from R2 pad 1 at 48.0mm.
    // (R3 right edge is 48.68mm, far from R2 edges 47.5mm/52.5mm; R3 centre is 47.18mm, far from R2 centre 50.0mm.)
    let pad_res = snapper.snap_moved(
        anchor,
        Point::mm(37.18, 15.0),
        &move_ctx,
        &snapshot,
    );
    assert_eq!(pad_res.kind, SnapKind::AlignmentGuide);
    assert_eq!(pad_res.point, Point::mm(47.0, 25.0));
    assert!(
        pad_res
            .guides
            .iter()
            .any(|g| g.a.x == g.b.x && g.a.x == 48_000_000),
        "expected vertical alignment guide at pad centre x = 48mm, got {:?}",
        pad_res.guides
    );

    // 4. Simultaneous X and Y alignment: align X with R1 centre (20.0mm) and Y with R2 centre/pad Y (10.0mm).
    let both_res = snapper.snap_moved(
        anchor,
        Point::mm(10.1, 0.15),
        &move_ctx,
        &snapshot,
    );
    assert_eq!(both_res.kind, SnapKind::AlignmentGuide);
    assert_eq!(both_res.point, Point::mm(20.0, 10.0));
    assert!(
        both_res
            .guides
            .iter()
            .any(|g| g.a.x == g.b.x && g.a.x == 20_000_000),
        "expected vertical guide at x = 20mm"
    );
    assert!(
        both_res
            .guides
            .iter()
            .any(|g| g.a.y == g.b.y && g.a.y == 10_000_000),
        "expected horizontal guide at y = 10mm"
    );
}

#[test]
fn non_move_context_skips_alignment_guides() {
    let mut board = Board::new();
    let r1 = make_two_pad_component("R1", Point::mm(20.0, 30.0), 1_500_000, (1_000_000, 2_000_000));
    board.footprints.push(r1);

    let snapshot = Snapshot::new(0, Arc::new(board));
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(AlignmentGuideSource::new()));

    // Cursor context (no anchor) should fall through to Grid.
    let res = snapper.snap(
        Point::mm(20.1, 50.1),
        &SnapContext::cursor(Modifiers::NONE),
        &snapshot,
    );
    assert_eq!(res.kind, SnapKind::Grid);
    assert!(res.guides.is_empty());
}

#[test]
fn bounded_to_nearest_components() {
    let mut board = Board::new();
    // Add 80 components in a grid far enough from each other, plus one distant component
    // at (20mm, 500mm) (beyond default 100mm search radius) and one nearby at (20mm, 30mm).
    for i in 0..80 {
        let x = 100.0 + (i % 10) as f64 * 10.0;
        let y = 100.0 + (i / 10) as f64 * 10.0;
        let fp = make_two_pad_component(
            &format!("U{i}"),
            Point::mm(x, y),
            1_000_000,
            (500_000, 500_000),
        );
        board.footprints.push(fp);
    }

    // Distant component aligned at x = 25.0mm, y = 500.0mm (outside 100mm search radius).
    let distant = make_two_pad_component("D1", Point::mm(25.0, 500.0), 1_000_000, (500_000, 500_000));
    board.footprints.push(distant);

    // Moved component at (10mm, 10mm).
    let moved = make_two_pad_component("M1", Point::mm(10.0, 10.0), 1_000_000, (500_000, 500_000));
    board.footprints.push(moved);

    let snapshot = Snapshot::new(0, Arc::new(board));
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(AlignmentGuideSource::new()));

    let anchor = Point::mm(10.0, 10.0);
    let move_ctx = SnapContext::for_move(Some(GridObjectType::Components), anchor, Modifiers::NONE);

    // Moving near x = 25.1mm, y = 10.0mm: distant D1 at y = 500mm is beyond search radius,
    // so alignment source declines and snapper falls back to Grid.
    let res = snapper.snap_moved(anchor, Point::mm(15.1, 0.0), &move_ctx, &snapshot);
    assert_ne!(res.kind, SnapKind::AlignmentGuide);
}
