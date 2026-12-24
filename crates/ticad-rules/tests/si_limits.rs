//! Signal integrity limits as design rules (REQ_RUL_141): stored, resolved per net and written
//! back. ticad does not check them.
use serde_json::json;
use ticad_model::read::{apply_settings, from_sexpr};
use ticad_model::Board;
use ticad_project::settings_from_json;
use ticad_rules::file::parse_rules_checked;
use ticad_rules::si_limits::SiLimits;
use ticad_rules::{write_rules, MinOptMax, Resolver, RuleKind, RuleSet};
use ticad_sexpr::parse;

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "CLK0") (net 2 "CLK1") (net 3 "DATA")
)"#;

const RULES: &str = r#"(version 1)

# Signal integrity limits of the clock class.
(rule "clock si"
  (condition "A.NetClass == 'clock'")
  (constraint overshoot (max 0.5V))
  (constraint undershoot (max 0.3V))
  (constraint slope (min 1V/ns) (max 4.5V/ns))
  (constraint flight_time (max 600ps)))

(rule "clk1 tighter"
  (condition "A.NetName == 'CLK1'")
  (constraint overshoot (max 0.25V))
  (constraint flight_time (min 100ps) (max 450ps)))
"#;

fn board() -> Board {
    let mut b = from_sexpr(&parse(PCB).unwrap()).unwrap();
    let pro = json!({"net_settings": {
        "classes": [{"name": "Default"}, {"name": "clock", "priority": 0}],
        "netclass_patterns": [{"netclass": "clock", "pattern": "CLK*"}]
    }});
    apply_settings(&mut b, &settings_from_json(&pro));
    b.custom_rules = RULES.to_owned();
    b
}

fn limit(min: Option<i64>, max: Option<i64>) -> MinOptMax {
    MinOptMax { min, opt: None, max }
}

// req: REQ_RUL_141
#[test]
fn req_rul_141_si_limits_stored_resolved_and_round_trip() {
    let b = board();
    let res = Resolver::new(&b);
    let of = |name: &str| res.si_limits(&b, b.net(name).expect(name));
    // Volts are stored in microvolts, slopes in microvolts per nanosecond, times in picoseconds.
    let clk0 = SiLimits {
        overshoot: limit(None, Some(500_000)),
        undershoot: limit(None, Some(300_000)),
        slope: limit(Some(1_000_000), Some(4_500_000)),
        flight_time: limit(None, Some(600)),
    };
    assert_eq!(of("CLK0"), clk0);
    // The later net rule wins for the kinds it sets; the class rule still gives the others.
    let clk1 = SiLimits { overshoot: limit(None, Some(250_000)), flight_time: limit(Some(100), Some(450)), ..clk0 };
    assert_eq!(of("CLK1"), clk1);
    assert_eq!(of("DATA"), SiLimits::default());

    // The file as read is written back byte for byte.
    let rs = RuleSet::parse(RULES);
    assert_eq!(write_rules(&rs), RULES);

    // Rules written from scratch keep every value and unit, and are stable.
    let fresh = write_rules(&RuleSet(rs.0.clone(), Default::default()));
    for text in ["(max 0.25V)", "(max 0.3V)", "(min 1V/ns)", "(max 4.5V/ns)", "(min 100ps)"] {
        assert!(fresh.contains(text), "{text} missing from {fresh}");
    }
    let again = RuleSet::parse(&fresh);
    assert_eq!(again, rs);
    assert_eq!(write_rules(&again), fresh);
}

// req: REQ_RUL_141
#[test]
fn req_rul_141_si_limit_with_the_wrong_unit_is_reported() {
    for bad in ["overshoot (max 1mm)", "overshoot (max 5ps)", "slope (min 1V)", "flight_time (max 1ns)", "undershoot (max 100mV)"] {
        let (rules, errors) = parse_rules_checked(&format!("(rule \"bad\" (constraint {bad}))"));
        assert!(rules.is_empty(), "{bad}: {rules:?}");
        assert_eq!(errors.len(), 1, "{bad}");
    }
    // A bare number is in the constraint's own unit.
    let (rules, errors) = parse_rules_checked("(rule \"bare\" (constraint overshoot (max 2)))");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(rules[0].kind, RuleKind::Overshoot);
    assert_eq!(rules[0].constraint(&RuleKind::Overshoot).and_then(|v| v.max), Some(2_000_000));
}
