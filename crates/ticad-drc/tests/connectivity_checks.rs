//! T2.518: Connectivity DRC checks — unrouted connections, shorts, and net ties
//! (REQ_RUL_103, REQ_RUL_105, REQ_RUL_106).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{describe, DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{
    Footprint, Graphic, GraphicGeom, Shape, Track, TrackGeom, Via,
};
use ticad_model::*;

const MM: Nm = 1_000_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_conn_drc_{tag}_{}_{}",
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

// req: REQ_RUL_103
#[test]
fn req_rul_103_each_unrouted_connection_reported_with_endpoints_and_total_count() {
    let mut b = base_board();
    let net_a = b.intern_net("SIG_A");
    let net_b = b.intern_net("SIG_B");

    // 3 pads on SIG_A (2 unrouted edges) + 2 pads on SIG_B (1 unrouted edge) = 3 total.
    let mut fp = parse_fp(
        r#"(footprint "Test:FP" (layer "F.Cu") (at 0 0) (uuid "fp-u1")
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "ref-u1"))
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "u1-p1"))
    (pad "2" thru_hole circle (at 5 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "u1-p2"))
    (pad "3" thru_hole circle (at 10 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "u1-p3"))
    (pad "4" thru_hole circle (at 0 5) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "u1-p4"))
    (pad "5" thru_hole circle (at 5 5) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "u1-p5"))
  )"#,
    );
    fp.pads[0].net = net_a;
    fp.pads[1].net = net_a;
    fp.pads[2].net = net_a;
    fp.pads[3].net = net_b;
    fp.pads[4].net = net_b;
    b.footprints.push(fp);

    let expected_edges = ticad_conn::ratsnest(&b);
    assert_eq!(expected_edges.len(), 3);

    let v = run_default(&b);
    let unconn: Vec<&Violation> = v.iter().filter(|x| x.kind == "unconnected_items").collect();
    assert_eq!(unconn.len(), expected_edges.len(), "total must equal unrouted");

    for edge in &expected_edges {
        assert!(
            unconn.iter().any(|u| {
                u.items == vec![edge.a_item, edge.b_item]
                    && u.pos == edge.a
                    && u.actual == Some(edge.length as Nm)
            }),
            "missing ratsnest edge {edge:?} in {unconn:?}"
        );
    }

    // Route one connection on SIG_A: total unrouted drops from 3 to 2.
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(0, 0),
            b: Point::new(5 * MM, 0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_a,
        uuid: "trk-1".into(),
        locked: false,
    });

    let expected_after = ticad_conn::ratsnest(&b);
    assert_eq!(expected_after.len(), 2);

    let v_after = run_default(&b);
    let unconn_after: Vec<&Violation> = v_after
        .iter()
        .filter(|x| x.kind == "unconnected_items")
        .collect();
    assert_eq!(unconn_after.len(), expected_after.len());

    // skip_unconnected omits unconnected_items.
    let idx = CopperIndex::build(&b);
    let skipped = ticad_drc::run(
        &b,
        &idx,
        &DrcOptions {
            skip_unconnected: true,
            ..Default::default()
        },
    );
    assert_eq!(
        skipped.iter().filter(|x| x.kind == "unconnected_items").count(),
        0
    );
}

// req: REQ_RUL_105
#[test]
fn req_rul_105_short_identifies_both_nets_and_shorting_object() {
    let mut b = base_board();
    let vcc = b.intern_net("VCC");
    let gnd = b.intern_net("GND");

    // Overlapping parallel tracks on F.Cu (250 um wide, centrelines 100 um apart -> short).
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(0, 0),
            b: Point::new(5 * MM, 0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: vcc,
        uuid: "trk-vcc".into(),
        locked: false,
    });
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(0, 100_000),
            b: Point::new(5 * MM, 100_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: gnd,
        uuid: "trk-gnd".into(),
        locked: false,
    });

    // Multi-layer overlapping vias on both F.Cu and B.Cu: must be reported ONCE.
    b.vias.push(Via {
        pos: Point::new(20 * MM, 0),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: vcc,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
        uuid: "via-vcc".into(),
        locked: false,
    });
    b.vias.push(Via {
        pos: Point::new(20 * MM + 200_000, 0),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: gnd,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
        uuid: "via-gnd".into(),
        locked: false,
    });

    let v = run_default(&b);
    let shorts: Vec<&Violation> = v.iter().filter(|x| x.kind == "shorting_items").collect();
    assert_eq!(shorts.len(), 2, "expected 1 track short + 1 via short, got {shorts:?}");

    let trk_short = shorts
        .iter()
        .find(|s| s.items.contains(&ItemRef::Track(0)) && s.items.contains(&ItemRef::Track(1)))
        .expect("track short missing");
    let trk_desc = format!(
        "{} | {} | {}",
        trk_short.describe(),
        describe(&b, trk_short.items[0]),
        describe(&b, trk_short.items[1])
    );
    assert!(trk_desc.contains("VCC") && trk_desc.contains("GND"), "nets missing: {trk_desc}");
    assert!(trk_desc.contains("track"), "object missing: {trk_desc}");

    let via_short = shorts
        .iter()
        .find(|s| s.items.contains(&ItemRef::Via(0)) && s.items.contains(&ItemRef::Via(1)))
        .expect("via short missing");
    let via_desc = format!(
        "{} | {} | {}",
        via_short.describe(),
        describe(&b, via_short.items[0]),
        describe(&b, via_short.items[1])
    );
    assert!(via_desc.contains("VCC") && via_desc.contains("GND"), "nets missing: {via_desc}");
    assert!(via_desc.contains("via"), "object missing: {via_desc}");
}

// req: REQ_RUL_106
#[test]
fn req_rul_106_net_tie_pads_and_copper_exempt_from_short_check() {
    let mut b = base_board();
    let agnd = b.intern_net("AGND");
    let dgnd = b.intern_net("DGND");
    let vcc = b.intern_net("VCC");

    let mut fp = parse_fp(
        r#"(footprint "Test:NT" (layer "F.Cu") (at 0 0) (uuid "fp-nt1")
    (property "Reference" "NT1" (at 0 0) (layer "F.SilkS") (uuid "ref-nt1"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "nt-p1"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (uuid "nt-p2"))
    (pad "3" smd rect (at 0 5) (size 1 1) (layers "F.Cu") (uuid "nt-p3"))
  )"#,
    );
    fp.pads[0].net = agnd;
    fp.pads[1].net = dgnd;
    fp.pads[2].net = vcc;
    // Copper graphic bridging pads 1 (AGND) and 2 (DGND).
    let bridge_12_idx = fp.graphics.len() as u32;
    fp.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(0, 0),
            b: Point::new(2 * MM, 0),
        }),
        layer: LayerId::F_CU,
        width: 300_000,
        filled: false,
        net: agnd,
        uuid: "nt-bridge-12".into(),
    });
    b.footprints.push(fp);

    // Without net_tie_groups: bridge 1-2 is a short.
    let without = run_default(&b);
    assert!(
        without.iter().any(|x| x.kind == "shorting_items"
            && x.items.contains(&ItemRef::FpGraphic { fp: 0, idx: bridge_12_idx })),
        "without net-tie group, copper bridge must be reported as short: {without:?}"
    );

    // Designate pads 1 and 2 as a net-tie group: copper bridge is exempt.
    b.footprints[0].net_tie_groups = vec![vec!["1".into(), "2".into()]];
    let with_tie = run_default(&b);
    assert_eq!(
        with_tie
            .iter()
            .filter(|x| matches!(x.kind, "shorting_items" | "clearance")
                && x.items.contains(&ItemRef::FpGraphic { fp: 0, idx: bridge_12_idx }))
            .count(),
        0,
        "net-tie copper must be exempt: {with_tie:?}"
    );

    // Overlapping net-tie pads themselves are also exempt from short/clearance.
    b.footprints[0].pads[1].pos = Point::new(500_000, 0);
    let overlapping_pads = run_default(&b);
    assert_eq!(
        overlapping_pads
            .iter()
            .filter(|x| matches!(x.kind, "shorting_items" | "clearance"))
            .count(),
        0,
        "designated net-tie pads must be exempt: {overlapping_pads:?}"
    );

    // A copper bridge to pad 3 (VCC, outside the net-tie group) is still a short.
    let bridge_13_idx = b.footprints[0].graphics.len() as u32;
    b.footprints[0].graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(0, 0),
            b: Point::new(0, 5 * MM),
        }),
        layer: LayerId::F_CU,
        width: 300_000,
        filled: false,
        net: agnd,
        uuid: "nt-bridge-13".into(),
    });
    let non_tie = run_default(&b);
    assert!(
        non_tie.iter().any(|x| x.kind == "shorting_items"
            && x.items.contains(&ItemRef::FpGraphic { fp: 0, idx: bridge_13_idx })),
        "bridge to pad outside net-tie group must still be flagged as short: {non_tie:?}"
    );
}

#[test]
fn kicad_agrees() {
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
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "Test:NT" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000010")
    (attr virtual)
    (net_tie_pad_groups "1,2")
    (fp_line (start 0 0) (end 2 0) (stroke (width 0.3) (type default)) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000011"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000012"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net 2 "N2") (uuid "00000000-0000-0000-0000-000000000013"))
  )
  (footprint "Test:Pad" (layer "F.Cu") (at 20 10) (uuid "00000000-0000-0000-0000-000000000020")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000021"))
  )
  (footprint "Test:Pad2" (layer "F.Cu") (at 10 20) (uuid "00000000-0000-0000-0000-000000000022")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000023"))
  )
  (footprint "Test:Pad3" (layer "F.Cu") (at 15 20.1) (uuid "00000000-0000-0000-0000-000000000024")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "N2") (uuid "00000000-0000-0000-0000-000000000025"))
  )
  (segment (start 10 20) (end 13 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000030"))
  (segment (start 12 20.1) (end 15 20.1) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000031"))
)
"#;

    let tmp = TempDir::new("kicad");
    let pcb_path = tmp.path().join("board.kicad_pcb");
    let out_path = tmp.path().join("drc.json");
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
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "kicad-cli failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );

    let kjson = std::fs::read_to_string(&out_path).unwrap();
    let k_unconn = parse_kicad_array(&kjson, "unconnected_items").len();
    let k_shorts: BTreeSet<BTreeSet<String>> = parse_kicad_array(&kjson, "violations")
        .into_iter()
        .filter(|obj| {
            extract_json_str_values(obj, "type")
                .into_iter()
                .last()
                .as_deref()
                == Some("shorting_items")
        })
        .map(|obj| extract_json_str_values(&obj, "uuid").into_iter().collect())
        .collect();

    let (b, _) = ticad_model::load(&pcb_path).unwrap();
    let v = run_default(&b);
    let t_unconn = v.iter().filter(|x| x.kind == "unconnected_items").count();
    let t_shorts: BTreeSet<BTreeSet<String>> = v
        .iter()
        .filter(|x| x.kind == "shorting_items")
        .map(|x| x.item_uuids.iter().cloned().collect())
        .collect();

    assert_eq!(t_unconn, k_unconn, "unconnected_items count mismatch");
    assert_eq!(t_shorts, k_shorts, "shorting_items mismatch");
    assert_eq!(t_shorts.len(), 1, "expected only the shorting tracks, not the net tie");
}

fn parse_kicad_array(json: &str, key_name: &str) -> Vec<String> {
    let key = format!("\"{key_name}\"");
    let Some(start) = json.find(&key) else {
        return Vec::new();
    };
    let rest = &json[start + key.len()..];
    let Some(arr_open) = rest.find('[') else {
        return Vec::new();
    };
    let body = &rest[arr_open + 1..];
    let bytes = body.as_bytes();
    let mut out = Vec::new();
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
                    out.push(body[s..=i].to_owned());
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
