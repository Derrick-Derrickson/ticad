//! T2.519: Dangling tracks and vias, unconnected pins (REQ_RUL_107, REQ_RUL_108, REQ_RUL_109).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Footprint, Track, TrackGeom};
use ticad_model::*;

const MM: Nm = 1_000_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_dangling_drc_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 200_000;
    rules.min_copper_edge_clearance = 0;
    rules.min_hole_clearance = 0;
    rules.min_track_width = 100_000;
    rules.min_via_diameter = 200_000;
    rules.min_through_hole = 100_000;
    rules.min_annular_ring = 10_000;
    rules.min_hole_to_hole = 0;
    rules.min_resolved_spokes = 0;
    b
}

fn parse_fp(sexpr: &str) -> Footprint {
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  {sexpr}
)"#
    );
    let tmp = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).unwrap()).unwrap();
    tmp.footprints.into_iter().next().unwrap().clone()
}

fn run_default(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    Registry::default_checks().run(&Ctx::new(b, &idx, &opts), None)
}

fn add_track(b: &mut Board, net: NetId, layer: LayerId, a: Point, c: Point, uuid: &str) {
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a, b: c },
        width: 250_000,
        layer,
        net,
        uuid: uuid.into(),
        locked: false,
    });
}

fn add_via(b: &mut Board, net: NetId, pos: Point, uuid: &str) {
    let net_name = b.net_name(net).to_owned();
    let x = pos.x as f64 / MM as f64;
    let y = pos.y as f64 / MM as f64;
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "{net_name}")
  (via (at {x} {y}) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "{uuid}"))
)"#
    );
    let tmp = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).unwrap()).unwrap();
    let mut via = tmp.vias.into_iter().next().unwrap().clone();
    via.net = net;
    b.vias.push(via);
}

fn add_filled_zone(b: &mut Board, net: NetId, layer: LayerId, min: Point, max: Point, uuid: &str) {
    let net_name = b.net_name(net).to_owned();
    let lname = layer.name();
    let x0 = min.x as f64 / MM as f64;
    let y0 = min.y as f64 / MM as f64;
    let x1 = max.x as f64 / MM as f64;
    let y1 = max.y as f64 / MM as f64;
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "{net_name}")
  (zone (net 1) (net_name "{net_name}") (layer "{lname}") (uuid "{uuid}")
    (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.2))
    (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))
    (filled_polygon (layer "{lname}") (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))
  )
)"#
    );
    let tmp = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).unwrap()).unwrap();
    let mut zone = tmp.zones.into_iter().next().unwrap().clone();
    zone.net = net;
    b.zones.push(zone);
}

// req: REQ_RUL_107
#[test]
fn req_rul_107_track_with_unconnected_end_flagged_unless_exempt() {
    let mut b = base_board();
    let net_sig = b.intern_net("SIG");
    let net_ant = b.intern_net("ANT");

    // Two pads on SIG at (0, 0) and (20, 0).
    let mut fp = parse_fp(
        r#"(footprint "Test:FP" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "ref-1"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-sig-1"))
    (pad "2" smd rect (at 20 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-sig-2"))
    (pad "3" smd rect (at 0 10) (size 1.6 1.6) (layers "F.Cu") (uuid "p-ant-1"))
  )"#,
    );
    fp.pads[0].net = net_sig;
    fp.pads[1].net = net_sig;
    fp.pads[2].net = net_ant;
    b.footprints.push(fp);

    // 1. Track connecting pad 1 to a fill of its own net -> both ends connected, NOT flagged.
    add_filled_zone(
        &mut b,
        net_sig,
        LayerId::F_CU,
        Point::new(15 * MM, -5 * MM),
        Point::new(25 * MM, 5 * MM),
        "zone-sig",
    );
    add_track(
        &mut b,
        net_sig,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(17 * MM, 0),
        "trk-pad-to-fill",
    );

    // 2. Dangling track on SIG (one end at pad 1, other end free at (0, -5)) -> flagged.
    add_track(
        &mut b,
        net_sig,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(0, -5 * MM),
        "trk-sig-dangling",
    );

    // 3. Wanted stub on ANT (one end at pad 3, other end free at (5, 10)) -> flagged before exemption.
    add_track(
        &mut b,
        net_ant,
        LayerId::F_CU,
        Point::new(0, 10 * MM),
        Point::new(5 * MM, 10 * MM),
        "trk-ant-stub",
    );

    let v = run_default(&b);
    let dangling: BTreeSet<&str> = v
        .iter()
        .filter(|x| x.kind == "track_dangling")
        .flat_map(|x| x.item_uuids.iter().map(String::as_str))
        .collect();
    assert!(
        !dangling.contains("trk-pad-to-fill"),
        "track ending in a fill of its own net must be connected: {dangling:?}"
    );
    assert!(
        dangling.contains("trk-sig-dangling"),
        "unconnected track end must be flagged: {dangling:?}"
    );
    assert!(
        dangling.contains("trk-ant-stub"),
        "unexempt stub must be flagged: {dangling:?}"
    );

    // Exempt ANT stubs via a design rule.
    b.custom_rules = r#"(rule "wanted_stubs" (condition "A.NetName == 'ANT'") (constraint track_dangling) (severity ignore))"#.to_owned();
    let v_exempt = run_default(&b);
    let dangling_exempt: BTreeSet<&str> = v_exempt
        .iter()
        .filter(|x| x.kind == "track_dangling")
        .flat_map(|x| x.item_uuids.iter().map(String::as_str))
        .collect();
    assert!(
        !dangling_exempt.contains("trk-ant-stub"),
        "exempted stub must not be flagged: {dangling_exempt:?}"
    );
    assert!(
        dangling_exempt.contains("trk-sig-dangling"),
        "non-exempt track must still be flagged: {dangling_exempt:?}"
    );
}

// req: REQ_RUL_108
#[test]
fn req_rul_108_via_on_fewer_than_two_layers_flagged_unless_exempt() {
    let mut b = base_board();
    let net_sig = b.intern_net("SIG");
    let net_gnd = b.intern_net("GND");

    let mut fp = parse_fp(
        r#"(footprint "Test:FP" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "ref-1"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-sig-1"))
    (pad "2" smd rect (at 20 0) (size 1.6 1.6) (layers "B.Cu") (uuid "p-sig-2"))
  )"#,
    );
    fp.pads[0].net = net_sig;
    fp.pads[1].net = net_sig;
    b.footprints.push(fp);

    // 1. Properly connected via on SIG (F.Cu track + B.Cu track) -> NOT flagged.
    add_via(&mut b, net_sig, Point::new(10 * MM, 0), "via-good");
    add_track(&mut b, net_sig, LayerId::F_CU, Point::new(0, 0), Point::new(10 * MM, 0), "trk-f");
    add_track(&mut b, net_sig, LayerId::B_CU, Point::new(10 * MM, 0), Point::new(20 * MM, 0), "trk-b");

    // 2. Dangling via on SIG connected on only 1 layer (two tracks on F.Cu, nothing on B.Cu) -> flagged.
    add_via(&mut b, net_sig, Point::new(5 * MM, 0), "via-1layer");

    // 3. Stitching via on GND connected to nothing (or 1 fill) -> flagged unless exempt.
    add_via(&mut b, net_gnd, Point::new(10 * MM, 20 * MM), "via-stitch");

    let v = run_default(&b);
    let dangling: BTreeSet<&str> = v
        .iter()
        .filter(|x| x.kind == "via_dangling")
        .flat_map(|x| x.item_uuids.iter().map(String::as_str))
        .collect();
    assert!(!dangling.contains("via-good"), "via connected on 2 layers must not be flagged: {dangling:?}");
    assert!(dangling.contains("via-1layer"), "via connected on only 1 layer must be flagged: {dangling:?}");
    assert!(dangling.contains("via-stitch"), "unexempt stitching via must be flagged: {dangling:?}");

    // Exempt GND stitching vias via a design rule.
    b.custom_rules = r#"(rule "stitching_vias" (condition "A.NetName == 'GND'") (constraint via_dangling) (severity ignore))"#.to_owned();
    let v_exempt = run_default(&b);
    let dangling_exempt: BTreeSet<&str> = v_exempt
        .iter()
        .filter(|x| x.kind == "via_dangling")
        .flat_map(|x| x.item_uuids.iter().map(String::as_str))
        .collect();
    assert!(
        !dangling_exempt.contains("via-stitch"),
        "exempted stitching via must not be flagged: {dangling_exempt:?}"
    );
    assert!(
        dangling_exempt.contains("via-1layer"),
        "non-exempt 1-layer via must still be flagged: {dangling_exempt:?}"
    );
}

// req: REQ_RUL_109
#[test]
fn req_rul_109_netted_pad_without_connection_flagged() {
    let mut b = base_board();
    let net_a = b.intern_net("SIG_A");
    let net_single = b.intern_net("SINGLE_PAD");

    // SIG_A has 3 pads: pads 1 & 2 connected by track, pad 3 unconnected.
    // SINGLE_PAD has 1 pad: single-pad net is NOT an unconnected pin.
    // Pad 5 has no net (NetId::NONE): NOT an unconnected pin.
    let mut fp = parse_fp(
        r#"(footprint "Test:FP" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "ref-1"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-a1"))
    (pad "2" smd rect (at 10 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-a2"))
    (pad "3" smd rect (at 20 0) (size 1.6 1.6) (layers "F.Cu") (uuid "p-a3-unconn"))
    (pad "4" smd rect (at 0 10) (size 1.6 1.6) (layers "F.Cu") (uuid "p-single"))
    (pad "5" smd rect (at 10 10) (size 1.6 1.6) (layers "F.Cu") (uuid "p-nonet"))
  )"#,
    );
    fp.pads[0].net = net_a;
    fp.pads[1].net = net_a;
    fp.pads[2].net = net_a;
    fp.pads[3].net = net_single;
    // fp.pads[4].net remains NetId::NONE.
    b.footprints.push(fp);

    add_track(&mut b, net_a, LayerId::F_CU, Point::new(0, 0), Point::new(10 * MM, 0), "trk-a12");

    let v = run_default(&b);
    let unconn_pins: BTreeSet<&str> = v
        .iter()
        .filter(|x| x.kind == "unconnected_pin")
        .flat_map(|x| x.item_uuids.iter().map(String::as_str))
        .collect();
    assert_eq!(
        unconn_pins,
        BTreeSet::from(["p-a3-unconn"]),
        "only netted pad on multi-pad net without connection should be flagged"
    );
    let pin_v = v.iter().find(|x| x.kind == "unconnected_pin").unwrap();
    assert_eq!(pin_v.items, vec![ItemRef::Pad { fp: 0, pad: 2 }]);
}

fn enclosing_object_bounds(json_str: &str, needle_pos: usize) -> Option<(usize, usize)> {
    let bytes = json_str.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut i = needle_pos;
    let mut start = None;
    while i > 0 {
        i -= 1;
        if bytes[i] == b'"' {
            let mut bs = 0usize;
            let mut k = i;
            while k > 0 && bytes[k - 1] == b'\\' {
                bs += 1;
                k -= 1;
            }
            if bs.is_multiple_of(2) {
                in_str = !in_str;
            }
            continue;
        }
        if in_str {
            continue;
        }
        match bytes[i] {
            b'}' => depth += 1,
            b'{' => {
                if depth == 0 {
                    start = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let start = start?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut j = needle_pos;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut bs = 0usize;
            let mut k = j;
            while k > 0 && bytes[k - 1] == b'\\' {
                bs += 1;
                k -= 1;
            }
            if bs.is_multiple_of(2) {
                in_str = !in_str;
            }
        } else if !in_str {
            match bytes[j] {
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 {
                        return Some((start, j + 1));
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        j += 1;
    }
    None
}

fn parse_kicad_uuids(json_str: &str, vtype: &str) -> BTreeSet<String> {
    let mut uuids = BTreeSet::new();
    let needle = format!("\"type\": \"{vtype}\"");
    let mut pos = 0;
    while let Some(idx) = json_str[pos..].find(&needle) {
        let abs = pos + idx;
        let (obj_start, obj_end) =
            enclosing_object_bounds(json_str, abs).unwrap_or((0, abs + needle.len()));
        let block = &json_str[obj_start..obj_end];
        let mut p = 0;
        while let Some(u) = block[p..].find("\"uuid\": \"") {
            let s = p + u + 9;
            if let Some(e) = block[s..].find('"') {
                uuids.insert(block[s..s + e].to_owned());
                p = s + e + 1;
            } else {
                break;
            }
        }
        pos = abs + needle.len();
    }
    uuids
}

#[test]
fn kicad_agrees_on_the_fixtures() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        eprintln!("kicad-cli not installed; skipping kicad_agrees_on_the_fixtures");
        return;
    }

    let tmp = TempDir::new("kicad");
    let pcb_path = tmp.path().join("dangling.kicad_pcb");
    let out_path = tmp.path().join("drc.json");

    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "SIG") (net 2 "GND")
  (gr_rect (start -5 -5) (end 45 35) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-4000-8000-000000000001"))
  (footprint "Test:FP" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-4000-8000-000000000002")
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "00000000-0000-4000-8000-000000000003"))
    (pad "1" smd rect (at 0 0) (size 1.6 1.6) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-4000-8000-000000000011"))
    (pad "2" smd rect (at 20 0) (size 1.6 1.6) (layers "B.Cu") (net 1 "SIG") (uuid "00000000-0000-4000-8000-000000000012"))
    (pad "3" smd rect (at 30 0) (size 1.6 1.6) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-4000-8000-000000000013"))
  )
  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-4000-8000-000000000021"))
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-4000-8000-000000000031"))
  (segment (start 10 0) (end 20 0) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-4000-8000-000000000032"))
  (segment (start 0 0) (end 0 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-4000-8000-000000000033"))
  (via (at 5 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-4000-8000-000000000022"))
  (zone (net 2) (net_name "GND") (layer "F.Cu") (uuid "00000000-0000-4000-8000-000000000041")
    (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.2))
    (polygon (pts (xy 15 15) (xy 25 15) (xy 25 25) (xy 15 25)))
    (filled_polygon (layer "F.Cu") (pts (xy 15 15) (xy 25 15) (xy 25 25) (xy 15 25)))
  )
  (zone (net 2) (net_name "GND") (layer "B.Cu") (uuid "00000000-0000-4000-8000-000000000042")
    (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.2))
    (polygon (pts (xy 15 15) (xy 25 15) (xy 25 25) (xy 15 25)))
    (filled_polygon (layer "B.Cu") (pts (xy 15 15) (xy 25 15) (xy 25 25) (xy 15 25)))
  )
  (via (at 20 20) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "00000000-0000-4000-8000-000000000023"))
  (segment (start 20 20) (end 23 20) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-4000-8000-000000000034"))
  (segment (start 0 25) (end 10 25) (width 0.25) (layer "F.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000035"))
  (segment (start 10 25) (end 20 25) (width 0.25) (layer "F.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000036"))
  (segment (start 20 25) (end 20 30) (width 0.25) (layer "B.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000037"))
  (via (at 20 25) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000024"))
  (via (at 30 25) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000025"))
  (via (at 35 25) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000026"))
  (segment (start 35 25) (end 40 25) (width 0.25) (layer "F.Cu") (net 0) (uuid "00000000-0000-4000-8000-000000000038"))
)"#;
    std::fs::write(&pcb_path, pcb).unwrap();

    let status = Command::new("kicad-cli")
        .args([
            "pcb",
            "drc",
            "--format",
            "json",
            "--output",
            out_path.to_str().unwrap(),
            pcb_path.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");

    let kjson = std::fs::read_to_string(&out_path).unwrap();
    let k_trk = parse_kicad_uuids(&kjson, "track_dangling");
    let k_via = parse_kicad_uuids(&kjson, "via_dangling");

    let (b, _) = ticad_model::load(&pcb_path).unwrap();
    let v = run_default(&b);
    let t_trk: BTreeSet<String> = v
        .iter()
        .filter(|x| x.kind == "track_dangling")
        .flat_map(|x| x.item_uuids.iter().cloned())
        .collect();
    let t_via: BTreeSet<String> = v
        .iter()
        .filter(|x| x.kind == "via_dangling")
        .flat_map(|x| x.item_uuids.iter().cloned())
        .collect();

    assert_eq!(t_trk, k_trk, "track_dangling mismatch with KiCad");
    assert_eq!(t_via, k_via, "via_dangling mismatch with KiCad");
}

#[test]
fn skip_unconnected_disables_dangling_checks() {
    let mut b = base_board();
    let net_sig = b.intern_net("SIG");
    add_track(
        &mut b,
        net_sig,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        "trk-dangling",
    );
    add_via(&mut b, net_sig, Point::new(10 * MM, 10 * MM), "via-dangling");

    let idx = CopperIndex::build(&b);
    let opts = DrcOptions {
        region: None,
        skip_unconnected: true,
        ..Default::default()
    };
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &opts), None);
    assert!(
        v.iter().all(|x| !matches!(
            x.kind,
            "track_dangling" | "via_dangling" | "unconnected_pin"
        )),
        "skip_unconnected must disable all dangling/unconnected checks, got: {v:?}"
    );
}
