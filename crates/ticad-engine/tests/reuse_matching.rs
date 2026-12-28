//! T3.028 circuit matching for layout reuse.

use std::collections::BTreeMap;
use std::path::PathBuf;
use ticad_engine::reuse::{apply_sets, match_circuits, sets_to_text, Conflict, Mapping, MappingError};
use ticad_model::board::Board;

fn multichannel() -> Board {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/multichannel/multichannel_mixer.kicad_pcb");
    ticad_model::read::load(&p).expect("corpus board").0
}

fn sheet(b: &Board, path: &str) -> Vec<String> {
    let v: Vec<String> = b.footprints.iter().filter(|f| f.sheet_path == path).map(|f| f.reference.clone()).collect();
    assert!(!v.is_empty(), "{path}");
    v
}

/// The symbol UUID of each component: the same in every instance of a sheet.
fn symbols(b: &Board) -> BTreeMap<String, String> {
    b.footprints
        .iter()
        .map(|f| (f.reference.clone(), f.symbol_path.rsplit('/').next().unwrap_or("").to_owned()))
        .collect()
}

/// One part of a synthetic board: reference, footprint, value and the nets of pads 1, 2, ...
type P<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);

fn board(parts: &[P]) -> Board {
    let mut nets: Vec<&str> = Vec::new();
    let mut body = String::new();
    for (i, (reference, lib, value, pads)) in parts.iter().enumerate() {
        body += &format!(
            "(footprint \"l:{lib}\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {i} 0)\n\
             (property \"Reference\" \"{reference}\") (property \"Value\" \"{value}\")\n"
        );
        for (n, net) in pads.iter().enumerate() {
            let id = match nets.iter().position(|x| x == net) {
                Some(p) => p + 1,
                None => {
                    nets.push(net);
                    nets.len()
                }
            };
            body += &format!("(pad \"{}\" smd rect (at {n} 0) (size 1 1) (layers \"F.Cu\") (net {id} \"{net}\"))\n", n + 1);
        }
        body += ")\n";
    }
    let decl: String = nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")\n", i + 1)).collect();
    let src = format!("(kicad_pcb (version 20241229) (net 0 \"\")\n{decl}{body})");
    ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).expect("sexpr")).expect("board")
}

/// Two copies of an amplifier stage (R1, R2, C1, U1 and R11, R12, C11, U11) on a shared ground.
fn two_stages() -> Vec<P<'static>> {
    vec![
        ("R1", "R", "10k", &["/IN1", "/A1"]),
        ("R2", "R", "10k", &["/A1", "/OUT1"]),
        ("C1", "C", "1u", &["/OUT1", "GND"]),
        ("U1", "OPA", "OPA", &["/A1", "GND", "/OUT1"]),
        ("R11", "R", "10k", &["/IN2", "/A2"]),
        ("R12", "R", "10k", &["/A2", "/OUT2"]),
        ("C11", "C", "1u", &["/OUT2", "GND"]),
        ("U11", "OPA", "OPA", &["/A2", "GND", "/OUT2"]),
    ]
}

fn pairs(m: &Mapping) -> Vec<(String, String)> {
    m.pairs().into_iter().map(|(a, b)| (a.to_owned(), b.to_owned())).collect()
}

fn want(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn match_by_hierarchy_on_multichannel_corpus_board() {
    let b = multichannel();
    let (one, two) = (sheet(&b, "/CH1/"), sheet(&b, "/CH2/"));
    let m = match_circuits(&b, &one, &two).unwrap();
    assert!(m.is_complete(), "unmatched: {:?}", m.unmatched());
    assert!(m.conflicts().is_empty(), "{:?}", m.conflicts());
    assert_eq!(m.pairs().len(), one.len());
    let sym = symbols(&b);
    for (s, t) in m.pairs() {
        assert_eq!(sym[s], sym[t], "{s} -> {t}");
        assert!(two.iter().any(|r| r == t));
    }
    let nets = m.nets();
    let out = nets.iter().find(|n| n.source == "/CH1/OUT").expect("channel output");
    // Every channel drives the one mix bus, named after channel 1.
    assert_eq!(out.target, "/CH1/OUT");
    assert!(out.boundary, "the output leaves the channel");
    let gnd = nets.iter().find(|n| n.source == "GND").expect("ground");
    assert_eq!((gnd.target.as_str(), gnd.boundary), ("GND", true));
    assert!(nets.iter().any(|n| !n.boundary && n.source != n.target), "internal nets are mapped");
    assert!(m.unmatched_nets().is_empty(), "{:?}", m.unmatched_nets());

    // Candidates holding several instances of the sheet: none is picked.
    let mut both = two;
    both.extend(sheet(&b, "/CH3/"));
    let m = match_circuits(&b, &one, &both).unwrap();
    assert!(m.pairs().is_empty(), "{:?}", m.pairs());
    assert_eq!(m.unmatched().len(), one.len());

    // Capacitors in parallel, which connectivity cannot tell apart: only the path pairs them.
    let mut b = board(&[
        ("U1", "OPA", "OPA", &["/P1", "GND"]),
        ("C1", "C", "100n", &["/P1", "GND"]),
        ("C2", "C", "100n", &["/P1", "GND"]),
        ("U11", "OPA", "OPA", &["/P2", "GND"]),
        ("C11", "C", "100n", &["/P2", "GND"]),
        ("C12", "C", "100n", &["/P2", "GND"]),
    ]);
    let paths = ["/s1/u", "/s1/a", "/s1/b", "/s2/u", "/s2/b", "/s2/a"];
    for (i, path) in paths.iter().enumerate() {
        b.footprints[i].symbol_path = (*path).to_owned();
    }
    let m = match_circuits(&b, &["U1", "C1", "C2"], &["U11", "C11", "C12"]).unwrap();
    assert_eq!(pairs(&m), want(&[("C1", "C12"), ("C2", "C11"), ("U1", "U11")]));

    // Two candidates with one path (a footprint copied on the board): neither is picked.
    b.footprints[4].symbol_path = "/s2/a".to_owned();
    let m = match_circuits(&b, &["U1", "C1", "C2"], &["U11", "C11", "C12"]).unwrap();
    assert_eq!(pairs(&m), want(&[("U1", "U11")]));
}

#[test]
fn match_by_connectivity_without_hierarchy() {
    let b = board(&two_stages());
    let m = match_circuits(&b, &["R1", "R2", "C1", "U1"], &["U11", "C11", "R12", "R11"]).unwrap();
    assert_eq!(pairs(&m), want(&[("C1", "C11"), ("R1", "R11"), ("R2", "R12"), ("U1", "U11")]));
    assert!(m.is_complete() && m.conflicts().is_empty());
    let nets: Vec<(String, String, bool)> =
        m.nets().into_iter().map(|n| (n.source, n.target, n.boundary)).collect();
    let n = |a: &str, b: &str, x: bool| (a.to_owned(), b.to_owned(), x);
    assert_eq!(
        nets,
        vec![n("/A1", "/A2", false), n("/IN1", "/IN2", false), n("/OUT1", "/OUT2", false), n("GND", "GND", true)]
    );

    // The corpus channels without their hierarchy: whatever is matched agrees with it.
    let with = multichannel();
    let (one, two) = (sheet(&with, "/CH1/"), sheet(&with, "/CH2/"));
    let sym = symbols(&with);
    let mut flat = with.clone();
    for i in 0..flat.footprints.len() {
        flat.footprints[i].sheet_path.clear();
        flat.footprints[i].symbol_path.clear();
    }
    let m = match_circuits(&flat, &one, &two).unwrap();
    assert!(!m.pairs().is_empty());
    for (s, t) in m.pairs() {
        assert_eq!(sym[s], sym[t], "{s} -> {t}");
    }
    assert!(m.conflicts().is_empty(), "{:?}", m.conflicts());
}

#[test]
fn ambiguous_parts_left_unmatched_not_guessed() {
    // C1/C2 and C11/C12 are in parallel: nothing tells them apart.
    let b = board(&[
        ("U1", "OPA", "OPA", &["/P1", "GND"]),
        ("C1", "C", "100n", &["/P1", "GND"]),
        ("C2", "C", "100n", &["/P1", "GND"]),
        ("U11", "OPA", "OPA", &["/P2", "GND"]),
        ("C11", "C", "100n", &["/P2", "GND"]),
        ("C12", "C", "100n", &["/P2", "GND"]),
    ]);
    let mut m = match_circuits(&b, &["U1", "C1", "C2"], &["U11", "C11", "C12"]).unwrap();
    assert_eq!(pairs(&m), want(&[("U1", "U11")]));
    assert_eq!(m.unmatched(), ["C1", "C2"]);
    assert_eq!(m.unused_candidates(), ["C11", "C12"]);
    assert_eq!(m.unmatched_nets(), Vec::<String>::new());
    assert!(!m.is_complete());

    // The rest is mapped by hand.
    m.apply_text("C1:C12, C2:C11").unwrap();
    assert!(m.is_complete() && m.conflicts().is_empty());
    assert_eq!(m.to_text(), "C1:C12,C2:C11,U1:U11");

    // A shared target, an incompatible footprint, and split/merged nets are reported.
    m.set("C2", "C12").unwrap();
    assert_eq!(m.conflicts(), [Conflict::SharedTarget { target: "C12".into(), sources: vec!["C1".into(), "C2".into()] }]);
    m.set("C2", "U11").unwrap();
    assert!(m.conflicts().contains(&Conflict::Footprint { source: "C2".into(), target: "U11".into() }));
    m.unset("C2").unwrap();
    assert_eq!(m.unmatched(), ["C2"]);

    let split_net = board(&[
        ("R1", "R", "10k", &["/A", "/B"]),
        ("R2", "R", "10k", &["/A", "/C"]),
        ("R11", "R", "10k", &["/D", "/E"]),
        ("R12", "R", "10k", &["/F", "/G"]),
    ]);
    let mut cm = match_circuits(&split_net, &["R1", "R2"], &["R11", "R12"]).unwrap();
    cm.apply_text("R1:R11,R2:R12").unwrap();
    assert!(cm.conflicts().contains(&Conflict::SplitNet { source: "/A".into(), targets: vec!["/D".into(), "/F".into()] }));
    let mut rev = match_circuits(&split_net, &["R11", "R12"], &["R1", "R2"]).unwrap();
    rev.apply_text("R11:R1,R12:R2").unwrap();
    assert!(rev.conflicts().contains(&Conflict::MergedNet { target: "/A".into(), sources: vec!["/D".into(), "/F".into()] }));

    // Duplicate references: lookup by reference is ambiguous, so UUIDs are used instead.
    let dup = board(&[
        ("R1", "R", "10k", &["/A", "/B"]),
        ("R1", "R", "10k", &["/B", "/C"]),
        ("R2", "R", "10k", &["/D", "/E"]),
    ]);
    let u0 = dup.footprints[0].uuid.clone();
    let u1 = dup.footprints[1].uuid.clone();
    let u2 = dup.footprints[2].uuid.clone();
    assert_eq!(match_circuits(&dup, &["R1"], &["R2"]).unwrap_err(), MappingError::AmbiguousReference("R1".into()));
    let mut dm = match_circuits(&dup, &[u0.as_str(), u1.as_str()], &[u2.as_str()]).unwrap();
    dm.set(&u0, "R2").unwrap();
    assert_eq!(dm.uuid_pairs(), vec![(u0.as_str(), u2.as_str())]);
    assert_eq!(dm.to_text(), format!("{u0}:R2"));

    // Bad text changes nothing.
    let before = m.to_text();
    assert!(matches!(m.apply_text("C2:C11,C1"), Err(MappingError::Syntax(_))));
    assert!(matches!(m.apply_text("C2:C11,C1:R99"), Err(MappingError::NotACandidate(_))));
    assert!(matches!(m.apply_text("C2:C11,R99:C12"), Err(MappingError::NotInSource(_))));
    assert!(matches!(m.apply_text("C2:C11,C2:C12"), Err(MappingError::Repeated(_))));
    assert_eq!(m.to_text(), before);
    assert_eq!(match_circuits(&b, &["X1"], &["U11"]).unwrap_err(), MappingError::UnknownComponent("X1".into()));

    // Each part has one footprint match, but the two together would split /A: neither is made.
    let split = board(&[
        ("D1", "D", "D", &["/A", "/B"]),
        ("Q1", "Q", "Q", &["/A", "/C"]),
        ("D11", "D", "D", &["/D", "/E"]),
        ("Q11", "Q", "Q", &["/F", "/G"]),
    ]);
    let m = match_circuits(&split, &["D1", "Q1"], &["D11", "Q11"]).unwrap();
    assert!(m.pairs().is_empty(), "{:?}", m.pairs());

    // D12 does not join its pads as D1 does, so D11 is the only candidate.
    let joined = board(&[
        ("D1", "D", "D", &["/A", "/A"]),
        ("D11", "D", "D", &["/B", "/B"]),
        ("D12", "D", "D", &["/C", "/E"]),
    ]);
    let m = match_circuits(&joined, &["D1"], &["D11", "D12"]).unwrap();
    assert_eq!(pairs(&m), want(&[("D1", "D11")]));

    // Two identical candidate circuits: neither is chosen.
    let mut parts = two_stages();
    parts.extend([
        ("R21", "R", "10k", &["/IN3", "/A3"] as &[&str]),
        ("R22", "R", "10k", &["/A3", "/OUT3"]),
        ("C21", "C", "1u", &["/OUT3", "GND"]),
        ("U21", "OPA", "OPA", &["/A3", "GND", "/OUT3"]),
    ]);
    let b = board(&parts);
    let m = match_circuits(&b, &["R1", "R2", "C1", "U1"], &["R11", "R12", "C11", "U11", "R21", "R22", "C21", "U21"]).unwrap();
    assert!(m.pairs().is_empty(), "{:?}", m.pairs());
}

#[test]
fn mapping_is_deterministic() {
    let b = multichannel();
    let (mut one, mut two) = (sheet(&b, "/CH1/"), sheet(&b, "/CH2/"));
    let first = match_circuits(&b, &one, &two).unwrap();
    one.reverse();
    two.rotate_left(3);
    assert_eq!(match_circuits(&b, &one, &two).unwrap(), first);

    // A value breaks a tie that footprint and connectivity leave, in any order of the input.
    let b = board(&[
        ("R1", "R", "10k", &["/X1", "GND"]),
        ("R2", "R", "22k", &["/X1", "GND"]),
        ("R11", "R", "22k", &["/X2", "GND"]),
        ("R12", "R", "10k", &["/X2", "GND"]),
    ]);
    let m = match_circuits(&b, &["R1", "R2"], &["R11", "R12"]).unwrap();
    assert_eq!(pairs(&m), want(&[("R1", "R12"), ("R2", "R11")]));
    assert_eq!(match_circuits(&b, &["R2", "R1"], &["R12", "R11"]).unwrap(), m);
}

#[test]
fn map_parameter_gives_each_target_set_its_own_pairs() {
    // Three channels of two parallel resistors: nothing tells R from R within a channel.
    let b = board(&[
        ("R1", "R", "10k", &["/A", "/B"]),
        ("R2", "R", "10k", &["/A", "/B"]),
        ("R101", "R", "10k", &["/C", "/D"]),
        ("R102", "R", "10k", &["/C", "/D"]),
        ("R201", "R", "10k", &["/E", "/F"]),
        ("R202", "R", "10k", &["/E", "/F"]),
    ]);
    let set = |targets: &[&str]| match_circuits(&b, &["R1", "R2"], targets).unwrap();
    let mut sets = [set(&["R101", "R102"]), set(&["R201", "R202"])];
    assert_eq!(sets_to_text(&sets), ";");

    // A group that is empty or left out keeps the set as it is.
    apply_sets(&mut sets, ";R1:R202").unwrap();
    assert_eq!(sets_to_text(&sets), ";R1:R202");
    apply_sets(&mut sets, "R1:R101").unwrap();
    assert_eq!(sets_to_text(&sets), "R1:R101;R1:R202");

    let full = "R1:R101,R2:R102;R1:R201,R2:R202";
    apply_sets(&mut sets, full).unwrap();
    assert!(sets.iter().all(Mapping::is_complete));
    assert_eq!(sets_to_text(&sets), full);

    // A bad group changes no set, and neither does a group too many.
    assert_eq!(apply_sets(&mut sets, "R1:R102;R1:R101"), Err(MappingError::NotACandidate("R101".into())));
    assert_eq!(
        apply_sets(&mut sets, "R1:R102;R1:R202;R1:R101"),
        Err(MappingError::NoTargetSet("R1:R101".into()))
    );
    assert_eq!(sets_to_text(&sets), full);
}
