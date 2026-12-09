use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey, ViolationState};
use ticad_edit::overlays::markers::{
    build_marker_overlay, marker_glyph_and_token, marker_selection_id, pick_marker_at,
    select_marker, select_marker_at, DEFAULT_MARKER_BUDGET, MARKER_GLYPH_SIZE_PX,
};
use ticad_edit::EditorState;
use ticad_engine::markers::{Marker, MarkerStore, KEY as MARKERS_KEY};
use ticad_engine::Engine;
use ticad_model::{LayerId, NetId, Point, Rect, Track, TrackGeom};
use ticad_render::overlay::{
    draw_overlays, GlyphKind, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme,
    OverlayToken,
};
use ticad_render::{Image, View};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_marker_overlay_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        highlight_net: 0,
        highlight_color: [1.0, 1.0, 1.0, 1.0],
        dim_others: 0.6,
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

fn snapshot_with_tracks_and_markers(
    tag: &str,
    tracks: Vec<Track>,
    markers: Vec<Marker>,
) -> (TempDir, Snapshot) {
    let dir = TempDir::new(tag);
    let pcb = dir.0.join("board.kicad_pcb");
    let mut engine = Engine::new();
    engine.new_board(&pcb, 2, &[], None).unwrap();
    let mut snap = (*engine.snapshot().unwrap()).clone();
    let mut board = (*snap.board).clone();
    for t in tracks {
        board.tracks.push(t);
    }
    snap.board = Arc::new(board);

    let mut store = MarkerStore::new();
    store.replace_run(None, None, markers);
    let snap = snap.with_part(snap.rev, Part::Stage(MARKERS_KEY, Arc::new(store)));
    (dir, snap)
}

fn make_track(uuid: &str, a_mm: (f64, f64), b_mm: (f64, f64), width_mm: f64) -> Track {
    Track {
        uuid: uuid.to_owned(),
        net: NetId(1),
        layer: LayerId::F_CU,
        width: (width_mm * 1_000_000.0).round() as i64,
        geom: TrackGeom::Segment {
            a: Point::mm(a_mm.0, a_mm.1),
            b: Point::mm(b_mm.0, b_mm.1),
        },
        locked: false,
    }
}

fn make_clearance_marker(
    uuids: Vec<&str>,
    pos_mm: (f64, f64),
    severity: Severity,
    state: ViolationState,
    boxes: Vec<Rect>,
) -> Marker {
    let mut item_uuids: Vec<String> = uuids.into_iter().map(str::to_owned).collect();
    item_uuids.sort();
    Marker {
        key: ViolationKey {
            check: "clearance",
            item_uuids: item_uuids.clone(),
            layer: Some(LayerId::F_CU),
        },
        kind: "clearance",
        rule: "clearance".to_owned(),
        pos: Point::mm(pos_mm.0, pos_mm.1),
        layer: Some(LayerId::F_CU),
        required: Some(200_000),
        actual: Some(100_000),
        severity,
        state,
        items: item_uuids,
        boxes,
    }
}

// req: REQ_RUL_153
#[test]
fn req_rul_153_marker_shows_offending_objects_and_measured_location_and_differs_by_severity() {
    let t1 = make_track("track-a", (10.0, 10.0), (20.0, 10.0), 0.25);
    let t2 = make_track("track-b", (10.0, 10.35), (20.0, 10.35), 0.25);
    let box_a = Rect::from_points(Point::mm(10.0, 9.875), Point::mm(20.0, 10.125));
    let box_b = Rect::from_points(Point::mm(10.0, 10.225), Point::mm(20.0, 10.475));

    let err_marker = make_clearance_marker(
        vec!["track-a", "track-b"],
        (15.0, 10.175),
        Severity::Error,
        ViolationState::Open,
        vec![box_a, box_b],
    );
    let warn_marker = make_clearance_marker(
        vec!["track-a", "track-b"],
        (15.0, 10.175),
        Severity::Warning,
        ViolationState::Open,
        vec![box_a, box_b],
    );
    let waived_marker = make_clearance_marker(
        vec!["track-a", "track-b"],
        (15.0, 10.175),
        Severity::Error,
        ViolationState::Waived,
        vec![box_a, box_b],
    );

    // 1. Error, warning, and waived differ by shape (UIG-045 / UIG-133) and use overlay tokens (UIG-027).
    let (err_glyph, err_tok) = marker_glyph_and_token(Severity::Error, ViolationState::Open);
    let (warn_glyph, warn_tok) = marker_glyph_and_token(Severity::Warning, ViolationState::Open);
    let (waived_glyph, waived_tok) =
        marker_glyph_and_token(Severity::Error, ViolationState::Waived);
    assert_ne!(err_glyph, warn_glyph, "error and warning must differ in shape");
    assert_ne!(err_glyph, waived_glyph, "error and waived must differ in shape");
    assert_ne!(warn_glyph, waived_glyph, "warning and waived must differ in shape");
    assert_eq!(err_tok, OverlayToken::Error);
    assert_eq!(warn_tok, OverlayToken::Warning);
    assert_eq!(waived_tok, OverlayToken::Info);

    // Screenshot comparison with identical monochrome palette so differences are purely shape-based.
    let (_dir_err, snap_err) = snapshot_with_tracks_and_markers(
        "err",
        vec![t1.clone(), t2.clone()],
        vec![err_marker.clone()],
    );
    let (_dir_warn, snap_warn) = snapshot_with_tracks_and_markers(
        "warn",
        vec![t1.clone(), t2.clone()],
        vec![warn_marker.clone()],
    );
    let (_dir_waived, snap_waived) = snapshot_with_tracks_and_markers(
        "waived",
        vec![t1.clone(), t2.clone()],
        vec![waived_marker.clone()],
    );

    let editor = EditorState::new();
    let view = test_view((15.0, 10.175), (4.0, 4.0), (160, 160));
    let mut mono_palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    mono_palette.error = [255, 255, 255, 255];
    mono_palette.warning = [255, 255, 255, 255];
    mono_palette.info = [255, 255, 255, 255];

    let mut list_err = OverlayList::new();
    build_marker_overlay(&snap_err, &editor, &view, &mut list_err);
    let mut img_err = blank_image(160, 160, [0, 0, 0]);
    draw_overlays(&mut img_err, &view, &list_err, &mono_palette);

    let mut list_warn = OverlayList::new();
    build_marker_overlay(&snap_warn, &editor, &view, &mut list_warn);
    let mut img_warn = blank_image(160, 160, [0, 0, 0]);
    draw_overlays(&mut img_warn, &view, &list_warn, &mono_palette);

    let mut list_waived = OverlayList::new();
    build_marker_overlay(&snap_waived, &editor, &view, &mut list_waived);
    let mut img_waived = blank_image(160, 160, [0, 0, 0]);
    draw_overlays(&mut img_waived, &view, &list_waived, &mono_palette);

    assert_ne!(
        img_err.rgba, img_warn.rgba,
        "error and warning markers must render differently even with identical colour"
    );
    assert_ne!(
        img_err.rgba, img_waived.rgba,
        "error and waived markers must render differently even with identical colour"
    );
    assert_ne!(
        img_warn.rgba, img_waived.rgba,
        "warning and waived markers must render differently even with identical colour"
    );

    // 2. Constant screen size (12..16 px) across zoom levels (UIG-046).
    let zoomed_out = test_view((15.0, 10.175), (40.0, 40.0), (160, 160));
    let mut list_zoom = OverlayList::new();
    build_marker_overlay(&snap_err, &editor, &zoomed_out, &mut list_zoom);
    for list in [&list_err, &list_zoom] {
        let glyphs: Vec<_> = list
            .primitives
            .iter()
            .filter_map(|p| match p {
                OverlayPrimitive::GlyphMarker { size_px, kind, .. } => Some((*size_px, *kind)),
                _ => None,
            })
            .collect();
        assert_eq!(glyphs.len(), 1);
        assert!(
            (12.0..=16.0).contains(&glyphs[0].0),
            "glyph size {} must be in 12..=16 px",
            glyphs[0].0
        );
        assert_eq!(glyphs[0].0, MARKER_GLYPH_SIZE_PX);
        assert_eq!(glyphs[0].1, GlyphKind::Diamond);
    }

    // 3. Selecting a marker puts it in the selection model, survives sync_snapshot, and shows
    //    offending object outlines + dimension line between closest points + measured value.
    let mut sel_editor = EditorState::new();
    let picked = pick_marker_at(&snap_err, &view, (15.02, 10.18), 10.0);
    assert_eq!(picked.as_ref(), Some(&err_marker.key));
    let selected = select_marker_at(&mut sel_editor, &snap_err, &view, (15.02, 10.18), 10.0);
    assert_eq!(selected.as_ref(), Some(&err_marker.key));
    assert_eq!(
        sel_editor.selection.items(),
        &[marker_selection_id(&err_marker.key)]
    );
    assert!(
        !sel_editor.sync_snapshot(&snap_err),
        "selected marker present in MarkerStore must survive sync_snapshot"
    );

    let mut list_sel = OverlayList::new();
    build_marker_overlay(&snap_err, &sel_editor, &view, &mut list_sel);

    let has_outline = list_sel.primitives.iter().any(|p| {
        matches!(
            p,
            OverlayPrimitive::Polyline { .. } | OverlayPrimitive::Rect { .. }
        )
    });
    assert!(has_outline, "selected marker must outline offending objects");

    let has_dim_line = list_sel.primitives.iter().any(|p| match p {
        OverlayPrimitive::Line { a_mm, b_mm, .. } => {
            (a_mm.1 - 10.125).abs() < 0.01 && (b_mm.1 - 10.225).abs() < 0.01
                || (b_mm.1 - 10.125).abs() < 0.01 && (a_mm.1 - 10.225).abs() < 0.01
        }
        _ => false,
    });
    assert!(
        has_dim_line,
        "selected marker must draw a dimension line between the closest points"
    );

    let has_measured_label = list_sel.primitives.iter().any(|p| match p {
        OverlayPrimitive::TextLabel { text, .. } => text.contains("0.100 mm"),
        _ => false,
    });
    assert!(
        has_measured_label,
        "selected marker must label the measured value"
    );

    let mut img_sel = blank_image(160, 160, [0, 0, 0]);
    draw_overlays(
        &mut img_sel,
        &view,
        &list_sel,
        &OverlayPalette::for_theme(OverlayTheme::Dark),
    );
    assert_ne!(
        img_sel.rgba, img_err.rgba,
        "selected marker must render outlines and dimension line"
    );
}

#[test]
fn ten_thousand_markers_within_overlay_budget() {
    let mut markers = Vec::with_capacity(10_000);
    for i in 0..10_000usize {
        let x = (i % 100) as f64;
        let y = (i / 100) as f64;
        let uuid = format!("item-{i:05}");
        let sev = if i % 3 == 0 {
            Severity::Error
        } else {
            Severity::Warning
        };
        let state = if i % 5 == 0 {
            ViolationState::Waived
        } else {
            ViolationState::Open
        };
        markers.push(Marker {
            key: ViolationKey {
                check: "clearance",
                item_uuids: vec![uuid.clone()],
                layer: Some(LayerId::F_CU),
            },
            kind: "clearance",
            rule: "clearance".to_owned(),
            pos: Point::mm(x, y),
            layer: Some(LayerId::F_CU),
            required: Some(200_000),
            actual: Some(100_000),
            severity: sev,
            state,
            items: vec![uuid],
            boxes: vec![Rect::from_points(Point::mm(x - 0.1, y - 0.1), Point::mm(x + 0.1, y + 0.1))],
        });
    }

    let last_key = markers.last().unwrap().key.clone();
    let (_dir, snap) = snapshot_with_tracks_and_markers("10k", Vec::new(), markers);
    let view = test_view((50.0, 50.0), (120.0, 120.0), (800, 800));

    let mut editor = EditorState::new();
    let mut list = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list);
    assert!(
        !list.is_empty() && list.len() <= DEFAULT_MARKER_BUDGET,
        "10,000 markers must be capped to overlay budget ({} <= {})",
        list.len(),
        DEFAULT_MARKER_BUDGET
    );

    // Even when 10,000 markers exceed the budget, a selected marker is always included.
    assert!(select_marker(&mut editor, &last_key));
    let mut list_selected = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list_selected);
    assert!(list_selected.len() <= DEFAULT_MARKER_BUDGET);
    let has_last_glyph = list_selected.primitives.iter().any(|p| match p {
        OverlayPrimitive::GlyphMarker { at_mm, .. } => {
            (at_mm.0 - 99.0).abs() < 1e-6 && (at_mm.1 - 99.0).abs() < 1e-6
        }
        _ => false,
    });
    assert!(has_last_glyph, "selected marker must never be dropped by the budget cap");
}
