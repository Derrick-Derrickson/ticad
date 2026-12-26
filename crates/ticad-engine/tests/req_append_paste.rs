//! Appending a board and pasting between boards with net and layer remapping (T3.085,
//! REQ_BRD_175, REQ_BRD_176). Every board is written into a fresh directory under the system temp
//! dir, which is removed on drop.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::clipboard;
use ticad_engine::clipboard_paste::{paste, paste_with, PasteOptions, RefMode};
use ticad_engine::reuse::append::{append, NetOption};
use ticad_engine::Engine;
use ticad_model::annot::{Anchor, DimKind, Dimension};
use ticad_model::board::{PadShape, TrackGeom};
use ticad_model::layer::LayerId;
use ticad_model::read::translate_graphic;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_append_{}_{}_{tag}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        TempDir(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).expect("write board");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TWO_LAYERS: &str = "(0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user)";

fn pcb(layers: &str, body: &str) -> String {
    format!("(kicad_pcb (version 20260206) (generator \"ticad\")\n(layers {layers})\n{body})\n")
}

fn uuid(tag: u32, n: u32) -> String {
    format!("{tag:08x}-0000-4000-8000-{n:012}")
}

/// An SMD footprint with one pad per net, 2 mm apart.
fn footprint(n: u32, reference: &str, lib: &str, at: (f64, f64), nets: &[&str]) -> String {
    let pads: String = nets
        .iter()
        .enumerate()
        .map(|(i, net)| {
            format!(
                "(pad \"{}\" smd rect (at {} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"{}\"))\n",
                i + 1,
                2 * i,
                uuid(0x1000 + n, i as u32)
            )
        })
        .collect();
    format!(
        "(footprint \"{lib}\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n\
         (property \"Reference\" \"{reference}\" (at 0 -2) (layer \"F.SilkS\"))\n{pads})\n",
        uuid(1, n),
        at.0,
        at.1
    )
}

fn track(n: u32, y: f64, width: f64, layer: &str, net: &str) -> String {
    format!(
        "(segment (start 10 {y}) (end 20 {y}) (width {width}) (layer \"{layer}\") (net \"{net}\") (uuid \"{}\"))\n",
        uuid(2, n)
    )
}

fn via(n: u32, at: (f64, f64), layers: (&str, &str), net: &str) -> String {
    let blind = if layers == ("F.Cu", "B.Cu") { "" } else { " blind" };
    format!(
        "(via{blind} (at {} {}) (size 0.6) (drill 0.3) (layers \"{}\" \"{}\") (net \"{net}\") (uuid \"{}\"))\n",
        at.0,
        at.1,
        layers.0,
        layers.1,
        uuid(3, n)
    )
}

/// The destination: R1 on DSIG and GND, and X1 on the nets in `other`.
fn destination(dir: &TempDir, other: &[&str]) -> PathBuf {
    let body = footprint(1, "R1", "l:R", (50.0, 50.0), &["DSIG", "GND"])
        + &footprint(2, "X1", "l:X", (60.0, 50.0), other);
    dir.write("dst.kicad_pcb", &pcb(TWO_LAYERS, &body))
}

/// The source: R1 (as on the destination, but its first net is SIG) and C1 on the new net AUX.
/// The track on SIG is 0.2 mm wide and the track on AUX 0.3 mm.
fn source(dir: &TempDir) -> PathBuf {
    let body = footprint(3, "R1", "l:R", (10.0, 10.0), &["SIG", "GND"])
        + &footprint(4, "C1", "l:C", (10.0, 20.0), &["AUX", "GND"])
        + &track(1, 30.0, 0.2, "F.Cu", "SIG")
        + &track(2, 32.0, 0.3, "F.Cu", "AUX")
        + &via(1, (25.0, 30.0), ("F.Cu", "B.Cu"), "GND");
    dir.write("module.kicad_pcb", &pcb(TWO_LAYERS, &body))
}

fn open(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(path).expect("open");
    e
}

fn uuids(e: &Engine) -> BTreeSet<String> {
    let b = e.board().expect("board");
    let mut all: BTreeSet<String> = b.footprints.iter().map(|f| f.uuid.clone()).collect();
    all.extend(b.tracks.iter().map(|t| t.uuid.clone()));
    all.extend(b.vias.iter().map(|v| v.uuid.clone()));
    all.extend(b.zones.iter().map(|z| z.uuid.clone()));
    all.extend(b.graphics.iter().map(|g| g.uuid.clone()));
    all
}

/// The nets of the items that were not on the board before: pads by the new reference, tracks
/// by width in micrometres, vias.
#[derive(Debug, PartialEq)]
struct Added {
    pads: BTreeMap<String, Vec<String>>,
    tracks: BTreeMap<i64, String>,
    vias: Vec<String>,
}

fn added(e: &Engine, before: &BTreeSet<String>) -> Added {
    let b = e.board().expect("board");
    let name = |n| b.net_name(n).to_owned();
    Added {
        pads: b
            .footprints
            .iter()
            .filter(|f| !before.contains(&f.uuid))
            .map(|f| (f.reference.clone(), f.pads.iter().map(|p| name(p.net)).collect()))
            .collect(),
        tracks: b.tracks.iter().filter(|t| !before.contains(&t.uuid)).map(|t| (t.width / 1000, name(t.net))).collect(),
        vias: b.vias.iter().filter(|v| !before.contains(&v.uuid)).map(|v| name(v.net)).collect(),
    }
}

/// `R1` of the source arrives as `R2` (the destination has an R1), `C1` keeps its number.
fn expected(r: [&str; 2], c: [&str; 2], sig: &str, aux: &str, gnd: &str) -> Added {
    let owned = |v: [&str; 2]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    Added {
        pads: BTreeMap::from([("R2".to_owned(), owned(r)), ("C1".to_owned(), owned(c))]),
        tracks: BTreeMap::from([(200, sig.to_owned()), (300, aux.to_owned())]),
        vias: vec![gnd.to_owned()],
    }
}

/// Appends the source to the destination with `nets` and returns what arrived.
fn append_with(nets: &str, other: &[&str]) -> Added {
    let dir = TempDir::new("nets");
    let (dst, src) = (destination(&dir, other), source(&dir));
    let source_bytes = std::fs::read(&src).expect("read source");
    let mut e = open(&dst);
    let before = uuids(&e);
    let option = NetOption::parse(nets).expect("option");
    let done = append(&mut e, &src, None, &option).expect("append");
    assert_eq!(done.count, 5, "{}", done.text);
    assert_eq!(std::fs::read(&src).expect("read source"), source_bytes, "the source file is never written");
    let refs: BTreeSet<String> = e.board().expect("board").footprints.iter().map(|f| f.reference.clone()).collect();
    assert_eq!(refs.len(), 4, "reference designators are unique: {refs:?}");
    added(&e, &before)
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_append_board_remaps_nets_by_option() {
    // GND exists by name; SIG is mapped through R1; AUX is new.
    assert_eq!(
        append_with("keep", &["OTHER"]),
        expected(["DSIG", "GND"], ["AUX", "GND"], "DSIG", "AUX", "GND")
    );
    // A prefix gives every incoming net a net of its own: nothing is merged.
    assert_eq!(
        append_with("prefix:B_", &["OTHER"]),
        expected(["B_SIG", "B_GND"], ["B_AUX", "B_GND"], "B_SIG", "B_AUX", "B_GND")
    );
    // A prefixed name that is in use is not merged into.
    assert_eq!(
        append_with("prefix:B_", &["B_AUX"]),
        expected(["B_SIG", "B_GND"], ["B_AUX_2", "B_GND"], "B_SIG", "B_AUX_2", "B_GND")
    );
    // A pair given by hand merges because the option says so.
    assert_eq!(
        append_with("map:AUX=OTHER", &["OTHER"]),
        expected(["DSIG", "GND"], ["OTHER", "GND"], "DSIG", "OTHER", "GND")
    );
    // What is found neither by name nor through a component gets a prefix or no net.
    assert_eq!(
        append_with("map:*=prefix:B_", &["OTHER"]),
        expected(["DSIG", "GND"], ["B_AUX", "GND"], "DSIG", "B_AUX", "GND")
    );
    assert_eq!(
        append_with("map:*=none", &["OTHER"]),
        expected(["DSIG", "GND"], ["", "GND"], "DSIG", "", "GND")
    );
    // A pair with no destination takes the net off.
    assert_eq!(
        append_with("map:GND=", &["OTHER"]),
        expected(["DSIG", ""], ["AUX", ""], "DSIG", "AUX", "")
    );
    assert_eq!(append_with("reset", &["OTHER"]), expected(["", ""], ["", ""], "", "", ""));

    let dir = TempDir::new("refused");
    let (dst, src) = (destination(&dir, &["OTHER"]), source(&dir));
    let mut e = open(&dst);
    let before = e.s().expect("session").to_kicad_string();
    let unknown = NetOption::parse("map:NOPE=GND").expect("option");
    let refused = append(&mut e, &src, None, &unknown).expect_err("no such source net");
    assert!(refused.0.contains("NOPE"), "{}", refused.0);
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
    for bad in ["", "merge", "prefix:", "map:", "map:GND", "map:*=all"] {
        assert!(NetOption::parse(bad).is_err(), "{bad:?} is not an option");
    }
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_append_places_the_layout_as_a_group_at_the_position() {
    let dir = TempDir::new("group");
    let dst = destination(&dir, &["OTHER"]);
    let body = via(1, (10.0, 10.0), ("F.Cu", "B.Cu"), "GND") + &via(2, (14.0, 10.0), ("F.Cu", "B.Cu"), "GND");
    let src = dir.write("pair.kicad_pcb", &pcb(TWO_LAYERS, &body));
    let mut e = open(&dst);
    let target = Point::new(mm_f64(80.0), mm_f64(40.0));
    append(&mut e, &src, Some(target), &NetOption::Keep).expect("append");

    let b = e.board().expect("board");
    let mut at: Vec<Point> = b.vias.iter().map(|v| v.pos).collect();
    at.sort_by_key(|p| p.x);
    assert_eq!(at, [Point::new(mm_f64(78.0), mm_f64(40.0)), Point::new(mm_f64(82.0), mm_f64(40.0))]);
    assert_eq!(b.groups.len(), 1);
    assert_eq!(b.groups[0].name, "pair");
    let members: BTreeSet<&str> = b.groups[0].members.iter().map(String::as_str).collect();
    let vias: BTreeSet<&str> = b.vias.iter().map(|v| v.uuid.as_str()).collect();
    assert_eq!(members, vias);
}

/// The clipboard text of everything on the board at `path`.
fn copy_all(path: &Path) -> String {
    let e = open(path);
    let selection: Vec<String> = uuids(&e).into_iter().collect();
    clipboard::copy(&e.snapshot().expect("snapshot"), &selection)
}

// req: REQ_BRD_176
#[test]
fn req_brd_176_paste_from_other_board_remaps_nets() {
    let dir = TempDir::new("paste");
    let (dst, src) = (destination(&dir, &["OTHER"]), source(&dir));
    let text = copy_all(&src);

    let mut e = open(&dst);
    let before = uuids(&e);
    assert_eq!(paste(&mut e, &text, PasteOptions::default()).expect("paste"), 5);
    assert_eq!(added(&e, &before), expected(["DSIG", "GND"], ["AUX", "GND"], "DSIG", "AUX", "GND"));

    let mut e = open(&dst);
    let option = NetOption::parse("prefix:P_").expect("option");
    paste_with(&mut e, &text, PasteOptions::default(), &option).expect("paste");
    assert_eq!(added(&e, &before), expected(["P_SIG", "P_GND"], ["P_AUX", "P_GND"], "P_SIG", "P_AUX", "P_GND"));

    // An R1 of another footprint is not the same component: SIG stays a net of its own.
    let other = footprint(1, "R1", "l:OTHER", (50.0, 50.0), &["DSIG", "GND"]);
    let mut e = open(&dir.write("other.kicad_pcb", &pcb(TWO_LAYERS, &other)));
    let before = uuids(&e);
    paste(&mut e, &text, PasteOptions { refs: RefMode::Reset, ..Default::default() }).expect("paste");
    assert_eq!(added(&e, &before), expected(["SIG", "GND"], ["AUX", "GND"], "SIG", "AUX", "GND"));
}

// req: REQ_BRD_176
#[test]
fn req_brd_176_component_mapping_never_joins_two_pasted_nets() {
    let dir = TempDir::new("join");
    let src = dir.write("src.kicad_pcb", &pcb(TWO_LAYERS, &footprint(3, "R1", "l:R", (10.0, 10.0), &["A", "B"])));
    let dst = dir.write("dst.kicad_pcb", &pcb(TWO_LAYERS, &footprint(1, "R1", "l:R", (50.0, 50.0), &["M", "M"])));
    let text = copy_all(&src);
    let mut e = open(&dst);
    let before = uuids(&e);
    paste(&mut e, &text, PasteOptions::default()).expect("paste");
    assert_eq!(added(&e, &before).pads["R2"], ["A", "B"]);
}

const SOURCE_LAYERS: &str = "(0 \"F.Cu\" signal) (4 \"In1.Cu\" signal \"SIG\") (6 \"In2.Cu\" power \"PWR\") \
     (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user) (39 \"User.1\" user \"Notes\")";

fn layered_source(dir: &TempDir) -> PathBuf {
    let through = format!(
        "(footprint \"l:J\" (layer \"F.Cu\") (uuid \"{}\") (at 40 40)\n\
         (property \"Reference\" \"J1\" (at 0 -2) (layer \"F.SilkS\"))\n\
         (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\") (net \"GND\") (uuid \"{}\")))\n",
        uuid(1, 9),
        uuid(0x2000, 0)
    );
    let body = through
        + &track(1, 30.0, 0.2, "In1.Cu", "S")
        + &track(2, 32.0, 0.3, "In2.Cu", "P")
        + &via(1, (25.0, 30.0), ("F.Cu", "B.Cu"), "GND")
        + &via(2, (27.0, 30.0), ("F.Cu", "In1.Cu"), "S")
        + &format!(
            "(zone (net \"GND\") (layers \"F.Cu\" \"In1.Cu\") (uuid \"{}\") (name \"z\")\n\
             (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill (thermal_gap 0.3) (thermal_bridge_width 0.3))\n\
             (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10))))\n\
             (gr_line (start 0 0) (end 5 5) (stroke (width 0.1) (type solid)) (layer \"User.1\") (uuid \"{}\"))\n",
            uuid(4, 1),
            uuid(5, 1)
        );
    dir.write("layered.kicad_pcb", &pcb(SOURCE_LAYERS, &body))
}

fn track_layers(e: &Engine) -> BTreeMap<i64, LayerId> {
    e.board().expect("board").tracks.iter().map(|t| (t.width / 1000, t.layer)).collect()
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_layer_mismatch_reported() {
    let dir = TempDir::new("layers");
    let src = layered_source(&dir);
    let (in1, in2) = (LayerId::inner(1), LayerId::inner(2));

    // One inner plane, under another name: PWR goes to it by function; SIG and Notes have no
    // counterpart.
    let planes = "(0 \"F.Cu\" signal) (4 \"In1.Cu\" power \"3V3\") (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)";
    let mut e = open(&dir.write("one.kicad_pcb", &pcb(planes, "")));
    let done = append(&mut e, &src, None, &NetOption::Keep).expect("append");
    assert!(done.text.contains("SIG (In1.Cu)") && done.text.contains("Notes (User.1)"), "{}", done.text);
    assert!(!done.text.contains("PWR"), "{}", done.text);
    assert_eq!(track_layers(&e), BTreeMap::from([(300, in1)]));
    let b = e.board().expect("board");
    assert_eq!(b.vias.iter().map(|v| v.layers).collect::<Vec<_>>(), [(LayerId::F_CU, LayerId::B_CU)]);
    assert!(b.graphics.is_empty());
    assert_eq!(b.zones.len(), 1);
    assert_eq!(b.zones[0].layers.iter().collect::<Vec<_>>(), [LayerId::F_CU]);
    // A pad on every copper layer stays on every copper layer.
    assert_eq!(b.footprints[0].pads[0].layers.copper(), b.copper_layers());

    // By name before function: PWR is the second inner plane here.
    let named = "(0 \"F.Cu\" signal) (4 \"In1.Cu\" power \"GNDPLANE\") (6 \"In2.Cu\" power \"PWR\") (2 \"B.Cu\" signal)";
    let mut e = open(&dir.write("two.kicad_pcb", &pcb(named, "")));
    append(&mut e, &src, None, &NetOption::Keep).expect("append");
    assert_eq!(track_layers(&e), BTreeMap::from([(300, in2)]));
    assert_eq!(e.board().expect("board").footprints[0].pads[0].layers.copper(), e.board().expect("board").copper_layers());

    // Pasting maps layers the same way.
    let two_layer = dir.write("paste.kicad_pcb", &pcb(TWO_LAYERS, ""));
    let text = copy_all(&src);
    let mut e = open(&two_layer);
    let done = paste_with(&mut e, &text, PasteOptions::default(), &NetOption::Keep).expect("paste");
    assert!(done.unmapped.contains("SIG (In1.Cu)") && done.unmapped.contains("PWR (In2.Cu)"), "{}", done.unmapped);
    assert!(e.board().expect("board").tracks.is_empty());
    assert!(!e
        .board()
        .expect("board")
        .vias
        .iter()
        .any(|v| v.layers.1 != LayerId::B_CU), "no via to a layer the board lacks");
}

/// Gives a user layer a function, as `layer.add_user` records it.
fn set_function(e: &mut Engine, layer: LayerId, function: &str) {
    let mut defs = e.board().expect("board").layers.clone();
    let def = defs.iter_mut().find(|d| d.id == layer).expect("layer");
    def.function = Some(function.to_owned());
    e.apply(vec![Op::SetBoardPart(BoardPart::Layers(defs))]).expect("set function");
}

// req: REQ_BRD_176
#[test]
fn req_brd_176_user_layers_are_paired_by_function() {
    let dir = TempDir::new("function");
    let line = format!(
        "(gr_line (start 0 0) (end 5 5) (stroke (width 0.1) (type solid)) (layer \"User.1\") (uuid \"{}\"))\n",
        uuid(5, 1)
    );
    let layers = "(0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (39 \"User.1\" user \"Assembly\")";
    let mut from = open(&dir.write("src.kicad_pcb", &pcb(layers, &line)));
    set_function(&mut from, LayerId::user(1), "assembly drawing");
    let selection: Vec<String> = uuids(&from).into_iter().collect();
    let text = clipboard::copy(&from.snapshot().expect("snapshot"), &selection);

    let layers = "(0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (41 \"User.2\" user \"Drawings\")";
    let mut e = open(&dir.write("dst.kicad_pcb", &pcb(layers, "")));
    set_function(&mut e, LayerId::user(2), "assembly drawing");
    paste(&mut e, &text, PasteOptions::default()).expect("paste");
    let on: Vec<LayerId> = e.board().expect("board").graphics.iter().map(|g| g.layer).collect();
    assert_eq!(on, [LayerId::user(2)]);
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_appending_a_copy_of_the_board_keeps_annotations_on_their_copies() {
    let dir = TempDir::new("itself");
    let src = source(&dir);
    // A dimension between the first pads of R1 and C1.
    let mut e = open(&src);
    let pads: Vec<String> = e.board().expect("board").footprints.iter().map(|f| f.pads[0].uuid.clone()).collect();
    let anchor = |i: usize| Anchor::Pad { uuid: pads[i].clone() };
    let dimension = Dimension::new(&uuid(6, 1), DimKind::Aligned, anchor(0), anchor(1), mm_f64(3.0));
    e.apply(vec![Op::Add(Item::Dimension(dimension))]).expect("add dimension");
    e.save(None).expect("save");
    let copy = dir.write("copy.kicad_pcb", &std::fs::read_to_string(&src).expect("read source"));

    let mut e = open(&src);
    let before = uuids(&e);
    append(&mut e, &copy, None, &NetOption::Keep).expect("append");
    assert_eq!(uuids(&e).len(), 2 * before.len());
    let b = e.board().expect("board");
    assert_eq!(b.dimensions.len(), 2);
    let copied = b.dimensions.iter().find(|d| d.uuid != uuid(6, 1)).expect("the copy");
    let new_pads: BTreeSet<&str> = b
        .footprints
        .iter()
        .filter(|f| !before.contains(&f.uuid))
        .map(|f| f.pads[0].uuid.as_str())
        .collect();
    let anchored: BTreeSet<&str> = [&copied.a, &copied.b].iter().filter_map(|a| a.as_ref().map(Anchor::uuid)).collect();
    assert_eq!(anchored, new_pads);
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_appended_custom_pads_are_saved() {
    let dir = TempDir::new("custom");
    let footprint = format!(
        "(footprint \"l:JP\" (layer \"F.Cu\") (uuid \"{}\") (at 10 10 90)\n\
         (property \"Reference\" \"JP1\" (at 0 -2) (layer \"F.SilkS\"))\n\
         (pad \"1\" smd custom (at 2 0 90) (size 1 1) (layers \"F.Cu\") (options (clearance outline) (anchor rect))\n\
         (primitives (gr_poly (pts (xy 0 -0.5) (xy 1 -0.5) (xy 1 0.5)) (width 0) (fill yes))\n\
         (gr_line (start 0 0) (end 0 1.5) (width 0.2))) (uuid \"{}\")))\n",
        uuid(1, 1),
        uuid(0x3000, 0)
    );
    let src = dir.write("jumper.kicad_pcb", &pcb(TWO_LAYERS, &footprint));
    let mut e = open(&destination(&dir, &["OTHER"]));
    append(&mut e, &src, Some(Point::new(mm_f64(80.0), mm_f64(40.0))), &NetOption::Keep).expect("append");
    let shape = |e: &Engine| {
        let b = e.board().expect("board");
        let pad = &b.footprint("JP1").expect("JP1").pads[0];
        let PadShape::Custom { anchor_circle, prims } = &pad.shape else { panic!("not a custom pad") };
        // Geometry about the pad, without the identities that a primitive does not have.
        let prims: Vec<_> = prims
            .iter()
            .map(|g| {
                let mut g = g.clone();
                translate_graphic(&mut g, Point::ZERO - pad.pos);
                (g.geom, g.width, g.filled)
            })
            .collect();
        (*anchor_circle, prims)
    };
    let appended = shape(&e);
    assert_eq!(appended.1.len(), 2);
    e.save(None).expect("a board with an appended custom pad is saved");
    let saved = e.board_path().expect("path");
    assert_eq!(shape(&open(&saved)), appended);
}

// req: REQ_BRD_175
#[test]
fn req_brd_175_appended_footprints_show_the_texts_their_source_shows() {
    let dir = TempDir::new("fields");
    // As older KiCad files hold it: a property with no place or layer, which draws nothing.
    let bare = footprint(3, "R1", "l:R", (10.0, 10.0), &["SIG"]).replace(
        "(property \"Reference\"",
        "(property \"ki_fp_filters\" \"R_*\")\n(property \"Reference\"",
    );
    let src = dir.write("old.kicad_pcb", &pcb(TWO_LAYERS, &bare));
    let mut e = open(&destination(&dir, &["OTHER"]));
    append(&mut e, &src, None, &NetOption::Keep).expect("append");
    let graphics = |e: &Engine| {
        let b = e.board().expect("board");
        b.footprints.iter().find(|f| f.reference == "R2").expect("R2").graphics.len()
    };
    let shown = graphics(&e);
    e.save(None).expect("save");
    assert_eq!(graphics(&open(&e.board_path().expect("path"))), shown);
}

#[test]
fn append_is_one_undo_step() {
    let dir = TempDir::new("undo");
    let (dst, src) = (destination(&dir, &["OTHER"]), source(&dir));
    let mut e = open(&dst);
    let before = e.s().expect("session").to_kicad_string();
    let history = e.s().expect("session").history().len();
    append(&mut e, &src, None, &NetOption::Keep).expect("append");
    assert_eq!(e.s().expect("session").history().len(), history + 1);
    let b = e.board().expect("board");
    assert!(b.tracks.iter().all(|t| matches!(t.geom, TrackGeom::Segment { .. })));
    assert_eq!(b.tracks.len(), 2);
    e.undo().expect("undo");
    assert_eq!(e.s().expect("session").to_kicad_string(), before);
}
