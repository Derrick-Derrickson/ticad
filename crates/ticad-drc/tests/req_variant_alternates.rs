//! T3.060: alternate components that are never fitted in the same variant do not conflict with
//! each other (REQ_BRD_200, ARCH_MODEL_005, ARCH_DRC_005).

use ticad_drc::courtyard::{courtyard_hits, Trial};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemIndex};
use ticad_model::read::board_from_tree;
use ticad_model::Board;
use ticad_sexpr::parse;

/// A footprint with two SMD pads on nets A and B, an unconnected through-hole pad between them,
/// a silkscreen line and a courtyard. `n` makes its uuids unique.
fn footprint(n: u32, reference: &str, x: f64, attr: &str, nets: (u32, u32)) -> String {
    let id = |k: u32| format!("00000000-0000-0000-0000-{:012}", n * 100 + k);
    let name = |i: u32| if i == 1 { "A" } else { "B" };
    format!(
        r#"(footprint "ALT" (layer "F.Cu") (uuid "{}") (at {x} 0) {attr}
    (property "Reference" "{reference}" (at 0 -3 0) (layer "F.Fab") (uuid "{}"))
    (fp_line (start -1.5 -1.2) (end 1.5 -1.2) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "{}"))
    (fp_rect (start -1.8 -1.5) (end 1.8 1) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd") (uuid "{}"))
    (pad "1" smd rect (at -1 0) (size 0.8 0.8) (layers "F.Cu" "F.Mask") (net {} "{}") (uuid "{}"))
    (pad "2" smd rect (at 1 0) (size 0.8 0.8) (layers "F.Cu" "F.Mask") (net {} "{}") (uuid "{}"))
    (pad "3" thru_hole circle (at 0 0) (size 0.6 0.6) (drill 0.3) (layers "*.Cu" "*.Mask") (uuid "{}")))"#,
        id(0),
        id(1),
        id(2),
        id(3),
        nets.0,
        name(nets.0),
        id(4),
        nets.1,
        name(nets.1),
        id(5),
        id(6),
    )
}

fn board(footprints: &[String]) -> Board {
    let src = format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
  {}
)"#,
        footprints.join("\n")
    );
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

const DNP: &str = "(attr smd dnp)";
const FITTED: &str = "(attr smd)";

/// Add a variant that sets the fitted state of the named components.
fn variant(b: &mut Board, name: &str, fitted: &[(&str, bool)]) {
    let id = b.add_variant(name);
    for &(reference, f) in fitted {
        let fp = b.footprint(reference).unwrap().uuid.clone();
        b.variant_mut(&id).unwrap().set_fitted(&fp, Some(f));
    }
}

/// R1 (fitted in the base) and R2 (fitted in the variant `alt`) at one location.
fn alternates(others: Vec<String>) -> Board {
    let mut fps = vec![footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", 0.0, DNP, (1, 2))];
    fps.extend(others);
    let mut b = board(&fps);
    variant(&mut b, "alt", &[("R1", false), ("R2", true)]);
    b
}

/// The violations that involve items of both components.
fn between(b: &Board, a: &str, c: &str) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let owned = |r: &str| {
        let f = b.footprint(r).unwrap();
        let mut ids: Vec<String> = f.pads.iter().map(|p| p.uuid.clone()).collect();
        ids.extend(f.graphics.iter().map(|g| g.uuid.clone()));
        ids.push(f.uuid.clone());
        ids
    };
    let (ia, ic) = (owned(a), owned(c));
    ticad_drc::run(b, &idx, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.item_uuids.iter().any(|u| ia.contains(u)) && v.item_uuids.iter().any(|u| ic.contains(u)))
        .collect()
}

/// `footprint` with a rule area around the origin that forbids pads and footprints.
fn with_keepout(footprint: &str) -> String {
    let body = footprint.strip_suffix(')').unwrap();
    format!(
        r#"{body}
    (zone (net 0) (net_name "") (layers "F.Cu") (uuid "00000000-0000-0000-0000-000000000098") (hatch edge 0.5)
      (keepout (tracks allowed) (vias allowed) (pads not_allowed) (copperpour allowed) (footprints not_allowed))
      (polygon (pts (xy -3 -3) (xy 3 -3) (xy 3 3) (xy -3 3)))))"#
    )
}

/// What R1's rule area reports against R2. These violations name only R2, not the area's owner.
fn in_keepout_of_r1(b: &Board) -> Vec<Violation> {
    let f = b.footprint("R2").unwrap();
    let mut ids: Vec<&String> = f.pads.iter().map(|p| &p.uuid).collect();
    ids.push(&f.uuid);
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
        .into_iter()
        .filter(|v| matches!(v.kind, "items_not_allowed" | "component_in_keepout"))
        .filter(|v| v.item_uuids.iter().any(|u| ids.contains(&u)))
        .collect()
}

fn kinds(v: &[Violation]) -> Vec<&str> {
    let mut k: Vec<&str> = v.iter().map(|v| v.kind).collect();
    k.sort_unstable();
    k.dedup();
    k
}

fn hits(b: &Board, reference: &str) -> Vec<String> {
    let i = b.footprints.iter().position(|f| f.reference == reference).unwrap();
    courtyard_hits(b, &ItemIndex::build(b), i, Trial::NONE)
        .into_iter()
        .map(|h| b.footprints[h.footprint].reference.clone())
        .collect()
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_alternates_at_one_location_give_no_violation() {
    let b = alternates(Vec::new());
    assert!(between(&b, "R1", "R2").is_empty(), "{:?}", kinds(&between(&b, "R1", "R2")));
    assert!(hits(&b, "R1").is_empty());

    // The same board with both fitted does conflict: the test sees what the filter excludes.
    let same = board(&[footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", 0.0, FITTED, (1, 2))]);
    let found = between(&same, "R1", "R2");
    for kind in ["clearance", "holes_co_located", "silk_overlap"] {
        assert!(kinds(&found).contains(&kind), "{kind} missing from {:?}", kinds(&found));
    }
    assert_eq!(hits(&same, "R1"), ["R2"]);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_alternates_still_checked_against_neighbours() {
    let b = alternates(vec![footprint(3, "R3", 1.5, FITTED, (1, 2))]);
    for alt in ["R1", "R2"] {
        let found = between(&b, alt, "R3");
        assert!(kinds(&found).contains(&"shorting_items"), "{alt}: {:?}", kinds(&found));
        assert!(kinds(&found).contains(&"silk_overlap"), "{alt}: {:?}", kinds(&found));
        assert_eq!(hits(&b, alt), ["R3"]);
    }
    assert_eq!(hits(&b, "R3"), ["R1", "R2"]);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_components_sharing_a_variant_do_conflict() {
    let conflicts = |b: &Board| {
        assert!(!between(b, "R1", "R2").is_empty());
        assert_eq!(hits(b, "R1"), ["R2"]);
    };
    // Both fitted in one variant, though they are apart on the base board and in the other.
    let mut b = alternates(Vec::new());
    variant(&mut b, "both", &[("R2", true)]);
    conflicts(&b);

    // Both fitted only on the base board: every variant keeps them apart.
    let mut b = board(&[footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", 0.0, FITTED, (1, 2))]);
    variant(&mut b, "one", &[("R1", false)]);
    variant(&mut b, "two", &[("R2", false)]);
    conflicts(&b);

    // A part that is not fitted and that no variant fits is not an alternate.
    let b = board(&[footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", 0.0, DNP, (1, 2))]);
    conflicts(&b);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_short_between_alternates_is_reported() {
    let mut b = board(&[footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", 0.0, DNP, (2, 1))]);
    variant(&mut b, "alt", &[("R1", false), ("R2", true)]);
    // The nets are swapped, so the airwires between them are reported too.
    assert_eq!(kinds(&between(&b, "R1", "R2")), ["shorting_items", "unconnected_items"]);
}

// req: REQ_BRD_200
#[test]
fn req_brd_200_alternates_are_excluded_from_every_pair_check() {
    // A silkscreen line across the pads, a keep-out inside R1, a minimum mask web, and rules that
    // switch on the optional pair checks. The offsets bring out the checks that need overlapping
    // pads or a gap between them.
    let at = |x: f64, attr: &str| {
        let mut b = board(
            &[footprint(1, "R1", 0.0, FITTED, (1, 2)), footprint(2, "R2", x, attr, (1, 2))]
                .map(|f| f.replace("-1.2) (end 1.5 -1.2)", "0) (end 1.5 0)"))
                .map(|f| if f.contains("\"R1\"") { with_keepout(&f) } else { f }),
        );
        std::sync::Arc::make_mut(&mut b.rules).min_mask_web = 250_000;
        b.custom_rules = r#"(version 1)
(rule "c" (constraint creepage (min 3mm)) (condition "A.NetName == 'A' && B.NetName == 'B'"))
(rule "p" (constraint physical_clearance (min 0.5mm)))
(rule "s" (constraint same_net_spacing (min 0.5mm)))
(rule "a" (constraint assembly_spacing (allowed *,*,any,any,0.5mm)))
"#
        .into();
        b
    };
    let mut seen = Vec::new();
    for x in [0.0, 0.2, 0.9] {
        let same = at(x, FITTED);
        seen.extend(between(&same, "R1", "R2").iter().map(|v| v.kind));
        seen.extend(in_keepout_of_r1(&same).iter().map(|v| v.kind));
        let mut b = at(x, DNP);
        variant(&mut b, "alt", &[("R1", false), ("R2", true)]);
        let mut found = between(&b, "R1", "R2");
        // Pads of one net that do not touch still have an airwire between them.
        found.retain(|v| v.kind != "unconnected_items");
        assert!(found.is_empty(), "offset {x}: {:?}", kinds(&found));
        let kept_out = in_keepout_of_r1(&b);
        assert!(kept_out.is_empty(), "offset {x}: {:?}", kinds(&kept_out));
    }
    for kind in [
        "assembly_spacing",
        "clearance",
        "component_in_keepout",
        "creepage",
        "hole_to_hole",
        "holes_co_located",
        "items_not_allowed",
        "mask_web",
        "physical_clearance",
        "same_net_spacing",
        "silk_over_copper",
        "silk_overlap",
        "solder_mask_bridge",
    ] {
        assert!(seen.contains(&kind), "{kind} is not exercised: {seen:?}");
    }
}
