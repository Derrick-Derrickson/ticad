//! T1.064: a session save writes exactly the nodes of the items that changed, for every item kind
//! the board file can hold; everything else keeps its text.
use std::path::{Path, PathBuf};
use ticad_core::*;
use ticad_model::group::Group;
use ticad_model::layer::LayerId;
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

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("ticad_save_generic");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn fixture(name: &str) -> PathBuf {
    let p = tmp(name);
    std::fs::write(&p, BOARD).unwrap();
    p
}

fn save_text(s: &mut Session, name: &str) -> (PathBuf, String) {
    let p = tmp(name);
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    (p, text)
}

/// The lines that differ between `a` and `b`: the common prefix and suffix are removed, what is
/// left on each side is the changed block.
fn changed_block<'a>(a: &'a str, b: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let p = x.iter().zip(&y).take_while(|(l, r)| l == r).count();
    let max_suffix = x.len().min(y.len()) - p;
    let s = (0..max_suffix).take_while(|&k| x[x.len() - 1 - k] == y[y.len() - 1 - k]).count();
    (x[p..x.len() - s].to_vec(), y[p..y.len() - s].to_vec())
}

/// Edit one item of `kind` (or remove it, when `remove` is set). Returns the text the changed
/// node must contain, or `None` for a kind this task does not write yet.
fn edit(kind: ItemKind, s: &mut Session, remove: bool) -> Option<&'static str> {
    let b = &mut s.board;
    Some(match (kind, remove) {
        (ItemKind::Track, false) => {
            b.tracks.iter_mut().next().unwrap().width = mm_f64(0.5);
            "(width 0.5)"
        }
        (ItemKind::Track, true) => {
            let id = b.tracks.iter_ids().next().unwrap().0;
            b.tracks.remove(id);
            "t1"
        }
        (ItemKind::Via, false) => {
            b.vias.iter_mut().next().unwrap().size = mm_f64(1.0);
            "(size 1)"
        }
        (ItemKind::Via, true) => {
            let id = b.vias.iter_ids().next().unwrap().0;
            b.vias.remove(id);
            "v1"
        }
        (ItemKind::Pad, false) => {
            let gnd = b.intern_net("GND");
            b.footprints[0].pads[0].net = gnd;
            "(net \"GND\")"
        }
        (ItemKind::Footprint, false) => {
            // The footprint and its pad move together (the pad's position is absolute in the model).
            b.footprints[0].pos = Point::mm(14.0, 22.0);
            b.footprints[0].pads[0].pos = Point::mm(13.0, 22.0);
            for g in &mut b.footprints[0].graphics {
                if let GraphicGeom::Text { item, .. } = &mut g.geom {
                    item.at = Point::mm(14.0, 20.0);
                }
            }
            "(at 14 22)"
        }
        (ItemKind::Footprint, true) => {
            b.footprints.clear();
            "fp1"
        }
        (ItemKind::Zone, false) => {
            b.zones[0].fills.push((LayerId::F_CU, vec![Point::mm(0.0, 0.0), Point::mm(1.0, 0.0), Point::mm(1.0, 1.0)]));
            "filled_polygon"
        }
        (ItemKind::Zone, true) => {
            b.zones.clear();
            "z1"
        }
        (ItemKind::Graphic, false) => {
            b.graphics[0].geom = GraphicGeom::Simple(Shape::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(20.0, 0.0) });
            "(end 20 0)"
        }
        (ItemKind::Graphic, true) => {
            b.graphics.clear();
            "g1"
        }
        (ItemKind::Text, false) => {
            b.texts[0].text = "EDITED".into();
            "\"EDITED\""
        }
        (ItemKind::Text, true) => {
            b.texts.clear();
            "tx1"
        }
        (ItemKind::Group, false) => {
            b.add_group(Group { name: "new".into(), uuid: "g-new".into(), members: vec!["y1".into()] }).unwrap();
            "g-new"
        }
        // Kinds without a writer for a single item yet: their fields arrive with later tasks
        // (Dimension, Table, Barcode, Region, FabNote hold only a UUID), or their settings are
        // written by the settings writers and not as items.
        _ => return None,
    })
}

/// Kinds for which `edit` returns `None`, and why.
const NOT_WRITTEN_YET: [ItemKind; 10] = [
    ItemKind::PadShape,
    ItemKind::Padstack,
    ItemKind::Stackup,
    ItemKind::Area,
    ItemKind::Variant,
    ItemKind::FabNote,
    ItemKind::Region,
    ItemKind::Dimension,
    ItemKind::Table,
    ItemKind::Barcode,
];

#[test]
fn save_edit_one_item_of_each_kind_is_minimal_diff() {
    let src = fixture("minimal_in.kicad_pcb");
    for kind in ItemKind::ALL {
        if NOT_WRITTEN_YET.contains(&kind) {
            continue;
        }
        let mut base = Session::open(&src).unwrap();
        let (_, before) = save_text(&mut base, &format!("before_{}.kicad_pcb", kind.name()));
        let mut s = Session::open(&src).unwrap();
        let expect = edit(kind, &mut s, false).unwrap_or_else(|| panic!("{:?} has no writer", kind));
        let (_, after) = save_text(&mut s, &format!("after_{}.kicad_pcb", kind.name()));
        let (old, new) = changed_block(&before, &after);
        assert!(!new.is_empty(), "{:?}: the edit changed nothing", kind);
        assert!(new.len() <= 40, "{:?}: {} lines changed\n{}", kind, new.len(), new.join("\n"));
        assert!(new.iter().any(|l| l.contains(expect)), "{:?}: expected {expect} in\n{}", kind, new.join("\n"));
        assert!(old.len() <= new.len() + 40, "{:?}: old block {} lines", kind, old.len());
    }
}

#[test]
fn save_remove_one_item_of_each_kind_is_minimal_diff() {
    let src = fixture("remove_in.kicad_pcb");
    for kind in [ItemKind::Track, ItemKind::Via, ItemKind::Footprint, ItemKind::Zone, ItemKind::Graphic, ItemKind::Text] {
        let mut base = Session::open(&src).unwrap();
        let (_, before) = save_text(&mut base, &format!("rbefore_{}.kicad_pcb", kind.name()));
        let mut s = Session::open(&src).unwrap();
        let expect = edit(kind, &mut s, true).unwrap();
        let (_, after) = save_text(&mut s, &format!("rafter_{}.kicad_pcb", kind.name()));
        let (old, new) = changed_block(&before, &after);
        assert!(new.is_empty(), "{:?}: removal left lines\n{}", kind, new.join("\n"));
        assert!(old.iter().any(|l| l.contains(expect)), "{:?}: removed node not in\n{}", kind, old.join("\n"));
        assert!(old.len() <= 40, "{:?}: {} lines removed", kind, old.len());
    }
}

#[test]
fn save_then_load_gives_equal_board_for_each_kind() {
    let src = fixture("roundtrip_in.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    for kind in ItemKind::ALL {
        if !NOT_WRITTEN_YET.contains(&kind) {
            edit(kind, &mut s, false).unwrap();
        }
    }
    let (out, _) = save_text(&mut s, "roundtrip_out.kicad_pcb");
    let back = Session::open(&out).unwrap();
    let (a, b) = (&s.board, &back.board);
    assert_eq!(a.tracks, b.tracks, "tracks");
    assert_eq!(a.vias, b.vias, "vias");
    assert_eq!(a.footprints, b.footprints, "footprints");
    assert_eq!(a.zones, b.zones, "zones");
    assert_eq!(a.graphics, b.graphics, "graphics");
    assert_eq!(a.texts, b.texts, "texts");
    assert_eq!(a.groups, b.groups, "groups");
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
        let out = tmp(&format!("unchanged_{name}"));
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
    let src = fixture("cli_in.kicad_pcb");
    let mut s = Session::open(&src).unwrap();
    edit(ItemKind::Footprint, &mut s, false).unwrap();
    edit(ItemKind::Graphic, &mut s, false).unwrap();
    let (out, _) = save_text(&mut s, "cli_out.kicad_pcb");
    let report = tmp("cli_report.json");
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
