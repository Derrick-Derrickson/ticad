use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_model::board::{Board, DrillInfo, Track, TrackGeom, UnusedLayers, Via};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{LayerId, LayerSet, NetId, Nm, PadKind, PadShape};
use ticad_render::overlay::{OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme};
use ticad_render::{Image, View};
use ticad_ui::overlays::OverlayProvider;
use ticad_ui::overlays::labels::{
    DEFAULT_MAX_LABELS, LabelSettings, LabelsProvider, format_via_span,
};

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

fn make_pad(number: &str, pos: Point, size: (Nm, Nm), angle: f64, net: NetId) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle,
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
        pad_to_die_delay: None,
        fab_property: FabProperty::default(),
        uuid: format!("pad-{number}"),
    }
}

fn make_footprint(reference: &str, pos: Point, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:Test".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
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

fn make_via(pos: Point, size_nm: Nm, layers: (LayerId, LayerId), net: NetId, uuid: &str) -> Via {
    Via {
        pos,
        size: size_nm,
        drill: size_nm / 2,
        layers,
        net,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.to_owned(),
        drill_info: DrillInfo::default(),
    }
}

fn make_track(a: Point, b: Point, width_nm: Nm, net: NetId, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: width_nm,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: uuid.to_owned(),
    }
}

type LabelEntry<'a> = ((f64, f64), (i64, i64), &'a str, i64);

fn extract_labels(list: &OverlayList) -> Vec<LabelEntry<'_>> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel {
                at_mm,
                offset_px,
                text,
                scale,
                ..
            } => Some((*at_mm, *offset_px, text.as_str(), *scale)),
            _ => None,
        })
        .collect()
}

// req: REQ_UI_016
#[test]
fn req_ui_016_net_names_on_tracks_pads_vias() {
    let mut board = Board::new();
    let vcc = board.intern_net("VCC");
    let gnd = board.intern_net("GND");
    let sig = board.intern_net("SIG");

    // Long track (30 mm) so net name repeats at intervals along the track.
    board.tracks.push(make_track(
        Point::mm(5.0, 10.0),
        Point::mm(35.0, 10.0),
        1_000_000, // 1.0 mm wide
        vcc,
        "trk-1",
    ));
    // Track outside the viewport (at y = 200 mm) must not be emitted.
    board.tracks.push(make_track(
        Point::mm(5.0, 200.0),
        Point::mm(35.0, 200.0),
        1_000_000,
        sig,
        "trk-offscreen",
    ));

    // Pad with net GND.
    let pad = make_pad("1", Point::mm(15.0, 20.0), (4_000_000, 2_000_000), 0.0, gnd);
    board
        .footprints
        .push(make_footprint("U1", Point::mm(15.0, 20.0), vec![pad]));

    // Via with net SIG.
    board.vias.push(make_via(
        Point::mm(25.0, 25.0),
        2_000_000, // 2.0 mm diameter
        (LayerId::F_CU, LayerId::B_CU),
        sig,
        "via-1",
    ));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 40 mm across 1600 px => 0.025 mm/px (zoomed in).
    let view = test_view((20.0, 20.0), (40.0, 40.0), (1600, 1600));

    // With only net-name labels enabled (pad_numbers / via_spans off), all three nets appear.
    let net_only = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: true,
        via_nets: true,
        pad_numbers: false,
        via_spans: false,
    });
    let mut list = OverlayList::new();
    net_only.build(&snapshot, &editor, &view, &mut list);
    let labels = extract_labels(&list);

    let vcc_labels: Vec<_> = labels.iter().filter(|l| l.2 == "VCC").collect();
    let gnd_labels: Vec<_> = labels.iter().filter(|l| l.2 == "GND").collect();
    let sig_labels: Vec<_> = labels.iter().filter(|l| l.2 == "SIG").collect();

    assert!(
        vcc_labels.len() >= 2,
        "expected repeated net labels along 30 mm track, got {}",
        vcc_labels.len()
    );
    assert_eq!(gnd_labels.len(), 1, "expected 1 pad net label");
    assert_eq!(sig_labels.len(), 1, "expected 1 via net label (offscreen track culled)");

    // Verify each label fits inside its copper in board mm (font8x8: 8 * scale px per char).
    let mm_per_px = view.mm_per_px();
    for &&(at, _, text, scale) in &vcc_labels {
        let char_h_mm = (scale as f64) * 8.0 * mm_per_px;
        let text_w_mm = char_h_mm * (text.chars().count() as f64);
        assert!(char_h_mm <= 1.0 + 1e-6, "track label height {char_h_mm} > 1.0 mm");
        assert!(text_w_mm <= 30.0 + 1e-6, "track label width {text_w_mm} > 30.0 mm");
        assert!((at.1 - 10.0).abs() < 1e-6);
    }
    for &&(at, _, text, scale) in &gnd_labels {
        let char_h_mm = (scale as f64) * 8.0 * mm_per_px;
        let text_w_mm = char_h_mm * (text.chars().count() as f64);
        assert!(char_h_mm <= 2.0 + 1e-6, "pad label height {char_h_mm} > 2.0 mm");
        assert!(text_w_mm <= 4.0 + 1e-6, "pad label width {text_w_mm} > 4.0 mm");
        assert!((at.0 - 15.0).abs() < 1e-6 && (at.1 - 20.0).abs() < 1e-6);
    }

    // Settings switch each label kind independently.
    let no_track = LabelsProvider::new(LabelSettings {
        track_nets: false,
        pad_nets: true,
        via_nets: true,
        pad_numbers: false,
        via_spans: false,
    });
    list.clear();
    no_track.build(&snapshot, &editor, &view, &mut list);
    assert!(!extract_labels(&list).iter().any(|l| l.2 == "VCC"));
    assert!(extract_labels(&list).iter().any(|l| l.2 == "GND"));
    assert!(extract_labels(&list).iter().any(|l| l.2 == "SIG"));

    let no_pad = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: false,
        via_nets: true,
        pad_numbers: false,
        via_spans: false,
    });
    list.clear();
    no_pad.build(&snapshot, &editor, &view, &mut list);
    assert!(extract_labels(&list).iter().any(|l| l.2 == "VCC"));
    assert!(!extract_labels(&list).iter().any(|l| l.2 == "GND"));
    assert!(extract_labels(&list).iter().any(|l| l.2 == "SIG"));

    let no_via = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: true,
        via_nets: false,
        pad_numbers: false,
        via_spans: false,
    });
    list.clear();
    no_via.build(&snapshot, &editor, &view, &mut list);
    assert!(extract_labels(&list).iter().any(|l| l.2 == "VCC"));
    assert!(extract_labels(&list).iter().any(|l| l.2 == "GND"));
    assert!(!extract_labels(&list).iter().any(|l| l.2 == "SIG"));

    // Label count bounded per frame.
    let bounded = LabelsProvider::new(LabelSettings::default()).with_max_labels(2);
    list.clear();
    bounded.build(&snapshot, &editor, &view, &mut list);
    assert!(list.len() <= 2);
    const { assert!(DEFAULT_MAX_LABELS >= 256) };
}

// req: REQ_UI_017
#[test]
fn req_ui_017_pad_numbers() {
    let mut board = Board::new();
    let net_a = board.intern_net("SDA");
    let pad1 = make_pad("1", Point::mm(10.0, 10.0), (4_000_000, 2_500_000), 0.0, net_a);
    let pad2 = make_pad("A12", Point::mm(20.0, 10.0), (4_000_000, 2_500_000), 90.0, NetId::NONE);
    board
        .footprints
        .push(make_footprint("J1", Point::mm(15.0, 10.0), vec![pad1, pad2]));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    let view = test_view((15.0, 10.0), (30.0, 30.0), (1200, 1200));

    // Both pad numbers and pad nets enabled: pad 1 gets both without overlapping.
    let both = LabelsProvider::default();
    let mut list = OverlayList::new();
    both.build(&snapshot, &editor, &view, &mut list);
    let labels = extract_labels(&list);

    let pad1_num = labels.iter().find(|l| l.2 == "1").expect("pad 1 number");
    let pad1_net = labels.iter().find(|l| l.2 == "SDA").expect("pad 1 net");
    assert_ne!(
        pad1_num.1.1, pad1_net.1.1,
        "pad number and net label must be vertically separated so they do not overlap"
    );
    assert!(labels.iter().any(|l| l.2 == "A12"), "unconnected pad number must appear");

    // Switching pad_numbers off hides pad numbers while keeping pad net names.
    let no_nums = LabelsProvider::new(LabelSettings {
        pad_numbers: false,
        ..LabelSettings::default()
    });
    list.clear();
    no_nums.build(&snapshot, &editor, &view, &mut list);
    let labels_off = extract_labels(&list);
    assert!(!labels_off.iter().any(|l| l.2 == "1" || l.2 == "A12"));
    assert!(labels_off.iter().any(|l| l.2 == "SDA"));

    // Text remains readable (upright, centered) in a mirrored View (negative X span).
    let mirrored_view = test_view((15.0, 10.0), (-30.0, 30.0), (1200, 1200));
    list.clear();
    both.build(&snapshot, &editor, &mirrored_view, &mut list);
    let mirrored_labels = extract_labels(&list);
    let mirrored_pad1 = mirrored_labels
        .iter()
        .find(|l| l.2 == "1")
        .expect("pad 1 number in mirrored view");
    assert!(mirrored_pad1.3 >= 1, "label scale must remain positive");

    let mut img = blank_image(1200, 1200, [20, 20, 24]);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    ticad_render::overlay::draw_overlays(&mut img, &mirrored_view, &list, &palette);
    // Pad 1 at (10, 10) mm is left of center (15, 10) mm, so in a mirrored view it renders on the right half (x > 600, y ~ 600).
    let right_half_has_pixels = (500..700u32).any(|y| {
        (600..1200u32).any(|x| {
            let idx = ((y * 1200 + x) * 4) as usize;
            img.rgba[idx..idx + 4] != [20, 20, 24, 255]
        })
    });
    assert!(
        right_half_has_pixels,
        "mirrored view must draw upright label at mirrored X position"
    );
}

// req: REQ_UI_018
#[test]
fn req_ui_018_via_layer_span() {
    let mut board = Board::new();
    let net = board.intern_net("CLK");
    let thru_via = make_via(
        Point::mm(10.0, 10.0),
        3_000_000,
        (LayerId::F_CU, LayerId::B_CU),
        net,
        "via-thru",
    );
    let blind_via = make_via(
        Point::mm(20.0, 10.0),
        3_000_000,
        (LayerId::F_CU, LayerId::inner(1)),
        NetId::NONE,
        "via-blind",
    );
    assert_eq!(format_via_span(&thru_via), "F.Cu-B.Cu");
    assert_eq!(format_via_span(&blind_via), "F.Cu-In1.Cu");

    board.vias.push(thru_via);
    board.vias.push(blind_via);

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 30 mm across 1500 px => 0.02 mm/px.
    let view = test_view((15.0, 10.0), (30.0, 30.0), (1500, 1500));

    let provider = LabelsProvider::default();
    let mut list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut list);
    let labels = extract_labels(&list);

    let span_thru = labels
        .iter()
        .find(|l| l.2 == "F.Cu-B.Cu")
        .expect("through via span label");
    let net_thru = labels
        .iter()
        .find(|l| l.2 == "CLK")
        .expect("through via net label");
    assert_ne!(
        span_thru.1.1, net_thru.1.1,
        "via net and via span labels must not overlap"
    );
    assert!(
        labels.iter().any(|l| l.2 == "F.Cu-In1.Cu"),
        "blind via span label must appear"
    );

    // Switching via_spans off hides via span labels while keeping via net labels.
    let no_spans = LabelsProvider::new(LabelSettings {
        via_spans: false,
        ..LabelSettings::default()
    });
    list.clear();
    no_spans.build(&snapshot, &editor, &view, &mut list);
    let labels_off = extract_labels(&list);
    assert!(!labels_off.iter().any(|l| l.2 == "F.Cu-B.Cu" || l.2 == "F.Cu-In1.Cu"));
    assert!(labels_off.iter().any(|l| l.2 == "CLK"));
}

// req: REQ_RTE_168
#[test]
fn req_rte_168_net_names_scale_with_zoom() {
    let mut board = Board::new();
    let net = board.intern_net("NET1");
    board.tracks.push(make_track(
        Point::mm(10.0, 10.0),
        Point::mm(30.0, 10.0),
        1_000_000, // 1.0 mm wide
        net,
        "trk-1",
    ));
    let pad = make_pad("1", Point::mm(20.0, 20.0), (4_000_000, 1_000_000), 0.0, net);
    board
        .footprints
        .push(make_footprint("R1", Point::mm(20.0, 20.0), vec![pad]));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    let provider = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: true,
        via_nets: false,
        pad_numbers: false,
        via_spans: false,
    });

    // Zoomed out: 200 mm across 800 px => 0.25 mm/px => 0.8 mm label is 3.2 px (< 8 px) -> absent.
    let zoomed_out = test_view((20.0, 15.0), (200.0, 200.0), (800, 800));
    let mut list_out = OverlayList::new();
    provider.build(&snapshot, &editor, &zoomed_out, &mut list_out);
    assert!(
        extract_labels(&list_out).is_empty(),
        "labels below 8 px must be absent"
    );

    // Medium zoom: 80 mm across 800 px => 0.10 mm/px => 0.8 mm label is 8.0 px -> scale 1.
    let zoom_med = test_view((20.0, 15.0), (80.0, 80.0), (800, 800));
    let mut list_med = OverlayList::new();
    provider.build(&snapshot, &editor, &zoom_med, &mut list_med);
    let med_labels = extract_labels(&list_med);
    assert!(med_labels.len() >= 2, "expected track and pad net labels at 8 px");
    let med_scale = med_labels[0].3;
    assert_eq!(med_scale, 1);

    // Zoomed in: 20 mm across 800 px => 0.025 mm/px => 0.8 mm label is 32.0 px -> scale 4.
    let zoom_in = test_view((20.0, 15.0), (20.0, 20.0), (800, 800));
    let mut list_in = OverlayList::new();
    provider.build(&snapshot, &editor, &zoom_in, &mut list_in);
    let in_labels = extract_labels(&list_in);
    assert!(in_labels.len() >= 2);
    let in_scale = in_labels[0].3;
    assert!(
        in_scale > med_scale,
        "expected label scale to grow with zoom: med={med_scale}, in={in_scale}"
    );
}

// Infrastructure test, no requirement (T2.085 review: vertical & diagonal track labels stay inside copper).
#[test]
fn non_horizontal_track_labels_stay_inside_copper() {
    let mut board = Board::new();
    let net = board.intern_net("NET1");

    // 1. Narrow vertical track (0.25 mm x 10 mm): at 0.025 mm/px, horizontal "NET1" cannot fit
    //    at >= 8 px without spilling outside 0.25 mm, so it must be suppressed.
    board.tracks.push(make_track(
        Point::mm(5.0, 5.0),
        Point::mm(5.0, 15.0),
        250_000, // 0.25 mm
        net,
        "trk-narrow-vert",
    ));

    // 2. Wide vertical track (2.0 mm x 10 mm): label fits horizontally inside 2.0 mm.
    board.tracks.push(make_track(
        Point::mm(15.0, 5.0),
        Point::mm(15.0, 15.0),
        2_000_000, // 2.0 mm
        net,
        "trk-wide-vert",
    ));

    // 3. Diagonal 45-degree track (2.0 mm wide, 10 mm long).
    let d = 10.0 / std::f64::consts::SQRT_2;
    board.tracks.push(make_track(
        Point::mm(22.0, 5.0),
        Point::mm(22.0 + d, 5.0 + d),
        2_000_000, // 2.0 mm
        net,
        "trk-diag",
    ));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 40 mm across 1600 px => 0.025 mm/px.
    let view = test_view((18.0, 10.0), (40.0, 40.0), (1600, 1600));
    let provider = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: false,
        via_nets: false,
        pad_numbers: false,
        via_spans: false,
    });
    let mut list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut list);
    let labels = extract_labels(&list);

    // Narrow vertical track must have no label at this zoom.
    assert!(
        !labels.iter().any(|l| (l.0.0 - 5.0).abs() < 0.1),
        "narrow vertical track label would spill outside 0.25 mm copper and must be skipped"
    );

    let mm_per_px = view.mm_per_px().abs();

    // Wide vertical track label must fit within [15 - 1.0, 15 + 1.0].
    let vert_labels: Vec<_> = labels.iter().filter(|l| (l.0.0 - 15.0).abs() < 0.1).collect();
    assert!(!vert_labels.is_empty(), "expected label on wide vertical track");
    for &&(_, _, text, scale) in &vert_labels {
        let h_mm = (scale as f64) * 8.0 * mm_per_px;
        let w_mm = h_mm * (text.chars().count() as f64);
        assert!(
            w_mm <= 2.0 + 1e-6,
            "vertical track label width {w_mm} mm exceeds 2.0 mm copper"
        );
    }

    // Diagonal track label corners must stay within half-width (1.0 mm) of the centerline.
    let diag_labels: Vec<_> = labels.iter().filter(|l| l.0.0 > 20.0).collect();
    assert!(!diag_labels.is_empty(), "expected label on wide diagonal track");
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    for &&(at, _, text, scale) in &diag_labels {
        let h_mm = (scale as f64) * 8.0 * mm_per_px;
        let w_mm = h_mm * (text.chars().count() as f64);
        for sx in [-0.5, 0.5] {
            for sy in [-0.5, 0.5] {
                let cx = at.0 + sx * w_mm;
                let cy = at.1 + sy * h_mm;
                // Perpendicular distance from (cx, cy) to line through (22, 5) at 45 deg:
                let perp = ((cx - 22.0) * (-inv_sqrt2) + (cy - 5.0) * inv_sqrt2).abs();
                assert!(
                    perp <= 1.0 + 1e-6,
                    "diagonal track label corner ({cx}, {cy}) is {perp} mm from centerline (> 1.0 mm)"
                );
            }
        }
    }
}

#[test]
fn large_board_zoomed_query_labels_items_after_1024() {
    let mut board = Board::new();
    board.layers = vec![
        ticad_model::board::LayerDef {
            id: LayerId::F_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
        ticad_model::board::LayerDef {
            id: LayerId::B_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
    ];
    let filler_net = board.intern_net("FILL");
    let target_net = board.intern_net("TARGET");

    for i in 0..1100i64 {
        let x = (i % 50) as f64 * 5.0;
        let y = (i / 50) as f64 * 5.0;
        board.tracks.push(make_track(
            Point::mm(x, y),
            Point::mm(x + 2.0, y),
            500_000,
            filler_net,
            &format!("fill-trk-{i}"),
        ));
        let pad = make_pad(
            &format!("F{i}"),
            Point::mm(x, y + 1.0),
            (500_000, 500_000),
            0.0,
            filler_net,
        );
        board
            .footprints
            .push(make_footprint(&format!("U{i}"), Point::mm(x, y + 1.0), vec![pad]));
        board.vias.push(Via {
            pos: Point::mm(x + 1.0, y + 2.0),
            size: 600_000,
            drill: 300_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: filler_net,
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            locked: false,
            drill_info: DrillInfo::default(),
            uuid: format!("fill-via-{i}"),
        });
    }

    // Place target items after index 1024 in a zoomed-in region around (500, 500),
    // marked locked so StateMarksProvider also finds them after index 1024.
    let mut target_trk = make_track(
        Point::mm(495.0, 500.0),
        Point::mm(505.0, 500.0),
        2_000_000,
        target_net,
        "target-trk",
    );
    target_trk.locked = true;
    board.tracks.push(target_trk);
    let target_pad = make_pad(
        "P99",
        Point::mm(500.0, 496.0),
        (3_000_000, 2_000_000),
        0.0,
        target_net,
    );
    let mut target_fp = make_footprint(
        "UTARGET",
        Point::mm(500.0, 496.0),
        vec![target_pad],
    );
    target_fp.locked = true;
    board.footprints.push(target_fp);
    board.vias.push(Via {
        pos: Point::mm(500.0, 504.0),
        size: 3_000_000,
        drill: 1_000_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: target_net,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        locked: true,
        drill_info: DrillInfo::default(),
        uuid: "target-via".to_owned(),
    });

    let mut session = ticad_core::Session::from_board(board);
    let _ = session.index();
    let snapshot = session.snapshot();
    assert!(snapshot.index().is_some(), "expected copper index on snapshot");

    let editor = EditorState::new();
    // 20 mm x 20 mm <= 50 mm so the viewport-query path is taken.
    let mut view = test_view((500.0, 500.0), (20.0, 20.0), (1600, 1600));
    view.layers = vec![
        (ticad_render::SceneLayer::Board(LayerId::F_CU), [1.0; 4]),
        (ticad_render::SceneLayer::Board(LayerId::B_CU), [1.0; 4]),
    ];
    let provider = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: true,
        via_nets: true,
        pad_numbers: true,
        via_spans: true,
    });
    // A board this large is labelled on the worker: the first build asks for the labels.
    let (tx, rx) = std::sync::mpsc::channel();
    provider.set_wake(Arc::new(move || {
        let _ = tx.send(());
    }));
    provider.build(&snapshot, &editor, &view, &mut OverlayList::new());
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("labels worker must wake after building");
    let mut list = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut list);
    let texts: Vec<&str> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"TARGET"), "missing TARGET net label: {texts:?}");
    assert!(texts.contains(&"P99"), "missing P99 pad number label: {texts:?}");
    assert!(texts.contains(&"F.Cu-B.Cu"), "missing via span label: {texts:?}");

    // StateMarksProvider must also emit lock marks for the locked items after index 1024.
    let marks_provider = ticad_ui::overlays::state_marks::StateMarksProvider::new();
    let (tx, rx) = std::sync::mpsc::channel();
    marks_provider.set_wake(Arc::new(move || {
        let _ = tx.send(());
    }));
    let mut marks_initial = OverlayList::new();
    marks_provider.build(&snapshot, &editor, &view, &mut marks_initial);
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("state marks worker must wake after building lock marks");
    let mut marks_after = OverlayList::new();
    marks_provider.build(&snapshot, &editor, &view, &mut marks_after);
    let lock_glyphs = marks_after
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::GlyphMarker {
                    kind: ticad_render::overlay::GlyphKind::Lock,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        lock_glyphs, 3,
        "expected 3 lock marks (footprint, track, via) after index 1024, got {lock_glyphs}"
    );
}

#[test]
fn net_hover_cache_miss_with_different_net_falls_back_to_item_outline() {
    use ticad_ui::overlays::hover::{HoverHighlightMode, HoverProvider, HoverSettings, HoverSettingsHandle};

    let mut board = Board::new();
    let net_a = board.intern_net("NET_A");
    let net_b = board.intern_net("NET_B");
    let filler = board.intern_net("FILL");

    for i in 0..1050i64 {
        let x = (i % 50) as f64 * 5.0;
        let y = (i / 50) as f64 * 5.0;
        board.tracks.push(make_track(
            Point::mm(x, y),
            Point::mm(x + 1.0, y),
            300_000,
            filler,
            &format!("nh-fill-{i}"),
        ));
    }

    // Net A has two tracks: one at (500, 500) and a far-away one at (510, 500).
    board.tracks.push(make_track(
        Point::mm(498.0, 500.0),
        Point::mm(502.0, 500.0),
        1_000_000,
        net_a,
        "net-a-1",
    ));
    board.tracks.push(make_track(
        Point::mm(508.0, 500.0),
        Point::mm(512.0, 500.0),
        1_000_000,
        net_a,
        "net-a-2",
    ));
    // Net B has one track at (500, 505).
    board.tracks.push(make_track(
        Point::mm(498.0, 505.0),
        Point::mm(502.0, 505.0),
        1_000_000,
        net_b,
        "net-b-1",
    ));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let settings = HoverSettingsHandle::default();
    settings.set(HoverSettings {
        enabled: true,
        mode: HoverHighlightMode::Net,
        card_enabled: false,
        max_net_items: 64,
    });
    let provider = HoverProvider::with_handle(settings);
    let (tx, rx) = std::sync::mpsc::channel();
    provider.set_wake(Arc::new(move || {
        let _ = tx.send(());
    }));

    let mut editor = EditorState::new();
    let mut view = test_view((504.0, 502.0), (20.0, 20.0), (1600, 1600));
    view.layers = vec![(ticad_render::SceneLayer::Board(LayerId::F_CU), [1.0; 4])];

    let cursor_at = |pt: Point| ticad_edit::state::CursorState {
        raw: pt,
        snapped: pt,
        snap_kind: ticad_edit::snap::SnapKind::ObjectHotspot,
        snap_target: None,
    };

    // 1. Hover Net A and wait for the worker to cache Net A's outlines.
    editor.set_cursor(cursor_at(Point::mm(500.0, 500.0)));
    let mut out_a1 = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut out_a1);
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("worker must finish Net A outlines");

    // 2. Move hover to Net B; before the worker finishes Net B, must emit Net B's item outline
    //    (around y=505), NOT Net A's cached outlines (around y=500).
    editor.set_cursor(cursor_at(Point::mm(500.0, 505.0)));
    let mut out_b_pending = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut out_b_pending);
    assert!(
        !out_b_pending.primitives.is_empty(),
        "must emit fallback item outline for Net B on cache miss"
    );
    for prim in &out_b_pending.primitives {
        if let OverlayPrimitive::Line { a_mm, b_mm, .. } = prim {
            assert!(
                a_mm.1 > 503.0 && b_mm.1 > 503.0,
                "stale Net A outline leaked while hovering Net B: {a_mm:?} -> {b_mm:?}"
            );
        }
    }
}

#[test]
fn large_board_wide_view_worker_populates_after_wake() {
    let mut board = Board::new();
    let filler_net = board.intern_net("FILL");
    let wide_net = board.intern_net("WIDE_NET");

    for i in 0..1100i64 {
        let x = (i % 50) as f64 * 2.0;
        let y = (i / 50) as f64 * 2.0;
        board.tracks.push(make_track(
            Point::mm(x, y),
            Point::mm(x + 1.0, y),
            200_000,
            filler_net,
            &format!("wfill-{i}"),
        ));
    }
    board.tracks.push(make_track(
        Point::mm(20.0, 100.0),
        Point::mm(180.0, 100.0),
        10_000_000,
        wide_net,
        "wide-target",
    ));

    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 200 mm > 50 mm so query_small is false and OverlayWorker is used.
    let view = test_view((100.0, 100.0), (200.0, 200.0), (1600, 1600));
    let provider = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: false,
        via_nets: false,
        pad_numbers: false,
        via_spans: false,
    });
    let (tx, rx) = std::sync::mpsc::channel();
    provider.set_wake(Arc::new(move || {
        let _ = tx.send(());
    }));

    let mut initial = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut initial);
    assert!(
        initial.primitives.is_empty(),
        "initial wide build should return immediately without blocking"
    );

    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("worker must signal wake after building labels");

    let mut after_wake = OverlayList::new();
    provider.build(&snapshot, &editor, &view, &mut after_wake);
    let texts: Vec<&str> = after_wake
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts.contains(&"WIDE_NET"),
        "expected WIDE_NET label after worker wake, got {texts:?}"
    );
}


// Infrastructure test, no requirement (T3.195 review: the zoomed-in label and backdrill paths
// resolve copper-index numbers by live position, so they stay right after items are removed).
#[test]
fn zoomed_labels_and_backdrill_after_removal() {
    use std::collections::BTreeSet;
    use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop};
    use ticad_ui::overlays::backdrill::BackdrillProvider;

    let mut board = Board::new();
    board.layers = vec![
        ticad_model::board::LayerDef {
            id: LayerId::F_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
        ticad_model::board::LayerDef {
            id: LayerId::B_CU,
            kind: "signal".to_owned(),
            user_name: None,
            function: None,
        },
    ];
    board.stack = ticad_model::stack::LayerStack::default_for(
        &["F.Cu".into(), "B.Cu".into()],
        1_600_000,
    );
    let back_drill = BackDrill {
        top: None,
        bottom: Some(BackDrillCut {
            stop: BackDrillStop::Stub(200_000),
            size: 2_000_000,
        }),
    };
    for i in 0..3i64 {
        let y = i as f64 * 6.0;
        let trk_net = board.intern_net(&format!("TRK{i}"));
        board.tracks.push(make_track(
            Point::mm(0.0, y),
            Point::mm(8.0, y),
            1_000_000,
            trk_net,
            &format!("rm-trk-{i}"),
        ));
        let pad_net = board.intern_net(&format!("PADNET{i}"));
        let mut pad = make_pad(
            &format!("N{i}"),
            Point::mm(12.0, y),
            (3_000_000, 3_000_000),
            0.0,
            pad_net,
        );
        pad.layers.insert(LayerId::F_MASK);
        pad.uuid = format!("rm-pad-{i}");
        board
            .footprints
            .push(make_footprint(&format!("U{i}"), Point::mm(12.0, y), vec![pad]));
        let via_net = board.intern_net(&format!("VIA{i}"));
        let mut via = make_via(
            Point::mm(18.0, y),
            3_000_000,
            (LayerId::F_CU, LayerId::B_CU),
            via_net,
            &format!("rm-via-{i}"),
        );
        via.padstack.back_drill = back_drill.clone();
        board.vias.push(via);
    }
    // Remove the first of each kind: the stores keep a hole at slot 0, so slot numbers and
    // live positions differ for every remaining item.
    let first_trk = board.tracks.id_at(0).expect("track 0");
    board.tracks.remove(first_trk).expect("remove track 0");
    let first_fp = board.footprints.id_at(0).expect("footprint 0");
    board.footprints.remove(first_fp).expect("remove footprint 0");
    let first_via = board.vias.id_at(0).expect("via 0");
    board.vias.remove(first_via).expect("remove via 0");

    let mut session = ticad_core::Session::from_board(board);
    let _ = session.index();
    let snapshot = session.snapshot();
    assert!(snapshot.index().is_some(), "expected copper index on snapshot");

    let editor = EditorState::new();
    // 40 mm x 40 mm <= 50 mm, so both providers take the copper-index (zoomed-in) path.
    let mut view = test_view((10.0, 6.0), (40.0, 40.0), (1600, 1600));
    view.layers = vec![
        (ticad_render::SceneLayer::Board(LayerId::F_CU), [1.0; 4]),
        (ticad_render::SceneLayer::Board(LayerId::B_CU), [1.0; 4]),
    ];
    let provider = LabelsProvider::new(LabelSettings {
        track_nets: true,
        pad_nets: true,
        via_nets: true,
        pad_numbers: true,
        via_spans: false,
    });
    let label_set = |view: &View| -> BTreeSet<String> {
        let mut list = OverlayList::new();
        provider.build(&snapshot, &editor, view, &mut list);
        list.primitives
            .iter()
            .filter_map(|p| match p {
                OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };

    let texts = label_set(&view);
    let expected: BTreeSet<String> = [
        "TRK1", "TRK2", "N1", "N2", "PADNET1", "PADNET2", "VIA1", "VIA2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(texts, expected, "labels must belong to the remaining items only");

    // Copper hidden, mask shown: the pads are still labelled through their mask layer and the
    // vias are labelled regardless of copper visibility, as on the whole-board path.
    let mut mask_view = view.clone();
    mask_view.layers = vec![(ticad_render::SceneLayer::Board(LayerId::F_MASK), [1.0; 4])];
    let mask_texts = label_set(&mask_view);
    let mask_expected: BTreeSet<String> =
        ["N1", "N2", "PADNET1", "PADNET2", "VIA1", "VIA2"]
            .into_iter()
            .map(str::to_owned)
            .collect();
    assert_eq!(
        mask_texts, mask_expected,
        "pads with visible mask and all vias must be labelled with copper hidden"
    );

    // Backdrill marks sit on the remaining vias only.
    let mut marks = OverlayList::new();
    BackdrillProvider::default().build(&snapshot, &editor, &view, &mut marks);
    let centres: BTreeSet<(i64, i64)> = marks
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Circle { center_mm, .. } => Some((
                (center_mm.0 * 1000.0).round() as i64,
                (center_mm.1 * 1000.0).round() as i64,
            )),
            _ => None,
        })
        .collect();
    let want: BTreeSet<(i64, i64)> = [(18_000, 6_000), (18_000, 12_000)].into_iter().collect();
    assert_eq!(centres, want, "backdrill marks must sit on the remaining vias");
}

// Infrastructure test, no requirement (T2.085 review: default registry includes labels and prefs sync works).
#[test]
fn default_registry_includes_labels_and_prefs_sync() {
    use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle};
    use ticad_ui::overlays::labels::{PREF_LABEL_TRACK_NETS, register_label_prefs};
    use ticad_ui::overlays::{LabelSettingsHandle, OverlayRegistry};

    let reg = OverlayRegistry::with_defaults();
    assert!(reg.provider_names().contains(&"labels"));
    assert!(reg.provider_names().contains(&"tool_preview"));

    let prefs = PrefsHandle::new(Prefs::default());
    prefs.register_schema(register_label_prefs).unwrap();
    let handle = LabelSettingsHandle::default();
    let reg_with_handle = OverlayRegistry::with_label_settings(handle.clone());

    let mut board = Board::new();
    let vcc = board.intern_net("VCC");
    board.tracks.push(make_track(
        Point::mm(5.0, 10.0),
        Point::mm(35.0, 10.0),
        1_000_000,
        vcc,
        "trk-1",
    ));
    let snapshot = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    let view = test_view((20.0, 10.0), (40.0, 40.0), (1600, 1600));

    assert!(!handle.sync_from_prefs(&prefs)); // defaults are all true
    let list_on = reg_with_handle.assemble(&snapshot, &editor, &view);
    assert!(!extract_labels(&list_on).is_empty());

    prefs
        .set(PREF_LABEL_TRACK_NETS, PrefValue::Bool(false))
        .unwrap();
    assert!(handle.sync_from_prefs(&prefs));
    let list_off = reg_with_handle.assemble(&snapshot, &editor, &view);
    assert!(extract_labels(&list_off).is_empty());
}
