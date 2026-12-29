//! T3.156: placed footprints changed for a different library footprint (`ticad_lib::swap`,
//! `footprint.change`).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_core::session::Session;
use ticad_core::Op;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::eco::{back_annotation, BackAnnotationKind};
use ticad_engine::structure::parse_netlist;
use ticad_engine::Engine;
use ticad_lib::compare::{compare, Tolerance};
use ticad_lib::library::FootprintLibs;
use ticad_lib::swap::{swap, Scope, Swap, SwapError};
use ticad_lib::update::{Keep, Options, SkipReason};
use ticad_model::footprint::Height;
use ticad_model::units::Nm;
use ticad_model::{Footprint, Item, NetId, Pad};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-fp-swap-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("TestLib.pretty")).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FONT: &str = "(effects (font (size 1 1) (thickness 0.15)))";

/// The footprint changed to: pads 1 and 2 moved and grown, no pad 3, a new pad 4.
fn big_source() -> String {
    format!(
        r#"(footprint "Big"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -4 0) (layer "F.SilkS") {FONT})
  (property "Value" "Big" (at 0 4 0) (layer "F.Fab") {FONT})
  (property "MPN" "LIB-MPN" (at 0 6 0) (layer "F.Fab") (hide yes) {FONT})
  (clearance 0.1)
  (attr smd)
  (fp_line (start -2 -1.5) (end 2 -1.5) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (pad "1" smd rect (at -1.5 0) (size 1.4 1.2) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 1.5 0) (size 1.4 1.2) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "4" smd rect (at 0 -2) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask"))
  (model "big.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))
)
"#
    )
}

/// A footprint as placed from `TestLib:Part`, with data of its own.
struct Placed {
    n: usize,
    reference: &'static str,
    value: &'static str,
    lib: &'static str,
    at: (f64, f64),
    angle: f64,
    back: bool,
    locked: bool,
}

fn part(n: usize, reference: &'static str, at: (f64, f64)) -> Placed {
    Placed { n, reference, value: "4k7", lib: "TestLib:Part", at, angle: 0.0, back: false, locked: false }
}

fn placed_source(p: &Placed) -> String {
    let (n, (x, y), angle) = (p.n, p.at, p.angle);
    let l = if p.back { "B" } else { "F" };
    let m = |v: f64| if p.back { -v } else { v };
    let justify = if p.back { " (justify mirror)" } else { "" };
    let font = format!("(effects (font (size 1 1) (thickness 0.15)){justify})");
    let text_angle = if p.back { angle + 180.0 } else { angle };
    let id = |k: usize| format!("(uuid \"00000000-0000-0000-{k:04}-{n:012}\")");
    let locked = if p.locked { "(locked yes)" } else { "" };
    let prop = |k: usize, name: &str, value: &str, at: f64, layer: &str, hide: &str| {
        format!("(property \"{name}\" \"{value}\" (at 0 {} {text_angle}) (layer \"{l}.{layer}\") {hide} {} {font})", m(at), id(k))
    };
    let pad = |k: usize, number: &str, at: (f64, f64), extra: &str, net: &str| {
        format!(
            "(pad \"{number}\" smd rect (at {} {} {angle}) (size 0.9 0.95) (layers \"{l}.Cu\" \"{l}.Paste\" \"{l}.Mask\") {extra} (net {net}) {})",
            at.0,
            m(at.1),
            id(k)
        )
    };
    format!(
        r#"(footprint "{lib}" {locked}
  (layer "{l}.Cu")
  (uuid "00000000-0000-0000-0000-{n:012}")
  (at {x} {y} {angle})
  (descr "the old package")
  (tags "old")
  {reference}
  {value}
  {mpn}
  {name}
  {extra}
  (clearance 0.3)
  (attr smd)
  (fp_line (start -1.5 {line}) (end 1.5 {line}) (stroke (width 0.12) (type solid)) (layer "{l}.SilkS") {u5})
  {pad1}
  {pad2}
  {pad3}
  (model "old.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))
)
"#,
        lib = p.lib,
        reference = prop(1, "Reference", p.reference, -3.0, "SilkS", ""),
        value = prop(2, "Value", p.value, 3.0, "SilkS", ""),
        mpn = prop(3, "MPN", "OLD-1", 5.0, "Fab", "(hide yes)"),
        name = prop(11, "Footprint", p.lib, 8.0, "Fab", "(hide yes)"),
        extra = prop(4, "Extra", "mine", 7.0, "Fab", "(hide yes)"),
        line = m(-0.7),
        u5 = id(5),
        pad1 = pad(8, "1", (-0.8, 0.0), "(die_length 1.5) (clearance 0.25)", "1 \"A\""),
        pad2 = pad(9, "2", (0.8, 0.0), "", "2 \"B\""),
        pad3 = pad(10, "3", (0.0, 1.5), "", "3 \"C\""),
    )
}

/// A track on net C ending on pad 3 of an unrotated front footprint at (50, 60).
const TRACK: &str = r#"(segment (start 50 61.5) (end 50 70) (width 0.25) (layer "F.Cu") (net 3) (uuid "22222222-0000-0000-0000-000000000001"))"#;

fn board_source(footprints: &[Placed]) -> String {
    let footprints: String = footprints.iter().map(placed_source).collect();
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (13 "F.Paste" user) (15 "B.Paste" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (1 "F.Mask" user) (3 "B.Mask" user) (35 "F.Fab" user) (33 "B.Fab" user) (31 "F.CrtYd" user) (29 "B.CrtYd" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B") (net 3 "C")
  (gr_rect (start 0 0) (end 200 200) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "11111111-0000-0000-0000-000000000000"))
{footprints}  {TRACK}
)
"#
    )
}

/// A board with `footprints` and, beside it, the library that holds `TestLib:Big`.
fn fixture(footprints: &[Placed]) -> (TempDir, PathBuf) {
    let dir = TempDir::new();
    std::fs::write(dir.0.join("TestLib.pretty/Big.kicad_mod"), big_source()).unwrap();
    let board = dir.0.join("board.kicad_pcb");
    std::fs::write(&board, board_source(footprints)).unwrap();
    (dir, board)
}

struct Bench {
    dir: TempDir,
    session: Session,
}

impl Bench {
    fn new(footprints: &[Placed]) -> Bench {
        let (dir, board) = fixture(footprints);
        let session = Session::open(&board).unwrap();
        Bench { dir, session }
    }

    fn plan(&self, scope: &Scope, new_id: &str, options: &Options) -> Result<Swap, SwapError> {
        let libs = FootprintLibs::new(&[], Some(&self.dir.0.join("board.kicad_pcb")));
        swap(&self.session, &libs, scope, new_id, options)
    }

    fn apply(&mut self, scope: &Scope, options: &Options) -> Swap {
        let mut result = self.plan(scope, "TestLib:Big", options).unwrap();
        self.session.apply(std::mem::take(&mut result.update.ops)).unwrap();
        result
    }

    fn footprint(&self, reference: &str) -> Footprint {
        let b = &self.session.board;
        b.footprints.iter().find(|f| f.reference == reference).unwrap().clone()
    }

    /// The board saved and opened again: the footprint, and the saved text.
    fn reloaded(&mut self, reference: &str) -> (Footprint, String) {
        let path = self.dir.0.join("saved.kicad_pcb");
        self.session.save(Some(&path)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let again = Session::open(&path).unwrap();
        let f = again.board.footprints.iter().find(|f| f.reference == reference).unwrap().clone();
        (f, text)
    }
}

fn pad<'a>(f: &'a Footprint, number: &str) -> &'a Pad {
    f.pads.iter().find(|p| p.number == number).unwrap_or_else(|| panic!("no pad {number}"))
}

fn net_of(session: &Session, f: &Footprint, number: &str) -> String {
    session.board.net_name(pad(f, number).net).to_owned()
}

fn mm(v: f64) -> Nm {
    (v * 1e6).round() as Nm
}

fn changed_references(s: &Swap) -> BTreeSet<String> {
    s.update.changed.iter().map(|c| c.reference.clone()).collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

fn one(reference: &str) -> Scope {
    Scope::Component(reference.to_owned())
}

// req: REQ_BRD_181
#[test]
fn req_brd_181_change_keeps_reference_nets_and_placement() {
    let front = Placed { angle: 30.0, ..part(1, "R1", (50.0, 60.0)) };
    let back = Placed { angle: 135.0, back: true, ..part(2, "R2", (80.0, 60.0)) };
    let mut bench = Bench::new(&[front, back]);
    let original = bench.session.to_kicad_string();
    let tracks = bench.session.board.tracks.len();
    let library = ticad_model::read::read_footprint_file(&big_source()).unwrap().0;

    for reference in ["R1", "R2"] {
        let old = bench.footprint(reference);
        let result = bench.apply(&one(reference), &Options::default());
        assert_eq!(changed_references(&result), set(&[reference]));
        let new = bench.footprint(reference);
        let (saved, text) = bench.reloaded(reference);
        for (f, what) in [(&new, "applied"), (&saved, "saved")] {
            let at = format!("{reference} {what}");
            assert_eq!(f.lib_id, "TestLib:Big", "{at}");
            assert_eq!(f.reference, old.reference, "{at}");
            assert_eq!(f.value, old.value, "{at}");
            assert_eq!(f.uuid, old.uuid, "{at}");
            assert_eq!(f.pos, old.pos, "{at}");
            assert_eq!(f.angle, old.angle, "{at}");
            assert_eq!(f.layer, old.layer, "{at}");
            assert_eq!(net_of(&bench.session, &new, "1"), "A", "{at}");
            assert_eq!(net_of(&bench.session, &new, "2"), "B", "{at}");
            assert_eq!(pad(f, "1").uuid, pad(&old, "1").uuid, "{at}");
            assert_eq!(pad(f, "1").size.0, mm(1.4), "{at}: the pad is the new footprint's");
        }
        assert!(text.contains("big.step"), "{text}");
        let again = bench.plan(&one(reference), "TestLib:Big", &Options::default()).unwrap();
        assert_eq!(again.update.unchanged, 1, "a footprint that already is the new one is left alone");
        assert!(again.update.ops.is_empty());
    }
    assert_eq!(bench.session.board.tracks.len(), tracks, "attached tracks stay");

    // The change is recorded for back-annotation: the board no longer names what the netlist does.
    let netlist = parse_netlist(
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "4k7") (footprint "TestLib:Part"))
    (comp (ref "R2") (value "4k7") (footprint "TestLib:Part")))
  (nets))"#,
    )
    .unwrap();
    let changes = back_annotation(&bench.session.snapshot(), &netlist).changes;
    let footprints: Vec<(&str, &str, &str)> = changes
        .iter()
        .filter_map(|c| match &c.kind {
            BackAnnotationKind::Footprint { reference, old_footprint, new_footprint } => {
                Some((reference.as_str(), old_footprint.as_str(), new_footprint.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(footprints, [("R1", "TestLib:Part", "TestLib:Big"), ("R2", "TestLib:Part", "TestLib:Big")]);

    assert!(bench.session.undo());
    assert!(bench.session.undo(), "one commit per change");
    assert_eq!(bench.session.to_kicad_string(), original, "one undo step each restores everything");

    // With nothing kept, the geometry is the library footprint's alone.
    let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
    let reset = Options { keep: Keep { overrides: false, text_positions: false, text_content: false, text_effects: false, ..Keep::default() }, remove_missing: true };
    bench.apply(&one("R1"), &reset);
    let differences = compare(&bench.footprint("R1"), &library, &Tolerance::default());
    assert!(differences.iter().all(|d| d.item.starts_with("field")), "{differences:#?}");
}

#[test]
fn change_drops_what_belongs_to_the_old_package() {
    let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
    let mut old = bench.footprint("R1");
    old.heights.footprint = Some(Height { min: 0, max: mm(3.0) });
    bench.session.apply(vec![Op::Replace(Item::Footprint(old))]).unwrap();
    bench.apply(&one("R1"), &Options::default());
    let (saved, text) = bench.reloaded("R1");
    for f in [bench.footprint("R1"), saved] {
        assert_eq!(f.heights.footprint, None);
        assert_eq!(pad(&f, "1").pad_to_die, None);
        assert_eq!(f.field("Footprint").unwrap().text, "TestLib:Big");
    }
    assert!(!text.contains("the old package") && !text.contains("(tags \"old\")"), "{text}");
    assert!(!text.contains("die_length") && !text.contains("ticad:heights"), "{text}");
}

// req: REQ_LIB_110
#[test]
fn req_lib_110_scope_one_same_value_same_footprint() {
    let parts = || {
        [
            part(1, "R1", (30.0, 30.0)),
            Placed { lib: "TestLib:Other", ..part(2, "R2", (50.0, 30.0)) },
            Placed { value: "10k", ..part(3, "R3", (70.0, 30.0)) },
            Placed { locked: true, ..part(4, "R4", (90.0, 30.0)) },
            Placed { value: "1u", lib: "TestLib:Other", ..part(5, "C1", (110.0, 30.0)) },
        ]
    };
    let cases = [
        (one("R1"), set(&["R1"]), 0),
        (Scope::SameValue("R1".into()), set(&["R1", "R2"]), 1),
        (Scope::SameFootprint("R1".into()), set(&["R1", "R3"]), 1),
    ];
    for (scope, expected, locked) in cases {
        let mut bench = Bench::new(&parts());
        let original = bench.session.to_kicad_string();
        let result = bench.apply(&scope, &Options::default());
        assert_eq!(changed_references(&result), expected, "{scope:?}");
        assert_eq!(result.update.skipped.len(), locked, "{scope:?}");
        assert!(result.update.skipped.iter().all(|(r, why)| r == "R4" && *why == SkipReason::Locked));
        let changed: BTreeSet<String> = bench.session.board.footprints.iter().filter(|f| f.lib_id == "TestLib:Big").map(|f| f.reference.clone()).collect();
        assert_eq!(changed, expected, "{scope:?}: nothing outside the scope");
        assert!(bench.session.undo());
        assert_eq!(bench.session.to_kicad_string(), original, "{scope:?}: one undo step");
    }

    let bench = Bench::new(&parts());
    let error = |scope: &Scope, id: &str| bench.plan(scope, id, &Options::default()).map(|_| ()).unwrap_err();
    assert_eq!(error(&one("Q9"), "TestLib:Big"), SwapError::NoComponent("Q9".into()));
    assert_eq!(error(&one("R1"), "TestLib:Nowhere"), SwapError::Item("TestLib:Nowhere".into(), SkipReason::Missing));
    assert_eq!(error(&one("R1"), " "), SwapError::NoItem);
}

#[test]
fn change_refuses_a_reference_that_does_not_decide_the_footprints() {
    let bench = Bench::new(&[
        part(1, "REF**", (30.0, 30.0)),
        Placed { value: "10k", ..part(2, "REF**", (50.0, 30.0)) },
        part(3, "", (70.0, 30.0)),
        part(4, "", (90.0, 30.0)),
    ]);
    let error = |scope: &Scope| bench.plan(scope, "TestLib:Big", &Options::default()).map(|_| ()).unwrap_err();
    let ambiguous = SwapError::Ambiguous("REF**".into(), 2);
    assert_eq!(error(&one("REF**")), ambiguous);
    assert_eq!(error(&Scope::SameValue("REF**".into())), ambiguous, "their values differ");
    for scope in [one(""), Scope::SameValue(String::new()), Scope::SameFootprint(String::new())] {
        assert_eq!(error(&scope), SwapError::NoReference, "{scope:?}");
    }

    // Namesakes with the same library footprint name one set of footprints.
    let shared = bench.plan(&Scope::SameFootprint("REF**".into()), "TestLib:Big", &Options::default()).unwrap();
    assert_eq!(shared.update.changed.len(), 4);
}

// req: REQ_LIB_110
#[test]
fn req_lib_110_selected_fields_preserved() {
    let changed = |keep: Keep, remove_missing: bool| {
        let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
        bench.apply(&one("R1"), &Options { keep, remove_missing });
        let (saved, text) = bench.reloaded("R1");
        assert_eq!(saved.reference, "R1");
        assert_eq!(saved.value, "4k7");
        (saved, text)
    };
    let text_of = |f: &Footprint, name: &str| f.field(name).map(|x| x.text.clone());
    let place_of = |f: &Footprint, name: &str| f.field(name).unwrap().position;

    let (kept, text) = changed(Keep::default(), false);
    assert_eq!(text_of(&kept, "MPN").as_deref(), Some("OLD-1"));
    assert_eq!(text_of(&kept, "Extra").as_deref(), Some("mine"));
    assert_eq!(place_of(&kept, "Reference"), ticad_model::Point::new(0, mm(-3.0)));
    assert_eq!(kept.overrides.clearance, Some(mm(0.3)));
    assert_eq!(pad(&kept, "1").clearance, Some(mm(0.25)));
    assert!(text.contains("big.step") && !text.contains("old.step"), "{text}");

    let (lib_words, _) = changed(Keep { text_content: false, ..Keep::default() }, false);
    assert_eq!(text_of(&lib_words, "MPN").as_deref(), Some("LIB-MPN"));

    let (lib_places, _) = changed(Keep { text_positions: false, ..Keep::default() }, false);
    assert_eq!(place_of(&lib_places, "Reference"), ticad_model::Point::new(0, mm(-4.0)));

    let (lib_overrides, _) = changed(Keep { overrides: false, ..Keep::default() }, false);
    assert_eq!(lib_overrides.overrides.clearance, Some(mm(0.1)));
    assert_eq!(pad(&lib_overrides, "1").clearance, None);

    let (old_models, text) = changed(Keep { models: true, ..Keep::default() }, false);
    assert_eq!(old_models.lib_id, "TestLib:Big");
    assert!(text.contains("old.step") && !text.contains("big.step"), "{text}");

    let (pruned, _) = changed(Keep::default(), true);
    assert_eq!(text_of(&pruned, "Extra"), None);
}

// req: REQ_LIB_110
#[test]
fn req_lib_110_unmatched_pads_reported() {
    let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
    let tracks: Vec<_> = bench.session.board.tracks.iter().cloned().collect();
    let result = bench.apply(&one("R1"), &Options::default());

    let lost: Vec<(&str, &str)> = result.update.changed[0].lost_pads.iter().map(|p| (p.number.as_str(), p.net.as_str())).collect();
    assert_eq!(lost, [("3", "C")], "the old pad with no counterpart loses its net and is listed");
    assert_eq!(result.new_pads, [("R1".to_owned(), "4".to_owned())], "so is the new pad with no counterpart");

    let (saved, _) = bench.reloaded("R1");
    for f in [bench.footprint("R1"), saved] {
        assert!(f.pads.iter().all(|p| p.number != "3"));
        assert_eq!(pad(&f, "4").net, NetId::NONE);
    }
    let after: Vec<_> = bench.session.board.tracks.iter().cloned().collect();
    assert_eq!(after, tracks, "the track to the lost pad is left in place, on its net");
}

#[test]
fn change_command_lists_pads_and_drc_shows_the_open_track() {
    // C1, outside the scope, has its pad 3 (net C) on the far end of the track, at (50, 70).
    let far_end = Placed { value: "1u", angle: 180.0, ..part(3, "C1", (50.0, 71.5)) };
    let (_dir, board) = fixture(&[part(1, "R1", (50.0, 60.0)), part(2, "R2", (80.0, 60.0)), far_end]);
    let reg = registry();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let original = e.s().unwrap().to_kicad_string();
    let params = Params::new()
        .with("reference", Value::Text("R1".into()))
        .with("footprint", Value::Text("TestLib:Big".into()))
        .with("scope", Value::Text("value".into()));
    let before = reg.invoke(&mut e, "check.drc", Params::new());
    assert!(!before.is_error && !before.text.contains("track_dangling"), "{}", before.text);
    let reply = reg.invoke(&mut e, "footprint.change", params.clone());
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.starts_with("changed 2 footprint(s) to TestLib:Big"), "{}", reply.text);
    assert!(reply.text.contains("R1: pad 3 (net C) has no counterpart"), "{}", reply.text);
    assert!(reply.text.contains("R2: new pad 4 has no counterpart"), "{}", reply.text);

    let drc = reg.invoke(&mut e, "check.drc", Params::new());
    // The end at the lost pad is new; the other still ends on C1.
    let dangling: Vec<&str> = drc.text.lines().filter(|l| l.contains(" track_dangling @")).collect();
    assert!(dangling.len() == 1 && dangling[0].contains(" track_dangling @50,61.5 ") && !dangling[0].contains("pre-existing"), "{}", drc.text);

    assert!(e.s_mut().unwrap().undo(), "one commit");
    assert_eq!(e.s().unwrap().to_kicad_string(), original);

    let missing = reg.invoke(&mut e, "footprint.change", params.with("footprint", Value::Text("TestLib:Nowhere".into())));
    assert!(missing.is_error && missing.text.contains("TestLib:Nowhere"), "{}", missing.text);
}
