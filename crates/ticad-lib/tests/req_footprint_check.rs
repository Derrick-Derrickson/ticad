//! T3.099: the footprint checker (REQ_LIB_056) and the `footprint_definition` board check
//! (REQ_RUL_111).

use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_drc::checks::footprint_def::{check_definitions, FootprintDefect, FOOTPRINT_DEFINITION};
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::par::NoCtx;
use ticad_lib::check::{check_footprint, LibRules};
use ticad_model::{Board, Footprint, LayerId, Point};

const MM: i64 = 1_000_000;

fn pt(x: f64, y: f64) -> Point {
    Point::new((x * MM as f64).round() as i64, (y * MM as f64).round() as i64)
}

fn parse(body: &str) -> Footprint {
    let src = format!("(footprint \"T\" (version 20241229) (generator \"test\") (layer \"F.Cu\")\n{body}\n)");
    ticad_model::read::read_footprint_file(&src).expect("fixture parses").0
}

fn line(a: (f64, f64), b: (f64, f64), layer: &str, width: f64) -> String {
    format!(
        "(fp_line (start {} {}) (end {} {}) (stroke (width {width}) (type solid)) (layer \"{layer}\"))",
        a.0, a.1, b.0, b.1
    )
}

/// A closed courtyard rectangle of `2 hx` by `2 hy` around the origin.
fn courtyard(hx: f64, hy: f64) -> String {
    format!(
        "(fp_rect (start {} {}) (end {} {}) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\"))",
        -hx, -hy, hx, hy
    )
}

fn smd(number: &str, x: f64, y: f64, w: f64, h: f64) -> String {
    format!("(pad \"{number}\" smd rect (at {x} {y}) (size {w} {h}) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))")
}

fn tht(number: &str, x: f64, y: f64, size: f64, drill: f64) -> String {
    format!("(pad \"{number}\" thru_hole circle (at {x} {y}) (size {size} {size}) (drill {drill}) (layers \"*.Cu\" \"*.Mask\"))")
}

/// A two-pad SMD part with nothing wrong.
fn good_body() -> String {
    format!(
        "(attr smd) {} {} {} {}",
        courtyard(2.0, 1.0),
        smd("1", -1.0, 0.0, 0.8, 1.0),
        smd("2", 1.0, 0.0, 0.8, 1.0),
        line((-0.2, -0.7), (0.2, -0.7), "F.SilkS", 0.12),
    )
}

fn found(fp: &Footprint) -> Vec<(FootprintDefect, Violation)> {
    check_footprint(fp, &LibRules::default())
        .into_iter()
        .map(|v| {
            assert_eq!(v.kind, FOOTPRINT_DEFINITION);
            (FootprintDefect::of(&v).expect("a known defect"), v)
        })
        .collect()
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2
}

// req: REQ_LIB_056
#[test]
fn req_lib_056_each_named_defect_is_found_with_location() {
    use FootprintDefect as D;
    let pads = format!("{} {}", smd("1", -1.0, 0.0, 0.8, 1.0), smd("2", 1.0, 0.0, 0.8, 1.0));
    let crt = courtyard(3.0, 2.0);
    let cases: Vec<(&str, String, D, Point)> = vec![
        ("no courtyard", format!("(attr smd) {pads}"), D::MissingCourtyard, pt(0.0, 0.0)),
        (
            "open courtyard",
            format!(
                "(attr smd) {pads} {} {} {}",
                line((-3.0, -2.0), (3.0, -2.0), "F.CrtYd", 0.05),
                line((3.0, -2.0), (3.0, 2.0), "F.CrtYd", 0.05),
                line((3.0, 2.0), (-3.0, 2.0), "F.CrtYd", 0.05),
            ),
            D::MalformedCourtyard,
            pt(-3.0, -2.0),
        ),
        (
            "self-intersecting courtyard",
            format!(
                "(attr smd) {pads} {} {} {} {}",
                line((-3.0, -2.0), (3.0, 2.0), "F.CrtYd", 0.05),
                line((3.0, 2.0), (3.0, -2.0), "F.CrtYd", 0.05),
                line((3.0, -2.0), (-3.0, 2.0), "F.CrtYd", 0.05),
                line((-3.0, 2.0), (-3.0, -2.0), "F.CrtYd", 0.05),
            ),
            D::MalformedCourtyard,
            pt(0.0, 0.0),
        ),
        (
            "pads of different numbers overlap",
            format!("(attr smd) {crt} {} {}", smd("1", -0.3, 0.0, 0.8, 1.0), smd("2", 0.3, 0.0, 0.8, 1.0)),
            D::ShortingPads,
            pt(0.0, 0.0),
        ),
        (
            "copper graphic shorts two pads",
            format!("(attr smd) {crt} {pads} {}", line((-1.0, 0.0), (1.0, 0.0), "F.Cu", 0.2)),
            D::ShortingPads,
            pt(-1.0, 0.0),
        ),
        (
            "drill larger than pad",
            format!("(attr through_hole) {crt} {}", tht("1", 0.5, 0.25, 1.0, 1.2)),
            D::DrillLargerThanPad,
            pt(0.5, 0.25),
        ),
        (
            "SMD pad without mask",
            format!("(attr smd) {crt} {} (pad \"2\" smd rect (at 1 0) (size 0.8 1) (layers \"F.Cu\" \"F.Paste\"))", smd("1", -1.0, 0.0, 0.8, 1.0)),
            D::MissingMask,
            pt(1.0, 0.0),
        ),
        (
            "SMD pad without paste",
            format!("(attr smd) {crt} {} (pad \"2\" smd rect (at 1 0) (size 0.8 1) (layers \"F.Cu\" \"F.Mask\"))", smd("1", -1.0, 0.0, 0.8, 1.0)),
            D::MissingPaste,
            pt(1.0, 0.0),
        ),
        (
            "SMD pad on an inner layer",
            format!("(attr smd) {crt} {} (pad \"2\" smd rect (at 1 0) (size 0.8 1) (layers \"In1.Cu\"))", smd("1", -1.0, 0.0, 0.8, 1.0)),
            D::SmdOnInnerLayer,
            pt(1.0, 0.0),
        ),
        (
            "through-hole pad without hole",
            format!("(attr through_hole) {crt} (pad \"1\" thru_hole circle (at 0.5 0) (size 1.5 1.5) (layers \"*.Cu\" \"*.Mask\"))"),
            D::PadWithoutHole,
            pt(0.5, 0.0),
        ),
        (
            "silkscreen over a pad",
            format!("(attr smd) {crt} {pads} {}", line((0.0, 0.0), (1.0, 0.0), "F.SilkS", 0.12)),
            D::SilkOverPad,
            pt(1.0, 0.0),
        ),
        (
            "silkscreen clipped by a mask opening",
            format!(
                "(attr smd) {crt} {pads} (fp_rect (start -0.2 1) (end 0.2 1.4) (stroke (width 0) (type solid)) (fill yes) (layer \"F.Mask\")) {}",
                line((-0.5, 1.2), (0.5, 1.2), "F.SilkS", 0.12)
            ),
            D::SilkOverPad,
            pt(0.0, 1.2),
        ),
        (
            "net tie naming a pad that does not exist",
            format!("(attr smd) (net_tie_pad_groups \"1, 7\") {crt} {pads}"),
            D::InvalidNetTie,
            pt(-1.0, 0.0),
        ),
        (
            "net tie group of one pad",
            format!("(attr smd) (net_tie_pad_groups \"2\") {crt} {pads}"),
            D::InvalidNetTie,
            pt(1.0, 0.0),
        ),
        (
            "SMD attribute with through-hole pads",
            format!("(attr smd) {crt} {}", tht("1", 0.0, 0.0, 1.8, 1.0)),
            D::AttributeMismatch,
            pt(0.0, 0.0),
        ),
        ("through-hole attribute with SMD pads", format!("(attr through_hole) {crt} {pads}"), D::AttributeMismatch, pt(0.0, 0.0)),
    ];
    let mut covered = std::collections::BTreeSet::new();
    for (name, body, defect, pos) in cases {
        let got = found(&parse(&body));
        let kinds: std::collections::BTreeSet<D> = got.iter().map(|(d, _)| *d).collect();
        assert_eq!(kinds, [defect].into(), "{name}: {got:#?}");
        assert!(got.iter().any(|(_, v)| near(v.pos, pos)), "{name}: expected {pos:?}, got {got:#?}");
        assert!(got.iter().all(|(_, v)| !v.items.is_empty()), "{name}: a violation names no item");
        covered.insert(defect);
    }
    assert_eq!(covered, D::ALL.into_iter().collect(), "every defect has a fixture");
}

/// Footprints written the way KiCad's own libraries write them.
fn library_style_footprints() -> Vec<(&'static str, Footprint)> {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/R_0603_1608Metric.kicad_mod");
    let chip = ticad_model::read::read_footprint_file(&std::fs::read_to_string(data).unwrap()).unwrap().0;
    // Exposed pad with paste apertures and thermal vias with a back-side copper pad.
    let qfn = format!(
        "(attr smd) {} {} {} {} \
         (pad \"3\" smd rect (at 0 0) (size 2 2) (property pad_prop_heatsink) (layers \"F.Cu\" \"F.Mask\")) \
         (pad \"\" smd roundrect (at -0.5 0) (size 0.8 1.6) (layers \"F.Paste\") (roundrect_rratio 0.25)) \
         (pad \"\" smd roundrect (at 0.5 0) (size 0.8 1.6) (layers \"F.Paste\") (roundrect_rratio 0.25)) \
         (pad \"3\" thru_hole circle (at 0 0) (size 0.6 0.6) (drill 0.3) (property pad_prop_heatsink) (layers \"*.Cu\")) \
         (pad \"3\" smd rect (at 0 0) (size 1.5 1.5) (property pad_prop_heatsink) (layers \"B.Cu\"))",
        courtyard(3.0, 3.0),
        smd("1", -2.0, 0.0, 0.8, 0.3),
        smd("2", 2.0, 0.0, 0.8, 0.3),
        line((-1.6, -1.6), (1.6, -1.6), "F.SilkS", 0.12),
    );
    let dip = format!(
        "(attr through_hole) {} {} {} (fp_text user \"${{REFERENCE}}\" (at 3.81 1.27 90) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))",
        "(fp_rect (start -1.05 -1.05) (end 8.67 3.6) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\"))",
        tht("1", 0.0, 0.0, 1.6, 0.8),
        tht("2", 7.62, 0.0, 1.6, 0.8),
    );
    let hole = "(attr exclude_from_pos_files exclude_from_bom) \
        (fp_circle (center 0 0) (end 3.45 0) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\")) \
        (pad \"\" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers \"*.Cu\" \"*.Mask\"))"
        .to_owned();
    let test_point = "(attr exclude_from_pos_files exclude_from_bom) \
        (fp_circle (center 0 0) (end 1.25 0) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\")) \
        (fp_circle (center 0 0) (end 0 0.95) (stroke (width 0.12) (type solid)) (fill no) (layer \"F.SilkS\")) \
        (pad \"1\" smd circle (at 0 0) (size 1.5 1.5) (layers \"F.Cu\" \"F.Mask\"))"
        .to_owned();
    let net_tie = "(attr exclude_from_pos_files exclude_from_bom allow_missing_courtyard) (net_tie_pad_groups \"1, 2\") \
        (fp_poly (pts (xy -0.25 -0.25) (xy 0.25 -0.25) (xy 0.25 0.25) (xy -0.25 0.25)) (stroke (width 0) (type solid)) (fill yes) (layer \"F.Cu\")) \
        (pad \"1\" smd circle (at -0.5 0) (size 0.5 0.5) (layers \"F.Cu\")) \
        (pad \"2\" smd circle (at 0.5 0) (size 0.5 0.5) (layers \"F.Cu\"))"
        .to_owned();
    vec![
        ("R_0603", chip),
        ("QFN with thermal vias", parse(&qfn)),
        ("DIP", parse(&dip)),
        ("mounting hole", parse(&hole)),
        ("test point", parse(&test_point)),
        ("net tie", parse(&net_tie)),
        ("two-pad SMD", parse(&good_body())),
    ]
}

/// Footprints sampled from an installed KiCad, when there is one (CI installs no libraries).
/// Some library footprints do not pass, see [`KICAD_KNOWN_FINDINGS`].
const KICAD_SAMPLE: &[(&str, &str)] = &[
    ("Resistor_SMD", "R_0402_1005Metric"),
    ("Resistor_SMD", "R_0603_1608Metric"),
    ("Capacitor_SMD", "C_0805_2012Metric"),
    ("Capacitor_SMD", "CP_Elec_5x5.3"),
    ("Resistor_THT", "R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal"),
    ("Capacitor_THT", "C_Disc_D5.0mm_W2.5mm_P5.00mm"),
    ("LED_THT", "LED_D5.0mm"),
    ("Package_DIP", "DIP-8_W7.62mm"),
    ("Package_SO", "SOIC-8_3.9x4.9mm_P1.27mm"),
    ("Package_SO", "TSSOP-20_4.4x6.5mm_P0.65mm"),
    ("Package_QFP", "LQFP-48_7x7mm_P0.5mm"),
    ("Package_DFN_QFN", "QFN-32-1EP_5x5mm_P0.5mm_EP3.45x3.45mm"),
    ("Package_DFN_QFN", "QFN-32-1EP_5x5mm_P0.5mm_EP3.45x3.45mm_ThermalVias"),
    ("Package_TO_SOT_SMD", "SOT-23"),
    ("Package_TO_SOT_SMD", "TO-263-2"),
    ("Package_TO_SOT_THT", "TO-220-3_Vertical"),
    ("Package_BGA", "BGA-100_11.0x11.0mm_Layout10x10_P1.0mm_Ball0.5mm_Pad0.4mm_NSMD"),
    ("Connector_PinHeader_2.54mm", "PinHeader_2x05_P2.54mm_Vertical"),
    ("MountingHole", "MountingHole_3.2mm_M3"),
    ("MountingHole", "MountingHole_3.2mm_M3_Pad_Via"),
    ("TestPoint", "TestPoint_Pad_D1.5mm"),
    ("NetTie", "NetTie-2_SMD_Pad0.5mm"),
    ("Fiducial", "Fiducial_1mm_Mask2mm"),
];

// req: REQ_LIB_056
#[test]
fn req_lib_056_clean_kicad_library_footprints_pass() {
    for (name, fp) in library_style_footprints() {
        let v = check_footprint(&fp, &LibRules::default());
        assert!(v.is_empty(), "{name}: {v:#?}");
    }
    let root = ticad_platform::kicad_footprint_dir();
    let mut bad = Vec::new();
    for (lib, name) in KICAD_SAMPLE {
        let path = root.join(format!("{lib}.pretty")).join(format!("{name}.kicad_mod"));
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        let fp = ticad_model::read::read_footprint_file(&src).expect("KiCad footprint parses").0;
        for v in check_footprint(&fp, &LibRules::default()) {
            bad.push(format!("{lib}:{name}: {}", v.describe()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// KiCad library footprints the checker is expected to report, with what it reports. Their pads
/// of different numbers really do overlap, and a footprint alone has no nets to say that this is
/// meant:
/// - USB-C receptacles stack the two pins sharing a land (A1/B12, A4/B9, A9/B4, A12/B1). Board DRC
///   sees that both carry one net.
/// - Some thermal-via parts number the vias unlike the exposed pad under them. This one also has
///   through-hole vias not marked as heatsink pads in an SMD footprint, which KiCad's rule for
///   `footprint_type_mismatch` counts as through-hole.
const KICAD_KNOWN_FINDINGS: &[(&str, &str, &[FootprintDefect])] = &[
    ("Connector_USB", "USB_C_Receptacle_HRO_TYPE-C-31-M-12", &[FootprintDefect::ShortingPads]),
    (
        "Package_SO",
        "Infineon_PG-DSO-20-85_ThermalVias",
        &[FootprintDefect::ShortingPads, FootprintDefect::AttributeMismatch],
    ),
];

// req: REQ_LIB_056
#[test]
fn req_lib_056_kicad_library_footprints_with_overlapping_pads_are_reported() {
    let root = ticad_platform::kicad_footprint_dir();
    for &(lib, name, defects) in KICAD_KNOWN_FINDINGS {
        let path = root.join(format!("{lib}.pretty")).join(format!("{name}.kicad_mod"));
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        let fp = ticad_model::read::read_footprint_file(&src).expect("KiCad footprint parses").0;
        let got: std::collections::BTreeSet<_> = found(&fp).into_iter().map(|(d, _)| d).collect();
        assert_eq!(got, defects.iter().copied().collect(), "{lib}:{name}");
    }
}

/// A board holding `n` copies of `fp` at assorted positions, angles and sides.
fn place_copies(b: &mut Board, fp: &Footprint, tag: &str, n: usize, y: f64) {
    const ANGLES: [f64; 6] = [0.0, 90.0, 180.0, 270.0, 33.3, 145.0];
    for i in 0..n {
        let mut f = fp.clone();
        f.reference = format!("{tag}{i}");
        f.value = format!("{i}k");
        f.uuid = format!("{tag}-fp-{i}");
        for (j, p) in f.pads.iter_mut().enumerate() {
            p.uuid = format!("{tag}-pad-{i}-{j}");
        }
        if i % 2 == 1 {
            let pairs = b.layer_pairs.clone();
            flip_footprint_in_place(&mut f, FlipAxis::TopBottom, &pairs);
        }
        place_footprint_in_place(&mut f, pt(i as f64 * 10.0, y), ANGLES[i % ANGLES.len()]);
        b.footprints.push(f);
    }
}

fn definition_violations(b: &Board) -> Vec<Violation> {
    ticad_drc::run_board(b, &DrcOptions::default()).into_iter().filter(|v| v.kind == FOOTPRINT_DEFINITION).collect()
}

/// A hole set off centre so that it breaks out of its pad.
fn bad_drill() -> Footprint {
    parse(&format!(
        "(attr through_hole) {} (pad \"1\" thru_hole circle (at 1 0.5) (size 1.6 1.6) (drill 0.8 (offset 0.6 0)) (layers \"*.Cu\" \"*.Mask\"))",
        courtyard(3.0, 2.0)
    ))
}

// req: REQ_RUL_111
#[test]
fn req_rul_111_board_flags_instances_of_bad_footprint() {
    let mut b = Board::new();
    place_copies(&mut b, &bad_drill(), "H", 6, 0.0);
    place_copies(&mut b, &parse(&good_body()), "R", 4, 20.0);

    let v = definition_violations(&b);
    assert_eq!(v.len(), 6, "{v:#?}");
    for (i, f) in b.footprints.iter().take(6).enumerate() {
        let pad = &f.pads[0];
        let hit = v.iter().find(|v| v.item_uuids == [pad.uuid.clone()]).unwrap_or_else(|| panic!("instance {i} not flagged"));
        assert!(near(hit.pos, pad.pos), "instance {i}: marker at {:?}, pad at {:?}", hit.pos, pad.pos);
        assert_eq!(FootprintDefect::of(hit), Some(FootprintDefect::DrillLargerThanPad));
        assert_eq!(hit.severity, Severity::Error);
    }
}

// req: REQ_RUL_111
#[test]
fn req_rul_111_checked_once_per_distinct_footprint() {
    let mut b = Board::new();
    place_copies(&mut b, &bad_drill(), "H", 12, 0.0);
    // An open courtyard: graphics and pads of every copy, whatever its side and angle, match.
    let open = parse(&format!(
        "(attr smd) {} {} {} {}",
        smd("1", -1.0, 0.0, 0.8, 1.0),
        smd("2", 1.0, 0.0, 0.8, 1.0),
        line((-3.0, -2.0), (3.0, -2.0), "F.CrtYd", 0.05),
        line((3.0, -2.0), (3.0, 2.0), "F.CrtYd", 0.05),
    ));
    place_copies(&mut b, &open, "R", 12, 20.0);

    let run = check_definitions(&b, &NoCtx).unwrap();
    assert_eq!(run.checked, 2, "one check per distinct footprint");
    assert_eq!(run.violations.len(), 24, "every instance is flagged");
    let open: Vec<_> = run.violations.iter().filter(|v| FootprintDefect::of(v) == Some(FootprintDefect::MalformedCourtyard)).collect();
    assert_eq!(open.len(), 12);
    for v in open {
        let graphic = v.items.iter().find_map(|i| match *i {
            ticad_geom::ItemRef::FpGraphic { fp, idx } => Some((fp, idx)),
            _ => None,
        });
        let (fp, idx) = graphic.expect("the courtyard drawing is named");
        let f = &b.footprints[fp as usize];
        let back = f.layer == LayerId::B_CU;
        assert_eq!(f.graphics[idx as usize].layer, if back { LayerId::B_CRTYD } else { LayerId::F_CRTYD });
        assert_eq!(v.layer, Some(f.graphics[idx as usize].layer));
        let ends = f.graphics.iter().flat_map(|g| match g.geom {
            ticad_model::GraphicGeom::Simple(ticad_model::Shape::Segment { a, b }) => vec![a, b],
            _ => Vec::new(),
        });
        assert!(ends.into_iter().any(|e| near(v.pos, e)), "{}: marker at {:?}, not on an end", f.reference, v.pos);
    }

    // An instance edited on the board is a definition of its own.
    let mut edited = b.footprints[2].clone();
    edited.pads[0].size = (2 * MM, 2 * MM);
    b.footprints.push(edited);
    let run = check_definitions(&b, &NoCtx).unwrap();
    assert_eq!(run.checked, 3);
    assert_eq!(run.violations.len(), 24, "the repaired copy is not flagged");
}

/// The kinds board DRC reports for one footprint whose pads are on `nets`, in pad order.
fn board_kinds(body: &str, nets: &[&str]) -> std::collections::BTreeSet<String> {
    let mut b = Board::new();
    b.layers = [LayerId::F_CU, LayerId::inner(1), LayerId::B_CU]
        .map(|id| ticad_model::LayerDef { id, kind: "signal".into(), user_name: None, function: None })
        .into();
    let mut f = parse(body);
    for (p, net) in f.pads.iter_mut().zip(nets) {
        p.net = b.intern_net(net);
    }
    place_copies(&mut b, &f, "U", 1, 0.0);
    ticad_drc::run_board(&b, &DrcOptions::default()).into_iter().map(|v| v.kind.to_string()).collect()
}

// req: REQ_RUL_111
#[test]
fn req_rul_111_board_reports_each_defect_once() {
    let crt = courtyard(3.0, 2.0);
    let pads = format!("{} {}", smd("1", -1.0, 0.0, 0.8, 1.0), smd("2", 1.0, 0.0, 0.8, 1.0));
    let overlap = format!("(attr smd) {crt} {} {}", smd("1", -0.3, 0.0, 0.8, 1.0), smd("2", 0.3, 0.0, 0.8, 1.0));
    let second = |layers: &str| {
        format!("(attr smd) {crt} {} (pad \"2\" smd rect (at 1 0) (size 0.8 1) (layers {layers}))", smd("1", -1.0, 0.0, 0.8, 1.0))
    };
    // What a board check reports, footprint_definition leaves to it.
    let cases: [(&str, String, &[&str], &str); 10] = [
        ("overlap without nets", overlap.clone(), &[], "clearance"),
        ("overlap of two nets", overlap.clone(), &["A", "B"], "overlapping_pads"),
        ("copper graphic short", format!("(attr smd) {crt} {pads} {}", line((-1.0, 0.0), (1.0, 0.0), "F.Cu", 0.2)), &["A", "B"], "shorting_items"),
        ("no mask", second("\"F.Cu\" \"F.Paste\""), &[], "missing_mask_opening"),
        ("no paste", second("\"F.Cu\" \"F.Mask\""), &[], "missing_paste_opening"),
        ("silk over pad", format!("(attr smd) {crt} {pads} {}", line((0.0, 0.0), (1.0, 0.0), "F.SilkS", 0.12)), &[], "silk_over_copper"),
        ("attribute", format!("(attr through_hole) {crt} {pads}"), &[], "footprint_type_mismatch"),
        ("drill over the whole pad", format!("(attr through_hole) {crt} {}", tht("1", 0.0, 0.0, 1.0, 1.2)), &[], "padstack"),
        ("no hole", format!("(attr through_hole) {crt} (pad \"1\" thru_hole circle (at 0 0) (size 1.5 1.5) (layers \"*.Cu\" \"*.Mask\"))"), &[], "padstack"),
        ("SMD on inner layer", second("\"In1.Cu\""), &[], "padstack"),
    ];
    for (name, body, nets, check) in cases {
        let kinds = board_kinds(&body, nets);
        assert!(kinds.contains(check), "{name}: no {check} in {kinds:?}");
        assert!(!kinds.contains(FOOTPRINT_DEFINITION), "{name}: reported twice, {kinds:?}");
        assert!(!found(&parse(&body)).is_empty(), "{name}: the footprint checker reports it");
    }
    // Pads of one net may overlap on purpose, as stacked connector pins do.
    let kinds = board_kinds(&overlap, &["GND", "GND"]);
    for check in [FOOTPRINT_DEFINITION, "shorting_items", "clearance", "overlapping_pads"] {
        assert!(!kinds.contains(check), "one net: {kinds:?}");
    }
}

#[test]
fn footprint_check_severities_are_configurable() {
    let fp = parse(&format!("(attr smd) {}", smd("1", 0.0, 0.0, 1.0, 1.0)));
    assert_eq!(check_footprint(&fp, &LibRules::default())[0].severity, Severity::Warning);
    let mut rules = LibRules::default();
    rules.severities.insert(FootprintDefect::MissingCourtyard, Severity::Error);
    assert_eq!(check_footprint(&fp, &rules)[0].severity, Severity::Error);
    rules.severities.insert(FootprintDefect::MissingCourtyard, Severity::Ignore);
    assert!(check_footprint(&fp, &rules).is_empty());

    let mut b = Board::new();
    place_copies(&mut b, &fp, "C", 1, 0.0);
    // Board DRC leaves a missing courtyard out unless the project asks for it, as KiCad does.
    assert!(definition_violations(&b).is_empty());
    let set = |b: &Board, key: &str, severity: &str| {
        let mut b = b.clone();
        std::sync::Arc::make_mut(&mut b.rules).rule_severities.insert(key.into(), severity.into());
        b
    };
    for key in [FootprintDefect::MissingCourtyard.id(), "missing_courtyard"] {
        let v = definition_violations(&set(&b, key, "error"));
        assert_eq!((v.len(), v[0].severity), (1, Severity::Error), "{key}");
    }
    let on = set(&b, "missing_courtyard", "warning");
    assert!(definition_violations(&set(&on, FOOTPRINT_DEFINITION, "ignore")).is_empty());
    let mut off = on;
    let mut cfg = ticad_drc::DrcConfig::default();
    cfg.set_enabled(FootprintDefect::MissingCourtyard.id(), ticad_drc::DrcMode::Batch, false);
    off.drc_config = cfg.to_json();
    assert!(definition_violations(&off).is_empty());
}
