//! T2.497: Copper clearance between all copper object kinds (REQ_RUL_040) and
//! crossing tracks on one layer (REQ_RUL_041).

use std::process::Command;
use std::sync::Arc;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::board::{
    Graphic, GraphicGeom, Shape, Track, TrackGeom, Via, Zone, ZoneConnection,
};
use ticad_model::annot::TextItem;
use ticad_model::*;

const MM: Nm = 1_000_000;
const CLEARANCE: Nm = 200_000; // 0.2 mm

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Track,
    Via,
    Pad,
    ZoneFill,
    PlaneAntiPad,
    CopperText,
    CopperGraphic,
}

const ALL_KINDS: [Kind; 7] = [
    Kind::Track,
    Kind::Via,
    Kind::Pad,
    Kind::ZoneFill,
    Kind::PlaneAntiPad,
    Kind::CopperText,
    Kind::CopperGraphic,
];

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
    b.intern_net("A");
    b.intern_net("B");
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = CLEARANCE;
    rules.min_copper_edge_clearance = 0;
    rules.min_track_width = 50_000;
    rules.min_via_diameter = 100_000;
    rules.min_through_hole = 50_000;
    rules.min_annular_ring = 10_000;
    rules.min_hole_to_hole = 0;
    rules.min_resolved_spokes = 0;
    b
}

/// Adds an object of `kind` on `F.Cu` with `net` positioned so its leftmost/inner copper edge
/// facing `-x` is at `x_edge` (when `side > 0`, facing `-x`; when `side < 0`, its rightmost
/// copper edge facing `+x` is at `x_edge`), centred on `y = 0`.
///
/// For `PlaneAntiPad`, `side > 0` places a plane zone fill on `F.Cu` with a square anti-pad
/// cutout around `(-2 * MM, 0)` whose right-facing cutout edge (the copper boundary at `x_edge`
/// on the left side of the partner) is at `x_edge`... Specifically:
/// - `side < 0`: item occupies `x <= x_edge` (copper edge at `x = x_edge`).
/// - `side > 0`: item occupies `x >= x_edge` (copper edge at `x = x_edge`).
///
/// For `PlaneAntiPad` with `side > 0`, we surround the partner region `x <= 0` with a plane
/// fill whose anti-pad cutout edge is at `x = x_edge` (a keyhole polygon surrounding `[-5mm, x_edge] x [-2mm, 2mm]`
/// inside `[-10mm, 10mm] x [-10mm, 10mm]`), so the cutout edge at `x = x_edge` faces `-x`.
fn add_kind(b: &mut Board, kind: Kind, net: NetId, side: i64, x_edge: Nm, tag: &str) {
    match kind {
        Kind::Track => {
            // 0.2 mm wide horizontal track, half-width 0.1 mm.
            let r = 100_000;
            let (ax, bx) = if side < 0 {
                (x_edge - 4 * MM, x_edge - r)
            } else {
                (x_edge + r, x_edge + 4 * MM)
            };
            b.tracks.push(Track {
                geom: TrackGeom::Segment {
                    a: Point::new(ax, 0),
                    b: Point::new(bx, 0),
                },
                width: 2 * r,
                layer: LayerId::F_CU,
                net,
                locked: false,
                uuid: format!("tr-{tag}"),
            });
        }
        Kind::Via => {
            let r = 300_000;
            let cx = if side < 0 { x_edge - r } else { x_edge + r };
            b.vias.push(Via {
                pos: Point::new(cx, 0),
                size: 2 * r,
                drill: 200_000,
                layers: (LayerId::F_CU, LayerId::B_CU),
                net,
                locked: false,
                unused: Default::default(),
                padstack: Default::default(),
                uuid: format!("via-{tag}"),
                drill_info: Default::default(),
            });
        }
        Kind::Pad => {
            let hw = 400_000;
            let cx = if side < 0 { x_edge - hw } else { x_edge + hw };
            let cx_mm = cx as f64 / 1e6;
            let src = format!(
                r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal))
  (net 0 "")
  (footprint "R" (layer "F.Cu") (at {cx_mm} 0) (uuid "fp-{tag}")
    (pad "1" smd rect (at 0 0) (size 0.8 0.8) (layers "F.Cu") (uuid "pad-{tag}"))))"#
            );
            let tmp = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).unwrap()).unwrap();
            let mut fp = tmp.footprints.into_iter().next().unwrap().clone();
            fp.reference = format!("U{tag}");
            fp.pads[0].net = net;
            b.footprints.push(fp);
        }
        Kind::ZoneFill => {
            let (x0, x1) = if side < 0 {
                (x_edge - 4 * MM, x_edge)
            } else {
                (x_edge, x_edge + 4 * MM)
            };
            let pts = vec![
                Point::new(x0, -2 * MM),
                Point::new(x1, -2 * MM),
                Point::new(x1, 2 * MM),
                Point::new(x0, 2 * MM),
            ];
            b.zones.push(Zone {
                net,
                layers: LayerSet::single(LayerId::F_CU),
                name: format!("zf-{tag}"),
                priority: 0,
                outline: vec![pts.clone()],
                fills: Arc::new(vec![(LayerId::F_CU, pts)]),
                clearance: CLEARANCE,
                min_thickness: 100_000,
                thermal_gap: 200_000,
                thermal_bridge_width: 200_000,
                keepout: None,
                pad_connection: ZoneConnection::Full,
                island_removal: 0,
                min_island_area: 0.0,
                filled: true,
                teardrop: false,
                smoothing: None,
                uuid: format!("zf-{tag}"),
            });
        }
        Kind::PlaneAntiPad => {
            // A plane zone fill with a keyhole anti-pad cutout around the partner side.
            // Outer box [-10mm, 10mm] x [-10mm, 10mm]; cutout on the partner side leaves
            // copper starting at `x_edge` on the `side` half-plane, and far (>5mm) away elsewhere.
            let (cx0, cx1) = if side < 0 {
                (x_edge, 6 * MM)
            } else {
                (-6 * MM, x_edge)
            };
            let outer = vec![
                Point::new(-10 * MM, -10 * MM),
                Point::new(10 * MM, -10 * MM),
                Point::new(10 * MM, 10 * MM),
                Point::new(-10 * MM, 10 * MM),
            ];
            // Keyhole slit from bottom outer edge (x = 0, y = -10mm) up to cutout (x = 0, y = -4mm)
            let fill = vec![
                Point::new(-10 * MM, -10 * MM),
                Point::new(0, -10 * MM),
                Point::new(0, -4 * MM),
                Point::new(cx0, -4 * MM),
                Point::new(cx0, 4 * MM),
                Point::new(cx1, 4 * MM),
                Point::new(cx1, -4 * MM),
                Point::new(0, -4 * MM),
                Point::new(0, -10 * MM),
                Point::new(10 * MM, -10 * MM),
                Point::new(10 * MM, 10 * MM),
                Point::new(-10 * MM, 10 * MM),
            ];
            b.zones.push(Zone {
                net,
                layers: LayerSet::single(LayerId::F_CU),
                name: format!("plane-{tag}"),
                priority: 0,
                outline: vec![outer],
                fills: Arc::new(vec![(LayerId::F_CU, fill)]),
                clearance: CLEARANCE,
                min_thickness: 100_000,
                thermal_gap: 200_000,
                thermal_bridge_width: 200_000,
                keepout: None,
                pad_connection: ZoneConnection::Full,
                island_removal: 0,
                min_island_area: 0.0,
                filled: true,
                teardrop: false,
                smoothing: None,
                uuid: format!("plane-{tag}"),
            });
        }
        Kind::CopperText => {
            // Vertical stroke "I" at x = x_edge +/- half_stroke, height 2mm.
            let half_stroke = 50_000;
            let cx = if side < 0 {
                x_edge - half_stroke
            } else {
                x_edge + half_stroke
            };
            let t = TextItem {
                text: "I".into(),
                at: Point::new(cx, 0),
                layer: LayerId::F_CU,
                size: (MM, MM),
                thickness: 2 * half_stroke,
                uuid: format!("txt-{tag}"),
                ..Default::default()
            };
            b.texts.push(t);
        }
        Kind::CopperGraphic => {
            let hw = 50_000;
            let cx = if side < 0 { x_edge - hw } else { x_edge + hw };
            b.graphics.push(Graphic {
                geom: GraphicGeom::Simple(Shape::Segment {
                    a: Point::new(cx, -MM),
                    b: Point::new(cx, MM),
                }),
                layer: LayerId::F_CU,
                width: 2 * hw,
                filled: false,
                net,
                uuid: format!("gfx-{tag}"),
            });
        }
    }
}

fn run_clearance_check(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions {
        skip_unconnected: true,
        region: None,
        ..Default::default()
    };
    let reg = Registry::default_checks();
    let cpu = reg.run(&Ctx::new(b, &idx, &opts), None);
    if let Some((d, q, _)) = ticad_gpu::compute_device() {
        let bp = ticad_gpu::CapsuleBroadphase::new(d, q);
        let gpu = reg.run(&Ctx::new(b, &idx, &opts).with_gpu(Some(&bp)), None);
        assert_eq!(cpu, gpu, "CPU and GPU DRC results must be identical");
    }
    cpu
}

fn measure_text_x_bounds(b: &Board) -> (Nm, Nm) {
    let idx = CopperIndex::build(b);
    let it = idx
        .items
        .iter()
        .find(|i| matches!(i.item, ticad_geom::ItemRef::Text(_)))
        .expect("text item");
    (it.bbox.min.x, it.bbox.max.x)
}

// req: REQ_RUL_040
#[test]
fn req_rul_040_clearance_flagged_between_each_pair_of_copper_object_kinds() {
    // CopperText has NetId::NONE; two NetId::NONE items are same-net (unconnected) so
    // (CopperText, CopperText) is excluded. Every other pair of the 7 copper object kinds
    // has distinct nets and is tested at just-illegal (gap = 190 um < 200 um) and
    // just-legal (gap = 210 um >= 200 um).
    for (ai, &ka) in ALL_KINDS.iter().enumerate() {
        for &kb in &ALL_KINDS[ai..] {
            if (ka == Kind::CopperText && kb == Kind::CopperText)
                || (ka == Kind::PlaneAntiPad && kb == Kind::PlaneAntiPad)
            {
                continue;
            }
            for (illegal, gap_nm) in [(true, 190_000_i64), (false, 210_000_i64)] {
                let mut b = base_board();
                let net_a = b.intern_net("A");
                let net_b = b.intern_net("B");
                // CopperText always has NetId::NONE; give the partner a real net.
                let (na, nb) = match (ka, kb) {
                    (Kind::CopperText, _) => (NetId::NONE, net_b),
                    (_, Kind::CopperText) => (net_a, NetId::NONE),
                    _ => (net_a, net_b),
                };

                // Place `ka` on the left (edge at x = 0) and `kb` on the right (edge at x = gap_nm).
                // For CopperText, measure its actual rendered glyph bbox so the gap is exact.
                add_kind(&mut b, ka, na, -1, 0, "a");
                if ka == Kind::CopperText {
                    let (_, max_x) = measure_text_x_bounds(&b);
                    add_kind(&mut b, kb, nb, 1, max_x + gap_nm, "b");
                } else {
                    add_kind(&mut b, kb, nb, 1, gap_nm, "b");
                    if kb == Kind::CopperText {
                        let (min_x, _) = measure_text_x_bounds(&b);
                        b.texts[0].at.x += gap_nm - min_x;
                    }
                }

                let viols = run_clearance_check(&b);
                let clearance_count = viols.iter().filter(|v| v.kind == "clearance").count();
                if illegal {
                    assert_eq!(
                        clearance_count, 1,
                        "expected 1 clearance violation for ({ka:?}, {kb:?}) at gap {gap_nm} nm, got {viols:?}"
                    );
                } else {
                    assert_eq!(
                        clearance_count, 0,
                        "expected 0 clearance violations for ({ka:?}, {kb:?}) at gap {gap_nm} nm, got {viols:?}"
                    );
                }
            }
        }
    }
}

// req: REQ_RUL_041
#[test]
fn req_rul_041_crossing_tracks_reported_separately_from_clearance() {
    // 1. Crossing tracks of different nets on F.Cu -> `tracks_crossing` only, no `clearance` or `shorting_items`.
    let mut b = base_board();
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-10 * MM, -10 * MM),
            b: Point::new(10 * MM, 10 * MM),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "00000000-0000-0000-0000-0000000000ff".into(),
    });
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(-5 * MM, 0),
            b: Point::new(5 * MM, 0),
        },
        width: 200_000,
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "00000000-0000-0000-0000-000000000001".into(),
    });
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(0, -5 * MM),
            b: Point::new(0, 5 * MM),
        },
        width: 200_000,
        layer: LayerId::F_CU,
        net: net_b,
        locked: false,
        uuid: "00000000-0000-0000-0000-000000000002".into(),
    });
    let v = run_clearance_check(&b);
    assert_eq!(v.len(), 1, "expected exactly 1 violation, got {v:?}");
    assert_eq!(v[0].kind, "tracks_crossing");
    assert_eq!(v[0].layer, Some(LayerId::F_CU));

    // 2. Crossing tracks on different layers (F.Cu vs B.Cu) -> clean.
    b.tracks[1].layer = LayerId::B_CU;
    assert!(run_clearance_check(&b).is_empty(), "different layers must not flag tracks_crossing");

    // 3. Crossing tracks on the same net -> clean.
    b.tracks[1].layer = LayerId::F_CU;
    b.tracks[1].net = net_a;
    assert!(run_clearance_check(&b).is_empty(), "same net must not flag tracks_crossing");

    // 4. Parallel tracks of different nets: too close (gap 100 um) -> `clearance`, not `tracks_crossing`.
    b.tracks[1].net = net_b;
    b.tracks[1].geom = TrackGeom::Segment {
        a: Point::new(-5 * MM, 300_000),
        b: Point::new(5 * MM, 300_000),
    };
    let v = run_clearance_check(&b);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].kind, "clearance");

    // 5. Parallel tracks of different nets with overlapping copper (gap 0, centrelines 100 um apart)
    // -> `shorting_items`, not `tracks_crossing`.
    b.tracks[1].geom = TrackGeom::Segment {
        a: Point::new(-5 * MM, 100_000),
        b: Point::new(5 * MM, 100_000),
    };
    let v = run_clearance_check(&b);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].kind, "shorting_items");

    // 6. Arc track crossing a segment track of a different net -> `shorting_items` (KiCad only flags
    //    `tracks_crossing` for two straight segments).
    b.tracks[1].geom = TrackGeom::Arc {
        start: Point::new(0, -3 * MM),
        mid: Point::new(2 * MM, 0),
        end: Point::new(0, 3 * MM),
    };
    let v = run_clearance_check(&b);
    assert_eq!(v.len(), 1, "expected arc/segment shorting, got {v:?}");
    assert_eq!(v[0].kind, "shorting_items");
}

#[test]
fn kicad_agrees_on_the_fixtures() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
  (footprint "R" (layer "F.Cu") (at -5 0) (uuid "00000000-0000-0000-0000-000000000011")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000012")))
  (footprint "R" (layer "F.Cu") (at 5 0) (uuid "00000000-0000-0000-0000-000000000013")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000014")))
  (footprint "R" (layer "F.Cu") (at 0 -5) (uuid "00000000-0000-0000-0000-000000000015")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000016")))
  (footprint "R" (layer "F.Cu") (at 0 5) (uuid "00000000-0000-0000-0000-000000000017")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000018")))
  (footprint "R" (layer "F.Cu") (at -6 8) (uuid "00000000-0000-0000-0000-000000000021")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000022")))
  (footprint "R" (layer "F.Cu") (at 6 8.1) (uuid "00000000-0000-0000-0000-000000000023")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000024")))
  (segment (start -5 0) (end 5 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 0 -5) (end 0 5) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000002"))
  (segment (start -6 8) (end 5 8) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000003"))
  (segment (start -5 8.1) (end 6 8.1) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000004"))
  (segment (start -5 12) (end 5 12) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000005"))
  (segment (start -5 12.3) (end 5 12.3) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000006"))
  (footprint "R" (layer "F.Cu") (at -5 -12) (uuid "00000000-0000-0000-0000-000000000031")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000032")))
  (footprint "R" (layer "F.Cu") (at 0 -17) (uuid "00000000-0000-0000-0000-000000000033")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000034")))
  (footprint "R" (layer "F.Cu") (at 0 -7) (uuid "00000000-0000-0000-0000-000000000035")
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000036")))
  (segment (start -5 -12) (end 5 -12) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000007"))
  (arc (start 0 -17) (mid 2 -12) (end 0 -7) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000008"))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad_t2_497_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pcb_path = dir.join("fixture.kicad_pcb");
    let json_path = dir.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let (board, _) = ticad_model::load(&pcb_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let viols = run_clearance_check(&board);
    let mut ours: Vec<(String, Vec<String>)> = viols
        .iter()
        .filter(|v| matches!(v.kind, "tracks_crossing" | "shorting_items" | "clearance"))
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (v.kind.to_owned(), u)
        })
        .collect();
    ours.sort();

    let mut kicad_viols: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| matches!(k.as_str(), "tracks_crossing" | "shorting_items" | "clearance"))
        .collect();
    kicad_viols.sort();
    assert_eq!(kicad_viols, ours, "kicad-cli violations disagree with ticad: {kicad_out}");

    assert_eq!(
        ours,
        vec![
            (
                "clearance".into(),
                vec![
                    "00000000-0000-0000-0000-000000000005".into(),
                    "00000000-0000-0000-0000-000000000006".into(),
                ]
            ),
            (
                "shorting_items".into(),
                vec![
                    "00000000-0000-0000-0000-000000000003".into(),
                    "00000000-0000-0000-0000-000000000004".into(),
                ]
            ),
            (
                "shorting_items".into(),
                vec![
                    "00000000-0000-0000-0000-000000000007".into(),
                    "00000000-0000-0000-0000-000000000008".into(),
                ]
            ),
            (
                "tracks_crossing".into(),
                vec![
                    "00000000-0000-0000-0000-000000000001".into(),
                    "00000000-0000-0000-0000-000000000002".into(),
                ]
            ),
        ]
    );
}

/// Extract `(type, sorted_uuids)` for each object in the `"violations": [...]` array of kicad-cli JSON.
fn parse_kicad_violations(json: &str) -> Vec<(String, Vec<String>)> {
    let key = "\"violations\"";
    let start = json.find(key).expect("missing violations key");
    let rest = &json[start + key.len()..];
    let arr_open = rest.find('[').expect("missing violations array");
    let body = &rest[arr_open + 1..];

    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    let mut depth = 0usize;
    let mut obj_start = None;

    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 {
                    obj_start = Some(i);
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0
                    && let Some(s) = obj_start.take()
                {
                    let obj = &body[s..=i];
                    let kind = extract_json_str_values(obj, "type")
                        .into_iter()
                        .last()
                        .unwrap_or_default();
                    let mut uuids = extract_json_str_values(obj, "uuid");
                    uuids.sort();
                    out.push((kind, uuids));
                }
            }
            b']' if depth == 0 => break,
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_json_str_values(obj: &str, field: &str) -> Vec<String> {
    let pat = format!("\"{field}\"");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(idx) = obj[pos..].find(&pat) {
        let after = &obj[pos + idx + pat.len()..];
        let trimmed = after.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            let v = after_colon.trim_start();
            if let Some(rest) = v.strip_prefix('"')
                && let Some(end) = rest.find('"')
            {
                out.push(rest[..end].to_owned());
            }
        }
        pos += idx + pat.len();
    }
    out
}
