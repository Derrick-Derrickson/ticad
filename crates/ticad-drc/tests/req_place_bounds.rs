//! T3.058: component outside the board, over a cut-out, and in or outside a rule area
//! (REQ_BRD_207, REQ_BRD_208, REQ_BRD_209, ARCH_DRC_005, ARCH_MODEL_004).
//!
//! The boards are written in the test: rectangular courtyards drawn with a zero-width line, so the
//! polygon tested is exactly the rectangle written.

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::area::KeepIn;
use ticad_model::read::board_from_tree;
use ticad_model::Board;
use ticad_sexpr::parse;

/// A part: a `w` by `h` mm courtyard centred on (`x`, `y`) mm, on the top or bottom side.
struct Part {
    reference: &'static str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    bottom: bool,
    courtyard: bool,
    overhang: bool,
}

fn part(reference: &'static str, x: f64, y: f64, w: f64, h: f64) -> Part {
    Part { reference, x, y, w, h, bottom: false, courtyard: true, overhang: false }
}

impl Part {
    fn bottom(mut self) -> Part {
        self.bottom = true;
        self
    }
    fn no_courtyard(mut self) -> Part {
        self.courtyard = false;
        self
    }
    fn overhang(mut self) -> Part {
        self.overhang = true;
        self
    }
}

/// The Edge.Cuts graphics, a keep-out or keep-in zone per entry of `zones` (name, layer, x0, y0,
/// x1, y1 in mm, `footprints` forbidden), and the parts.
fn board(edge: &str, zones: &[(&str, &str, f64, f64, f64, f64, bool)], parts: &[Part]) -> Board {
    let mut s = format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (39 "F.CrtYd" user "F.Courtyard") (38 "B.CrtYd" user "B.Courtyard") (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
{edge}
"#
    );
    for (k, (name, layer, x0, y0, x1, y1, forbid)) in zones.iter().enumerate() {
        let f = if *forbid { "not_allowed" } else { "allowed" };
        s += &format!(
            r#"  (zone (net 0) (net_name "") (layer "{layer}") (name "{name}") (uuid "00000000-0000-0000-0004-{k:012}")
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints {f}))
    (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1}))))
"#
        );
    }
    for (k, p) in parts.iter().enumerate() {
        let (layer, yard) = if p.bottom { ("B.Cu", "B.CrtYd") } else { ("F.Cu", "F.CrtYd") };
        let rect = if p.courtyard {
            format!(
                r#"(fp_rect (start {} {}) (end {} {}) (stroke (width 0) (type solid)) (fill none) (layer "{yard}") (uuid "00000000-0000-0000-0002-{k:012}"))"#,
                -p.w / 2.0,
                -p.h / 2.0,
                p.w / 2.0,
                p.h / 2.0
            )
        } else {
            String::new()
        };
        let overhang = if p.overhang { r#"(property "Allow_Overhang" "yes")"# } else { "" };
        s += &format!(
            r#"  (footprint "Test:Part" (layer "{layer}") (at {} {}) (uuid "00000000-0000-0000-0001-{k:012}")
    (property "Reference" "{}")
    {overhang}
    {rect}
    (pad "1" smd rect (at {} 0) (size {} {}) (layers "{layer}") (net 0 "") (uuid "00000000-0000-0000-0003-{k:012}")))
"#,
            p.x,
            p.y,
            p.reference,
            -p.w / 2.0 + 0.25,
            0.5,
            p.h.min(0.5),
        );
    }
    s += ")\n";
    board_from_tree(&parse(&s).unwrap(), None).unwrap()
}

fn rect_edge(x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    format!(
        r#"  (gr_rect (start {x0} {y0}) (end {x1} {y1}) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000999"))"#
    )
}

/// The violations of one kind of a full DRC run, as the references of their footprints, sorted.
fn flagged(b: &Board, kind: &str) -> Vec<String> {
    let idx = CopperIndex::build(b);
    let mut out: Vec<String> = ticad_drc::run(b, &idx, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == kind)
        .map(|v| refs(b, &v))
        .collect();
    out.sort();
    out
}

fn refs(b: &Board, v: &Violation) -> String {
    let refs: Vec<String> = v
        .items
        .iter()
        .map(|it| match it {
            ticad_geom::ItemRef::Footprint(i) => b.footprints.nth(*i as usize).unwrap().reference.clone(),
            other => panic!("not a footprint: {other:?}"),
        })
        .collect();
    assert_eq!(refs.len(), 1, "one footprint per violation: {v:?}");
    refs.into_iter().next().unwrap()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// req: REQ_BRD_207
#[test]
fn req_brd_207_component_crossing_outline() {
    let b = board(
        &rect_edge(0.0, 0.0, 40.0, 30.0),
        &[],
        &[
            part("INSIDE", 10.0, 10.0, 4.0, 2.0),
            // The courtyard's right edge lies on the outline: inside.
            part("TOUCH", 38.0, 10.0, 4.0, 2.0),
            // 1 mm over the right edge.
            part("CROSS", 39.0, 20.0, 4.0, 2.0),
            // Wholly outside.
            part("OUTSIDE", 60.0, 10.0, 4.0, 2.0),
            // Bottom side parts are checked too.
            part("CROSSB", 1.0, 5.0, 4.0, 2.0).bottom(),
            // No courtyard: the pad (0.5 mm square left of the origin) is what is tested.
            part("PADOUT", -0.2, 15.0, 0.5, 0.5).no_courtyard(),
        ],
    );
    assert_eq!(flagged(&b, "component_outside_board"), strs(&["CROSS", "CROSSB", "OUTSIDE", "PADOUT"]));
}

// req: REQ_BRD_207
#[test]
fn req_brd_207_concave_outline_is_tested_exactly() {
    // An L-shaped board: the upper right quadrant (x > 20, y < 20) is missing. A part there is
    // inside the bounding box of the outline but outside the outline.
    let edge = r#"  (gr_poly (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 40 20) (xy 40 40) (xy 0 40)) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000999"))"#;
    let b = board(
        edge,
        &[],
        &[
            part("NOTCH", 30.0, 10.0, 4.0, 2.0),
            // The courtyard's corner reaches into the notch.
            part("CORNER", 19.0, 19.0, 4.0, 4.0),
            part("OK", 30.0, 30.0, 4.0, 2.0),
        ],
    );
    assert_eq!(flagged(&b, "component_outside_board"), strs(&["CORNER", "NOTCH"]));
}

// req: REQ_BRD_208
#[test]
fn req_brd_208_component_over_cutout() {
    let edge = format!(
        "{}\n{}",
        rect_edge(0.0, 0.0, 60.0, 40.0),
        // A cut-out from (20, 10) to (30, 20).
        rect_edge(20.0, 10.0, 30.0, 20.0).replace("0000000999", "0000000998")
    );
    let b = board(
        &edge,
        &[],
        &[
            // Straddles the cut-out's left edge.
            part("OVERLAP", 20.0, 15.0, 4.0, 2.0),
            // Wholly inside the cut-out.
            part("INHOLE", 25.0, 15.0, 4.0, 2.0),
            // Courtyard edge exactly on the cut-out's edge: touching is not overlapping.
            part("TOUCH", 18.0, 15.0, 4.0, 2.0),
            part("CLEAR", 45.0, 30.0, 4.0, 2.0),
            // Bottom side parts are over the cut-out too.
            part("OVERLAPB", 30.0, 12.0, 4.0, 2.0).bottom(),
        ],
    );
    assert_eq!(flagged(&b, "component_over_cutout"), strs(&["INHOLE", "OVERLAP", "OVERLAPB"]));
    // Inside the outline: the cut-out is not the outline.
    assert_eq!(flagged(&b, "component_outside_board"), Vec::<String>::new());
}

/// A placement keep-in zone: not forbidding anything, marked as keep-in.
fn mark_keep_in(b: &mut Board, name: &str) {
    for z in b.zones.iter_mut().filter(|z| z.name == name) {
        z.keepout.as_mut().unwrap().keep_in = Some(KeepIn::Placement);
    }
}

// req: REQ_BRD_209
#[test]
fn req_brd_209_component_in_keepout_and_outside_keepin() {
    // Keep-out for footprints on the top side at (10, 10)-(20, 20), and a placement keep-in on the
    // top side at (30, 0)-(50, 20), and a keep-out that forbids no footprints at (0, 25)-(10, 35).
    let mut b = board(
        &rect_edge(0.0, 0.0, 60.0, 40.0),
        &[
            ("KEEPOUT", "F.Cu", 10.0, 10.0, 20.0, 20.0, true),
            ("KEEPIN", "F.Cu", 30.0, 0.0, 50.0, 20.0, false),
            ("OTHER", "F.Cu", 0.0, 25.0, 10.0, 35.0, false),
        ],
        &[
            // Inside the keep-out.
            part("IN", 15.0, 15.0, 4.0, 2.0),
            // Crossing the keep-out's edge.
            part("CROSS", 20.0, 12.0, 4.0, 2.0),
            // Courtyard edge on the keep-out's edge: touching is not inside.
            part("TOUCH", 8.0, 15.0, 4.0, 2.0),
            // The keep-out is on the top side only.
            part("BOTTOM", 15.0, 15.0, 4.0, 2.0).bottom(),
            // Inside the keep-in, with its courtyard on its edge.
            part("KEPT", 32.0, 10.0, 4.0, 2.0),
            // Crossing the keep-in's edge, and outside it.
            part("LEAVES", 50.0, 10.0, 4.0, 2.0),
            part("FAR", 25.0, 30.0, 4.0, 2.0),
            // The keep-in is on the top side only.
            part("KEEPIN_BOTTOM", 55.0, 35.0, 4.0, 2.0).bottom(),
            // In a keep-out that forbids no footprints.
            part("ALLOWED", 5.0, 30.0, 4.0, 2.0),
        ],
    );
    mark_keep_in(&mut b, "KEEPIN");
    assert_eq!(flagged(&b, "component_in_keepout"), strs(&["CROSS", "IN"]));
    // Every top side part outside the keep-in, including those in the keep-out.
    assert_eq!(
        flagged(&b, "component_outside_keepin"),
        strs(&["ALLOWED", "CROSS", "FAR", "IN", "LEAVES", "TOUCH"])
    );
    // Each finding is reported once: the stage 1 disallow check leaves footprints in a keep-out
    // or outside a keep-in to these two checks.
    let idx = CopperIndex::build(&b);
    let all = ticad_drc::run(&b, &idx, &DrcOptions::default());
    assert_eq!(all.iter().filter(|v| v.kind == "items_not_allowed").count(), 0, "{all:?}");
    let for_in: Vec<&Violation> = all.iter().filter(|v| refs_of(&b, v) == "IN").collect();
    assert_eq!(for_in.len(), 2, "IN: one keep-out and one keep-in finding: {for_in:?}");
}

fn refs_of(b: &Board, v: &Violation) -> String {
    match v.items.as_slice() {
        [ticad_geom::ItemRef::Footprint(i)] => b.footprints.nth(*i as usize).unwrap().reference.clone(),
        _ => String::new(),
    }
}

// req: REQ_BRD_209
#[test]
fn req_brd_209_a_keepin_on_another_side_does_not_apply() {
    let mut b = board(
        &rect_edge(0.0, 0.0, 60.0, 40.0),
        &[("KEEPIN", "B.Cu", 30.0, 0.0, 50.0, 20.0, false)],
        &[part("TOP", 10.0, 10.0, 4.0, 2.0), part("BOTTOM", 10.0, 10.0, 4.0, 2.0).bottom()],
    );
    mark_keep_in(&mut b, "KEEPIN");
    assert_eq!(flagged(&b, "component_outside_keepin"), strs(&["BOTTOM"]));
}

// req: REQ_BRD_207
#[test]
fn overhang_allowed_component_not_flagged() {
    let mut b = board(
        &rect_edge(0.0, 0.0, 40.0, 30.0),
        &[("KEEPOUT", "F.Cu", -10.0, 0.0, 5.0, 10.0, true)],
        &[
            // An edge connector hanging 2 mm over the left edge.
            part("J1", 0.0, 20.0, 8.0, 4.0).overhang(),
            // The same part without the flag.
            part("J2", 0.0, 25.0, 8.0, 4.0),
            // Flagged, but it also overlaps the keep-out: the flag only exempts the outline check.
            part("J3", 0.0, 5.0, 8.0, 4.0).overhang(),
        ],
    );
    assert_eq!(flagged(&b, "component_outside_board"), strs(&["J2"]));
    assert_eq!(flagged(&b, "component_in_keepout"), strs(&["J3"]));
    // Clearing the flag flags the part again.
    for f in b.footprints.iter_mut().filter(|f| f.reference == "J1") {
        f.fields.retain(|f| f.name != "Allow_Overhang");
    }
    assert_eq!(flagged(&b, "component_outside_board"), strs(&["J1", "J2"]));
}
