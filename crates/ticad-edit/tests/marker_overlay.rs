use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey, ViolationState};
use ticad_edit::goto::{resolve_goto_target, search_goto};
use ticad_edit::overlays::markers::{
    build_marker_overlay, collect_markers, marker_glyph_and_token, marker_selection_id, pick_marker_at,
    select_marker, select_marker_at, DEFAULT_MARKER_BUDGET, MARKER_GLYPH_SIZE_PX,
};
use ticad_edit::units::DisplayUnits;
use ticad_edit::violation_view::{SnapshotViolationSource, ViolationSource};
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
        OverlayPrimitive::TextLabel { text, .. } => text.contains("0.1000 mm"),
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

#[test]
fn online_drc_markers_reach_canvas_overlay() {
    let dir = TempDir::new("online_overlay");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
)
"#;
    std::fs::write(&pcb_path, pcb).unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // Introduce a clearance violation without running batch DRC.
    let viol_uuid = "00000000-0000-0000-0000-000000000020".to_owned();
    eng.apply(vec![ticad_core::Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 10.35),
            b: Point::mm(20.0, 10.35),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(2),
        locked: false,
        uuid: viol_uuid.clone(),
    })])
    .unwrap();
    let rev = eng.snapshot().unwrap().rev;

    let t0 = std::time::Instant::now();
    let snap = loop {
        let s = eng.snapshot().unwrap();
        if s.rev == rev && eng.online_drc_keys().is_some() && !collect_markers(&s).is_empty() {
            break s;
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(10),
            "online DRC markers never reached collect_markers"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };

    let markers = collect_markers(&snap);
    assert!(
        markers
            .iter()
            .any(|m| m.kind == "clearance" && m.key.item_uuids.iter().any(|u| u == &viol_uuid)),
        "expected online clearance marker in collect_markers"
    );

    let editor = EditorState::new();
    let view = test_view((15.0, 10.0), (40.0, 40.0), (800, 800));
    let mut list = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list);
    assert!(
        list.primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::GlyphMarker { .. })),
        "expected online DRC marker glyph in canvas overlay"
    );
}

#[test]
fn online_drc_markers_visible_in_violation_source_and_survive_sync_snapshot() {
    let dir = TempDir::new("online_consumers");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
)
"#;
    std::fs::write(&pcb_path, pcb).unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // Introduce a clearance violation without running batch DRC.
    let viol_uuid = "00000000-0000-0000-0000-000000000020".to_owned();
    eng.apply(vec![ticad_core::Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 10.35),
            b: Point::mm(20.0, 10.35),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(2),
        locked: false,
        uuid: viol_uuid.clone(),
    })])
    .unwrap();
    let rev = eng.snapshot().unwrap().rev;

    let t0 = std::time::Instant::now();
    let snap = loop {
        let s = eng.snapshot().unwrap();
        if s.rev == rev && eng.online_drc_keys().is_some() && !collect_markers(&s).is_empty() {
            break s;
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(10),
            "online DRC markers never published"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };

    // No batch run: batch store is absent.
    assert!(ticad_engine::markers::from_snapshot(&snap).is_none());

    // Canvas marker overlay and SnapshotViolationSource must both surface the online violation
    // without a batch run.
    let markers = collect_markers(&snap);
    let clearance_marker = markers
        .iter()
        .find(|m| m.kind == "clearance" && m.key.item_uuids.iter().any(|u| u == &viol_uuid))
        .expect("collect_markers must see online clearance violation");
    let rows = SnapshotViolationSource.violations(&snap);
    assert!(
        rows.iter()
            .any(|r| r.kind == "clearance" && r.object_uuids.iter().any(|u| u == &viol_uuid)),
        "SnapshotViolationSource.violations must surface the online clearance violation without a batch run"
    );

    // Selecting the online marker must survive EditorState::sync_snapshot.
    let mut editor = EditorState::new();
    assert!(select_marker(&mut editor, &clearance_marker.key));
    assert!(
        !editor.sync_snapshot(&snap),
        "selected online marker must survive EditorState::sync_snapshot"
    );
    assert_eq!(
        editor.selection.items(),
        &[marker_selection_id(&clearance_marker.key)]
    );

    // Goto resolution and completion must also find the online marker.
    assert!(resolve_goto_target(&snap, "marker:#1", DisplayUnits::default()).is_ok());
    assert!(!search_goto(&snap, "clearance", DisplayUnits::default()).is_empty());
}

#[test]
fn marker_label_clear_of_glyph() {
    use ticad_render::overlay::LabelAnchor;

    // Two overlapping tracks at (10, 10) -> measured clearance 0, midpoint == marker pos.
    let t1 = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(8.0, 10.0),
            b: Point::mm(12.0, 10.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
        uuid: "00000000-0000-0000-0000-000000000101".to_owned(),
    };
    let t2 = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 8.0),
            b: Point::mm(10.0, 12.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(2),
        locked: false,
        uuid: "00000000-0000-0000-0000-000000000102".to_owned(),
    };
    let key = ViolationKey {
        check: "clearance",
        item_uuids: vec![t1.uuid.clone(), t2.uuid.clone()],
        layer: Some(LayerId::F_CU),
    };
    let m = Marker {
        key: key.clone(),
        kind: "clearance",
        rule: "clearance".to_owned(),
        pos: Point::mm(10.0, 10.0),
        layer: Some(LayerId::F_CU),
        required: Some(200_000),
        actual: Some(0),
        severity: Severity::Error,
        state: ViolationState::Open,
        items: vec![t1.uuid.clone(), t2.uuid.clone()],
        boxes: vec![],
    };
    let (_dir, snap) = snapshot_with_tracks_and_markers("clear_glyph", vec![t1, t2], vec![m]);
    let view = test_view((10.0, 10.0), (10.0, 10.0), (400, 400));

    let mut editor = EditorState::new();
    assert!(select_marker(&mut editor, &key));
    let mut list = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list);

    let (glyph_x, glyph_y) = view.mm_to_px(10.0, 10.0);
    // Selection ring around the marker glyph has radius MARKER_GLYPH_SIZE_PX * 0.65 (~9.1 px).
    let glyph_r = f64::from(MARKER_GLYPH_SIZE_PX) * 0.65;
    let gx0 = glyph_x - glyph_r;
    let gx1 = glyph_x + glyph_r;
    let gy0 = glyph_y - glyph_r;
    let gy1 = glyph_y + glyph_r;

    let label_prim = list
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::TextLabel {
                at_mm,
                offset_px,
                text,
                scale,
                anchor,
                ..
            } => Some((*at_mm, *offset_px, text.clone(), *scale, *anchor)),
            _ => None,
        })
        .expect("selected marker must emit a measured value TextLabel");

    let (at_mm, offset_px, text, scale, anchor) = label_prim;
    let (ax, ay) = view.mm_to_px(at_mm.0, at_mm.1);
    let px = ax + offset_px.0 as f64;
    let py = ay + offset_px.1 as f64;
    let font_h = ((scale.max(1) as f64) * 8.0).max(12.0);
    let w = (text.chars().count().max(1) as f64) * font_h * 0.62;
    let h = font_h * 1.25;
    let (lx0, lx1) = match anchor {
        LabelAnchor::TopLeft | LabelAnchor::BottomLeft => (px, px + w),
        LabelAnchor::TopRight | LabelAnchor::BottomRight => (px - w, px),
    };
    let (ly0, ly1) = match anchor {
        LabelAnchor::TopLeft | LabelAnchor::TopRight => (py, py + h),
        LabelAnchor::BottomLeft | LabelAnchor::BottomRight => (py - h, py),
    };
    let intersects = lx0 < gx1 && lx1 > gx0 && ly0 < gy1 && ly1 > gy0;
    assert!(
        !intersects,
        "marker label '{text}' rect [{lx0:.1}..{lx1:.1}, {ly0:.1}..{ly1:.1}] must be clear of glyph [{gx0:.1}..{gx1:.1}, {gy0:.1}..{gy1:.1}]"
    );
}

#[test]
fn marker_label_uses_readout_precision() {
    use ticad_edit::units::UnitsHandle;
    use ticad_model::numeric::LengthUnit;

    let key = ViolationKey {
        check: "clearance",
        item_uuids: vec!["a".to_owned(), "b".to_owned()],
        layer: Some(LayerId::F_CU),
    };
    let m = Marker {
        key: key.clone(),
        kind: "clearance",
        rule: "clearance".to_owned(),
        pos: Point::mm(10.0, 10.0),
        layer: Some(LayerId::F_CU),
        required: Some(200_000),
        actual: Some(0),
        severity: Severity::Error,
        state: ViolationState::Open,
        items: vec!["a".to_owned(), "b".to_owned()],
        boxes: vec![],
    };
    let (_dir, snap) = snapshot_with_tracks_and_markers("precision", vec![], vec![m]);
    let view = test_view((10.0, 10.0), (10.0, 10.0), (400, 400));

    let units = UnitsHandle::default();
    let mut editor = EditorState::new();
    editor.attach_units(units.clone());
    assert!(select_marker(&mut editor, &key));

    let mut list_mm = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list_mm);
    let text_mm = list_mm
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("marker label in mm");
    assert_eq!(text_mm, "0.0000 mm");

    units.set(DisplayUnits::new(LengthUnit::Mil, 6));
    let mut list_mil = OverlayList::new();
    build_marker_overlay(&snap, &editor, &view, &mut list_mil);
    let text_mil = list_mil
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("marker label in mil");
    assert_eq!(text_mil, "0.00 mil");
}
