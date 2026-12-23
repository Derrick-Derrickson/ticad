//! Rule inspector commands (REQ_UI_142, REQ_UI_143, REQ_RUL_173, REQ_RUL_174): `rules.explain_clearance`,
//! `rules.explain_item` and `rules.precedence` print the resolver's own trace (T1.122). Each reply
//! goes through the parity kit, so the registry, tl and MCP give the same text and change nothing.
//! The boards are copies in temp dirs, which the test removes, also when it fails.

use std::path::{Path, PathBuf};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::board::Board;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_rules::precedence::{self, ORDER};
use ticad_rules::Resolver;
use ticad_testkit::{corpus, parity_reply};

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the corpus board `name` (and the files beside it) into a temp dir; returns the dir and
/// the board file in it. The corpus itself is never opened for editing.
fn corpus_copy(name: &str, tag: &str) -> (TempDir, PathBuf) {
    let src = corpus(name);
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_rules_explain_{}_{tag}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    for e in std::fs::read_dir(src.parent().unwrap()).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_file() {
            std::fs::copy(e.path(), dir.0.join(e.file_name())).unwrap();
        }
    }
    let pcb = dir.0.join(src.file_name().unwrap());
    (dir, pcb)
}

fn open(pcb: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(pcb).unwrap();
    e
}

/// The parameters of `rules.explain_clearance`; an empty `layer` is left out.
fn clearance_params(a: &str, c: &str, layer: &str) -> Params {
    let p = Params::new().text("a", a).text("b", c);
    if layer.is_empty() {
        p
    } else {
        p.text("layer", layer)
    }
}

/// The step lines of an explain reply: `    N. <level>: ...`, in the order printed.
fn step_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("    ") && l.trim_start().split_once('.').is_some_and(|(n, _)| n.parse::<usize>().is_ok()))
        .collect()
}

/// The header lines of an explain-clearance reply, one per layer: `<layer>: <value> mm from ...`.
fn layer_headers(text: &str) -> Vec<&str> {
    text.lines().filter(|l| !l.starts_with(' ') && l.contains(" mm from ")).collect()
}

/// Two pads of different footprints that share at least two copper layers, as `reference.number`,
/// with the copper layers they share.
fn multi_layer_pads(b: &Board) -> (String, String, Vec<LayerId>) {
    let copper = b.copper_stack();
    let copper_of = |s: LayerSet| -> Vec<LayerId> { s.iter().filter(|l| copper.contains(l)).collect() };
    let mut found: Vec<(usize, String, LayerSet)> = Vec::new();
    for (i, fp) in b.footprints.iter().enumerate() {
        for p in &fp.pads {
            if copper_of(p.layers).len() >= 2 {
                found.push((i, format!("{}.{}", fp.reference, p.number), p.layers));
            }
        }
    }
    for x in &found {
        for y in &found {
            let shared = copper_of(x.2.intersect(y.2));
            if x.0 != y.0 && shared.len() >= 2 {
                return (x.1.clone(), y.1.clone(), shared);
            }
        }
    }
    panic!("no two pads of different footprints share two copper layers");
}

// req: REQ_UI_142
#[test]
fn req_ui_142_explain_clearance_names_the_winning_rule() {
    let (_dir, pcb) = corpus_copy("vme-wren", "ui142");
    // DDR4_CMD pad IC13.K2 against IC94.1: the custom rule clearance_under_fpga supplies the value.
    let text = parity_reply(&pcb, "rules.explain_clearance", clearance_params("IC13.K2", "IC94.1", "F.Cu"));
    assert!(
        layer_headers(&text).iter().any(|l| l.ends_with("0.1 mm from clearance_under_fpga (custom rule (later rule in priority order wins))")),
        "the winning rule is not named:\n{text}"
    );
    // The same pair with the rule's own net class in the other direction gives the same answer.
    let rev = parity_reply(&pcb, "rules.explain_clearance", clearance_params("IC94.1", "IC13.K2", "F.Cu"));
    assert_eq!(layer_headers(&rev), layer_headers(&text));
    // A pair that no custom rule touches names the board minimum instead.
    let plain = parity_reply(&pcb, "rules.explain_clearance", clearance_params("R337.1", "R374.2", "F.Cu"));
    assert!(layer_headers(&plain).iter().any(|l| l.contains(" mm from board minimum clearance ")), "{plain}");
}

// req: REQ_UI_143
#[test]
fn req_ui_143_explain_shows_resolution_steps() {
    let (_dir, pcb) = corpus_copy("vme-wren", "ui143");
    let text = parity_reply(&pcb, "rules.explain_clearance", clearance_params("IC13.K2", "IC94.1", "F.Cu"));
    let steps = step_lines(&text);
    assert_eq!(steps.len(), ORDER.len(), "one step per precedence level:\n{text}");
    for (i, level) in ORDER.iter().enumerate() {
        let want = format!("{}. {}:", i + 1, level.name());
        assert!(steps[i].trim_start().starts_with(&want), "step {} out of order: {}", i + 1, steps[i]);
    }
    // The custom rule is consulted second and is the step that supplies the value.
    assert!(steps[1].ends_with("0.1 mm, used"), "{}", steps[1]);
    assert!(steps[2..].iter().all(|s| s.ends_with("not used")), "{text}");
    // The precedence command prints the same order, through the same parity kit.
    let order = parity_reply(&pcb, "rules.precedence", Params::new());
    assert_eq!(order, precedence::describe());
}

// req: REQ_RUL_173
#[test]
fn req_rul_173_explain_clearance_command_per_layer() {
    let (_dir, pcb) = corpus_copy("vme-wren", "rul173");
    let e = open(&pcb);
    let b = e.board().unwrap();
    let (a, c, shared) = multi_layer_pads(b);
    // One block per shared layer, each with its value, source and the rules considered.
    let text = parity_reply(&pcb, "rules.explain_clearance", clearance_params(&a, &c, ""));
    assert_eq!(layer_headers(&text).len(), shared.len(), "one block per shared layer:\n{text}");
    assert_eq!(text.lines().filter(|l| l.starts_with("  rules considered:")).count(), shared.len(), "{text}");
    // The layer argument limits the answer to one layer, given as its copper index (L<n>).
    let n = b.copper_stack().iter().position(|&l| l == shared[0]).unwrap() + 1;
    let one = parity_reply(&pcb, "rules.explain_clearance", clearance_params(&a, &c, &format!("L{n}")));
    assert_eq!(layer_headers(&one).len(), 1, "{one}");
    assert!(layer_headers(&one)[0].starts_with(&format!("{}:", b.layer_name(shared[0]))), "{one}");
}

// req: REQ_RUL_174
#[test]
fn req_rul_174_explain_item_lists_every_rule() {
    let (_dir, pcb) = corpus_copy("vme-wren", "rul174");
    let text = parity_reply(&pcb, "rules.explain_item", Params::new().text("target", "IC13.K2").text("layer", "F.Cu"));
    let kinds: Vec<&str> = text.lines().filter(|l| !l.starts_with(' ') && l.contains(": min ")).collect();
    // Every rule kind that applies to the pad is listed with its resolved minimum, preferred value
    // and winning source; the rule kinds of the board's own custom rules are among them.
    for kind in ["track_width:", "via_diameter:", "hole_size:", "clearance:"] {
        assert!(kinds.iter().any(|l| l.starts_with(kind)), "{kind} not listed:\n{text}");
    }
    assert!(
        kinds.iter().any(|l| l.starts_with("via_diameter:") && l.contains("from clearance_under_fpga")),
        "the winning source of via_diameter is not named:\n{text}"
    );
    // The rules considered for a kind come with a verdict, in priority order.
    assert!(text.contains("    clearance_under_fpga: applied"), "{text}");
    // The kind filter keeps one kind; the limit caps the rules listed per kind.
    let one = parity_reply(&pcb, "rules.explain_item", Params::new().text("target", "IC13.K2").text("kind", "track_width").text("limit", "1"));
    assert_eq!(one.lines().filter(|l| !l.starts_with(' ') && l.contains(": min ")).count(), 1, "{one}");
    assert!(one.contains("    ... "), "the limit should count the rules it does not list:\n{one}");
    // Every rule kind the resolver finds for the pad on F.Cu is one line of the full answer.
    let e = open(&pcb);
    let b = e.board().unwrap();
    let fp = b.footprints.iter().position(|f| f.reference == "IC13").unwrap();
    let pad = b.footprints[fp].pads.iter().position(|p| p.number == "K2").unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let item = idx.items.iter().find(|c| c.item == ticad_geom::ItemRef::Pad { fp: fp as u32, pad: pad as u32 }).unwrap();
    let resolved = Resolver::new(b).explain_item(b, ticad_rules::resolver::copper_subject(item), e.layer("F.Cu").ok());
    assert_eq!(kinds.len(), resolved.len(), "{text}");
}

// req: REQ_RUL_141
#[test]
fn req_rul_141_rule_add_reads_si_limits_in_their_units() {
    let (_dir, pcb) = corpus_copy("vme-wren", "rul141");
    let mut e = open(&pcb);
    e.set_dispatch(std::sync::Arc::new(ticad_edit::commands::registry()));
    let add = |e: &mut Engine, name: &str, kind: &str, values: &str| {
        e.invoke("rule.add", Params::new().text("name", name).text("kind", kind).text("values", values))
    };
    for (name, kind, values) in [
        ("si_over", "overshoot", "max=0.5"),
        ("si_under", "undershoot", "max=0.3V"),
        ("si_slope", "slope", "min=1V/ns max=4.5"),
        ("si_time", "flight_time", "max=600"),
    ] {
        let r = add(&mut e, name, kind, values);
        assert!(!r.is_error, "{kind}: {}", r.text);
    }
    let text = e.board().unwrap().custom_rules.clone();
    for want in ["(max 0.5V)", "(max 0.3V)", "(min 1V/ns) (max 4.5V/ns)", "(max 600ps)"] {
        assert!(text.contains(want), "{want} missing from the rule file");
    }
    let bad = add(&mut e, "si_bad", "flight_time", "max=1ns");
    assert!(bad.is_error && bad.text.contains("is not a value in ps"), "{}", bad.text);
    assert_eq!(e.board().unwrap().custom_rules, text);

    let shown = e.invoke("rules.explain_item", Params::new().text("target", "IC13.K2"));
    assert!(!shown.is_error, "{}", shown.text);
    for want in [
        "overshoot: min - max 0.5V",
        "slope: min 1V/ns max 4.5V/ns",
        "flight_time: min - max 600ps",
    ] {
        assert!(shown.text.contains(want), "{want} missing from {}", shown.text);
    }
}
