use serde_json::json;
use ticad_model::{read::apply_settings, Board, NetId};
use ticad_project::settings_from_json;
use ticad_geom::ItemRef;
use ticad_rules::netclass::{classes_of, effective};
use ticad_rules::{Resolver, Subject};

fn board(nets: &[&str], pro: serde_json::Value) -> Board {
    let mut b = Board::default();
    b.nets = std::iter::once("").chain(nets.iter().copied()).map(str::to_owned).collect::<Vec<_>>().into();
    apply_settings(&mut b, &settings_from_json(&pro));
    b
}

fn id(b: &Board, n: &str) -> NetId {
    NetId(b.nets.iter().position(|x| x == n).unwrap() as u32)
}

fn names(b: &Board, n: &str) -> Vec<String> {
    classes_of(b, n).into_iter().map(|i| b.rules.netclasses()[i].name.clone()).collect()
}

// req: REQ_RUL_027
#[test]
fn req_rul_027_net_class_parameters_round_trip() {
    let pro = json!({"net_settings": {"classes": [{
        "name": "Default", "clearance": 0.2, "track_width": 0.25, "via_diameter": 0.6, "via_drill": 0.3,
        "microvia_diameter": 0.3, "microvia_drill": 0.1, "diff_pair_width": 0.2, "diff_pair_gap": 0.25,
        "diff_pair_via_gap": 0.25, "priority": 2147483647
    }]}});
    let s = settings_from_json(&pro);
    // `to_json` is the typed-settings helper; the engine's netclass writer (structure.rs) edits
    // the `.kicad_pro` JSON in place, so keys it does not manage (microvia, diff pair) are kept
    // as read. This checks the typed read/write pair, not the engine's writer.
    let again = settings_from_json(&json!({"net_settings": {"classes": [s.net_classes[0].to_json()]}}));
    assert_eq!(s, again);
    let b = board(&[], pro);
    let c = &b.rules.netclasses()[0];
    assert_eq!(
        [c.clearance, c.track_width, c.via_diameter, c.via_drill, c.microvia_diameter, c.microvia_drill, c.diff_pair_width, c.diff_pair_gap, c.diff_pair_via_gap],
        [200_000, 250_000, 600_000, 300_000, 300_000, 100_000, 200_000, 250_000, 250_000].map(Some)
    );
}

// req: REQ_RUL_028
#[test]
fn req_rul_028_net_in_two_classes_resolves_by_priority() {
    let mk = |pa: i64, pb: i64| {
        json!({"net_settings": {
            "classes": [
                {"name": "Default", "clearance": 0.2, "track_width": 0.25, "via_diameter": 0.6, "via_drill": 0.3, "priority": 2147483647},
                {"name": "Power", "clearance": 0.4, "track_width": 0.8, "priority": pa},
                {"name": "HV", "clearance": 0.6, "priority": pb}
            ],
            "netclass_assignments": {"VBUS": ["Power", "HV"]}
        }})
    };
    let b = board(&["VBUS"], mk(0, 1));
    assert_eq!(names(&b, "VBUS"), ["Power", "HV", "Default"]);
    let e = effective(&b, id(&b, "VBUS")).unwrap();
    // Clearance from the best class; track width Power; via size inherited from Default.
    assert_eq!((e.clearance, e.track_width, e.via_diameter), (400_000, 800_000, 600_000));
    assert_eq!(b.net_clearance(id(&b, "VBUS")), 400_000);
    // The consumers (rules resolver, router) see the same values, not the raw best class.
    let vbus = id(&b, "VBUS");
    let r = Resolver::new(&b);
    let sub = |i| Subject { item: ItemRef::Track(i), net: vbus, prims: &[] };
    assert_eq!(r.clearance(&b, sub(0), sub(1), None), 400_000);
    // Swap priorities: HV wins clearance, Power still the only one with a width.
    let b = board(&["VBUS"], mk(1, 0));
    assert_eq!(names(&b, "VBUS"), ["HV", "Power", "Default"]);
    let e = effective(&b, id(&b, "VBUS")).unwrap();
    assert_eq!((e.name, e.clearance, e.track_width), ("HV", 600_000, 800_000));
    // Best class (Power at priority 0) leaves clearance unset: the resolver falls through to HV.
    let b = board(&["VBUS"], json!({"net_settings": {
        "classes": [{"name": "Default", "clearance": 0.2, "priority": 2147483647},
                    {"name": "Power", "track_width": 0.8, "priority": 0},
                    {"name": "HV", "clearance": 0.6, "priority": 1}],
        "netclass_assignments": {"VBUS": ["Power", "HV"]}}}));
    let vbus = id(&b, "VBUS");
    let r = Resolver::new(&b);
    let sub = |i| Subject { item: ItemRef::Track(i), net: vbus, prims: &[] };
    assert_eq!(b.netclass_for(vbus).unwrap().clearance, None);
    assert_eq!(r.clearance(&b, sub(0), sub(1), None), 600_000);
}

// req: REQ_RUL_029
#[test]
fn req_rul_029_pattern_assignment_wildcard_and_regex() {
    let pro = json!({"net_settings": {
        "classes": [
            {"name": "Default", "clearance": 0.2, "track_width": 0.25, "priority": 2147483647},
            {"name": "Diff", "clearance": 0.15, "priority": 0},
            {"name": "Data", "clearance": 0.3, "priority": 1}
        ],
        "netclass_patterns": [
            {"netclass": "Diff", "pattern": "/USB*"},
            {"netclass": "Data", "pattern": "/D[0-9]{1,2}"},
            {"netclass": "Data", "pattern": ".*(SDA|SCL)"},
            {"netclass": "Diff", "pattern": "(broken"}
        ]
    }});
    let b = board(&["/USB_DP", "/D7", "/D123", "/I2C_SDA", "GND", "(broken"], pro);
    assert_eq!(names(&b, "/USB_DP"), ["Diff", "Default"]);
    assert_eq!(names(&b, "/D7"), ["Data", "Default"]);
    assert_eq!(names(&b, "/D123"), ["Default"]);
    assert_eq!(names(&b, "/I2C_SDA"), ["Data", "Default"]);
    assert_eq!(names(&b, "GND"), ["Default"]);
    // An invalid expression still works as a wildcard (KiCad tries both): its own text matches.
    assert_eq!(names(&b, "(broken"), ["Diff", "Default"]);
    // Regexes are anchored to the whole name, as KiCad does.
    assert_eq!(names(&b, "x/D7"), ["Default"]);
    // Both a wildcard and a regex match: priority decides, repeatably.
    let b = board(&["/USB_SDA"], json!({"net_settings": {"classes": [
        {"name": "Default"}, {"name": "A", "priority": 5}, {"name": "B", "priority": 3}],
        "netclass_patterns": [{"netclass": "A", "pattern": "/USB*"}, {"netclass": "B", "pattern": ".*SDA"}]}}));
    for _ in 0..3 {
        assert_eq!(names(&b, "/USB_SDA"), ["B", "A", "Default"]);
    }
}

/// An explicit 0 is a value (only an absent key falls through), and the per-net table follows
/// edits of the rules and of the net list.
#[test]
fn explicit_zero_is_kept_and_the_net_table_follows_edits() {
    let pro = json!({"net_settings": {
        "classes": [{"name": "Default", "clearance": 0.2, "track_width": 0.25, "priority": 2147483647},
                    {"name": "Tight", "clearance": 0.0, "priority": 0}],
        "netclass_patterns": [{"netclass": "Tight", "pattern": "T*"}]}});
    let s = settings_from_json(&pro);
    assert_eq!((s.net_classes[1].clearance, s.net_classes[1].track_width), (Some(0.0), None));
    let mut b = board(&["T1", "GND"], pro);
    let t1 = id(&b, "T1");
    assert_eq!(b.net_clearance(t1), 0);
    assert_eq!(b.net_track_width(t1), 250_000);
    assert_eq!(b.net_clearance(id(&b, "GND")), 200_000);
    // A net added after the first lookup gets its classes.
    let t2 = b.intern_net("T2");
    assert_eq!(b.netclass_for(t2).unwrap().name, "Tight");
    // Editing a class through the rules is seen by the next lookup (no stale table).
    std::sync::Arc::make_mut(&mut b.rules).netclasses_mut()[1].patterns[0] = "G*".into();
    std::sync::Arc::make_mut(&mut b.rules).netclasses_mut()[1].clearance = Some(100_000);
    assert_eq!(b.net_clearance(t1), 200_000);
    assert_eq!(b.net_clearance(id(&b, "GND")), 100_000);
    std::sync::Arc::make_mut(&mut b.rules).net_to_class_mut().insert("T1".into(), vec![1]);
    assert_eq!(names(&b, "T1"), ["Tight", "Default"]);
    assert_eq!(b.net_clearance(t1), 100_000);
    // A clone resolves the same; whole new rules are picked up too.
    let c = b.clone();
    assert_eq!(c.net_clearance(t1), 100_000);
    b.rules = Default::default();
    assert_eq!(b.net_clearance(t1), b.rules.clearance);
}
