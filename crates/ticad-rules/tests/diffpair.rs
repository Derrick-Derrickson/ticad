use ticad_model::read::from_sexpr;
use ticad_model::{Board, NetId};
use ticad_rules::diffpair::{all_pairs, define_pair, pair_of, PairError, PairSource};
use ticad_sexpr::{parse, to_compact, Sexpr};

fn board(nets: &[&str]) -> Board {
    let mut b = Board::new();
    for n in nets {
        b.intern_net(n);
    }
    b
}

fn id(b: &Board, n: &str) -> NetId {
    b.net(n).unwrap()
}

// req: REQ_RUL_034
#[test]
fn req_rul_034_pair_inferred_from_suffixes() {
    let b = board(&["USB_D_P", "USB_D_N", "CLK+", "CLK-", "PCIE_TX_P_1", "PCIE_TX_N_1", "HDMI.D2_N", "HDMI.D2_P", "GND", "VCC_P"]);
    let pairs = all_pairs(&b);
    let got: Vec<(&str, &str)> = pairs.iter().map(|p| (p.positive.as_str(), p.negative.as_str())).collect();
    assert_eq!(
        got,
        vec![("USB_D_P", "USB_D_N"), ("CLK+", "CLK-"), ("PCIE_TX_P_1", "PCIE_TX_N_1"), ("HDMI.D2_P", "HDMI.D2_N")]
    );
    assert!(pairs.iter().all(|p| p.source == PairSource::Inferred));
    // A single suffixed net with no partner, and a net without suffix, are in no pair.
    assert_eq!(pair_of(&b, "GND"), None);
    assert_eq!(pair_of(&b, "VCC_P"), None);
    // Positive and negative come from the suffix, whichever net is asked for.
    let p = pair_of(&b, "USB_D_N").unwrap();
    assert_eq!((p.positive.as_str(), p.negative.as_str()), ("USB_D_P", "USB_D_N"));
}

// req: REQ_RUL_034
#[test]
fn req_rul_034_inference_is_deterministic_and_one_pair_per_net() {
    // `X_P` and `X+` both complement different nets; each net has one partner only.
    let b = board(&["X_P", "X_N", "X+", "X-"]);
    let first = all_pairs(&b);
    assert_eq!(first, all_pairs(&b));
    assert_eq!(first.len(), 2);
    for net in ["X_P", "X_N", "X+", "X-"] {
        let n = first.iter().filter(|p| p.contains(net)).count();
        assert_eq!(n, 1, "net {net} must be in exactly one pair");
    }
    assert_eq!(pair_of(&b, "X_P").unwrap().negative, "X_N");
    assert_eq!(pair_of(&b, "X+").unwrap().negative, "X-");
}

// req: REQ_RUL_035
#[test]
fn req_rul_035_pair_defined_from_any_two_nets() {
    let mut b = board(&["SIG_A", "SIG_B", "D_P", "D_N", "E_P", "E_N"]);
    // Any two nets, names with no suffix at all.
    define_pair(&mut b, "bus1", "SIG_A", "SIG_B").unwrap();
    let p = pair_of(&b, "SIG_B").unwrap();
    assert_eq!((p.name.as_str(), p.positive.as_str(), p.negative.as_str()), ("bus1", "SIG_A", "SIG_B"));
    assert_eq!(p.source, PairSource::Explicit);
    assert_eq!(define_pair(&mut b, "bus2", "SIG_A", "E_N"), Err(PairError::AlreadyPaired("SIG_A".into())));
    assert_eq!(define_pair(&mut b, "bus3", "D_P", "D_P"), Err(PairError::SameNet));
    assert_eq!(define_pair(&mut b, "bus3", "D_P", "NOPE"), Err(PairError::UnknownNet("NOPE".into())));
    assert_eq!(define_pair(&mut b, "bus1", "D_P", "D_N"), Err(PairError::NameTaken("bus1".into())));

    // The explicit pair overrides inference: D_P is paired with E_P, so D_N is in no pair.
    define_pair(&mut b, "cross", "D_P", "E_P").unwrap();
    assert_eq!(pair_of(&b, "D_P").unwrap().negative, "E_P");
    assert_eq!(pair_of(&b, "D_N"), None);
    assert_eq!(pair_of(&b, "E_N"), None);
    assert!(!b.is_coupled_pair(id(&b, "D_P"), id(&b, "D_N")));
    assert!(b.is_coupled_pair(id(&b, "E_P"), id(&b, "D_P")));
    assert_eq!(all_pairs(&b).iter().filter(|p| p.contains("D_P")).count(), 1);

    // Explicit pairs survive save and reload, with the override intact.
    let mut root = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    for (i, n) in b.nets.iter().enumerate().skip(1) {
        root.as_list_mut().unwrap().push(Sexpr::list(vec![Sexpr::atom("net"), Sexpr::atom(i.to_string()), Sexpr::string(n.clone())]));
    }
    ticad_model::diffpair::write(&b, &mut root).unwrap();
    let text = to_compact(&root);
    let reloaded = from_sexpr(&parse(&text).unwrap()).unwrap();
    assert_eq!(reloaded.diff_pairs, b.diff_pairs);
    assert_eq!(pair_of(&reloaded, "D_P").unwrap().negative, "E_P");
    assert_eq!(pair_of(&reloaded, "SIG_B").unwrap().name, "bus1");
    assert!(!reloaded.is_coupled_pair(id(&reloaded, "D_P"), id(&reloaded, "D_N")));
    // Writing the reloaded board again gives the same text (deterministic).
    let mut root2 = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    ticad_model::diffpair::write(&reloaded, &mut root2).unwrap();
    let mut root1 = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    ticad_model::diffpair::write(&b, &mut root1).unwrap();
    assert_eq!(to_compact(&root1), to_compact(&root2));
}

// req: REQ_RTE_045
#[test]
fn req_rte_045_pair_recognised_by_suffix_or_definition() {
    let mut b = board(&["USB_D_P", "USB_D_N", "SIG_A", "SIG_B", "OTHER"]);
    // By suffix.
    assert!(b.is_coupled_pair(id(&b, "USB_D_P"), id(&b, "USB_D_N")));
    assert!(b.is_coupled_pair(id(&b, "USB_D_N"), id(&b, "USB_D_P")));
    // By explicit definition.
    assert!(!b.is_coupled_pair(id(&b, "SIG_A"), id(&b, "SIG_B")));
    define_pair(&mut b, "a", "SIG_A", "SIG_B").unwrap();
    assert!(b.is_coupled_pair(id(&b, "SIG_A"), id(&b, "SIG_B")));
    // Unrelated nets and the empty net are not a pair.
    assert!(!b.is_coupled_pair(id(&b, "USB_D_P"), id(&b, "OTHER")));
    assert!(!b.is_coupled_pair(id(&b, "SIG_A"), id(&b, "USB_D_N")));
    assert!(!b.is_coupled_pair(NetId::NONE, id(&b, "SIG_B")));
}
