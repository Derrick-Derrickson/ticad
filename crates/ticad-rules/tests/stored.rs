//! Stored-only rules: via protection by scope (ARCH_RULE_001).
use ticad_model::read::from_sexpr;
use ticad_rules::stored::{stored_rules, via_protection, ViaProtection};
use ticad_sexpr::parse;

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "") (net 1 "VCC") (net 2 "SIG")
  (via (at 1 1) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at 2 2) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000102"))
  (via (at 3 3) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 0) (uuid "00000000-0000-0000-0000-000000000103"))
)"#;

const RULES: &str = "(rule \"vcc plugged\" (condition \"A.NetName == 'VCC'\") (constraint via_tenting (value plugged)))
(rule \"sig tented\" (condition \"A.NetName == 'SIG'\") (constraint via_tenting (value tented)))";

// req: REQ_RUL_078
#[test]
fn req_rul_078_scope_sets_via_tenting() {
    let mut b = from_sexpr(&parse(PCB).unwrap()).unwrap();
    b.custom_rules = RULES.to_owned();
    let rules = stored_rules(&b);
    // Two scopes, two protections: VCC vias are plugged, SIG vias tented.
    assert_eq!(via_protection(&rules, &b, 0), Some(ViaProtection::Plugged));
    assert_eq!(via_protection(&rules, &b, 1), Some(ViaProtection::Tented));
    // A via no rule covers has no stored protection, and an index past the vias has none.
    assert_eq!(via_protection(&rules, &b, 2), None);
    assert_eq!(via_protection(&rules, &b, 9), None);
}
