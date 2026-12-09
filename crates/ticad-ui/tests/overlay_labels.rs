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
    let mut editor = EditorState::new();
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

    // Text remains readable (upright, centered) in a flipped view.
    editor.view.mirrored = true;
    list.clear();
    both.build(&snapshot, &editor, &view, &mut list);
    assert!(extract_labels(&list).iter().any(|l| l.2 == "1"));

    let mut img = blank_image(1200, 1200, [20, 20, 24]);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    ticad_render::overlay::draw_overlays(&mut img, &view, &list, &palette);
    assert!(img.rgba.as_chunks::<4>().0.iter().any(|&p| p != [20, 20, 24, 255]));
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
