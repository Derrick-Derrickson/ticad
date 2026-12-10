//! Acceptance tests for T2.566 slot output mode and NC route file
//! (REQ_OUT_023, REQ_OUT_024, ARCH_OUT_003).

use std::sync::Arc;
use ticad_fab::drill::excellon::{render_excellon, ExcellonSettings, SlotMode};
use ticad_fab::drill::route::{render_nc_route, NcRouteGenerator, NcRouteSettings, ToolCompensation};
use ticad_fab::drill::ExcellonGenerator;
use ticad_fab::framework::{Generator, OutputSink, Registry, Settings, Snapshot};
use ticad_geom::prim::P;
use ticad_model::board::{
    Board, Drill, DrillInfo, Footprint, Graphic, GraphicGeom, Pad, PadKind, PadShape, Shape,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;

fn slot_test_board() -> Board {
    let mut b = Board::new();
    let round_pad = Pad {
        mask_paste: Default::default(),
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos: Point::new(10_000_000, 10_000_000),
        angle: 0.0,
        size: (1_600_000, 1_600_000),
        drill: Some(Drill {
            size: (800_000, 800_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        layers: LayerSet::all_copper(),
        net: Default::default(),
        clearance: None,
        mask_margin: None,
        unused: Default::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        fab_property: Default::default(),
        uuid: "pad-round".into(),
    };
    let oval_slot_pad = Pad {
        number: "2".into(),
        shape: PadShape::Oval,
        pos: Point::new(20_000_000, 15_000_000),
        size: (3_000_000, 1_400_000),
        drill: Some(Drill {
            size: (2_500_000, 900_000),
            offset: Point::new(0, 0),
            info: DrillInfo::default(),
        }),
        uuid: "pad-slot".into(),
        ..round_pad.clone()
    };
    b.footprints.push(Footprint {
        lib_id: "Test:SlotFP".into(),
        reference: "J1".into(),
        value: "CONN".into(),
        layer: LayerId::F_CU,
        pos: Point::new(0, 0),
        angle: 0.0,
        locked: false,
        pads: vec![round_pad, oval_slot_pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: "fp-slot".into(),
    });
    b
}

fn outline_graphic(geom: GraphicGeom, uuid: &str) -> Graphic {
    Graphic {
        geom,
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: Default::default(),
        uuid: uuid.into(),
    }
}

/// Board with a rounded-corner rectangle (lines + arcs) and an internal circular cutout.
fn board_with_arcs_and_cutout() -> Board {
    let mut b = Board::new();
    // 40 mm x 30 mm board with 5 mm corner radius on (0,0)-(40,30) in mm.
    // Top-right corner has an arc; others are straight lines for a mixed line+arc contour.
    // Specifically: (0,0) -> (35,0) -> arc to (40,5) -> (40,30) -> (0,30) -> (0,0)
    let r = 5_000_000i64;
    let w = 40_000_000i64;
    let h = 30_000_000i64;
    // Midpoint on arc centered at (35, 5) with radius 5: (35 + 5*cos(-pi/4), 5 + 5*sin(-pi/4))
    let k = (5_000_000.0 * std::f64::consts::FRAC_1_SQRT_2).round() as i64;
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(0, 0),
            b: Point::new(w - r, 0),
        }),
        "seg-top",
    ));
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Arc {
            start: Point::new(w - r, 0),
            mid: Point::new(w - r + k, r - k),
            end: Point::new(w, r),
        }),
        "arc-tr",
    ));
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(w, r),
            b: Point::new(w, h),
        }),
        "seg-right",
    ));
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(w, h),
            b: Point::new(0, h),
        }),
        "seg-bot",
    ));
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(0, h),
            b: Point::new(0, 0),
        }),
        "seg-left",
    ));
    // Internal circular cutout of radius 4 mm at (15, 15).
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Circle {
            center: Point::new(15_000_000, 15_000_000),
            radius: 4_000_000,
        }),
        "cutout-circle",
    ));
    b
}

#[derive(Debug, Clone)]
enum RouteMove {
    Rapid(P),
    Plunge,
    Retract,
    Line(P),
    Arc { cw: bool, end: P, i: f64, j: f64 },
}

fn parse_nc_route(text: &str) -> Vec<RouteMove> {
    let mut moves = Vec::new();
    let mut in_body = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line == "%" {
            in_body = true;
            continue;
        }
        if !in_body {
            continue;
        }
        if line == "M15" {
            moves.push(RouteMove::Plunge);
            continue;
        }
        if line == "M16" {
            moves.push(RouteMove::Retract);
            continue;
        }
        if let Some(rest) = line.strip_prefix("G00") {
            let (x, y) = parse_xy(rest);
            moves.push(RouteMove::Rapid(P::new(x, y)));
        } else if let Some(rest) = line.strip_prefix("G01") {
            let (x, y) = parse_xy(rest);
            moves.push(RouteMove::Line(P::new(x, y)));
        } else if let Some(rest) = line.strip_prefix("G02") {
            let (end, i, j) = parse_xyij(rest);
            moves.push(RouteMove::Arc { cw: true, end, i, j });
        } else if let Some(rest) = line.strip_prefix("G03") {
            let (end, i, j) = parse_xyij(rest);
            moves.push(RouteMove::Arc { cw: false, end, i, j });
        }
    }
    moves
}

fn parse_coord_val(s: &str, key: char) -> Option<f64> {
    let idx = s.find(key)?;
    let tail = &s[idx + 1..];
    let end = tail
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(tail.len());
    tail[..end].parse::<f64>().ok()
}

fn parse_xy(s: &str) -> (f64, f64) {
    (
        parse_coord_val(s, 'X').expect("X coordinate"),
        parse_coord_val(s, 'Y').expect("Y coordinate"),
    )
}

fn parse_xyij(s: &str) -> (P, f64, f64) {
    let (x, y) = parse_xy(s);
    let i = parse_coord_val(s, 'I').expect("I offset");
    let j = parse_coord_val(s, 'J').expect("J offset");
    (P::new(x, y), i, j)
}

/// Extract routed contours (in mm, Y-up output coords) from parsed moves.
fn extract_contours(moves: &[RouteMove]) -> Vec<Vec<P>> {
    let mut contours = Vec::new();
    let mut cur_pos = P::new(0.0, 0.0);
    let mut cur_loop: Option<Vec<P>> = None;

    for m in moves {
        match *m {
            RouteMove::Rapid(p) => {
                cur_pos = p;
            }
            RouteMove::Plunge => {
                cur_loop = Some(vec![cur_pos]);
            }
            RouteMove::Retract => {
                if let Some(lp) = cur_loop.take() {
                    contours.push(lp);
                }
            }
            RouteMove::Line(p) => {
                if let Some(lp) = &mut cur_loop {
                    lp.push(p);
                }
                cur_pos = p;
            }
            RouteMove::Arc { cw, end, i, j } => {
                let center = P::new(cur_pos.x + i, cur_pos.y + j);
                let r = (cur_pos.x - center.x).hypot(cur_pos.y - center.y);
                let a0 = (cur_pos.y - center.y).atan2(cur_pos.x - center.x);
                let a1 = (end.y - center.y).atan2(end.x - center.x);
                let tau = std::f64::consts::TAU;
                let sweep = if cw {
                    let mut d = (a1 - a0).rem_euclid(tau);
                    if d > 0.0 {
                        d -= tau;
                    }
                    if d.abs() < 1e-9 {
                        -tau
                    } else {
                        d
                    }
                } else {
                    let mut d = (a1 - a0).rem_euclid(tau);
                    if d < 1e-9 {
                        d = tau;
                    }
                    d
                };
                if let Some(lp) = &mut cur_loop {
                    let steps = 32;
                    for s in 1..=steps {
                        let a = a0 + sweep * (s as f64 / steps as f64);
                        lp.push(P::new(center.x + r * a.cos(), center.y + r * a.sin()));
                    }
                }
                cur_pos = end;
            }
        }
    }
    contours
}

// req: REQ_OUT_023
#[test]
fn req_out_023_oval_holes_as_routed_paths_or_g85_slots() {
    let b = slot_test_board();

    // 1. Default / explicit G85 mode writes G85 drilled slots.
    let g85_settings = ExcellonSettings {
        slot_mode: SlotMode::DrilledG85,
        ..ExcellonSettings::default()
    };
    let g85_text = render_excellon(&b, Some(true), Point::ZERO, &g85_settings).unwrap();
    assert!(
        g85_text.contains("X19.2Y-15G85X20.8Y-15"),
        "expected G85 slot line in:\n{g85_text}"
    );
    assert!(
        !g85_text.contains("M15") && !g85_text.contains("M16"),
        "G85 mode must not emit M15/M16 route commands:\n{g85_text}"
    );

    // 2. Routed mode writes G00, M15, G01, M16 for slots, and keeps round holes in drill mode (G05).
    let routed_settings = ExcellonSettings {
        slot_mode: SlotMode::Routed,
        ..ExcellonSettings::default()
    };
    let routed_text = render_excellon(&b, Some(true), Point::ZERO, &routed_settings).unwrap();
    assert!(
        !routed_text.contains("G85"),
        "routed slot mode must not emit G85:\n{routed_text}"
    );
    assert!(
        routed_text.contains("G00X19.2Y-15\nM15\nG01X20.8Y-15\nM16\n"),
        "expected G00/M15/G01/M16 routed slot path in:\n{routed_text}"
    );
    assert!(
        routed_text.contains("X10Y-10\n"),
        "round hole must still be emitted as a drill hit:\n{routed_text}"
    );

    // 3. Generator schema + settings integration (`slot_mode = "route"`).
    let snap = Snapshot::new(Arc::new(b), "slot_board");
    let mut settings = Settings::new();
    settings.set("plated", toml::Value::Boolean(true));
    settings.set("slot_mode", toml::Value::String("route".into()));
    ExcellonGenerator.settings().validate(&settings).unwrap();
    let mut sink = OutputSink::new();
    ExcellonGenerator.generate(&snap, &settings, &mut sink).unwrap();
    let files = sink.into_files();
    assert_eq!(files.len(), 1);
    let out = std::str::from_utf8(&files[0].bytes).unwrap();
    assert_eq!(out, routed_text);
}

// req: REQ_OUT_024
#[test]
fn req_out_024_outline_and_cutouts_exported_as_nc_route_file() {
    let b = board_with_arcs_and_cutout();
    let snap = Snapshot::new(Arc::new(b.clone()), "board_arc");

    // Registered in default registry.
    let reg = Registry::with_defaults();
    assert!(reg.get("nc_route").is_some(), "nc_route must be registered");

    let mut settings = Settings::new();
    settings.set("tool_diameter", toml::Value::Float(1.5));
    settings.set("compensation", toml::Value::String("none".into()));
    NcRouteGenerator.settings().validate(&settings).unwrap();
    let mut sink = OutputSink::new();
    NcRouteGenerator.generate(&snap, &settings, &mut sink).unwrap();
    let files = sink.into_files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "board_arc.rou");

    let text = std::str::from_utf8(&files[0].bytes).unwrap();
    assert!(text.contains("T1C1.5\n"), "expected tool diameter T1C1.5 in:\n{text}");
    assert!(
        text.contains("G02") || text.contains("G03"),
        "expected G02/G03 arc commands in:\n{text}"
    );

    let moves = parse_nc_route(text);
    let contours = extract_contours(&moves);
    assert_eq!(contours.len(), 2, "expected 1 outer contour + 1 internal cutout");

    // Check read-back points match the expected outline and circular cutout within 0.01 mm.
    // Outer contour bbox in Y-up mm: x in [0, 40], y in [-30, 0].
    let outer = contours
        .iter()
        .max_by(|a, b| {
            let aw = a.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max)
                - a.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let bw = b.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max)
                - b.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            aw.total_cmp(&bw)
        })
        .unwrap();
    let min_x = outer.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let max_x = outer.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let min_y = outer.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let max_y = outer.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    assert!((min_x - 0.0).abs() < 0.01, "min_x={min_x}");
    assert!((max_x - 40.0).abs() < 0.01, "max_x={max_x}");
    assert!((min_y - (-30.0)).abs() < 0.01, "min_y={min_y}");
    assert!((max_y - 0.0).abs() < 0.01, "max_y={max_y}");

    // Verify arc points on top-right corner lie on circle center (35, -5), r = 5.
    let arc_pts: Vec<P> = outer
        .iter()
        .copied()
        .filter(|p| p.x > 35.01 && p.y > -4.99)
        .collect();
    assert!(!arc_pts.is_empty(), "expected points along top-right arc");
    for p in arc_pts {
        let d = (p.x - 35.0).hypot(p.y - (-5.0));
        assert!((d - 5.0).abs() < 0.01, "arc radius mismatch: {d} at {p:?}");
    }

    // Verify cutout circle points lie on center (15, -15), r = 4.
    let cutout = contours.iter().find(|c| !std::ptr::eq(*c, outer)).unwrap();
    for p in cutout {
        let d = (p.x - 15.0).hypot(p.y - (-15.0));
        assert!((d - 4.0).abs() < 0.01, "cutout radius mismatch: {d} at {p:?}");
    }
}

#[test]
fn nc_route_tool_compensation_and_multiple_bodies() {
    let mut b = Board::new();
    // Body 1: 20x20 mm rect at (0,0)..(20,20) with 6x6 mm rect cutout at (7,7)..(13,13)
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Rect {
            a: Point::new(0, 0),
            b: Point::new(20_000_000, 20_000_000),
        }),
        "body1-outer",
    ));
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Rect {
            a: Point::new(7_000_000, 7_000_000),
            b: Point::new(13_000_000, 13_000_000),
        }),
        "body1-cutout",
    ));
    // Body 2: 10x10 mm rect at (50,0)..(60,10)
    b.graphics.push(outline_graphic(
        GraphicGeom::Simple(Shape::Rect {
            a: Point::new(50_000_000, 0),
            b: Point::new(60_000_000, 10_000_000),
        }),
        "body2-outer",
    ));

    // Path on outline (compensation = none) -> 3 contours matching exact coordinates.
    let none_settings = NcRouteSettings {
        tool_diameter_nm: 2_000_000,
        compensation: ToolCompensation::None,
        ..NcRouteSettings::default()
    };
    let none_text = render_nc_route(&b, Point::ZERO, &none_settings).unwrap();
    assert!(none_text.contains("Tool compensation: none"));
    let none_contours = extract_contours(&parse_nc_route(&none_text));
    assert_eq!(none_contours.len(), 3, "expected 2 outer bodies + 1 cutout");

    // Outside compensation with 2.0 mm tool (radius = 1.0 mm):
    // Body 1 outer: [-1, 21] x [-21, 1]
    // Body 1 cutout: [8, 12] x [-12, -8]
    // Body 2 outer: [49, 61] x [-11, 1]
    let out_settings = NcRouteSettings {
        tool_diameter_nm: 2_000_000,
        compensation: ToolCompensation::Outside,
        ..NcRouteSettings::default()
    };
    let out_text = render_nc_route(&b, Point::ZERO, &out_settings).unwrap();
    assert!(out_text.contains("Tool compensation: outside"));
    let out_contours = extract_contours(&parse_nc_route(&out_text));
    assert_eq!(out_contours.len(), 3, "expected 2 outer bodies + 1 cutout");

    let bbox = |pts: &[P]| {
        (
            pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
            pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max),
            pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min),
            pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let bboxes: Vec<(f64, f64, f64, f64)> = out_contours.iter().map(|c| bbox(c)).collect();
    assert!(
        bboxes.iter().any(|&(x0, x1, y0, y1)| (x0 + 1.0).abs() < 0.02
            && (x1 - 21.0).abs() < 0.02
            && (y0 + 21.0).abs() < 0.02
            && (y1 - 1.0).abs() < 0.02),
        "missing offset body 1 outer in {bboxes:?}"
    );
    assert!(
        bboxes.iter().any(|&(x0, x1, y0, y1)| (x0 - 8.0).abs() < 0.02
            && (x1 - 12.0).abs() < 0.02
            && (y0 + 12.0).abs() < 0.02
            && (y1 + 8.0).abs() < 0.02),
        "missing offset body 1 cutout in {bboxes:?}"
    );
    assert!(
        bboxes.iter().any(|&(x0, x1, y0, y1)| (x0 - 49.0).abs() < 0.02
            && (x1 - 61.0).abs() < 0.02
            && (y0 + 11.0).abs() < 0.02
            && (y1 - 1.0).abs() < 0.02),
        "missing offset body 2 outer in {bboxes:?}"
    );
}
