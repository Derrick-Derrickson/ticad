//! Acceptance tests for the initial spread of components a netlist update adds (T3.080,
//! REQ_BRD_123).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_core::Op;
use ticad_engine::eco::PlanOptions;
use ticad_engine::place_auto::pack::ArrangeGroupBy;
use ticad_engine::structure::{AreaMark, Outline, ZoneSettings};
use ticad_engine::{courtyard, Engine};
use ticad_model::area::RoomBinding;
use ticad_model::group::Group;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point, Rect};
use ticad_model::{Board, Footprint, Item};

const BLANK: &str = "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(general (thickness 1.6))\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(2 \"B.Cu\" signal)\n\t\t(25 \"Edge.Cuts\" user)\n\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")\n\t\t(29 \"B.CrtYd\" user \"B.Courtyard\")\n\t\t(35 \"F.Fab\" user)\n\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")\n\t)\n\t(setup (pad_to_mask_clearance 0))\n\t(net 0 \"\")\n)\n";

/// The board outline is 0..30 x 0..20 mm.
const OUTLINE_RIGHT_MM: f64 = 30.0;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_spread_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A two-pad library footprint with a courtyard of `w` x `h` mm centred on its origin.
fn library_footprint(w: f64, h: f64) -> String {
    let (hw, hh) = (w / 2.0, h / 2.0);
    format!(
        "(footprint \"P\"\n\t(layer \"F.Cu\")\n\t(fp_rect (start {} {}) (end {hw} {hh}) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\"))\n\t(pad \"1\" smd rect (at -0.5 0) (size 0.6 0.6) (layers \"F.Cu\"))\n\t(pad \"2\" smd rect (at 0.5 0) (size 0.6 0.6) (layers \"F.Cu\"))\n)\n",
        -hw, -hh
    )
}

struct Fixture {
    dir: Scratch,
}

impl Fixture {
    /// A board with a 30 x 20 mm outline and a library with `Lib:Small` and `Lib:Big`.
    fn new(tag: &str) -> (Fixture, Engine) {
        let dir = Scratch::new(tag);
        let lib = dir.0.join("libs").join("Lib.pretty");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("Small.kicad_mod"), library_footprint(3.0, 2.0)).unwrap();
        std::fs::write(lib.join("Big.kicad_mod"), library_footprint(6.0, 4.0)).unwrap();
        let board = dir.0.join("b.kicad_pcb");
        std::fs::write(&board, BLANK).unwrap();
        let mut e = Engine::new();
        e.open(&board).unwrap();
        e.set_outline(Outline::Rect { x0: 0.0, y0: 0.0, x1: OUTLINE_RIGHT_MM, y1: 20.0, r: 0.0 }).unwrap();
        (Fixture { dir }, e)
    }

    fn libs(&self) -> Vec<PathBuf> {
        vec![self.dir.0.join("libs")]
    }

    fn netlist(&self, name: &str, comps: &[Comp]) -> PathBuf {
        let mut s = String::from("(export (version \"E\")\n  (components\n");
        for c in comps {
            s.push_str(&format!(
                "    (comp (ref \"{}\") (value \"{}\") (footprint \"Lib:{}\") (sheetpath (names \"/{}/\") (tstamps \"/sheet-{}/\")) (tstamps \"id-{}\"))\n",
                c.reference, c.value, c.footprint, c.sheet, c.sheet, c.reference
            ));
        }
        s.push_str("  )\n  (nets)\n  (groups\n");
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for c in comps {
            if let Some(g) = c.group {
                groups.entry(g).or_default().push(c.reference);
            }
        }
        for (g, members) in groups {
            let members: Vec<String> = members.iter().map(|m| format!("\"{m}\"")).collect();
            s.push_str(&format!("    (group \"{g}\" (members {}))\n", members.join(" ")));
        }
        s.push_str("  ))\n");
        let path = self.dir.0.join(name);
        std::fs::write(&path, s).unwrap();
        path
    }

    fn import(&self, e: &mut Engine, net: &Path) {
        e.import_netlist_with(net, &self.libs()).unwrap();
    }

    fn apply_with(&self, e: &mut Engine, net: &Path, group_new_by: ArrangeGroupBy, transfer_groups: bool) {
        let opts = PlanOptions { libs: self.libs(), group_new_by, transfer_groups, ..Default::default() };
        e.plan_netlist_with_options(net, opts).unwrap();
        e.apply_netlist(&[]).unwrap();
    }
}

#[derive(Clone, Copy)]
struct Comp {
    reference: &'static str,
    value: &'static str,
    footprint: &'static str,
    sheet: &'static str,
    group: Option<&'static str>,
}

fn comp(reference: &'static str, value: &'static str, sheet: &'static str) -> Comp {
    Comp { reference, value, footprint: "Small", sheet, group: None }
}

/// Twelve parts whose sheets and values alternate with the reference, in two sizes.
fn mixed_parts() -> Vec<Comp> {
    let mut v = vec![
        comp("R1", "10k", "A"),
        comp("R2", "10k", "B"),
        comp("R3", "1k", "A"),
        comp("R4", "1k", "B"),
        comp("R5", "10k", "A"),
        comp("R6", "10k", "B"),
        comp("R7", "1k", "A"),
        comp("R8", "1k", "B"),
        comp("C1", "100n", "A"),
        comp("C2", "100n", "B"),
        comp("U1", "MCU", "A"),
        comp("U2", "MCU", "B"),
    ];
    for c in &mut v {
        if c.reference.starts_with('U') {
            c.footprint = "Big";
        }
    }
    v
}

fn fp<'a>(b: &'a Board, reference: &str) -> &'a Footprint {
    b.footprint(reference).unwrap()
}

fn assert_no_overlap(b: &Board) {
    let all: Vec<(&str, Rect)> = b.footprints.iter().map(|f| (f.reference.as_str(), courtyard(f))).collect();
    for (i, (ra, a)) in all.iter().enumerate() {
        for (rb, c) in &all[i + 1..] {
            let apart = a.max.x <= c.min.x || c.max.x <= a.min.x || a.max.y <= c.min.y || c.max.y <= a.min.y;
            assert!(apart, "{ra} {a:?} overlaps {rb} {c:?}");
        }
    }
}

fn assert_outside_outline(b: &Board, refs: &[Comp]) {
    for c in refs {
        let r = courtyard(fp(b, c.reference));
        assert!(r.min.x > mm_f64(OUTLINE_RIGHT_MM), "{} is not outside the outline: {r:?}", c.reference);
    }
}

/// The keys of `parts` in reading order (rows top to bottom, left to right), runs collapsed.
fn runs(b: &Board, parts: &[Comp], key: impl Fn(&Comp) -> &'static str) -> Vec<&'static str> {
    let mut v: Vec<(i64, i64, &'static str)> = parts
        .iter()
        .map(|c| {
            let r = courtyard(fp(b, c.reference));
            (r.min.y, r.min.x, key(c))
        })
        .collect();
    v.sort();
    let mut out: Vec<&'static str> = v.into_iter().map(|t| t.2).collect();
    out.dedup();
    out
}

/// Every key forms exactly one run.
fn assert_grouped(b: &Board, parts: &[Comp], key: impl Fn(&Comp) -> &'static str) {
    let r = runs(b, parts, &key);
    let mut unique = r.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(r.len(), unique.len(), "groups are split: {r:?}");
}

fn positions(b: &Board) -> BTreeMap<String, (Point, LayerId)> {
    b.footprints.iter().map(|f| (f.reference.clone(), (f.pos, f.layer))).collect()
}

// req: REQ_BRD_123
#[test]
fn req_brd_123_new_parts_outside_outline_grouped_by_sheet() {
    let (f, mut e) = Fixture::new("sheet");
    let parts = mixed_parts();
    f.import(&mut e, &f.netlist("a.net", &parts));

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), parts.len());
    assert_outside_outline(b, &parts);
    assert_no_overlap(b);
    assert_grouped(b, &parts, |c| c.sheet);
    assert!(parts.iter().all(|c| b.never_moved.contains(&fp(b, c.reference).uuid)), "new parts are still unplaced");

    // Compact: a block of several rows beside the outline, not one long line.
    let block = b.footprints.iter().fold(Rect::EMPTY, |r, f| r.union(&courtyard(f)));
    assert!(block.width() < mm_f64(30.0) && block.height() < mm_f64(30.0), "{block:?}");
    assert!(block.min.x - mm_f64(OUTLINE_RIGHT_MM) <= mm_f64(5.1), "block stays next to the board: {block:?}");
}

// req: REQ_BRD_123
#[test]
fn req_brd_123_group_by_room_and_value_options() {
    let mut parts = mixed_parts();
    for c in &mut parts {
        if ["R1", "R4", "R6", "R7", "C2"].contains(&c.reference) {
            c.group = Some("PSU");
        }
    }

    // By value.
    let (f, mut e) = Fixture::new("value");
    f.apply_with(&mut e, &f.netlist("a.net", &parts), ArrangeGroupBy::Value, false);
    let b = e.board().unwrap();
    assert_outside_outline(b, &parts);
    assert_no_overlap(b);
    assert_grouped(b, &parts, |c| c.value);
    assert!(runs(b, &parts, |c| c.sheet).len() > 2, "value grouping must not be sheet grouping");

    // By sheet, chosen explicitly.
    let (f, mut e) = Fixture::new("sheet_option");
    f.apply_with(&mut e, &f.netlist("a.net", &parts), ArrangeGroupBy::Sheet, false);
    assert_grouped(e.board().unwrap(), &parts, |c| c.sheet);

    // By room: the room is bound to the group PSU, which the update fills.
    let (f, mut e) = Fixture::new("room");
    let group = Group { name: "PSU".into(), uuid: "00000000-0000-0000-0000-00000000f5f5".into(), members: Vec::new() };
    e.apply(vec![Op::Add(Item::Group(group.clone()))]).unwrap();
    let zone = ZoneSettings { name: Some("PsuRoom".into()), allow_footprints: Some(true), ..Default::default() };
    let mark = AreaMark { room: Some(RoomBinding::Group(group.uuid.clone())), ..Default::default() };
    let outline = Outline::Rect { x0: 2.0, y0: 2.0, x1: 20.0, y1: 15.0, r: 0.0 };
    e.add_area(&["F.Cu".into()], Some(outline), &zone, &mark).unwrap();
    f.apply_with(&mut e, &f.netlist("a.net", &parts), ArrangeGroupBy::Room, true);
    let b = e.board().unwrap();
    assert_outside_outline(b, &parts);
    assert_no_overlap(b);
    assert_grouped(b, &parts, |c| c.group.unwrap_or(""));
}

// req: REQ_BRD_123
#[test]
fn req_brd_123_second_import_does_not_stack_on_first() {
    let (f, mut e) = Fixture::new("second");
    let first = mixed_parts();
    f.import(&mut e, &f.netlist("a.net", &first));

    // One parked part is turned over: the next import must keep clear of it on either side.
    let mut turned = fp(e.board().unwrap(), "R1").clone();
    turned.layer = LayerId::B_CU;
    for g in &mut turned.graphics {
        g.layer = LayerId::B_CRTYD;
    }
    e.apply(vec![Op::Replace(Item::Footprint(turned))]).unwrap();
    let before = positions(e.board().unwrap());

    let added = [
        comp("R20", "10k", "A"),
        comp("R21", "10k", "B"),
        comp("R22", "1k", "A"),
        comp("R23", "1k", "B"),
        comp("R24", "22k", "A"),
        comp("R25", "22k", "B"),
    ];
    let mut both = first.clone();
    both.extend(added);
    f.import(&mut e, &f.netlist("b.net", &both));

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), both.len());
    let after = positions(b);
    for (reference, at) in &before {
        assert_eq!(after[reference], *at, "{reference} moved");
    }
    assert_outside_outline(b, &added);
    assert_no_overlap(b);
}

// req: REQ_BRD_123
#[test]
fn netlist_import_one_undo_step() {
    let (f, mut e) = Fixture::new("undo");
    f.import(&mut e, &f.netlist("a.net", &[comp("R1", "10k", "A")]));
    // R1 is placed on the board by the user: later updates must leave it there.
    let mut placed = fp(e.board().unwrap(), "R1").clone();
    let target = Point::new(mm_f64(10.0), mm_f64(10.0));
    ticad_core::ops::place_footprint_in_place(&mut placed, target, 90.0);
    e.apply(vec![Op::Replace(Item::Footprint(placed))]).unwrap();

    let before = positions(e.board().unwrap());
    let never_moved = e.board().unwrap().never_moved.clone();
    let applied = |e: &Engine| e.s().unwrap().entries().iter().filter(|x| x.applied).count();
    let steps = applied(&e);

    f.import(&mut e, &f.netlist("b.net", &mixed_parts()));
    assert_eq!(applied(&e), steps + 1, "footprints and their positions are one commit");
    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), mixed_parts().len());
    assert_eq!(fp(b, "R1").pos, target);
    assert_eq!(fp(b, "R1").angle, 90.0);
    assert_no_overlap(b);

    e.undo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(positions(b), before);
    assert_eq!(b.never_moved, never_moved);
}

/// A design block layout can be excluded after planning; its part must then still be beside the
/// board, and the other parts keep clear of the place the layout would have filled.
#[test]
fn excluded_design_block_layout_leaves_the_part_beside_the_board() {
    let parts = [comp("R1", "10k", "A"), comp("R2", "10k", "A")];
    for exclude in [false, true] {
        let (f, mut e) = Fixture::new(if exclude { "block_out" } else { "block_in" });
        let net = f.netlist("a.net", &parts);
        let text = std::fs::read_to_string(&net).unwrap();
        let text = text.trim_end().strip_suffix(')').unwrap();
        std::fs::write(&net, format!("{text}\n  (design_blocks (design_block (name \"blk\") (comp (ref \"R1\") (at 36 1 0)))))\n")).unwrap();

        let opts = PlanOptions { libs: f.libs(), apply_design_blocks: true, ..Default::default() };
        e.plan_netlist_with_options(&net, opts).unwrap();
        let ids: &[&str] = if exclude { &["block:R1:blk"] } else { &[] };
        e.apply_netlist(ids).unwrap();

        let b = e.board().unwrap();
        assert_no_overlap(b);
        if exclude {
            assert_outside_outline(b, &parts);
        } else {
            assert_eq!(fp(b, "R1").pos, Point::new(mm_f64(36.0), mm_f64(1.0)));
            assert_outside_outline(b, &parts[1..]);
        }
    }
}
