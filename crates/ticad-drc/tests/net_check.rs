//! T3.005: per-net and per-group check scope in the DRC engine.

use std::sync::Mutex;

use ticad_drc::check::{Check, Ctx, Registry, Unit};
use ticad_drc::report::{report, DrcResults, ReportFormat, ReportViolation};
use ticad_drc::{
    changed_group_nets, check_groups, fmt_mm_readout, CheckGroup, DrcOptions, GroupCheck, GroupKind, NetCheck,
    PerGroup, PerNet, Violation,
};
use ticad_geom::CopperIndex;
use ticad_model::diffpair::{DiffPair, PairSource};
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, Reference};
use ticad_model::{Board, NetId, Point};

/// A board with an inferred pair `CLK_P`/`CLK_N`, an explicit pair `USB` (`DP`, `DM`), the
/// matched group `BUS` (`D1`, `D0` and the pair `USB`), a net group `LOOSE` that no matched
/// group uses, and the ungrouped net `GND`.
fn board() -> Board {
    let mut b = Board::new();
    for n in ["GND", "D1", "D0", "CLK_P", "CLK_N", "DP", "DM", "D2"] {
        b.intern_net(n);
    }
    b.diff_pairs.push(DiffPair {
        name: "USB".into(),
        positive: "DP".into(),
        negative: "DM".into(),
        source: PairSource::Explicit,
    });
    b.net_groups.groups.push(NetGroup {
        name: "BUS".into(),
        members: vec![Member::Net("D1".into()), Member::Net("D0".into()), Member::DiffPair("USB".into())],
    });
    b.net_groups.groups.push(NetGroup { name: "LOOSE".into(), members: vec![Member::Net("D2".into())] });
    b.net_groups.matched.push(MatchedGroup {
        group: "BUS".into(),
        measure: Measure::Length,
        reference: Reference::Longest,
        tolerance: 100_000,
    });
    b
}

fn id(b: &Board, n: &str) -> NetId {
    b.net(n).unwrap()
}

/// One violation per net, at a position derived from the net, two per net out of position order.
struct PerNetProbe {
    seen: Mutex<Vec<NetId>>,
}

impl NetCheck for PerNetProbe {
    fn id(&self) -> &'static str {
        "t3005_net_probe"
    }
    fn run_net(&self, ctx: &Ctx<'_>, net: NetId) -> Vec<Violation> {
        self.seen.lock().unwrap().push(net);
        let x = net.0 as i64 * 1_000_000;
        [2, 1]
            .into_iter()
            .map(|k| Violation::new(ctx.board, "t3005_net_probe", "", vec![], Point::new(x, k), None, Some(200_000), Some(150_000)))
            .collect()
    }
}

/// One violation per group, at a position derived from its first net.
struct PerGroupProbe {
    seen: Mutex<Vec<String>>,
}

impl GroupCheck for PerGroupProbe {
    fn id(&self) -> &'static str {
        "t3005_group_probe"
    }
    fn run_group(&self, ctx: &Ctx<'_>, group: &CheckGroup) -> Vec<Violation> {
        self.seen.lock().unwrap().push(group.name.clone());
        let x = group.nets[0].0 as i64 * 1_000_000;
        vec![Violation::new(ctx.board, "t3005_group_probe", group.name.clone(), vec![], Point::new(x, 7), None, None, None)]
    }
}

fn net_probe() -> PerNet<PerNetProbe> {
    PerNet(PerNetProbe { seen: Mutex::new(Vec::new()) })
}

fn group_probe() -> PerGroup<PerGroupProbe> {
    PerGroup(PerGroupProbe { seen: Mutex::new(Vec::new()) })
}

#[test]
fn group_check_runs_once_per_group_in_stable_order() {
    let b = board();
    let groups = check_groups(&b);
    let names: Vec<(GroupKind, &str)> = groups.iter().map(|g| (g.kind, g.name.as_str())).collect();
    // Pairs first (by name: CLK_P inferred, USB explicit), then matched groups; LOOSE is not matched.
    assert_eq!(names, vec![(GroupKind::DiffPair, "CLK_P"), (GroupKind::DiffPair, "USB"), (GroupKind::Matched, "BUS")]);
    let bus = &groups[2];
    let mut want = vec![id(&b, "D1"), id(&b, "D0"), id(&b, "DP"), id(&b, "DM")];
    want.sort();
    assert_eq!(bus.nets, want, "a matched group holds its nets and the nets of its pairs, ascending");

    // The order does not depend on definition order.
    let mut swapped = b.clone();
    swapped.diff_pairs.clear();
    swapped.net_groups.groups.reverse();
    swapped.diff_pairs.push(b.diff_pairs[0].clone());
    assert_eq!(check_groups(&swapped), groups);

    let check = group_probe();
    assert_eq!(check.unit(), Unit::Group);
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let out = check.run(&Ctx::new(&b, &idx, &opts), None);
    let mut seen = check.0.seen.lock().unwrap().clone();
    seen.sort();
    assert_eq!(seen, vec!["BUS".to_string(), "CLK_P".to_string(), "USB".to_string()], "each group exactly once");
    let rules: Vec<&str> = out.iter().map(|v| v.rule.as_str()).collect();
    assert_eq!(rules, vec!["CLK_P", "USB", "BUS"], "output in group order");
}

#[test]
fn incremental_run_rechecks_only_touched_nets_and_their_groups() {
    let b = board();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let mut reg = Registry::new();
    reg.register(net_probe());
    reg.register(group_probe());

    // Probes outside the registry, so their logs can be read back.
    let net = net_probe();
    let group = group_probe();
    let run = |touched: &[NetId]| {
        net.0.seen.lock().unwrap().clear();
        group.0.seen.lock().unwrap().clear();
        let ctx = Ctx::new(&b, &idx, &opts).with_nets(Some(touched));
        let _ = net.run(&ctx, None);
        let _ = group.run(&ctx, None);
        let mut nets = net.0.seen.lock().unwrap().clone();
        nets.sort();
        let mut groups = group.0.seen.lock().unwrap().clone();
        groups.sort();
        (nets, groups)
    };

    // A full run: every net but the unconnected one, every group.
    let ctx = Ctx::new(&b, &idx, &opts);
    let _ = net.run(&ctx, None);
    assert_eq!(net.0.seen.lock().unwrap().len(), b.nets.len() - 1);

    // D0 is in BUS only.
    assert_eq!(run(&[id(&b, "D0")]), (vec![id(&b, "D0")], vec!["BUS".to_string()]));
    // DM is in the pair USB, and through it in BUS.
    assert_eq!(run(&[id(&b, "DM")]), (vec![id(&b, "DM")], vec!["BUS".to_string(), "USB".to_string()]));
    // GND is in no group.
    assert_eq!(run(&[id(&b, "GND")]), (vec![id(&b, "GND")], vec![]));

    // A membership change re-checks the whole group: D2 joins BUS.
    let mut after = b.clone();
    after.net_groups.groups[0].members.push(Member::Net("D2".into()));
    let changed = changed_group_nets(&b, &after);
    let mut want = vec![id(&after, "D0"), id(&after, "D1"), id(&after, "D2"), id(&after, "DP"), id(&after, "DM")];
    want.sort();
    assert_eq!(changed, want);
    assert!(changed_group_nets(&b, &b.clone()).is_empty(), "no change, nothing to re-check");
    // Removing the matched definition changes BUS too (it is no longer a group).
    let mut unmatched = b.clone();
    unmatched.net_groups.matched.clear();
    assert_eq!(changed_group_nets(&b, &unmatched).len(), 4);

    // The registry runs both through the same filter.
    let ctx = Ctx::new(&b, &idx, &opts).with_nets(Some(&changed[..1]));
    let out = reg.run(&ctx, None);
    assert!(out.iter().any(|v| v.kind == "t3005_group_probe" && v.rule == "BUS"));
    assert!(out.iter().filter(|v| v.kind == "t3005_net_probe").all(|v| v.pos.x == changed[0].0 as i64 * 1_000_000));
}

#[test]
fn violation_prints_measured_limit_margin() {
    let b = board();
    let v = Violation::new(&b, "track_width", "w", vec![], Point::ZERO, None, Some(200_000), Some(150_000));
    assert_eq!(v.margin(), Some(50_000));
    let over = Violation::new(&b, "track_width", "w", vec![], Point::ZERO, None, Some(150_000), Some(200_000));
    assert_eq!(over.margin(), Some(50_000), "a maximum rule misses by the same amount");
    assert_eq!(Violation::new(&b, "x", "", vec![], Point::ZERO, None, Some(1), None).margin(), None);

    let desc = v.describe();
    let want = format!(
        "rule {}, actual {}, margin {}",
        fmt_mm_readout(200_000),
        fmt_mm_readout(150_000),
        fmt_mm_readout(50_000)
    );
    assert!(desc.contains(&want), "{desc}");

    let rv = [ReportViolation::from_violation(&b, &v)];
    assert_eq!(rv[0].margin(), Some(50_000));
    let results = DrcResults::new(&b, &rv);
    let json: serde_json::Value = serde_json::from_str(&report(&results, ReportFormat::Json)).unwrap();
    fn find(v: &serde_json::Value) -> Option<&serde_json::Value> {
        match v {
            serde_json::Value::Object(o) if o.get("kind").and_then(|k| k.as_str()) == Some("track_width") => Some(v),
            serde_json::Value::Object(o) => o.values().find_map(find),
            serde_json::Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let entry = find(&json).expect("violation entry");
    assert_eq!(entry["margin_nm"], serde_json::json!(50_000));
    assert!(entry["margin"].is_string());
    let text = report(&results, ReportFormat::Text);
    assert!(text.contains(" margin="), "{text}");
    let html = report(&results, ReportFormat::Html);
    assert!(html.contains("<th>Margin</th>"), "{html}");
}

#[test]
fn net_and_group_checks_identical_at_1_and_8_threads() {
    let mut b = board();
    for i in 0..200 {
        b.intern_net(&format!("SIG{i}"));
    }
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let run = |threads: usize| {
        rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| {
            let mut reg = Registry::new();
            reg.register(net_probe());
            reg.register(group_probe());
            let ctx = Ctx::new(&b, &idx, &opts);
            let direct_net = net_probe().run(&ctx, None);
            let direct_group = group_probe().run(&ctx, None);
            (reg.run(&ctx, None), direct_net, direct_group)
        })
    };
    let one = run(1);
    let eight = run(8);
    assert_eq!(one, eight);
    // The adapter's own output is by net, then position.
    let keys: Vec<(i64, i64)> = one.1.iter().map(|v| (v.pos.x, v.pos.y)).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    assert_eq!(one.1.len(), 2 * (b.nets.len() - 1));
    assert_eq!(one.2.len(), 3);
}
