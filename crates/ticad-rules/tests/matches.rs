//! T3.010: the objects a rule scope matches, and rules whose scope matches nothing
//! (REQ_RUL_018, REQ_RUL_020, ARCH_RULE_004). The commands and the DRC warning are tested in
//! `ticad-edit/tests/rule_scope.rs`.

use std::path::PathBuf;

use ticad_geom::ItemIndex;
use ticad_model::{Board, ItemKind};
use ticad_rules::matches::{all, matches, matches_any, unreachable, uuid_of};
use ticad_rules::parse_rules;
use ticad_rules::scope::Expr;

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        if dir.join("corpus/boards").is_dir() {
            let p = dir.join("corpus/boards").join(rel);
            return p.exists().then_some(p);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn load(rel: &str) -> Option<(Board, ItemIndex)> {
    let Some(p) = corpus(rel) else {
        eprintln!("corpus board {rel} not available, skipping");
        return None;
    };
    let (b, _) = ticad_model::load(p).unwrap();
    let ix = ItemIndex::build(&b);
    Some((b, ix))
}

fn on_threads<T: Send>(n: usize, f: impl FnOnce() -> T + Send) -> T {
    rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap().install(f)
}

#[test]
fn matches_identical_at_1_and_8_threads() {
    let Some((b, ix)) = load("vme-wren/vme-wren.kicad_pcb") else { return };
    let text = std::fs::read_to_string(corpus("vme-wren/vme-wren.kicad_dru").unwrap()).unwrap();
    let rules = parse_rules(&text);
    let mut scopes: Vec<Expr> = rules.iter().filter_map(|r| r.condition.clone()).collect();
    scopes.extend(["A.Type == 'Via'", "A.Type == 'Pad' || A.Type == 'Zone'", "A.NetName == 'GND'"].map(|s| Expr::parse(s).unwrap()));
    assert!(scopes.len() > 5);
    let mut nonempty = 0;
    for e in &scopes {
        let one = on_threads(1, || matches(e, &b, &ix));
        let eight = on_threads(8, || matches(e, &b, &ix));
        assert_eq!(one, eight, "{e:?}");
        assert!(one.windows(2).all(|w| w[0] < w[1]), "sorted, without repeats");
        assert_eq!(matches_any(e, &b, &ix), !one.is_empty());
        nonempty += usize::from(!one.is_empty());
    }
    assert!(nonempty >= scopes.len() / 2, "most corpus scopes match something: {nonempty} of {}", scopes.len());
    assert_eq!(on_threads(1, || all(&b, &ix)), on_threads(8, || all(&b, &ix)));
}

#[test]
fn scope_matches_exactly_the_objects_it_names() {
    let Some((b, ix)) = load("pic_programmer/pic_programmer.kicad_pcb") else { return };
    let ids = |s: &str| matches(&Expr::parse(s).unwrap(), &b, &ix);

    // Every track, and nothing else.
    let tracks = ids("A.Type == 'Track'");
    assert_eq!(tracks.len(), b.tracks.len());
    assert!(tracks.iter().all(|id| id.kind == ItemKind::Track));

    // The pads of one footprint.
    let fp = b.footprints.iter().find(|f| f.pads.len() > 2).unwrap();
    let pads = ids(&format!("A.Type == 'Pad' && A.Reference == '{}'", fp.reference));
    assert_eq!(pads.len(), fp.pads.len(), "{}", fp.reference);
    let uuids: Vec<&str> = pads.iter().map(|id| uuid_of(&b, *id).unwrap()).collect();
    for p in &fp.pads {
        assert!(uuids.contains(&p.uuid.as_str()));
    }

    // A two-object condition matches an object that can be either side of the pair.
    let net = b.tracks.iter().map(|t| b.net_name(t.net).to_owned()).find(|n| !n.is_empty()).unwrap();
    let pair = ids(&format!("A.Type == 'Track' && B.NetName == '{net}'"));
    assert_eq!(pair.len(), b.tracks.len() + ids(&format!("A.NetName == '{net}'")).iter().filter(|id| id.kind != ItemKind::Track).count());

    // A net that does not exist matches nothing.
    assert!(ids("A.NetName == 'NO_SUCH_NET'").is_empty());
    assert!(all(&b, &ix).len() >= b.tracks.len() + b.footprints.len());
}

#[test]
fn unreachable_lists_enabled_rules_that_match_nothing() {
    let Some((b, ix)) = load("pic_programmer/pic_programmer.kicad_pcb") else { return };
    let rules = parse_rules(
        r#"(version 1)
(rule "nothing" (constraint clearance (min 0.3mm)) (constraint track_width (min 0.3mm)) (condition "A.NetName == 'NO_SUCH_NET'"))
(rule "tracks" (constraint track_width (min 0.2mm)) (condition "A.Type == 'Track'"))
(rule "everything" (constraint clearance (min 0.1mm)))
(rule "off" (enabled no) (constraint clearance (min 0.3mm)) (condition "A.NetName == 'ALSO_MISSING'"))
(rule "shadowed" (constraint track_width (min 0.1mm)) (condition "A.Type == 'Track'"))
"#,
    );
    let found = unreachable(&rules, &b, &ix);
    // Once per rule (not per constraint); the disabled rule and the shadowed one are not listed.
    assert_eq!(found.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["nothing"]);
    assert!(found[0].condition.contains("NO_SUCH_NET"), "{}", found[0].condition);
    let w = found[0].warning();
    assert!(w.starts_with("warning: rule 'nothing' matches no object") && w.contains("check its condition or disable it"), "{w}");
}

#[test]
fn corpus_rules_all_match_something() {
    // Every rule of the corpus rule files matches objects on its board, including the length
    // rules gated by `fromTo`, which ticad does not evaluate and so must not call unreachable.
    for name in ["vme-wren", "jetson-agx-thor-baseboard"] {
        let Some((b, ix)) = load(&format!("{name}/{name}.kicad_pcb")) else { continue };
        let rules = parse_rules(&std::fs::read_to_string(corpus(&format!("{name}/{name}.kicad_dru")).unwrap()).unwrap());
        assert!(!rules.is_empty());
        let t = std::time::Instant::now();
        let found = unreachable(&rules, &b, &ix);
        assert!(found.is_empty(), "{name}: {found:?}");
        eprintln!("{name}: {} rules checked in {:?}", rules.len(), t.elapsed());
    }
}
