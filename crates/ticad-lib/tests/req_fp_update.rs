//! T3.155: placed footprints replaced by their current library versions (`ticad_lib::update`).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_core::session::Session;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_lib::compare::{compare, Tolerance};
use ticad_lib::library::FootprintLibs;
use ticad_lib::update::{differences, update, Keep, Options, Scope, SkipReason, Update};
use ticad_model::{Footprint, Pad};
use ticad_model::units::Nm;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-fp-update-{}-{id}", std::process::id()));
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

/// The current library version of a footprint: the pads moved and grown, pad 3 gone, the silk
/// line and the texts moved, another part number, clearance and 3D model.
fn library_source(name: &str) -> String {
    format!(
        r#"(footprint "{name}"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (property "Reference" "REF**" (at 0 -4 0) (layer "F.SilkS") {FONT})
  (property "Value" "{name}" (at 0 4 0) (layer "F.Fab") {FONT})
  (property "MPN" "NEW-2" (at 0 6 0) (layer "F.Fab") (hide yes) {FONT})
  (clearance 0.1)
  (attr smd)
  (fp_line (start -1.5 -1) (end 1.5 -1) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (fp_text user "PIN1" (at -3 0 0) (layer "F.Fab") {FONT})
  (pad "1" smd rect (at -1 0) (size 1.1 1) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 1 0) (size 1.1 1) (layers "F.Cu" "F.Paste" "F.Mask"))
  (model "new.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))
)
"#
    )
}

/// A library footprint with a custom-shaped pad, which only its own node can hold.
const CUSTOM: &str = r#"(footprint "Custom"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (attr smd)
  (pad "1" smd custom (at -1 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask")
    (options (clearance outline) (anchor rect))
    (primitives (gr_poly (pts (xy 0 0) (xy 0.8 0.2) (xy 0 0.6)) (width 0) (fill yes))))
  (pad "2" smd rect (at 1 0) (size 1.1 1) (layers "F.Cu" "F.Mask"))
)
"#;

/// Two pads "1" that share a uuid, as KiCad writes stacked pads of one number.
const STACK: &str = r#"(footprint "Stack"
  (version 20241229) (generator "pcbnew")
  (layer "F.Cu")
  (attr smd)
  (pad "1" smd rect (at -1 0) (size 1.1 1) (layers "F.Cu" "F.Mask") (uuid "33333333-0000-0000-0000-000000000001"))
  (pad "1" smd rect (at -1 2) (size 1.3 1) (layers "F.Cu" "F.Mask") (uuid "33333333-0000-0000-0000-000000000001"))
  (pad "2" smd rect (at 1 0) (size 1.1 1) (layers "F.Cu" "F.Mask") (uuid "33333333-0000-0000-0000-000000000002"))
)
"#;

/// A footprint as placed from the old library version, with the user's own changes: moved and
/// restyled texts, an own field and text, fabrication attributes and local clearances.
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

fn footprint_uuid(n: usize) -> String {
    format!("00000000-0000-0000-0000-{n:012}")
}

fn placed_source(p: &Placed) -> String {
    let (n, (x, y), angle) = (p.n, p.at, p.angle);
    let l = if p.back { "B" } else { "F" };
    let m = |v: f64| if p.back { -v } else { v };
    let justify = if p.back { " (justify mirror)" } else { "" };
    let font = format!("(effects (font (size 1 1) (thickness 0.15)){justify})");
    let big = format!("(effects (font (size 1.5 1.5) (thickness 0.3)){justify})");
    let text_angle = if p.back { angle + 180.0 } else { angle };
    let id = |k: usize| format!("(uuid \"00000000-0000-0000-{k:04}-{n:012}\")");
    let locked = if p.locked { "(locked yes)" } else { "" };
    let prop = |k: usize, name: &str, value: &str, at: f64, layer: &str, hide: &str, font: &str| {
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
  (uuid "{uuid}")
  (at {x} {y} {angle})
  {reference}
  {value}
  {mpn}
  {extra}
  (clearance 0.3)
  (attr smd exclude_from_bom dnp)
  (fp_line (start -1.5 {line}) (end 1.5 {line}) (stroke (width 0.12) (type solid)) (layer "{l}.SilkS") {u5})
  (fp_text user "PIN1" (at -2 0 {text_angle}) (layer "{l}.Fab") {u6} {font})
  (fp_text user "MINE" (at 2 0 {text_angle}) (layer "{l}.Fab") {u7} {font})
  {pad1}
  {pad2}
  {pad3}
  (model "old.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))
)
"#,
        lib = p.lib,
        uuid = footprint_uuid(n),
        reference = prop(1, "Reference", p.reference, -3.0, "SilkS", "", &font),
        value = prop(2, "Value", p.value, 3.0, "SilkS", "", &big),
        mpn = prop(3, "MPN", "OLD-1", 5.0, "Fab", "(hide yes)", &font),
        extra = prop(4, "Extra", "mine", 7.0, "Fab", "(hide yes)", &font),
        line = m(-0.7),
        u5 = id(5),
        u6 = id(6),
        u7 = id(7),
        pad1 = pad(8, "1", (-0.8, 0.0), "(clearance 0.25)", "1 \"A\""),
        pad2 = pad(9, "2", (0.8, 0.0), "", "2 \"B\""),
        pad3 = pad(10, "3", (0.0, 1.5), "", "3 \"C\""),
    )
}

/// A track on net C ending on pad 3 of a footprint at (50, 60).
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

struct Bench {
    dir: TempDir,
    session: Session,
}

impl Bench {
    fn new(footprints: &[Placed]) -> Bench {
        let dir = TempDir::new();
        for name in ["Part", "Cap"] {
            std::fs::write(dir.0.join(format!("TestLib.pretty/{name}.kicad_mod")), library_source(name)).unwrap();
        }
        std::fs::write(dir.0.join("TestLib.pretty/Custom.kicad_mod"), CUSTOM).unwrap();
        std::fs::write(dir.0.join("TestLib.pretty/Stack.kicad_mod"), STACK).unwrap();
        Bench::open(dir, &board_source(footprints))
    }

    fn open(dir: TempDir, board_text: &str) -> Bench {
        let board = dir.0.join("board.kicad_pcb");
        std::fs::write(&board, board_text).unwrap();
        let session = Session::open(&board).unwrap();
        Bench { dir, session }
    }

    fn preview(&self, scope: &Scope, options: &Options) -> Update {
        let libs = FootprintLibs::new(&[], Some(&self.dir.0.join("board.kicad_pcb")));
        update(&self.session, &libs, scope, options)
    }

    fn apply(&mut self, scope: &Scope, options: &Options) -> Update {
        let mut result = self.preview(scope, options);
        self.session.apply(std::mem::take(&mut result.ops)).unwrap();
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

fn options(keep: Keep, remove_missing: bool) -> Options {
    Options { keep, remove_missing }
}

const KEEP_ALL: Keep = Keep {
    text_positions: true,
    text_content: true,
    text_effects: true,
    fabrication: true,
    overrides: true,
    models: true,
};

const RESET_ALL: Keep = Keep {
    text_positions: false,
    text_content: false,
    text_effects: false,
    fabrication: false,
    overrides: false,
    models: false,
};

fn library(name: &str) -> Footprint {
    let src = if name == "Custom" { CUSTOM.to_owned() } else { library_source(name) };
    ticad_model::read::read_footprint_file(&src).unwrap().0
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

fn changed_references(u: &Update) -> BTreeSet<String> {
    u.changed.iter().map(|c| c.reference.clone()).collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

// req: REQ_BRD_178
#[test]
fn req_brd_178_update_keeps_position_side_and_nets() {
    let front = Placed { angle: 30.0, ..part(1, "R1", (50.0, 60.0)) };
    let back = Placed { angle: 135.0, back: true, ..part(2, "R2", (80.0, 60.0)) };
    let custom = Placed { lib: "TestLib:Custom", angle: 90.0, ..part(3, "U1", (120.0, 60.0)) };
    let mut bench = Bench::new(&[front, back, custom]);
    let original = bench.session.to_kicad_string();
    let before: Vec<Footprint> = ["R1", "R2", "U1"].iter().map(|r| bench.footprint(r)).collect();
    let tracks = bench.session.board.tracks.iter().count();

    let result = bench.apply(&Scope::All, &options(RESET_ALL, true));
    assert_eq!(changed_references(&result), set(&["R1", "R2", "U1"]), "{result:#?}");
    for c in &result.changed {
        let lost: Vec<(&str, &str)> = c.lost_pads.iter().map(|p| (p.number.as_str(), p.net.as_str())).collect();
        assert_eq!(lost, [("3", "C")], "{}: the pad that is gone is reported", c.reference);
    }
    assert_eq!(bench.session.board.tracks.iter().count(), tracks, "the copper of a lost pad stays");

    for old in &before {
        let new = bench.footprint(&old.reference);
        let (saved, _) = bench.reloaded(&old.reference);
        for (f, what) in [(&new, "applied"), (&saved, "saved")] {
            let at = format!("{} {what}", old.reference);
            assert_eq!(f.pos, old.pos, "{at}");
            assert_eq!(f.angle, old.angle, "{at}");
            assert_eq!(f.layer, old.layer, "{at}");
            assert_eq!(f.uuid, old.uuid, "{at}");
            assert_eq!(f.value, old.value, "{at}");
            assert_eq!(net_of(&bench.session, &new, "1"), "A", "{at}");
            assert_eq!(net_of(&bench.session, &new, "2"), "B", "{at}");
            assert_eq!(f.pads.len(), 2, "{at}");
            assert_eq!(pad(f, "1").uuid, pad(old, "1").uuid, "{at}");
            let lib = library(if old.reference == "U1" { "Custom" } else { "Part" });
            let d = compare(f, &lib, &Tolerance::default());
            assert!(d.is_empty(), "{at} is the library footprint: {d:#?}");
        }
    }
    let (saved, text) = bench.reloaded("R2");
    assert!(pad(&saved, "1").layers.contains(ticad_model::LayerId::B_CU), "{:?}", pad(&saved, "1").layers);
    assert!(text.contains("new.step") && !text.contains("old.step"), "{text}");

    // A replaced footprint can be moved and turned afterwards like any other.
    let to = ticad_model::Point::new(mm(140.0), mm(90.0));
    let op = Op::PlaceFootprint { reference: "R2".into(), pos: to, angle: 45.0 };
    bench.session.apply(vec![op]).unwrap();
    let (saved, _) = bench.reloaded("R2");
    assert_eq!((saved.pos, saved.angle), (to, 45.0));
    assert_eq!(net_of(&bench.session, &bench.footprint("R2"), "1"), "A");
    let d = compare(&saved, &library("Part"), &Tolerance::default());
    assert!(d.is_empty(), "moved: {d:#?}");
    assert!(bench.session.undo());

    assert!(bench.session.undo(), "one commit");
    assert_eq!(bench.session.to_kicad_string(), original, "one undo step restores everything");
}

// req: REQ_BRD_179
#[test]
fn req_brd_179_scope_all_selection_reference_value_library_id() {
    let parts = [
        part(1, "R1", (30.0, 30.0)),
        Placed { value: "10k", ..part(2, "R2", (50.0, 30.0)) },
        Placed { value: "100n", lib: "TestLib:Cap", ..part(3, "C1", (70.0, 30.0)) },
        Placed { locked: true, ..part(4, "R4", (90.0, 30.0)) },
        Placed { lib: "TestLib:Nowhere", ..part(5, "R5", (110.0, 30.0)) },
    ];
    let bench = Bench::new(&parts);
    let run = |scope: Scope| bench.preview(&scope, &Options::default());

    let all = run(Scope::All);
    assert_eq!(changed_references(&all), set(&["R1", "R2", "C1"]));
    let skipped: Vec<(&str, &SkipReason)> = all.skipped.iter().map(|(r, why)| (r.as_str(), why)).collect();
    assert_eq!(skipped, [("R4", &SkipReason::Locked), ("R5", &SkipReason::Missing)]);

    let selection = Scope::Selection(BTreeSet::from([footprint_uuid(2)]));
    assert_eq!(changed_references(&run(selection)), set(&["R2"]));
    assert_eq!(changed_references(&run(Scope::Reference("R*".into()))), set(&["R1", "R2"]));
    assert_eq!(changed_references(&run(Scope::Reference("R2, C1".into()))), set(&["R2", "C1"]));
    assert_eq!(changed_references(&run(Scope::Value("10k".into()))), set(&["R2"]));
    assert_eq!(changed_references(&run(Scope::LibraryId("TestLib:Cap".into()))), set(&["C1"]));
    assert_eq!(changed_references(&run(Scope::LibraryId("TestLib:*".into()))), set(&["R1", "R2", "C1"]));
    assert!(run(Scope::Reference("Q*".into())).changed.is_empty());
}

// req: REQ_BRD_180
#[test]
fn req_brd_180_keep_or_replace_local_overrides_per_option() {
    for (keep_overrides, footprint, local) in [(true, mm(0.3), Some(mm(0.25))), (false, mm(0.1), None)] {
        let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
        bench.apply(&Scope::All, &options(Keep { overrides: keep_overrides, ..Keep::default() }, false));
        let (saved, _) = bench.reloaded("R1");
        for f in [bench.footprint("R1"), saved] {
            assert_eq!(f.overrides.clearance, Some(footprint), "keep {keep_overrides}");
            assert_eq!(pad(&f, "1").clearance, local, "keep {keep_overrides}");
            assert_eq!(pad(&f, "1").size.0, mm(1.1), "the pad itself is the library's");
        }
    }
}

/// What a footprint shows of each keep option, in the order of `Keep`'s fields.
fn aspects(bench: &mut Bench) -> [String; 6] {
    let (f, text) = bench.reloaded("R1");
    let field = |name: &str| f.fields.iter().find(|x| x.name == name).unwrap_or_else(|| panic!("no field {name}"));
    [
        format!("reference at {:?}", field("Reference").position),
        format!("MPN {}", field("MPN").text),
        format!("value on {} size {:?}", field("Value").layer, field("Value").size),
        format!("exclude from BOM {}", f.attrs.exclude_from_bom),
        format!("clearance {:?}", f.overrides.clearance),
        format!("models old {} new {}", text.contains("old.step"), text.contains("new.step")),
    ]
}

// req: REQ_LIB_107
#[test]
fn req_lib_107_each_keep_or_reset_option() {
    let updated = |keep: Keep| {
        let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
        bench.apply(&Scope::All, &options(keep, false));
        let f = bench.footprint("R1");
        assert!(f.attrs.dnp, "do-not-populate is the design's, not the library's");
        aspects(&mut bench)
    };
    let kept = aspects(&mut Bench::new(&[part(1, "R1", (50.0, 60.0))]));
    assert_eq!(updated(KEEP_ALL), kept);
    let reset = updated(RESET_ALL);
    for (i, a) in reset.iter().enumerate() {
        assert_ne!(a, &kept[i], "the fixture distinguishes aspect {i}");
    }
    let each = [
        Keep { text_positions: false, ..KEEP_ALL },
        Keep { text_content: false, ..KEEP_ALL },
        Keep { text_effects: false, ..KEEP_ALL },
        Keep { fabrication: false, ..KEEP_ALL },
        Keep { overrides: false, ..KEEP_ALL },
        Keep { models: false, ..KEEP_ALL },
    ];
    for (i, keep) in each.into_iter().enumerate() {
        let got = updated(keep);
        for (j, a) in got.iter().enumerate() {
            let want = if i == j { &reset[j] } else { &kept[j] };
            assert_eq!(a, want, "resetting option {i}, aspect {j}");
        }
    }
}

// req: REQ_LIB_107
#[test]
fn req_lib_107_remove_items_absent_from_library_option() {
    for remove in [false, true] {
        let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
        bench.apply(&Scope::All, &options(KEEP_ALL, remove));
        let (saved, text) = bench.reloaded("R1");
        for f in [bench.footprint("R1"), saved] {
            assert_eq!(f.fields.iter().any(|x| x.name == "Extra"), !remove, "remove {remove}");
            assert!(f.fields.iter().any(|x| x.name == "MPN"));
        }
        assert_eq!(text.contains("\"MINE\""), !remove, "remove {remove}: {text}");
        assert!(text.contains("\"PIN1\""));
    }
}

#[test]
fn update_preview_equals_applied_changes() {
    for keep in [Keep::default(), KEEP_ALL, RESET_ALL] {
        let parts = [part(1, "R1", (50.0, 60.0)), Placed { angle: 217.0, back: true, ..part(2, "R2", (80.0, 60.0)) }];
        let mut bench = Bench::new(&parts);
        let options = options(keep, false);
        let original = bench.session.to_kicad_string();
        let preview = bench.preview(&Scope::All, &options);
        assert_eq!(bench.session.to_kicad_string(), original, "a preview changes nothing");
        assert_eq!(preview.changed.len(), 2);
        let before = [bench.footprint("R1"), bench.footprint("R2")];
        let pairs = bench.session.board.layer_pairs.clone();

        bench.apply(&Scope::All, &options);
        for (old, shown) in before.iter().zip(&preview.changed) {
            let now = bench.footprint(&old.reference);
            let mut lines = differences(old, &now, &pairs);
            // The 3D models are not part of the footprint model.
            let listed: Vec<_> = shown.differences.iter().filter(|l| l.item != "3D models").cloned().collect();
            lines.retain(|l| l.item != "3D models");
            assert_eq!(listed, lines, "{}", old.reference);
            assert_eq!(shown.differences.iter().any(|l| l.item == "3D models"), !keep.models);
            assert!(listed.iter().any(|l| l.item == "pad 1" && l.property == "size"), "{listed:#?}");
        }
        let again = bench.preview(&Scope::All, &options);
        assert!(again.changed.is_empty(), "an updated footprint has nothing left to change: {:#?}", again.changed);
        assert_eq!(again.unchanged, 2);
    }
}

#[test]
fn update_stacked_pads_sharing_a_uuid_apply_save_and_undo() {
    let mut bench = Bench::new(&[Placed { lib: "TestLib:Stack", ..part(1, "J1", (50.0, 60.0)) }]);
    // The placed footprint's pad 2 becomes a second pad "1", with the first one's uuid and net.
    let path = bench.dir.0.join("board.kicad_pcb");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace(r#"(pad "2" smd rect (at 0.8 0 0)"#, r#"(pad "1" smd rect (at -0.8 2 0)"#)
        .replace(r#"(net 2 "B") (uuid "00000000-0000-0000-0009-"#, r#"(net 1 "A") (uuid "00000000-0000-0000-0008-"#)
        .replace(r#"(pad "3" smd rect (at 0 1.5 0)"#, r#"(pad "2" smd rect (at 0.8 0 0)"#);
    bench = Bench::open(bench.dir, &text);
    let original = bench.session.to_kicad_string();
    let shared = "00000000-0000-0000-0008-000000000001";
    let ones = |f: &Footprint| -> Vec<(String, Nm, Nm)> {
        f.pads.iter().filter(|p| p.number == "1").map(|p| (p.uuid.clone(), p.size.0, p.pos.y)).collect()
    };
    assert_eq!(ones(&bench.footprint("J1")), [(shared.to_owned(), mm(0.9), mm(60.0)), (shared.to_owned(), mm(0.9), mm(62.0))]);

    let result = bench.apply(&Scope::All, &options(RESET_ALL, true));
    assert_eq!(changed_references(&result), set(&["J1"]), "{result:#?}");
    let updated = [(shared.to_owned(), mm(1.1), mm(60.0)), (shared.to_owned(), mm(1.3), mm(62.0))];
    let check = |session: &Session, f: &Footprint| {
        assert_eq!(f.pads.len(), 3);
        assert_eq!(ones(f), updated);
        assert!(f.pads.iter().filter(|p| p.number == "1").all(|p| session.board.net_name(p.net) == "A"));
        assert_eq!(net_of(session, f, "2"), "C");
    };
    check(&bench.session, &bench.footprint("J1"));
    let (saved, _) = bench.reloaded("J1");
    check(&bench.session, &saved);

    // Moved after the update, a save still writes both pads of the shared uuid.
    let to = ticad_model::Point::new(mm(140.0), mm(90.0));
    bench.session.apply(vec![Op::PlaceFootprint { reference: "J1".into(), pos: to, angle: 0.0 }]).unwrap();
    let (saved, _) = bench.reloaded("J1");
    assert_eq!(ones(&saved), ones(&bench.footprint("J1")));
    assert_eq!(saved.pads.len(), 3);

    assert!(bench.session.undo());
    assert!(bench.session.undo(), "one commit");
    assert_eq!(bench.session.to_kicad_string(), original, "one undo step restores everything");
    assert!(bench.session.redo());
    check(&bench.session, &bench.footprint("J1"));
}

#[test]
fn model_paths_follow_an_update_and_can_be_remapped_after_it() {
    let mut bench = Bench::new(&[part(1, "R1", (50.0, 60.0))]);
    let original = bench.session.to_kicad_string();
    let uuid = footprint_uuid(1);
    bench.apply(&Scope::All, &options(RESET_ALL, true));
    assert_eq!(bench.session.board.model_paths[&uuid], ["new.step"]);

    // Remapped after the update, also back to the path the file was loaded with.
    for path in ["moved.step", "old.step"] {
        let mut paths = bench.session.board.model_paths.clone();
        paths.insert(uuid.clone(), vec![path.to_owned()]);
        bench.session.apply(vec![Op::SetBoardPart(BoardPart::ModelPaths(paths))]).unwrap();
        let (_, text) = bench.reloaded("R1");
        assert!(text.contains(path) && !text.contains("new.step"), "{path}: {text}");
    }

    for _ in 0..3 {
        assert!(bench.session.undo());
    }
    assert_eq!(bench.session.board.model_paths[&uuid], ["old.step"]);
    assert_eq!(bench.session.to_kicad_string(), original);
}
