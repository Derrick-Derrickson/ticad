//! T3.183: footprints updated or changed by a filter (`ticad_lib::global_update`,
//! `footprint.update_matching`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_testkit::{parity_run, standard_registry};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A library footprint whose two pads are `width` mm wide.
fn library_source(name: &str, width: f64) -> String {
    format!(
        r#"(footprint "{name}" (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -3 0) (layer "F.Fab"))
  (property "Value" "{name}" (at 0 3 0) (layer "F.Fab"))
  (pad "1" smd rect (at -2 0) (size {width} 1) (layers "F.Cu" "F.Mask"))
  (pad "2" smd rect (at 2 0) (size {width} 1) (layers "F.Cu" "F.Mask")))
"#
    )
}

/// Footprint `n`: a part placed from `lib` before the library widened its pads.
fn placed(n: usize, reference: &str, value: &str, lib: &str, back: bool) -> String {
    let l = if back { "B" } else { "F" };
    let id = |k: usize| format!("(uuid \"00000000-0000-0000-{k:04}-{n:012}\")");
    let y = 10 * n;
    let justify = if back { " (effects (justify mirror))" } else { "" };
    format!(
        r#"  (footprint "{lib}" (layer "{l}.Cu") {own} (at 50 {y})
    (property "Reference" "{reference}" (at 0 -3 0) (layer "{l}.Fab") {r}{justify})
    (property "Value" "{value}" (at 0 3 0) (layer "{l}.Fab") {v}{justify})
    (pad "1" smd rect (at -2 0) (size 1 1) (layers "{l}.Cu" "{l}.Mask") (net 1 "A") {p1})
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "{l}.Cu" "{l}.Mask") (net 2 "B") {p2}))
"#,
        own = id(0),
        r = id(1),
        v = id(2),
        p1 = id(3),
        p2 = id(4),
    )
}

/// R1, R2, R3 (on the back) and C1, the resistors from `TestLib:Part` and the capacitor from
/// `TestLib:Cap`; R1, R3 and C1 have the value 4k7. Beside the board is the library, with the
/// wider `Part` and `Cap` and the other footprint `Big`.
fn fixture() -> (TempDir, PathBuf) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-global-fp-{}-{id}", std::process::id())));
    let lib = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    for (name, width) in [("Part", 2.0), ("Cap", 2.0), ("Big", 3.0)] {
        std::fs::write(lib.join(format!("{name}.kicad_mod")), library_source(name, width)).unwrap();
    }
    let footprints = [
        placed(1, "R1", "4k7", "TestLib:Part", false),
        placed(2, "R2", "10k", "TestLib:Part", false),
        placed(3, "R3", "4k7", "TestLib:Part", true),
        placed(4, "C1", "4k7", "TestLib:Cap", false),
    ]
    .concat();
    let board = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &board,
        format!(
            r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (35 "F.Fab" user) (33 "B.Fab" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
{footprints})
"#
        ),
    )
    .unwrap();
    (dir, board)
}

struct Bench {
    _dir: TempDir,
    engine: Engine,
}

impl Bench {
    fn new() -> Bench {
        let (dir, board) = fixture();
        let mut engine = Engine::new();
        engine.open(&board).unwrap();
        Bench { _dir: dir, engine }
    }

    fn invoke(&mut self, params: Params) -> Reply {
        registry().invoke(&mut self.engine, "footprint.update_matching", params)
    }

    fn ok(&mut self, params: Params) -> String {
        let reply = self.invoke(params);
        assert!(!reply.is_error, "{}", reply.text);
        reply.text
    }

    /// Library identifier and width of pad 1 in nanometres.
    fn state(&self, reference: &str) -> (String, i64) {
        let board = self.engine.board().unwrap();
        let f = board.footprint(reference).unwrap();
        (f.lib_id.clone(), f.pads[0].size.0)
    }

    fn steps(&mut self) -> usize {
        self.engine.s().unwrap().history().len()
    }

    /// The references whose pad 1 is no longer the 1 mm the board came with.
    fn changed(&self) -> Vec<&'static str> {
        ["R1", "R2", "R3", "C1"].into_iter().filter(|r| self.state(r).1 != 1_000_000).collect()
    }

    fn undo(&mut self) {
        let reply = registry().invoke(&mut self.engine, "edit.undo", Params::new());
        assert!(!reply.is_error, "{}", reply.text);
        assert_eq!(self.changed(), Vec::<&str>::new(), "one undo step brings all back");
    }
}

fn filter(expr: &str) -> Params {
    Params::new().text("filter", expr)
}

fn yes(p: Params, name: &str) -> Params {
    p.with(name, Value::Bool(true))
}

// req: REQ_UI_161
#[test]
fn req_ui_161_update_all_components_matching_filter() {
    let mut bench = Bench::new();
    // Reference, value, library identifier, footprint name and side, alone and together.
    let cases: [(&str, &[&str]); 6] = [
        ("Reference == 'R*' && Value == '4k7'", &["R1", "R3"]),
        ("Value == '10k'", &["R2"]),
        ("Library_Id == 'TestLib:Cap'", &["C1"]),
        ("Footprint == '*:Pa*'", &["R1", "R2", "R3"]),
        ("Layer == 'B.Cu'", &["R3"]),
        ("", &["R1", "R2", "R3", "C1"]),
    ];
    for (expr, expected) in cases {
        let text = bench.ok(filter(expr));
        assert!(text.contains(&format!("updated {} footprint(s)", expected.len())), "{expr}: {text}");
        assert_eq!(bench.changed(), expected, "{expr}");
        assert_eq!(bench.steps(), 1, "{expr}: one commit");
        bench.undo();
    }

    // The selection narrows what the query matches.
    let uuid = |b: &Bench, r: &str| b.engine.board().unwrap().footprint(r).unwrap().uuid.clone();
    let reg = registry();
    let items = format!("{} {}", uuid(&bench, "R2"), uuid(&bench, "R3"));
    let reply = reg.invoke(&mut bench.engine, "select.set", Params::new().text("items", &items));
    assert!(!reply.is_error, "{}", reply.text);
    let reply = reg.invoke(&mut bench.engine, "footprint.update_matching", yes(filter("Value == '4k7'"), "selected"));
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(bench.changed(), ["R3"]);
    for reference in ["R1", "R2", "R3", "C1"] {
        let f = bench.engine.board().unwrap().footprint(reference).unwrap();
        assert_eq!(bench.engine.board().unwrap().net_name(f.pads[0].net), "A", "{reference}");
    }

    let bad = bench.invoke(filter("Value =="));
    assert!(bad.is_error && bad.text.starts_with("filter: "), "{}", bad.text);
}

// req: REQ_UI_161
#[test]
fn req_ui_161_change_all_matching_to_other_footprint() {
    let mut bench = Bench::new();
    let text = bench.ok(filter("Value == '4k7'").text("change_to", "TestLib:Big"));
    assert!(text.contains("changed 3 footprint(s) to TestLib:Big"), "{text}");
    for reference in ["R1", "R3", "C1"] {
        assert_eq!(bench.state(reference), ("TestLib:Big".to_owned(), 3_000_000), "{reference}");
        let board = bench.engine.board().unwrap();
        let f = board.footprint(reference).unwrap();
        assert_eq!((board.net_name(f.pads[0].net), board.net_name(f.pads[1].net)), ("A", "B"), "{reference}");
        assert_eq!(f.value, "4k7", "{reference}");
    }
    assert_eq!(bench.state("R2"), ("TestLib:Part".to_owned(), 1_000_000));
    assert_eq!(bench.steps(), 1, "one commit");
    bench.undo();
    assert_eq!(bench.state("C1").0, "TestLib:Cap");

    let missing = bench.invoke(filter("Value == '4k7'").text("change_to", "TestLib:Nothing"));
    assert!(missing.is_error && missing.text.contains("TestLib:Nothing"), "{}", missing.text);
    assert_eq!(bench.changed(), Vec::<&str>::new());
}

// req: REQ_UI_161
#[test]
fn req_ui_161_match_count_shown_before_applying() {
    let mut bench = Bench::new();
    for change_to in ["", "TestLib:Big"] {
        let text = bench.ok(yes(filter("Value == '4k7'").text("change_to", change_to), "preview"));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "matching components: 3", "{text}");
        for row in ["R1\t4k7\tTestLib:Part\tF.Cu", "R3\t4k7\tTestLib:Part\tB.Cu", "C1\t4k7\tTestLib:Cap\tF.Cu"] {
            assert!(lines.contains(&row), "{row} not listed: {text}");
        }
        assert!(!text.contains("R2\t"), "{text}");
        assert!(text.contains("3 to change"), "{text}");
    }
    // A footprint to change to that cannot be had leaves the list and says why.
    let text = bench.ok(yes(filter("Value == '10k'").text("change_to", "TestLib:Nothing"), "preview"));
    assert!(text.starts_with("matching components: 1\n") && text.contains("`TestLib:Nothing`"), "{text}");
    let none = bench.ok(yes(filter("Value == 'none'"), "preview"));
    assert_eq!(none, "matching components: 0");
    assert_eq!(bench.steps(), 0, "a preview changes nothing");
    assert_eq!(bench.changed(), Vec::<&str>::new());

    let refused = bench.invoke(filter("Value == 'none'"));
    assert!(refused.is_error && refused.text.contains("no component matches"), "{}", refused.text);
    // What was previewed is refused once the board has moved on.
    let stale = bench.invoke(filter("Value == '10k'").with("expected_rev", Value::Int(99)));
    assert!(stale.is_error && stale.text.contains("board changed"), "{}", stale.text);
}

// req: REQ_UI_161
#[test]
fn req_ui_161_same_board_by_registry_tl_mcp() {
    let (dir, board) = fixture();
    let table = format!("lib.table_add TestLib {}", dir.0.join("TestLib.pretty").display());
    let expr = "Reference == 'R*' && Value == '4k7'";
    let cases = [
        (filter(expr), format!("footprint.update_matching {expr}")),
        (filter(expr).text("change_to", "TestLib:Big"), format!("footprint.update_matching {expr} change_to=TestLib:Big")),
    ];
    for (params, line) in cases {
        let out = parity_run(&standard_registry, &board, &[&table], "footprint.update_matching", params, |_, _| line);
        assert_eq!(out.steps, 1, "one undo step");
        assert!(out.bytes != std::fs::read(&board).unwrap(), "the command changed the board");
    }
}
