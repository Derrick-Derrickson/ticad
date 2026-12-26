//! T1.098: exclude-from-BOM and exclude-from-placement are flags of a component, independent of
//! its fitted state and of the active variant. Outputs read all three through `Board::resolved`.
//!
//! Nothing here saves a board: the corpus board is only read and modified in memory.

use std::path::Path;
use ticad_fab::outputs::{render_output, Kind, OutputSpec, Quote};
use ticad_model::*;

fn corpus() -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    load(p).unwrap().0
}

/// An output spec with the given kind, columns and skip list; the other settings are defaults.
fn spec(kind: Kind, columns: &[(&str, &str)], skip: &[&str]) -> OutputSpec {
    OutputSpec {
        file: "out.csv".into(),
        kind,
        columns: columns.iter().map(|(h, t)| (h.to_string(), t.to_string())).collect(),
        group_by: vec![],
        skip: skip.iter().map(|s| s.to_string()).collect(),
        only: vec![],
        sort: None,
        separator: ",".into(),
        quote: if kind == Kind::Placement { Quote::Never } else { Quote::Needed },
        refs_separator: ",".into(),
        name: None,
        origin: None,
    }
}

/// Four parts named T1..T4 covering the four combinations: T1 fitted and kept, T2 DNP and
/// kept, T3 fitted and excluded, T4 DNP and excluded. Returns their footprint uuids.
fn four_parts(b: &mut Board) -> [String; 4] {
    let idx: Vec<usize> = b.footprints.iter().enumerate().filter(|(_, f)| !f.reference.is_empty() && !f.reference.starts_with('#')).map(|(i, _)| i).take(4).collect();
    assert_eq!(idx.len(), 4);
    let combos = [(false, false), (true, false), (false, true), (true, true)];
    let mut uuids = Vec::new();
    for (n, (&i, (dnp, excluded))) in idx.iter().zip(combos).enumerate() {
        let f = &mut b.footprints[i];
        f.reference = format!("T{}", n + 1);
        f.attrs.dnp = dnp;
        f.attrs.exclude_from_bom = excluded;
        f.attrs.exclude_from_pos_files = excluded;
        uuids.push(f.uuid.clone());
    }
    uuids.try_into().unwrap()
}

/// Lines of `text` whose first cell is one of the parts T1..T4 (the header and the rest of the
/// board are dropped).
fn t_lines(text: &str) -> Vec<String> {
    let is_t = |c: &str| matches!(c.trim_matches('"'), "T1" | "T2" | "T3" | "T4");
    text.lines().filter(|l| is_t(l.split(',').next().unwrap_or(""))).map(|l| l.to_owned()).collect()
}

// req: REQ_BRD_198
#[test]
fn req_brd_198_exclude_from_bom_independent_of_fitted() {
    let mut b = corpus();
    let [t1, t2, _t3, _t4] = four_parts(&mut b);
    let bom = spec(Kind::Bom, &[("Ref", "{ref}"), ("Qty", "{qty}")], &["exclude_from_bom"]);
    // Base board: excluded parts leave the BOM, DNP parts stay with quantity 0.
    let (_, text) = render_output(&b, "pic", &bom).unwrap();
    assert_eq!(t_lines(&text), ["T1,1", "T2,0"], "{text}");
    // A variant fits T2 and drops T1; the BOM exclusion of T1..T4 does not move.
    let v = b.add_variant("Full");
    b.variant_mut(&v).unwrap().set_fitted(&t2, Some(true));
    b.variant_mut(&v).unwrap().set_fitted(&t1, Some(false));
    b.set_active_variant(Some(v.as_str()));
    let (_, text) = render_output(&b, "pic", &bom).unwrap();
    assert_eq!(t_lines(&text), ["T1,0", "T2,1"], "{text}");
}

// req: REQ_BRD_198
#[test]
fn req_brd_198_resolved_exclude_flag_ignores_variant() {
    let mut b = corpus();
    let [t1, _t2, t3, _t4] = four_parts(&mut b);
    let base = b.resolved(&t1, None).unwrap();
    assert!(base.fitted && !base.exclude_from_bom);
    let r3 = b.resolved(&t3, None).unwrap();
    assert!(r3.fitted && r3.exclude_from_bom && r3.exclude_from_pos_files);
    let v = b.add_variant("Lite");
    b.variant_mut(&v).unwrap().set_fitted(&t1, Some(false));
    b.variant_mut(&v).unwrap().set_fitted(&t3, Some(false));
    let r1 = b.resolved(&t1, Some(v.as_str())).unwrap();
    assert!(!r1.fitted && !r1.exclude_from_bom, "fitted state does not change the BOM flag");
    let r3 = b.resolved(&t3, Some(v.as_str())).unwrap();
    assert!(!r3.fitted && r3.exclude_from_bom, "excluded stays excluded when unfitted");
}

// req: REQ_BRD_199
#[test]
fn req_brd_199_exclude_from_placement_independent_of_fitted() {
    let mut b = corpus();
    four_parts(&mut b);
    let pos = spec(Kind::Placement, &[("Ref", "{ref}")], &["exclude_from_pos_files"]);
    let (_, text) = render_output(&b, "pic", &pos).unwrap();
    let placed: Vec<&str> = text.lines().skip(1).filter(|l| matches!(*l, "T1" | "T2" | "T3" | "T4")).collect();
    assert_eq!(placed, ["T1", "T2"], "{text}");
    // The pick-and-place file (KiCad parity) agrees.
    let csv = ticad_fab::position_csv(&b);
    assert!(csv.lines().any(|l| l.starts_with("\"T1\",")) && csv.lines().any(|l| l.starts_with("\"T2\",")), "{csv}");
    assert!(!csv.lines().any(|l| l.starts_with("\"T3\",") || l.starts_with("\"T4\",")), "{csv}");
}
