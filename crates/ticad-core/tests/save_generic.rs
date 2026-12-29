//! T1.064: a session save writes exactly the nodes of the items that changed, for every item kind
//! the board file can hold; everything else keeps its text. The few changes the writers cannot
//! express are refused, and the file is not written.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ticad_core::*;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::KeepIn;
use ticad_model::board::Keepout;
use ticad_model::group::Group;
use ticad_model::layer::LayerId;
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::region::BoardRegion;
use ticad_model::variant::Variant;
use ticad_model::*;
use ticad_sexpr::Sexpr;

/// One track, via, footprint with a pad, zone, board graphic, board text and group. Modern
/// (KiCad 8) net syntax, so the saver writes net names and no legacy net table.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (segment (start 1 1) (end 5 1) (width 0.25) (layer "F.Cu") (net "") (uuid "t1"))
  (via (at 3 3) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net "") (uuid "v1"))
  (gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "g1"))
  (zone (net "") (net_name "") (layer "F.Cu") (uuid "z1") (name "") (hatch edge 0.5)
    (connect_pads (clearance 0.2)) (min_thickness 0.25)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 0 0) (xy 40 0) (xy 40 40) (xy 0 40)))
    (filled_polygon (layer "F.Cu") (pts (xy 0 0) (xy 40 0) (xy 40 40))))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp1") (at 12 22)
    (property "Reference" "R1" (at 0 -2) (layer "F.SilkS") (uuid "r1") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask") (net "") (uuid "p1"))
  )
  (gr_text "NOTE" (at 5 5 0) (layer "F.SilkS") (uuid "tx1") (effects (font (size 1.5 1.5) (thickness 0.3))))
  (group "old" (id "g-old") (members "x1" "x2"))
)
"#;

/// The files of one test, in a directory that is removed when the test ends (also on panic).
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_save_generic_{}_{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(scratch: &Scratch, name: &str) -> PathBuf {
    let p = scratch.file(name);
    std::fs::write(&p, BOARD).unwrap();
    p
}

fn save_text(scratch: &Scratch, s: &mut Session, name: &str) -> (PathBuf, String) {
    let p = scratch.file(name);
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    (p, text)
}

/// The lines that differ between `a` and `b`: the common prefix and suffix are removed. Returns
/// the index of the first changed line (the same in both texts) and the changed block on each side.
fn changed_block<'a>(a: &'a str, b: &'a str) -> (usize, Vec<&'a str>, Vec<&'a str>) {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let p = x.iter().zip(&y).take_while(|(l, r)| l == r).count();
    let max_suffix = x.len().min(y.len()) - p;
    let s = (0..max_suffix).take_while(|&k| x[x.len() - 1 - k] == y[y.len() - 1 - k]).count();
    (p, x[p..x.len() - s].to_vec(), y[p..y.len() - s].to_vec())
}

/// The line range `[start, end)` of the top-level node of `text` that carries `uuid` (a quoted
/// uuid). Top-level nodes start at a line indented by one tab.
fn top_node(text: &str, uuid: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let quoted = format!("\"{uuid}\"");
    let i = lines.iter().position(|l| l.contains(&quoted))?;
    let top = |l: &str| l.starts_with("\t(");
    let start = (0..=i).rev().find(|&k| top(lines[k]))?;
    let end = (i + 1..lines.len()).find(|&k| top(lines[k]) || lines[k].starts_with(')')).unwrap_or(lines.len());
    Some((start, end))
}

/// What an edit of one item of some kind must produce.
enum Edit {
    /// The item's own node is rewritten; the changed block lies inside it and contains `expect`.
    Node { uuid: &'static str, expect: &'static str },
    /// A settings node (layers, setup, stackup, extension properties) is rewritten; the block
    /// contains `expect`. Settings have no uuid, so the block is not tied to a node.
    Settings { expect: &'static str, max: usize },
}

/// Edit one item of `kind` (or remove it, when `remove` is set).
fn edit(kind: ItemKind, s: &mut Session, remove: bool) -> Edit {
    let b = &mut s.board;
    match (kind, remove) {
        (ItemKind::Track, false) => {
            b.tracks.iter_mut().next().unwrap().width = mm_f64(0.5);
            Edit::Node { uuid: "t1", expect: "(width 0.5)" }
        }
        (ItemKind::Track, true) => {
            let id = b.tracks.iter_ids().next().unwrap().0;
            b.tracks.remove(id);
            Edit::Node { uuid: "t1", expect: "" }
        }
        (ItemKind::Via, false) => {
            b.vias.iter_mut().next().unwrap().size = mm_f64(1.0);
            Edit::Node { uuid: "v1", expect: "(size 1)" }
        }
        (ItemKind::Via, true) => {
            let id = b.vias.iter_ids().next().unwrap().0;
            b.vias.remove(id);
            Edit::Node { uuid: "v1", expect: "" }
        }
        (ItemKind::Pad, false) => {
            let gnd = b.intern_net("GND");
            b.footprints[0].pads[0].net = gnd;
            Edit::Node { uuid: "fp1", expect: "(net \"GND\")" }
        }
        (ItemKind::Footprint, false) => {
            // The footprint and its pad and text move together (the pad's position is absolute in
            // the model, and the text's too).
            b.footprints[0].pos = Point::mm(14.0, 22.0);
            b.footprints[0].pads[0].pos = Point::mm(13.0, 22.0);
            for g in &mut b.footprints[0].graphics {
                if let GraphicGeom::Text { item, .. } = &mut g.geom {
                    item.at = Point::mm(14.0, 20.0);
                }
            }
            Edit::Node { uuid: "fp1", expect: "(at 14 22)" }
        }
        (ItemKind::Footprint, true) => {
            b.footprints.clear();
            Edit::Node { uuid: "fp1", expect: "" }
        }
        (ItemKind::Zone, false) => {
            std::sync::Arc::make_mut(&mut b.zones[0].fills).push((LayerId::F_CU, vec![Point::mm(0.0, 0.0), Point::mm(1.0, 0.0), Point::mm(1.0, 1.0)]));
            Edit::Node { uuid: "z1", expect: "filled_polygon" }
        }
        (ItemKind::Zone, true) => {
            b.zones.clear();
            Edit::Node { uuid: "z1", expect: "" }
        }
        (ItemKind::Graphic, false) => {
            b.graphics[0].geom = GraphicGeom::Simple(Shape::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(20.0, 0.0) });
            Edit::Node { uuid: "g1", expect: "(end 20 0)" }
        }
        (ItemKind::Graphic, true) => {
            b.graphics.clear();
            Edit::Node { uuid: "g1", expect: "" }
        }
        (ItemKind::Text, false) => {
            b.texts[0].text = "EDITED".into();
            Edit::Node { uuid: "tx1", expect: "\"EDITED\"" }
        }
        (ItemKind::Text, true) => {
            b.texts.clear();
            Edit::Node { uuid: "tx1", expect: "" }
        }
        (ItemKind::Group, false) => {
            b.add_group(Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] }).unwrap();
            Edit::Node { uuid: "g-new", expect: "g-new" }
        }
        (ItemKind::Generated, false) => {
            b.generated.push(ticad_model::group::Generated { uuid: "gen-new".into(), kind: "split_plane".into(), ..Default::default() });
            Edit::Settings { expect: "gen-new", max: 6 }
        }
        (ItemKind::Group, true) => {
            b.groups.clear();
            Edit::Node { uuid: "g-old", expect: "" }
        }
        // Items with no node of their own in KiCad's format are stored as one extension property
        // on the board, which is what changes.
        (ItemKind::Stackup, false) => {
            b.stackups.push(ticad_model::stack::Stackup { uuid: "su-new".into() });
            Edit::Settings { expect: "su-new", max: 6 }
        }
        (ItemKind::Padstack, false) => {
            b.padstacks.push(Padstack { uuid: "ps-new".into(), ..Default::default() });
            Edit::Settings { expect: "ps-new", max: 6 }
        }
        (ItemKind::PadShape, false) => {
            b.pad_shapes.push(PadShapeDef { uuid: "s-new".into() });
            Edit::Settings { expect: "s-new", max: 6 }
        }
        (ItemKind::Area, false) => {
            b.areas.push(ticad_model::area::Area { uuid: "a-new".into() });
            Edit::Settings { expect: "a-new", max: 6 }
        }
        (ItemKind::FabNote, false) => {
            b.fab_notes.push(ticad_model::fab::FabNote { uuid: "fn-new".into() });
            Edit::Settings { expect: "fn-new", max: 6 }
        }
        (ItemKind::Region, false) => {
            b.regions.push(BoardRegion { uuid: "r-new".into(), ..Default::default() });
            Edit::Settings { expect: "r-new", max: 6 }
        }
        (ItemKind::Dimension, false) => {
            b.dimensions.push(Dimension { uuid: "d-new".into(), ..Default::default() });
            // A new dimension now carries its KiCad format and style blocks too.
            Edit::Settings { expect: "d-new", max: 20 }
        }
        (ItemKind::Table, false) => {
            b.tables.push(Table { uuid: "t-new".into(), ..Default::default() });
            Edit::Node { uuid: "t-new", expect: "t-new" }
        }
        (ItemKind::Barcode, false) => {
            b.barcodes.push(Barcode { uuid: "b-new".into(), ..Default::default() });
            Edit::Settings { expect: "b-new", max: 6 }
        }
        (ItemKind::Leader, false) => {
            b.leaders.push(Leader { uuid: "l-new".into(), target: None, callout: TextItem::default(), last: Point::mm(1.0, 1.0) });
            // A leader is a KiCad leader dimension plus its ticad extension property.
            Edit::Settings { expect: "l-new", max: 40 }
        }
        (ItemKind::WireBond, false) => {
            b.wire_bonds.push(ticad_model::wire_bond::WireBond {
                uuid: "wb-new".into(),
                die_pad: "pad-1".into(),
                finger_pad: "pad-2".into(),
                ..Default::default()
            });
            Edit::Settings { expect: "wb-new", max: 10 }
        }
        // Settings with their own writers: the variants, and the keep-in mark of a zone.
        (ItemKind::Variant, false) => {
            b.variants.push(Variant { uuid: "v-new".into(), name: "Alt".into(), active: false, overlay: Default::default() });
            Edit::Settings { expect: "Alt", max: 40 }
        }
        _ => panic!("{kind:?}: no edit for this case"),
    }
}

#[test]
fn save_edit_one_item_of_each_kind_is_minimal_diff() {
    let scratch = Scratch::new("save_edit_one_item_of_each_kind_is_minimal_diff");
    let src = fixture(&scratch, "minimal_in.kicad_pcb");
    for kind in ItemKind::ALL {
        let mut base = Session::open(&src).unwrap();
        let (_, before) = save_text(&scratch, &mut base, &format!("before_{}.kicad_pcb", kind.name()));
        let mut s = Session::open(&src).unwrap();
        let e = edit(kind, &mut s, false);
        let out = scratch.file(&format!("after_{}.kicad_pcb", kind.name()));
        let _ = std::fs::remove_file(&out);
        match e {
            Edit::Node { uuid, expect } => {
                let (_, after) = save_text(&scratch, &mut s, &format!("after_{}.kicad_pcb", kind.name()));
                let (p, old, new) = changed_block(&before, &after);
                assert!(!new.is_empty(), "{kind:?}: the edit changed nothing");
                assert!(new.len() <= 40, "{kind:?}: {} lines changed\n{}", new.len(), new.join("\n"));
                assert!(new.iter().any(|l| l.contains(expect)), "{kind:?}: expected {expect} in\n{}", new.join("\n"));
                let (start, end) = top_node(&after, uuid).unwrap_or_else(|| panic!("{kind:?}: no node {uuid} after the save"));
                assert!(start <= p && p + new.len() <= end, "{kind:?}: changed lines {p}..{} outside the node {uuid} ({start}..{end})", p + new.len());
                if let Some((bs, be)) = top_node(&before, uuid) {
                    assert!(bs <= p && p + old.len() <= be, "{kind:?}: old lines outside the node {uuid} before the edit");
                } else {
                    assert!(old.is_empty(), "{kind:?}: lines removed for a node that is new");
                }
            }
            Edit::Settings { expect, max } => {
                let (_, after) = save_text(&scratch, &mut s, &format!("after_{}.kicad_pcb", kind.name()));
                // The lines the save added, wherever they are: a setting can touch a node and the
                // extension properties with the header sections, apart from each other.
                let mut gone: HashMap<&str, usize> = HashMap::new();
                for l in before.lines() {
                    *gone.entry(l).or_default() += 1;
                }
                let new: Vec<&str> = after.lines().filter(|l| match gone.get_mut(l) {
                    Some(n) if *n > 0 => { *n -= 1; false }
                    _ => true,
                }).collect();
                assert!(!new.is_empty(), "{kind:?}: the edit changed nothing");
                assert!(new.len() <= max, "{kind:?}: {} lines changed\n{}", new.len(), new.join("\n"));
                assert!(expect.is_empty() || new.iter().any(|l| l.contains(expect)), "{kind:?}: expected {expect} in\n{}", new.join("\n"));
            }
        }
    }
}

#[test]
fn save_remove_one_item_of_each_kind_is_minimal_diff() {
    let scratch = Scratch::new("save_remove_one_item_of_each_kind_is_minimal_diff");
    let src = fixture(&scratch, "remove_in.kicad_pcb");
    for kind in [ItemKind::Track, ItemKind::Via, ItemKind::Footprint, ItemKind::Zone, ItemKind::Graphic, ItemKind::Text, ItemKind::Group] {
        let mut base = Session::open(&src).unwrap();
        let (_, before) = save_text(&scratch, &mut base, &format!("rbefore_{}.kicad_pcb", kind.name()));
        let mut s = Session::open(&src).unwrap();
        let Edit::Node { uuid, .. } = edit(kind, &mut s, true) else { panic!("{kind:?}: removal is not a node edit") };
        let (_, after) = save_text(&scratch, &mut s, &format!("rafter_{}.kicad_pcb", kind.name()));
        let (p, old, new) = changed_block(&before, &after);
        assert!(new.is_empty(), "{:?}: removal left lines\n{}", kind, new.join("\n"));
        assert!(old.iter().any(|l| l.contains(&format!("\"{uuid}\""))), "{:?}: removed node {uuid} not in\n{}", kind, old.join("\n"));
        assert!(old.len() <= 40, "{:?}: {} lines removed", kind, old.len());
        let (start, end) = top_node(&before, uuid).unwrap();
        assert!(start <= p && p + old.len() <= end, "{kind:?}: removed lines outside the node {uuid}");
    }
}

/// The head of each top-level node of a saved file, in file order.
fn heads_of(text: &str) -> Vec<String> {
    let root = ticad_sexpr::parse(text).unwrap();
    root.as_list().unwrap().iter().map(|n| n.head().unwrap_or("").to_owned()).collect()
}

fn index_of_uuid(text: &str, uuid: &str) -> usize {
    let root = ticad_sexpr::parse(text).unwrap();
    root.as_list()
        .unwrap()
        .iter()
        .position(|n| n.child_str("uuid") == Some(uuid) || (n.head() == Some("group") && n.child_str("id") == Some(uuid)))
        .unwrap_or_else(|| panic!("no top-level node {uuid}"))
}

#[test]
fn save_added_nodes_go_where_kicad_writes_them() {
    let scratch = Scratch::new("save_added_nodes_go_where_kicad_writes_them");
    let src = fixture(&scratch, "place_in.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    s.board.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::mm(0.0, 5.0), b: Point::mm(5.0, 5.0) }),
        layer: LayerId::F_CU,
        width: mm_f64(0.1),
        filled: false,
        net: NetId::NONE,
        uuid: "g-new".into(),
    });
    s.board.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::mm(2.0, 2.0), b: Point::mm(4.0, 2.0) },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: "t-new".into(),
    });
    let (_, text) = save_text(&scratch, &mut s, "place_out.kicad_pcb");
    let heads = heads_of(&text);
    let fp = index_of_uuid(&text, "fp1");
    let grp = index_of_uuid(&text, "g-old");
    let gr = index_of_uuid(&text, "g-new");
    assert!(fp < gr && gr < grp, "a new graphic belongs after the footprints and before the groups: {heads:?}");
    let via = index_of_uuid(&text, "v1");
    let tr = index_of_uuid(&text, "t-new");
    assert!(via < tr && tr < grp, "a new track belongs after the vias and before the groups: {heads:?}");
}

#[test]
fn save_node_order_does_not_depend_on_edit_order() {
    let scratch = Scratch::new("save_node_order_does_not_depend_on_edit_order");
    let src = fixture(&scratch, "order_in.kicad_pcb");
    let add = |s: &mut Session, uuid: &str, x: i64| {
        s.board.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::mm(x as f64, 2.0), b: Point::mm(x as f64 + 1.0, 2.0) },
            width: mm_f64(0.25),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: uuid.into(),
        });
    };
    let mut ab = Session::open(&src).unwrap();
    add(&mut ab, "ta", 6);
    add(&mut ab, "tb", 8);
    let (_, one) = save_text(&scratch, &mut ab, "order_ab.kicad_pcb");
    let mut ba = Session::open(&src).unwrap();
    add(&mut ba, "tb", 8);
    add(&mut ba, "ta", 6);
    let (_, two) = save_text(&scratch, &mut ba, "order_ba.kicad_pcb");
    assert_eq!(one, two, "the same board saved after edits in another order differs");
}

#[test]
fn save_refuses_changes_it_cannot_write_and_writes_nothing() {
    let scratch = Scratch::new("save_refuses_changes_it_cannot_write_and_writes_nothing");
    type Change = fn(&mut Board);
    let cases: [(&str, Change); 4] = [
        ("custom pad shape", |b| b.footprints[0].pads[0].shape = PadShape::Custom { anchor_circle: false, prims: Vec::new() }),
        ("footprint text removed", |b| b.footprints[0].graphics.clear()),
        ("changed footprints sharing a uuid", |b| {
            let mut f = b.footprints[0].clone();
            f.pos = Point::mm(30.0, 30.0);
            b.footprints.push(f);
        }),
        ("board text graphic", |b| {
            let mut g = b.graphics[0].clone();
            g.uuid = "g-text".into();
            g.geom = GraphicGeom::Text { item: b.texts[0].clone(), face: None };
            b.graphics.push(g);
        }),
    ];
    let src = fixture(&scratch, "refuse_in.kicad_pcb");
    for (i, (what, change)) in cases.iter().enumerate() {
        let mut s = Session::open(&src).unwrap();
        change(&mut s.board);
        let out = scratch.file(&format!("refuse_{i}.kicad_pcb"));
        let _ = std::fs::remove_file(&out);
        assert!(s.save(Some(&out)).is_err(), "{what}: saved a change it cannot write");
        assert!(!out.exists(), "{what}: a refused save wrote a file");
    }
}

/// The lines of the changed block of a save of `change`, with the node of `uuid` located in the
/// saved text.
fn edit_and_diff(scratch: &Scratch, name: &str, change: impl Fn(&mut Board)) -> (String, String, Vec<String>) {
    let src = fixture(scratch, &format!("{name}_in.kicad_pcb"));
    let mut base = Session::open(&src).unwrap();
    let (_, before) = save_text(scratch, &mut base, &format!("{name}_before.kicad_pcb"));
    let mut s = Session::open(&src).unwrap();
    change(&mut s.board);
    let (_, after) = save_text(scratch, &mut s, &format!("{name}_after.kicad_pcb"));
    let new: Vec<String> = changed_block(&before, &after).2.iter().map(|l| l.to_string()).collect();
    (before, after, new)
}

/// Changes to a footprint's pad, a zone's own settings and a footprint's drawings are written
/// into that node alone.
#[test]
fn save_writes_pad_zone_and_footprint_changes_inside_their_node() {
    let scratch = Scratch::new("save_writes_pad_zone_and_footprint_changes_inside_their_node");
    type Change = fn(&mut Board);
    let cases: [(&str, &str, &str, Change); 8] = [
        ("pad_size", "fp1", "(size 2 2)", |b| b.footprints[0].pads[0].size = (mm_f64(2.0), mm_f64(2.0))),
        ("pad_shape", "fp1", "roundrect", |b| b.footprints[0].pads[0].shape = PadShape::RoundRect { rratio: 0.25 }),
        ("pad_kind", "fp1", "thru_hole", |b| b.footprints[0].pads[0].kind = PadKind::ThruHole),
        ("pad_layers", "fp1", "(layers \"*.Cu\" \"F.Mask\")", |b| b.footprints[0].pads[0].layers.insert(LayerId::B_CU)),
        ("zone_outline", "z1", "(xy 1 1)", |b| b.zones[0].outline[0][0] = Point::mm(1.0, 1.0)),
        ("zone_net", "z1", "GND", |b| {
            let gnd = b.intern_net("GND");
            b.zones[0].net = gnd;
        }),
        ("zone_priority", "z1", "(priority 3)", |b| b.zones[0].priority = 3),
        ("zone_layers", "z1", "\"B.Cu\"", |b| b.zones[0].layers.insert(LayerId::B_CU)),
    ];
    for (name, uuid, expect, change) in cases {
        let src = fixture(&scratch, &format!("{name}_in.kicad_pcb"));
        let mut base = Session::open(&src).unwrap();
        let (_, before) = save_text(&scratch, &mut base, &format!("{name}_before.kicad_pcb"));
        let mut s = Session::open(&src).unwrap();
        change(&mut s.board);
        let (_, after) = save_text(&scratch, &mut s, &format!("{name}_after.kicad_pcb"));
        let (p, old, new) = changed_block(&before, &after);
        assert!(new.iter().any(|l| l.contains(expect)), "{name}: expected {expect} in\n{}", new.join("\n"));
        let (start, end) = top_node(&after, uuid).unwrap();
        assert!(start <= p && p + new.len() <= end, "{name}: changed lines outside the node {uuid}");
        let (bs, be) = top_node(&before, uuid).unwrap();
        assert!(bs <= p && p + old.len() <= be, "{name}: old lines outside the node {uuid}");
        // Written and read back: the board is the one that was saved.
        let back = Session::open(scratch.file(&format!("{name}_after.kicad_pcb"))).unwrap();
        assert_eq!(back.board.footprints, s.board.footprints, "{name}: footprints after a reload");
        assert_eq!(back.board.zones, s.board.zones, "{name}: zones after a reload");
    }
}

#[test]
fn save_writes_added_footprint_and_zone_where_kicad_does() {
    let scratch = Scratch::new("save_writes_added_footprint_and_zone_where_kicad_does");
    let src = fixture(&scratch, "add_fz_in.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    let gnd = s.board.intern_net("GND");
    let mut f = s.board.footprints[0].clone();
    f.uuid = "fp-new".into();
    f.pos = Point::mm(30.0, 30.0);
    for p in &mut f.pads {
        p.uuid = "p-new".into();
        p.pos = Point::mm(29.0, 30.0);
        p.net = gnd;
    }
    for fl in &mut f.fields {
        fl.text = "R2".into();
    }
    f.reference = "R2".into();
    s.board.footprints.push(f);
    let mut z = s.board.zones[0].clone();
    z.uuid = "z-new".into();
    z.net = gnd;
    z.priority = 2;
    std::sync::Arc::make_mut(&mut z.fills).clear();
    z.outline = vec![vec![Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), Point::mm(5.0, 5.0)]];
    s.board.zones.push(z);
    let (out, text) = save_text(&scratch, &mut s, "add_fz_out.kicad_pcb");
    let heads = heads_of(&text);
    let (fp, new_fp) = (index_of_uuid(&text, "fp1"), index_of_uuid(&text, "fp-new"));
    let (grp, new_z) = (index_of_uuid(&text, "g-old"), index_of_uuid(&text, "z-new"));
    let via = index_of_uuid(&text, "v1");
    assert!(fp < new_fp && new_fp < grp, "a new footprint follows the footprints and precedes the groups: {heads:?}");
    assert!(via < new_z && new_z < grp, "a new zone follows the vias and precedes the groups: {heads:?}");
    // Texts come back from the property nodes with new uuids, so they are left out.
    let strip = |b: &Board| {
        let mut v = b.footprints.clone();
        v.iter_mut().for_each(|f| f.graphics.retain(|g| !matches!(g.geom, GraphicGeom::Text { .. })));
        v
    };
    let back = Session::open(&out).unwrap();
    assert_eq!(strip(&back.board), strip(&s.board), "footprints after a reload");
    assert_eq!(back.board.zones, s.board.zones, "zones after a reload");
    assert!(text.contains("\"R2\""), "the new footprint's fields are written");
    // The nodes that were not edited keep their text.
    let mut base = Session::open(&src).unwrap();
    let (_, before) = save_text(&scratch, &mut base, "add_fz_before.kicad_pcb");
    let (start, end) = top_node(&before, "t1").unwrap();
    let kept = before.lines().collect::<Vec<_>>()[start..end].join("\n");
    assert!(text.contains(&kept), "an unedited node changed");
}

/// Removing, adding and changing a footprint's drawings and pads touches only that node.
#[test]
fn save_writes_footprint_pad_and_drawing_additions_and_removals() {
    let scratch = Scratch::new("save_writes_footprint_pad_and_drawing_additions_and_removals");
    let text = BOARD.replace(
        "(pad \"1\" smd rect",
        "(fp_line (start -1 -1) (end 1 -1) (stroke (width 0.12) (type default)) (layer \"F.SilkS\") (uuid \"fl1\"))\n    (pad \"1\" smd rect",
    );
    let src = scratch.file("fp_gfx_in.kicad_pcb");
    std::fs::write(&src, &text).unwrap();
    let mut base = Session::open(&src).unwrap();
    let (_, before) = save_text(&scratch, &mut base, "fp_gfx_before.kicad_pcb");
    assert!(before.contains("fl1"), "the fixture drawing is read");
    // Change the line, add a second drawing and a second pad.
    let mut s = Session::open(&src).unwrap();
    let fp = &mut s.board.footprints[0];
    assert_eq!(fp.graphics.iter().filter(|g| !matches!(g.geom, GraphicGeom::Text { .. })).count(), 1);
    let line = fp.graphics.iter_mut().find(|g| g.uuid == "fl1").unwrap();
    line.width = mm_f64(0.2);
    let mut extra = line.clone();
    extra.uuid = "fl2".into();
    extra.geom = GraphicGeom::Simple(Shape::Segment { a: Point::mm(11.0, 21.0), b: Point::mm(13.0, 21.0) });
    fp.graphics.push(extra);
    let mut pad = fp.pads[0].clone();
    pad.uuid = "p2".into();
    pad.number = "2".into();
    pad.pos = Point::mm(13.0, 22.0);
    fp.pads.push(pad);
    let (out, after) = save_text(&scratch, &mut s, "fp_gfx_after.kicad_pcb");
    let (p, old, new) = changed_block(&before, &after);
    let (start, end) = top_node(&after, "fp1").unwrap();
    assert!(start <= p && p + new.len() <= end, "the changes are outside the footprint node");
    let (bs, be) = top_node(&before, "fp1").unwrap();
    assert!(bs <= p && p + old.len() <= be);
    assert!(after.contains("fl2") && after.contains("\"p2\"") && after.contains("(width 0.2)"), "{after}");
    let back = Session::open(&out).unwrap();
    assert_eq!(back.board.footprints, s.board.footprints);
    // Then remove them again.
    let mut s2 = Session::open(&out).unwrap();
    s2.board.footprints[0].pads.truncate(1);
    s2.board.footprints[0].graphics.retain(|g| g.uuid != "fl2" && g.uuid != "fl1");
    let (_, gone) = save_text(&scratch, &mut s2, "fp_gfx_gone.kicad_pcb");
    assert!(!gone.contains("fl1") && !gone.contains("fl2") && !gone.contains("\"p2\""));
    assert!(gone.contains("\"p1\""));
}

/// The settings with their own writers change only their own text.
#[test]
fn save_settings_changes_only_their_own_lines() {
    let scratch = Scratch::new("save_settings_changes_only_their_own_lines");
    // The fixture has no stackup, so the writer adds one: every added line is inside the stackup
    // node (two tabs for its own lines, deeper for its content) or is the extension property.
    let (before, after, _) = edit_and_diff(&scratch, "stack", |b| b.stack.via_plating = mm_f64(0.05));
    let mut old: Vec<&str> = before.lines().collect();
    let mut added = Vec::new();
    for l in after.lines() {
        match old.iter().position(|x| *x == l) {
            Some(i) => {
                old.remove(i);
            }
            None => added.push(l),
        }
    }
    assert!(old.is_empty(), "lines were lost: {old:?}");
    assert!(added.iter().any(|l| l.contains("via_plating") && l.contains("50000nm")), "{added:?}");
    assert!(
        added.iter().all(|l| l.starts_with("\t\t\t") || l.starts_with("\t\t(stackup") || l.starts_with("\t\t)") || l.starts_with("\t(property \"ticad:stack\"")),
        "a line outside the stackup changed: {added:?}"
    );
    let (_, _, fab) = edit_and_diff(&scratch, "fab", |b| b.fab.plated_edge = Some(true));
    assert!(fab.iter().any(|l| l.contains("edge_plating")) && fab.len() <= 40, "{fab:?}");
    let (_, _, area) = edit_and_diff(&scratch, "keepin", |b| {
        b.zones[0].keepout = Some(Keepout { tracks: false, vias: false, pads: false, copperpour: false, footprints: false, keep_in: Some(KeepIn::Routing), height: None, stencil: None });
    });
    assert!(area.iter().any(|l| l.contains("z1")) && area.len() <= 12, "{area:?}");
}

/// The board graphic `gr_line` with a loaded width form and its own net, stroke type and locked
/// flag. Its fill, stroke and net must come out as KiCad writes them.
#[test]
fn save_writes_graphic_in_kicad_syntax_and_keeps_what_it_does_not_model() {
    let scratch = Scratch::new("save_writes_graphic_in_kicad_syntax_and_keeps_what_it_does_not_model");
    let src = scratch.file("gr_syntax_in.kicad_pcb");
    let text = BOARD.replace(
        "(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type default)) (layer \"Edge.Cuts\") (uuid \"g1\"))",
        "(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type dash)) (layer \"Edge.Cuts\") (locked yes) (uuid \"g1\"))\n  (gr_rect (start 1 1) (end 2 2) (stroke (width 0.1) (type default)) (fill none) (layer \"F.SilkS\") (net \"\") (uuid \"gr1\"))",
    );
    std::fs::write(&src, &text).unwrap();
    let mut s = Session::open(&src).unwrap();
    s.board.graphics[0].geom = GraphicGeom::Simple(Shape::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(20.0, 0.0) });
    let (_, out) = save_text(&scratch, &mut s, "gr_syntax_out.kicad_pcb");
    let (start, end) = top_node(&out, "g1").unwrap();
    let node = out.lines().collect::<Vec<_>>()[start..end].join("\n");
    assert!(!node.contains("(fill"), "a line has no fill child:\n{node}");
    assert!(node.contains("(type dash)"), "the stroke type is kept:\n{node}");
    assert!(node.contains("(locked yes)"), "an unknown child is kept:\n{node}");
}

/// Every item kind, one edit each (an added item, or a changed or removed one), then one save and
/// one reload: the reloaded board equals the edited one, kind by kind.
#[test]
fn save_then_load_gives_equal_board_for_each_kind() {
    let scratch = Scratch::new("roundtrip");
    let src = scratch.file("roundtrip_in.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let out = scratch.file("roundtrip_out.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    for kind in ItemKind::ALL {
        edit(kind, &mut s, false);
    }
    s.save(Some(&out)).unwrap();
    let back = Session::open(&out).unwrap();
    let (a, b) = (&s.board, &back.board);
    assert_eq!(a.tracks, b.tracks, "tracks");
    assert_eq!(a.vias, b.vias, "vias");
    assert_eq!(a.footprints, b.footprints, "footprints");
    assert_eq!(a.zones, b.zones, "zones");
    assert_eq!(a.graphics, b.graphics, "graphics");
    assert_eq!(a.texts, b.texts, "texts");
    assert_eq!(a.groups, b.groups, "groups");
    assert_eq!(a.stackups, b.stackups, "stackups");
    assert_eq!(a.padstacks, b.padstacks, "padstacks");
    assert_eq!(a.pad_shapes, b.pad_shapes, "pad shapes");
    assert_eq!(a.areas, b.areas, "areas");
    assert_eq!(a.fab_notes, b.fab_notes, "fab notes");
    assert_eq!(a.regions, b.regions, "regions");
    assert_eq!(a.dimensions, b.dimensions, "dimensions");
    assert_eq!(a.tables, b.tables, "tables");
    assert_eq!(a.barcodes, b.barcodes, "barcodes");
    assert_eq!(a.leaders, b.leaders, "leaders");
}

fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // The worktree has no corpus; the main checkout one level above `.claude/worktrees` does.
    let Some(dir) = [root.join("../../corpus/boards"), root.join("../../../../../corpus/boards")].into_iter().find(|p| p.is_dir()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if let Ok(files) = std::fs::read_dir(e.path()) {
            for f in files.flatten() {
                if f.path().extension().is_some_and(|x| x == "kicad_pcb") {
                    out.push(f.path());
                }
            }
        }
    }
    out.sort();
    out
}

#[test]
fn save_unchanged_board_is_byte_identical_on_corpus() {
    let scratch = Scratch::new("save_unchanged_board_is_byte_identical_on_corpus");
    let boards = corpus_boards();
    if boards.is_empty() {
        eprintln!("corpus not available, skipping");
        return;
    }
    // Known exceptions, each checked semantically below instead of byte for byte:
    // - One-Air-Max repeats footprint field uuids across copies of one footprint; the loader
    //   repairs them (`read::dedup_uuids`), so the saved uuids differ and nothing else does.
    // - RoyalBlue54L-Feather has teardrop nodes written on one line; the saver writes KiCad's
    //   layout, and the parsed tree is the same.
    const UUID_REPAIRED: [&str; 1] = ["One-Air-Max.kicad_pcb"];
    const FORMAT_ONLY: [&str; 1] = ["RoyalBlue54L-Feather.kicad_pcb"];
    let mut changed = Vec::new();
    for src in &boards {
        let name = src.file_name().unwrap().to_string_lossy().into_owned();
        let original = std::fs::read_to_string(src).unwrap();
        let mut s = Session::open(src).unwrap();
        let out = scratch.file(&format!("unchanged_{name}"));
        s.save(Some(&out)).unwrap();
        let saved = std::fs::read_to_string(&out).unwrap();
        if saved == original {
            continue;
        }
        let same_tree = |a: &str, b: &str| {
            let (mut x, mut y) = (ticad_sexpr::parse(a).unwrap(), ticad_sexpr::parse(b).unwrap());
            mask_uuids(&mut x);
            mask_uuids(&mut y);
            x == y
        };
        if UUID_REPAIRED.contains(&name.as_str()) || FORMAT_ONLY.contains(&name.as_str()) {
            if !same_tree(&original, &saved) {
                changed.push(format!("{} (not the same tree apart from uuids)", src.display()));
            }
        } else {
            changed.push(src.display().to_string());
        }
    }
    assert!(changed.is_empty(), "{} of {} boards changed on an unchanged save:\n{}", changed.len(), boards.len(), changed.join("\n"));
}

/// Blank the value of every `(uuid ..)` node, so two trees compare equal when they differ only in
/// their uuids.
fn mask_uuids(s: &mut Sexpr) {
    if let Some(l) = s.as_list_mut() {
        if l.len() == 2 && matches!(&l[0], Sexpr::Atom(h) if h == "uuid") {
            l[1] = Sexpr::Str(String::new());
        } else {
            for c in l.iter_mut() {
                mask_uuids(c);
            }
        }
    }
}

#[test]
fn kicad_cli_opens_saved_fixture() {
    let scratch = Scratch::new("kicad_cli_opens_saved_fixture");
    let src = fixture(&scratch, "cli_in.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    edit(ItemKind::Footprint, &mut s, false);
    edit(ItemKind::Graphic, &mut s, false);
    let (out, _) = save_text(&scratch, &mut s, "cli_out.kicad_pcb");
    let report = scratch.file("cli_report.json");
    let _ = std::fs::remove_file(&report);
    match std::process::Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&report)
        .arg(&out)
        .output()
    {
        Ok(o) => {
            assert!(o.status.success(), "kicad-cli failed: {}", String::from_utf8_lossy(&o.stderr));
            assert!(report.exists(), "kicad-cli wrote no report");
        }
        Err(e) => eprintln!("kicad-cli not available, skipping: {e}"),
    }
}

/// KiCad's order of the header sections; the items follow them.
const HEADER: [&str; 10] = ["version", "generator", "generator_version", "general", "paper", "title_block", "layers", "setup", "property", "net"];

/// Assert the top-level nodes of `text` are in KiCad's order: the header sections in their order,
/// then the items; and the copper layers open the layer table.
fn assert_canonical_header(text: &str) {
    let root = ticad_sexpr::parse(text).unwrap();
    let heads: Vec<&str> = root.args().iter().filter_map(Sexpr::head).collect();
    let ranks: Vec<usize> = heads.iter().map(|h| HEADER.iter().position(|x| x == h).unwrap_or(HEADER.len())).collect();
    assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "top-level nodes out of KiCad's order: {heads:?}");
    for h in ["general", "paper", "layers", "setup"] {
        assert!(heads.contains(&h), "no ({h}) section: {heads:?}");
    }
    assert!(root.child("general").and_then(|g| g.child("thickness")).is_some(), "no board thickness in (general)");
    let layers: Vec<LayerId> = root.child("layers").unwrap().args().iter().filter_map(|e| e.arg(0)?.as_str().and_then(LayerId::from_name)).collect();
    let n_cu = layers.iter().filter(|l| l.is_copper()).count();
    assert!(n_cu >= 2 && layers[..n_cu].iter().all(|l| l.is_copper()), "the copper layers do not open the layer table: {layers:?}");
}

/// Load `path` with kicad-cli, when it is installed.
fn kicad_cli_loads(scratch: &Scratch, path: &Path) {
    let report = scratch.file("skeleton_report.json");
    match std::process::Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "--output"]).arg(&report).arg(path).output() {
        Ok(o) => assert!(o.status.success() && report.exists(), "kicad-cli could not load {}: {}{}", path.display(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(e) => eprintln!("kicad-cli not available, skipping: {e}"),
    }
}

/// A board with layers (listed out of KiCad's order) and items, built in code.
fn built_board() -> Board {
    let mut b = Board::new();
    for (id, kind) in [(LayerId::F_CU, "signal"), (LayerId::F_MASK, "user"), (LayerId::EDGE_CUTS, "user"), (LayerId::B_CU, "signal"), (LayerId::F_SILKS, "user")] {
        b.layers.push(LayerDef { id, kind: kind.into(), user_name: None, function: None });
    }
    let gnd = b.intern_net("GND");
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::mm(2.0, 2.0), b: Point::mm(8.0, 2.0) },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: gnd,
        locked: false,
        uuid: "t-sk".into(),
    });
    b
}

/// A board filled into a skeleton (a minimal file without header sections) is saved with the
/// sections it lacked in KiCad's order, before the items, and KiCad loads it.
#[test]
fn skeleton_board_saves_header_in_kicad_order() {
    let scratch = Scratch::new("skeleton_board_saves_header_in_kicad_order");
    // An imported or generated board: the session starts from a skeleton tree.
    let mut s = Session::from_board(built_board());
    let (out, text) = save_text(&scratch, &mut s, "from_board.kicad_pcb");
    assert_canonical_header(&text);
    kicad_cli_loads(&scratch, &out);

    // A skeleton file opened and filled in place.
    let src = scratch.file("skeleton.kicad_pcb");
    std::fs::write(&src, "(kicad_pcb (version 20240108) (generator \"ticad\"))\n").unwrap();
    let mut s = Session::open(&src).unwrap();
    let built = built_board();
    s.board.layers = built.layers.clone();
    let gnd = s.board.intern_net("GND");
    let mut t = built.tracks.iter().next().unwrap().clone();
    t.net = gnd;
    s.board.tracks.push(t);
    let (out, text) = save_text(&scratch, &mut s, "filled.kicad_pcb");
    assert_canonical_header(&text);
    kicad_cli_loads(&scratch, &out);

    // An unchanged skeleton is written as it was read.
    let mut s = Session::open(&src).unwrap();
    let (_, text) = save_text(&scratch, &mut s, "unchanged.kicad_pcb");
    assert_eq!(text, Session::open(&src).unwrap().to_kicad_string());
    assert!(!text.contains("(layers"), "an unchanged skeleton gained sections: {text}");
}
