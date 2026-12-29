//! Coupling screening analysis (REQ_RUL_190, T3.111).

use std::sync::Arc;

use ticad_core::jobs::Jobs;
use ticad_core::Snapshot;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, LayerId, Nm, Point, Track, TrackGeom};
use ticad_signal::analyses::coupling::{CoupledRun, Coupling, DEFAULT_MAX_GAP};
use ticad_signal::analysis::{spawn, Analyses, AnalysisResult, Cell, ParamValue, Params};

/// Planes on In1 (`power`) and In3 (`mixed`): F.Cu is microstrip, In2 stripline, In4 and B.Cu
/// are adjacent signal layers under In3.
const SIX: &str = r#"(0 "F.Cu" signal) (4 "In1.Cu" power) (6 "In2.Cu" signal) (8 "In3.Cu" mixed) (10 "In4.Cu" signal) (2 "B.Cu" signal)"#;
/// Two signal layers and no plane.
const TWO: &str = r#"(0 "F.Cu" signal) (2 "B.Cu" signal)"#;

/// Trace width of every synthetic track.
const W: Nm = 200_000;

fn load(copper: &str, tag: &str) -> Board {
    let pcb = format!(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers {copper} (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n)\n"
    );
    let dir = std::env::temp_dir().join(format!("ticad-sig-coupling-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("coupling.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap().0
}

fn mm(x: f64, y: f64) -> Point {
    Point { x: (x * 1e6).round() as Nm, y: (y * 1e6).round() as Nm }
}

fn layer(name: &str) -> LayerId {
    LayerId::from_name(name).unwrap()
}

/// Adds a track and returns its index.
fn add(b: &mut Board, net: &str, on: &str, geom: TrackGeom) -> u32 {
    let net = b.intern_net(net);
    b.tracks.push(Track { geom, width: W, layer: layer(on), net, locked: false, uuid: String::new() });
    b.tracks.len() as u32 - 1
}

fn seg(b: &mut Board, net: &str, on: &str, from: (f64, f64), to: (f64, f64)) -> u32 {
    add(b, net, on, TrackGeom::Segment { a: mm(from.0, from.1), b: mm(to.0, to.1) })
}

fn runs(b: &Board, net: &str) -> Vec<CoupledRun> {
    let index = CopperIndex::build(b);
    Coupling::new(b, &index, DEFAULT_MAX_GAP).coupled_runs(b.net(net).unwrap())
}

fn aggressors(b: &Board, runs: &[CoupledRun]) -> Vec<String> {
    let mut names: Vec<String> = runs.iter().map(|r| b.net_name(r.aggressor).to_owned()).collect();
    names.sort();
    names.dedup();
    names
}

fn analyse(b: Board, params: &[(&str, ParamValue)], threads: usize) -> AnalysisResult {
    let analysis = Analyses::builtin().get("coupling").expect("registered");
    let mut p = Params::defaults(&analysis.params());
    for (name, value) in params {
        assert!(p.0.insert((*name).to_owned(), value.clone()).is_some(), "{name} is in the schema");
    }
    let jobs = Jobs::new(threads);
    let snapshot = Arc::new(Snapshot::new(3, Arc::new(b)));
    spawn(&jobs, analysis, snapshot, p).recv().expect("delivered").expect("no panic").expect("not cancelled")
}

fn column(r: &AnalysisResult, name: &str) -> usize {
    r.columns.iter().position(|c| c.name == name).unwrap_or_else(|| panic!("no column {name}"))
}

fn text(r: &AnalysisResult, row: usize, name: &str) -> String {
    match &r.rows[row].cells[column(r, name)] {
        Cell::Text(v) => v.clone(),
        other => panic!("{name}: {other:?}"),
    }
}

fn num(r: &AnalysisResult, row: usize, name: &str) -> f64 {
    match r.rows[row].cells[column(r, name)] {
        Cell::Num(v) => v,
        ref other => panic!("{name}: {other:?}"),
    }
}

fn row_of(r: &AnalysisResult, victim: &str, aggressor: &str) -> usize {
    (0..r.rows.len())
        .find(|&i| text(r, i, "victim") == victim && text(r, i, "aggressor") == aggressor)
        .unwrap_or_else(|| panic!("no row {victim} {aggressor}"))
}

// req: REQ_RUL_190
#[test]
fn req_rul_190_parallel_run_found_with_length_and_gap() {
    let mut b = load(SIX, "found");
    // A and B side by side for 7 mm, B drawn the other way round; C crosses both.
    let a = seg(&mut b, "A", "F.Cu", (0.0, 0.0), (10.0, 0.0));
    let other = seg(&mut b, "B", "F.Cu", (13.0, 0.4), (3.0, 0.4));
    seg(&mut b, "C", "F.Cu", (5.0, -3.0), (5.0, 3.0));
    let found = runs(&b, "A");
    assert_eq!(found.len(), 1, "{found:?}");
    let r = &found[0];
    assert_eq!((b.net_name(r.victim), b.net_name(r.aggressor)), ("A", "B"));
    assert_eq!((r.layer, r.aggressor_layer), (LayerId::F_CU, LayerId::F_CU));
    assert_eq!((r.length, r.gap), (7_000_000, 200_000));
    assert_eq!((r.track, r.aggressor_track), (a, other));
    assert_eq!((r.from, r.to), (mm(3.0, 0.0), mm(10.0, 0.0)));
    assert!(runs(&b, "C").is_empty(), "a crossing is not a parallel run");

    // Adjacent layers couple (no lateral gap when one lies over the other); layers with another
    // copper layer between them do not.
    seg(&mut b, "G", "In4.Cu", (0.0, 40.0), (10.0, 40.0));
    seg(&mut b, "H", "B.Cu", (0.0, 40.0), (8.0, 40.0));
    seg(&mut b, "J", "F.Cu", (0.0, 60.0), (10.0, 60.0));
    seg(&mut b, "K", "In2.Cu", (0.0, 60.0), (10.0, 60.0));
    let found = runs(&b, "G");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].layer, found[0].aggressor_layer), (layer("In4.Cu"), LayerId::B_CU));
    assert_eq!((found[0].length, found[0].gap), (8_000_000, 0));
    assert!(found[0].coefficient.is_some_and(|k| k > 0.0 && k < 1.0), "{found:?}");
    assert!(runs(&b, "J").is_empty());

    // Concentric arcs, the second drawn the other way round.
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let arc = |r: f64| (mm(r, 100.0), mm(r * h, 100.0 + r * h), mm(0.0, 100.0 + r));
    let (start, mid, end) = arc(5.0);
    add(&mut b, "L", "F.Cu", TrackGeom::Arc { start, mid, end });
    let (start, mid, end) = arc(5.4);
    add(&mut b, "M", "F.Cu", TrackGeom::Arc { start: end, mid, end: start });
    let found = runs(&b, "L");
    assert_eq!(found.len(), 1, "{found:?}");
    let quarter = 5e6 * std::f64::consts::FRAC_PI_2;
    assert!((found[0].length as f64 - quarter).abs() < 10.0, "{found:?}");
    assert!((found[0].gap - 200_000).abs() <= 2, "{found:?}");

    // The two nets of a differential pair are not each other's aggressors.
    seg(&mut b, "D_P", "F.Cu", (0.0, 20.0), (10.0, 20.0));
    seg(&mut b, "D_N", "F.Cu", (0.0, 20.4), (10.0, 20.4));
    seg(&mut b, "E", "F.Cu", (0.0, 20.9), (10.0, 20.9));
    assert_eq!(aggressors(&b, &runs(&b, "D_P")), ["E"]);
    assert_eq!(aggressors(&b, &runs(&b, "D_N")), ["E"]);
    assert_eq!(aggressors(&b, &runs(&b, "E")), ["D_N", "D_P"]);
}

// req: REQ_RUL_190
#[test]
fn req_rul_190_closer_run_has_higher_coefficient() {
    // Microstrip, stripline and a board with no plane at all.
    for (copper, on, tag) in [(SIX, "F.Cu", "micro"), (SIX, "In2.Cu", "strip"), (TWO, "F.Cu", "noplane")] {
        let empty = load(copper, tag);
        let mut last = 1.0;
        for gap in [0.1, 0.2, 0.4, 0.8, 1.6] {
            let mut b = empty.clone();
            seg(&mut b, "A", on, (0.0, 0.0), (10.0, 0.0));
            seg(&mut b, "B", on, (0.0, 0.2 + gap), (10.0, 0.2 + gap));
            let found = runs(&b, "A");
            assert_eq!(found[0].assumed_reference, tag == "noplane");
            let k = found[0].coefficient.expect("assessable");
            assert!(k > 0.0 && k < last, "{tag} gap {gap}: {k} after {last}");
            last = k;
        }
    }

    // The victim sums its worst aggressors.
    let mut b = load(SIX, "sum");
    seg(&mut b, "V", "F.Cu", (0.0, 0.0), (10.0, 0.0));
    seg(&mut b, "NEAR", "F.Cu", (0.0, 0.4), (10.0, 0.4));
    seg(&mut b, "FAR", "F.Cu", (0.0, -0.8), (10.0, -0.8));
    let all = analyse(b.clone(), &[], 2);
    let (near, far) = (row_of(&all, "V", "NEAR"), row_of(&all, "V", "FAR"));
    let k = |r: &AnalysisResult, row| num(r, row, "coefficient estimate");
    assert!(k(&all, near) > k(&all, far));
    assert!((num(&all, near, "victim total estimate") - k(&all, near) - k(&all, far)).abs() < 1e-12);
    assert!(near < far, "worst aggressor first");
    assert_eq!(text(&all, 0, "victim"), "V", "worst victim first");
    let one = analyse(b, &[("worst", ParamValue::Int(1))], 2);
    let near = row_of(&one, "V", "NEAR");
    assert_eq!(num(&one, near, "victim total estimate"), k(&one, near));
}

// req: REQ_RUL_190
#[test]
fn req_rul_190_result_has_table_and_overlay_values() {
    let mut b = load(SIX, "table");
    // A in two collinear parts beside B; S is beside A for only 0.5 mm.
    let a1 = seg(&mut b, "A", "F.Cu", (0.0, 0.0), (4.0, 0.0));
    let a2 = seg(&mut b, "A", "F.Cu", (4.0, 0.0), (10.0, 0.0));
    let other = seg(&mut b, "B", "F.Cu", (0.0, 0.4), (10.0, 0.4));
    seg(&mut b, "S", "F.Cu", (0.0, -0.4), (0.5, -0.4));
    let r = analyse(b.clone(), &[], 2);
    assert_eq!((r.analysis.as_str(), r.revision), ("coupling", 3));
    assert_eq!(
        r.to_csv().lines().next().unwrap(),
        "victim,aggressor,layer,aggressor layer,length (mm),gap (mm),coefficient estimate,victim total estimate,reference"
    );
    assert_eq!(r.rows.len(), 2, "one row per victim and aggressor: {}", r.to_csv());
    let ab = row_of(&r, "A", "B");
    assert_eq!((text(&r, ab, "layer").as_str(), text(&r, ab, "aggressor layer").as_str()), ("F.Cu", "F.Cu"));
    assert_eq!((num(&r, ab, "length"), num(&r, ab, "gap")), (10.0, 0.2));
    assert_eq!(r.rows[ab].items, [ItemRef::Track(a1), ItemRef::Track(a2), ItemRef::Track(other)]);
    let k = num(&r, ab, "coefficient estimate");
    assert!(k > 0.0 && k < 1.0);
    assert_eq!(text(&r, ab, "reference"), "plane");

    let overlay = r.overlay.as_ref().expect("overlay");
    assert_eq!(overlay.values, [(ItemRef::Track(a1), k), (ItemRef::Track(a2), k), (ItemRef::Track(other), k)]);
    assert_eq!((overlay.min, overlay.max), (k, k));

    // Shorter runs count once the minimum length allows them, and only on their own segment.
    let short = analyse(b.clone(), &[("min_length", ParamValue::Length(100_000))], 2);
    let s = row_of(&short, "A", "S");
    assert_eq!(num(&short, s, "length"), 0.5);
    let values = short.overlay.expect("overlay").values;
    let on = |t: u32| values.iter().find(|v| v.0 == ItemRef::Track(t)).unwrap().1;
    assert!(on(a1) > on(a2));

    // Beyond the search distance nothing couples.
    let narrow = analyse(b, &[("max_gap", ParamValue::Length(100_000))], 2);
    assert!(narrow.rows.is_empty());
    assert!(narrow.overlay.expect("overlay").values.is_empty());
}

#[test]
fn coupling_identical_at_1_and_8_threads() {
    let mut b = load(SIX, "threads");
    for i in 0..60 {
        let y = f64::from(i) * 0.45;
        let on = ["F.Cu", "In4.Cu", "B.Cu"][i as usize % 3];
        let x = f64::from(i % 7);
        seg(&mut b, &format!("N{i}"), on, (x, y), (x + 10.0, y));
        seg(&mut b, &format!("N{i}"), on, (x + 10.0, y), (x + 12.0, y));
    }
    let one = analyse(b.clone(), &[], 1);
    let eight = analyse(b, &[], 8);
    assert!(one.rows.len() > 60);
    assert_eq!(one, eight);
    assert_eq!(one.to_csv(), eight.to_csv());
}
