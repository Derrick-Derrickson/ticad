//! Extended nets and pin-pair paths through series parts (REQ_RTE_073, REQ_RUL_037, T3.044).

use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_geom::ItemRef;
use ticad_model::Board;
use ticad_rules::xnet::ExplicitXNet;
use ticad_rules::{Resolver, RuleKind, Subject};
use ticad_signal::package::package_velocity;
use ticad_signal::{ExtNetConfig, ExtNetMetrics, ExtPathError, PinId, SeriesPart};

const MM: i64 = 1_000_000;

/// One pad of a part: number, x offset in mm, net name and an optional `(pintype ...)`.
struct P(&'static str, f64, &'static str, &'static str);

/// One footprint: reference, x in mm, component class and pads.
struct F(&'static str, f64, &'static str, Vec<P>);

/// A straight F.Cu track on a net from x0 to x1 (mm) at y 0.
struct T(&'static str, f64, f64);

/// A KiCad board with nets interned in `nets` order (so the net ids follow it).
fn text(nets: &[&str], fps: &[F], tracks: &[T]) -> String {
    let id = |n: &str| nets.iter().position(|m| *m == n).unwrap() + 1;
    let mut s = String::from(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  \
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n",
    );
    for (i, n) in nets.iter().enumerate() {
        s += &format!("  (net {} \"{n}\")\n", i + 1);
    }
    for (k, f) in fps.iter().enumerate() {
        let class = if f.2.is_empty() { String::new() } else { format!("(component_classes (class \"{}\"))", f.2) };
        s += &format!(
            "  (footprint \"Lib:Part\" (layer \"F.Cu\") (uuid \"fp-{k}\") (at {} 0)\n    {class}\n    \
             (property \"Reference\" \"{}\" (at 0 0) (layer \"F.Cu\"))\n",
            f.1, f.0
        );
        for (j, p) in f.3.iter().enumerate() {
            let pintype = if p.3.is_empty() { String::new() } else { format!("(pintype \"{}\")", p.3) };
            s += &format!(
                "    (pad \"{}\" smd rect (at {} 0) (size 1 1) (layers \"F.Cu\") (net {} \"{}\") {pintype} (uuid \"pad-{k}-{j}\"))\n",
                p.0,
                p.1,
                id(p.2),
                p.2
            );
        }
        s += "  )\n";
    }
    for (k, t) in tracks.iter().enumerate() {
        s += &format!("  (segment (start {} 0) (end {} 0) (width 0.25) (layer \"F.Cu\") (net {}) (uuid \"t-{k}\"))\n", t.1, t.2, id(t.0));
    }
    s + ")\n"
}

fn load(body: &str, tag: &str) -> Board {
    let dir = std::env::temp_dir().join(format!("ticad-sig-extnet-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("extnet.kicad_pcb");
    std::fs::write(&p, body).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap().0
}

fn snap(b: &Board) -> Snapshot {
    Snapshot::new(1, Arc::new(b.clone()))
}

fn pin(b: &Board, r: &str, n: &str) -> PinId {
    PinId::from_ref(b, r, n).unwrap()
}

fn series_cfg() -> ExtNetConfig {
    ExtNetConfig { series_classes: vec!["Series".into()], ..Default::default() }
}

/// Driver U1 at x 0, series resistor R1 at x 12 (pads at 11 and 13) and receiver U2 at x 30.
/// DRV runs 11 mm, RCV 17 mm.
fn driver_resistor_receiver(nets: &[&str]) -> String {
    text(
        nets,
        &[
            F("U1", 0.0, "", vec![P("1", 0.0, "DRV", "")]),
            F("R1", 12.0, "Series", vec![P("1", -1.0, "DRV", ""), P("2", 1.0, "RCV", "")]),
            F("U2", 30.0, "", vec![P("1", 0.0, "RCV", "")]),
        ],
        &[T("DRV", 0.0, 11.0), T("RCV", 13.0, 30.0)],
    )
}

// req: REQ_RTE_073
#[test]
fn req_rte_073_path_through_series_resistor_sums_both_nets() {
    let b = load(&driver_resistor_receiver(&["DRV", "RCV"]), "sum");
    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    let (u1, u2) = (pin(&b, "U1", "1"), pin(&b, "U2", "1"));
    let (drv, rcv) = (b.net("DRV").unwrap(), b.net("RCV").unwrap());

    let p = x.path(u1, u2).unwrap();
    assert_eq!(p.copper, 28 * MM);
    assert_eq!(p.length(), 28 * MM);
    assert_eq!(p.crossed, vec![1]);
    assert_eq!(p.nets, vec![drv, rcv]);
    // Each leg is the plain net path of its own net; the two sum.
    let leg_a = x.net(drv).unwrap().path(u1, pin(&b, "R1", "1")).unwrap();
    let leg_b = x.net(rcv).unwrap().path(pin(&b, "R1", "2"), u2).unwrap();
    assert_eq!((leg_a, leg_b), (11 * MM, 17 * MM));
    // The reverse walk crosses the part from the other side and measures the same.
    let back = x.path(u2, u1).unwrap();
    assert_eq!((back.length(), back.crossed.clone(), back.nets.clone()), (28 * MM, vec![1], vec![rcv, drv]));
    // Two pins of one net give that net's copper only.
    let same = x.path(u1, pin(&b, "R1", "1")).unwrap();
    assert_eq!((same.length(), same.crossed.len()), (11 * MM, 0));

    // The component's own length and delay are added where the configuration sets them.
    let mut cfg = series_cfg();
    cfg.parts.insert("R1".into(), SeriesPart { length: Some(2 * MM), delay_fs: None });
    let with_len = ExtNetMetrics::of(&snap(&b), &cfg).unwrap().path(u1, u2).unwrap();
    assert_eq!(with_len.copper, 28 * MM);
    assert_eq!(with_len.length(), 30 * MM);
    assert_eq!(with_len.fixed_delay_fs(), package_velocity(&b.stack).delay_fs(2 * MM));
    cfg.parts.insert("R1".into(), SeriesPart { length: None, delay_fs: Some(7_000) });
    let with_delay = ExtNetMetrics::of(&snap(&b), &cfg).unwrap().path(u1, u2).unwrap();
    assert_eq!((with_delay.length(), with_delay.fixed_delay_fs()), (28 * MM, 7_000));
}

#[test]
fn path_walks_a_chain_of_two_series_parts() {
    // DRV -R1- MID -R2- RCV: MID holds only the two parts' pins, so all three nets join.
    let b = load(
        &text(
            &["DRV", "MID", "RCV"],
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "DRV", "")]),
                F("R1", 6.0, "Series", vec![P("1", -1.0, "DRV", ""), P("2", 1.0, "MID", "")]),
                F("R2", 12.0, "Series", vec![P("1", -1.0, "MID", ""), P("2", 1.0, "RCV", "")]),
                F("U2", 20.0, "", vec![P("1", 0.0, "RCV", "")]),
            ],
            &[T("DRV", 0.0, 5.0), T("MID", 7.0, 11.0), T("RCV", 13.0, 20.0)],
        ),
        "chain",
    );
    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    assert_eq!(x.xnets().nets.len(), 1);
    let p = x.path(pin(&b, "U1", "1"), pin(&b, "U2", "1")).unwrap();
    assert_eq!(p.copper, (5 + 4 + 7) * MM);
    assert_eq!(p.crossed, vec![1, 2]);
    assert_eq!(p.nets.len(), 3);
}

// req: REQ_RUL_037
#[test]
fn req_rul_037_length_rule_on_extended_net_resolves() {
    let mut b = load(&driver_resistor_receiver(&["DRV", "RCV"]), "rule");
    // The rule names the driver net only.
    b.custom_rules = "(rule len (constraint length (max 50mm)) (condition \"A.NetName == 'DRV'\"))".to_owned();
    let (drv, rcv) = (b.net("DRV").unwrap(), b.net("RCV").unwrap());
    let subj = |net| Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] };

    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    let mut res = Resolver::new(&b);
    assert_eq!(res.value_extended(&b, &RuleKind::Length, subj(rcv), None).max, None);
    x.install(&mut res);
    for net in [drv, rcv] {
        assert_eq!(res.value_extended(&b, &RuleKind::Length, subj(net), None).max, Some(50 * MM));
    }
    assert_eq!(res.extended_net(rcv).map(|e| e.nets.clone()), Some(vec![drv, rcv]));
    // The measured path from source to destination is what that rule limits.
    let p = x.path(pin(&b, "U1", "1"), pin(&b, "U2", "1")).unwrap();
    assert!(p.length() <= 50 * MM);
}

// req: REQ_RUL_037
#[test]
fn req_rul_037_auto_extended_net_from_series_class() {
    // A coupling capacitor of the series class joins TX and TX_AC; an unmarked resistor between
    // OTHER_A and OTHER_B does not join anything.
    let layout = |nets: &[&str]| {
        text(
            nets,
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "TX", ""), P("2", 1.0, "OTHER_A", "")]),
                F("C1", 10.0, "Series", vec![P("1", -1.0, "TX", ""), P("2", 1.0, "TX_AC", "")]),
                F("U2", 20.0, "", vec![P("1", 0.0, "TX_AC", ""), P("2", 1.0, "OTHER_B", "")]),
                F("R9", 30.0, "", vec![P("1", -1.0, "OTHER_A", ""), P("2", 1.0, "OTHER_B", "")]),
            ],
            &[T("TX", 0.0, 9.0), T("TX_AC", 11.0, 20.0)],
        )
    };
    let orders: [&[&str]; 3] = [
        &["TX", "TX_AC", "OTHER_A", "OTHER_B"],
        &["OTHER_B", "TX_AC", "OTHER_A", "TX"],
        &["OTHER_A", "OTHER_B", "TX_AC", "TX"],
    ];
    for (k, order) in orders.iter().enumerate() {
        let b = load(&layout(order), &format!("class-{k}"));
        let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
        let nets = &x.xnets().nets;
        assert_eq!(nets.len(), 1, "order {order:?}");
        // Named after the member with the smallest name, whatever the net numbering.
        assert_eq!(nets[0].name, "TX");
        let mut names: Vec<&str> = nets[0].nets.iter().map(|&n| b.net_name(n)).collect();
        names.sort();
        assert_eq!(names, vec!["TX", "TX_AC"]);
        assert!(!nets[0].explicit);
        let p = x.path(pin(&b, "U1", "1"), pin(&b, "U2", "1")).unwrap();
        assert_eq!((p.copper, p.crossed.clone()), (18 * MM, vec![1]));
        assert!(x.ambiguities().is_empty());
        // Without the class marking nothing is derived.
        let none = ExtNetMetrics::of(&snap(&b), &ExtNetConfig::default()).unwrap();
        assert!(none.xnets().nets.is_empty());
    }
}

#[test]
fn pull_up_resistor_is_not_a_series_part() {
    // A pull-up from SIG to +3V3: both marked as series, yet a part to a power net never is one.
    let pull_up = |rail: &'static str, rail_pin: &'static str| {
        text(
            &["SIG", rail],
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "SIG", "")]),
                F("R2", 6.0, "Series", vec![P("1", -1.0, "SIG", ""), P("2", 1.0, rail, "")]),
                F("U3", 20.0, "", vec![P("1", 0.0, rail, rail_pin)]),
            ],
            &[T("SIG", 0.0, 5.0)],
        )
    };
    // By name, by the power pin type on a net with an ordinary name, and by a ground name.
    for (rail, pintype) in [("+3V3", ""), ("RAIL_A", "power_in"), ("/sheet/GND", ""), ("VDDIO", ""), ("RAIL_B", "power_out")] {
        let b = load(&pull_up(rail, pintype), "pullup");
        let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
        assert!(x.xnets().nets.is_empty(), "{rail} must not join SIG");
        // Not a series part, so not an ambiguity either.
        assert!(x.ambiguities().is_empty(), "{rail}");
        assert_eq!(x.path(pin(&b, "U1", "1"), pin(&b, "U3", "1")), Err(ExtPathError::NotOnExtendedNet(pin(&b, "U1", "1"))));
    }

    // A pull-up on a net that also has a real series part: the series path stays SIG to SIG_OUT
    // and never reaches the supply.
    let b = load(
        &text(
            &["SIG", "SIG_OUT", "+3V3"],
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "SIG", "")]),
                F("R1", 6.0, "Series", vec![P("1", -1.0, "SIG", ""), P("2", 1.0, "SIG_OUT", "")]),
                F("R2", 3.0, "Series", vec![P("1", -1.0, "SIG", ""), P("2", 1.0, "+3V3", "")]),
                F("U2", 20.0, "", vec![P("1", 0.0, "SIG_OUT", "")]),
                F("U3", 25.0, "", vec![P("1", 0.0, "+3V3", "")]),
            ],
            &[T("SIG", 0.0, 5.0), T("SIG_OUT", 7.0, 20.0)],
        ),
        "pullup-beside-series",
    );
    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    assert_eq!(x.xnets().nets.len(), 1);
    let names: Vec<&str> = x.xnets().nets[0].nets.iter().map(|&n| b.net_name(n)).collect();
    assert_eq!(names, vec!["SIG", "SIG_OUT"]);
    assert_eq!(x.xnets().nets[0].series, vec![1]);
    assert!(x.xnets().of_net(b.net("+3V3").unwrap()).is_none());
}

#[test]
fn parallel_series_parts_are_reported_not_guessed() {
    // R1 and R2 both join A and B: which one a signal takes is not known.
    let b = load(
        &text(
            &["A", "B"],
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "A", "")]),
                F("R1", 6.0, "Series", vec![P("1", -1.0, "A", ""), P("2", 1.0, "B", "")]),
                F("R2", 10.0, "Series", vec![P("1", -1.0, "A", ""), P("2", 1.0, "B", "")]),
                F("U2", 20.0, "", vec![P("1", 0.0, "B", "")]),
            ],
            &[T("A", 0.0, 5.0), T("B", 7.0, 20.0)],
        ),
        "parallel",
    );
    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    assert!(x.xnets().nets.is_empty());
    let refs: Vec<&str> = x.ambiguities().iter().map(|a| a.reference.as_str()).collect();
    assert_eq!(refs, vec!["R1", "R2"]);

    // Defined explicitly, the extended net exists, but a path through it has two routes.
    let mut cfg = series_cfg();
    cfg.explicit = vec![ExplicitXNet { name: "ab".into(), nets: vec!["A".into(), "B".into()] }];
    let x = ExtNetMetrics::of(&snap(&b), &cfg).unwrap();
    assert_eq!(x.xnets().nets.len(), 1);
    assert_eq!(
        x.path(pin(&b, "U1", "1"), pin(&b, "U2", "1")),
        Err(ExtPathError::Ambiguous(vec![vec!["R1".to_owned()], vec!["R2".to_owned()]]))
    );
}

#[test]
fn unrouted_leg_and_foreign_pins_are_errors() {
    // The receiver net has no track: the path cannot be measured, and says which net.
    let b = load(
        &text(
            &["DRV", "RCV", "ELSE"],
            &[
                F("U1", 0.0, "", vec![P("1", 0.0, "DRV", "")]),
                F("R1", 12.0, "Series", vec![P("1", -1.0, "DRV", ""), P("2", 1.0, "RCV", "")]),
                F("U2", 30.0, "", vec![P("1", 0.0, "RCV", ""), P("2", 1.0, "ELSE", "")]),
            ],
            &[T("DRV", 0.0, 11.0)],
        ),
        "errors",
    );
    let x = ExtNetMetrics::of(&snap(&b), &series_cfg()).unwrap();
    let (u1, u2, else_pin) = (pin(&b, "U1", "1"), pin(&b, "U2", "1"), pin(&b, "U2", "2"));
    assert!(matches!(x.path(u1, u2), Err(ExtPathError::Unrouted { .. })));
    assert_eq!(x.path(u1, else_pin), Err(ExtPathError::NotOnExtendedNet(else_pin)));
}
