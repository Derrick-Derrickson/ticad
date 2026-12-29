//! T3.100: design block libraries and saving a selection as a block (REQ_LIB_183, REQ_BRD_171,
//! REQ_LIB_187, ARCH_PLACE_003, ARCH_LIB_001).

use std::path::{Path, PathBuf};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::blocks::{self, BlockLibrary, DesignBlock};
use ticad_lib::Library;
use ticad_model::{Board, GraphicGeom, LayerId, Point, Shape, TrackGeom};

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ticad_t3100_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn part(reference: &str, sheet: &str, at: (f64, f64), nets: [&str; 2]) -> String {
    let (x, y) = at;
    format!(
        r#"  (footprint "Passive:P0603" (layer "F.Cu") (uuid "{reference}-fp") (at {x} {y})
    (property "Reference" "{reference}" (at 0 -1.5 0) (layer "F.SilkS") (uuid "{reference}-r") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "v-{reference}" (at 0 1.5 0) (layer "F.Fab") (uuid "{reference}-v") (effects (font (size 1 1) (thickness 0.15))))
    (path "/sym-{reference}") (sheetname "{sheet}") (sheetfile "channel.kicad_sch")
    (attr smd)
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.95) (layers "F.Cu" "F.Mask") (net "{a}") (uuid "{reference}-1"))
    (pad "2" smd rect (at 0.8 0) (size 0.8 0.95) (layers "F.Cu" "F.Mask") (net "{b}") (uuid "{reference}-2"))
    (model "${{KICAD10_3DMODEL_DIR}}/P0603.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))
  )
"#,
        a = nets[0],
        b = nets[1],
    )
}

fn zone(uuid: &str, net: &str, keepout: bool, x: f64) -> String {
    let body = if keepout {
        "(keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))".to_owned()
    } else {
        "(connect_pads (clearance 0.2)) (min_thickness 0.25) (fill (thermal_gap 0.3) (thermal_bridge_width 0.3))".to_owned()
    };
    let x2 = x + 4.0;
    format!(
        "  (zone (net \"{net}\") (layer \"F.Cu\") (uuid \"{uuid}\") (hatch edge 0.5) {body}\n    (polygon (pts (xy {x} 44) (xy {x2} 44) (xy {x2} 48) (xy {x} 48))))\n"
    )
}

/// A channel on sheet `/CH1/` (R1, C1, routing, a zone, a rule area, silk and a cut-out) with a
/// connector J1 on the root sheet, and some net-less copper.
fn board_text() -> String {
    let mut t = String::from(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user) (1 \"F.Mask\" user) (35 \"F.Fab\" user))\n",
    );
    t += &part("R1", "/CH1/", (50.0, 40.0), ["/CH1/IN", "/CH1/MID"]);
    t += &part("C1", "/CH1/", (55.0, 42.0), ["/CH1/MID", "GND"]);
    t += &part("J1", "/", (80.0, 40.0), ["/CH1/IN", "GND"]);
    t += r#"  (segment (start 50.8 40) (end 54.2 42) (width 0.25) (layer "F.Cu") (net "/CH1/MID") (uuid "t-mid-1"))
  (segment (start 54.2 42) (end 54.2 45) (width 0.25) (layer "F.Cu") (net "/CH1/MID") (uuid "t-mid-2"))
  (segment (start 49.2 40) (end 45 40) (width 0.25) (layer "F.Cu") (net "/CH1/IN") (uuid "t-in"))
  (segment (start 60 50) (end 64 50) (width 0.5) (layer "B.Cu") (net "") (uuid "t-loose"))
  (via (at 55.8 43) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND") (uuid "via-gnd"))
  (gr_line (start 48 38) (end 58 38) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "g-silk"))
  (gr_circle (center 62 52) (end 63 52) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "g-hole"))
"#;
    t += &zone("z-pour", "GND", false, 48.0);
    t += &zone("z-rule", "", true, 70.0);
    t += ")\n";
    t
}

/// The channel: everything of `/CH1/` but the second MID segment.
const CHANNEL: &str = "R1,C1,t-mid-1,t-in,via-gnd,g-silk,z-pour,z-rule";
/// Items with no connectivity.
const LOOSE: &str = "g-silk,g-hole,t-loose";

fn open(dir: &Temp) -> (Registry, Engine) {
    let path = dir.0.join("main.kicad_pcb");
    std::fs::write(&path, board_text()).unwrap();
    let registry = ticad_edit::commands::registry();
    let mut engine = Engine::default();
    let r = registry.invoke(&mut engine, "board.open", Params::new().text("path", &path.display().to_string()));
    assert!(!r.is_error, "{}", r.text);
    (registry, engine)
}

fn save(r: &Registry, e: &mut Engine, target: &str, extra: &[(&str, &str)]) -> Reply {
    let mut p = Params::new().text("target", target);
    for (k, v) in extra {
        p = p.text(k, v);
    }
    r.invoke(e, "block.save", p)
}

fn saved(r: &Registry, e: &mut Engine, target: &str, extra: &[(&str, &str)]) -> String {
    let reply = save(r, e, target, extra);
    assert!(!reply.is_error, "{}", reply.text);
    reply.text
}

fn library(dir: &Temp) -> BlockLibrary {
    BlockLibrary::open(dir.0.join("Reuse.kicad_blocks"))
}

fn block_board(block: &DesignBlock) -> Board {
    let tree = ticad_sexpr::parse(&block.board).unwrap_or_else(|e| panic!("{e}\n{}", block.board));
    ticad_model::read::from_sexpr(&tree).unwrap()
}

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64)
}

fn net_of(b: &Board, reference: &str, pad: &str) -> String {
    let f = b.footprints.iter().find(|f| f.reference == reference).unwrap();
    b.net_name(f.pads.iter().find(|p| p.number == pad).unwrap().net).to_owned()
}

// req: REQ_LIB_183
#[test]
fn req_lib_183_block_stores_placement_routing_zones_graphics_rule_areas() {
    let dir = Temp::new("content");
    let (r, mut e) = open(&dir);
    let before = e.s().unwrap().history().len();
    saved(&r, &mut e, "Reuse:Channel", &[("items", CHANNEL), ("anchor", "R1"), ("description", "An RC channel"), ("keywords", "rc filter")]);
    assert_eq!(e.s().unwrap().history().len(), before, "saving a block does not edit the board");

    let block = library(&dir).load("Channel").unwrap();
    let b = block_board(&block);
    // Placement is relative, about the anchor R1.
    let at = |reference: &str| b.footprints.iter().find(|f| f.reference == reference).unwrap().pos;
    assert_eq!(b.footprints.len(), 2);
    assert_eq!(at("R1"), Point::ZERO);
    assert_eq!(at("C1"), mm(5.0, 2.0));
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!(r1.pads[0].pos, mm(-0.8, 0.0));
    // Routing.
    let mid = b.tracks.iter().find(|t| t.uuid == "t-mid-1").unwrap();
    assert_eq!(mid.geom, TrackGeom::Segment { a: mm(0.8, 0.0), b: mm(4.2, 2.0) });
    assert_eq!(b.tracks.len(), 2);
    assert_eq!(b.vias.len(), 1);
    assert_eq!(b.vias.iter().next().unwrap().pos, mm(5.8, 3.0));
    // Zones and rule areas.
    let pour = b.zones.iter().find(|z| z.uuid == "z-pour").unwrap();
    assert_eq!(pour.outline[0][0], mm(-2.0, 4.0));
    assert_eq!(b.net_name(pour.net), "GND");
    let rule = b.zones.iter().find(|z| z.uuid == "z-rule").unwrap();
    assert!(rule.keepout.is_some(), "the rule area is kept");
    assert_eq!(rule.outline[0][0], mm(20.0, 4.0));
    // Graphics.
    let silk = b.graphics.iter().find(|g| g.uuid == "g-silk").unwrap();
    assert_eq!(silk.geom, GraphicGeom::Simple(Shape::Segment { a: mm(-2.0, -2.0), b: mm(8.0, -2.0) }));
    assert_eq!(silk.layer, LayerId::from_name("F.SilkS").unwrap());
    // What the model does not hold stays with the component.
    assert!(block.board.contains("P0603.step"), "the 3D model is kept: {}", block.board);

    // Nets have block-local names.
    assert_eq!(net_of(&b, "R1", "1"), "IN");
    assert_eq!(net_of(&b, "R1", "2"), "MID");
    assert_eq!(net_of(&b, "C1", "2"), "GND");
    assert!(!block.board.contains("/CH1/IN") && !block.board.contains("/CH1/MID"), "{}", block.board);

    let info = &block.info;
    assert_eq!(info.name, "Channel");
    assert_eq!(info.keywords, "rc filter");
    assert_eq!(info.revision, 1);
    assert_eq!(info.anchor.as_deref(), Some("R1"));
    assert_eq!(info.source_sheet.as_deref(), Some("/CH1/"));
    assert_eq!(info.schematic.as_deref(), Some("channel.kicad_sch"));
    assert_eq!(info.netlist["MID"], vec!["C1.1".to_owned(), "R1.2".to_owned()]);
    assert_eq!(info.netlist["IN"], vec!["R1.1".to_owned()]);
    assert_eq!(info.netlist["GND"], vec!["C1.2".to_owned()]);
    assert_eq!(info.boundary_nets, vec!["GND".to_owned(), "IN".to_owned()]);
    // Only one of the two MID segments was selected: it is saved as it is and noted.
    assert_eq!(info.partial_nets, vec!["MID".to_owned()]);
    assert!(info.description.starts_with("An RC channel\n") && info.description.contains("MID"), "{}", info.description);
}

// req: REQ_LIB_183
#[test]
fn req_lib_183_block_without_connectivity() {
    let dir = Temp::new("loose");
    let (r, mut e) = open(&dir);
    saved(&r, &mut e, "Reuse:Pattern", &[("items", LOOSE)]);
    let block = library(&dir).load("Pattern").unwrap();
    let b = block_board(&block);
    assert!(b.footprints.is_empty() && b.zones.is_empty());
    assert_eq!((b.graphics.len(), b.tracks.len()), (2, 1));
    assert!(block.info.netlist.is_empty() && block.info.boundary_nets.is_empty() && block.info.partial_nets.is_empty());
    assert_eq!(block.info.anchor, None);
    assert_eq!(block.info.source_sheet, None);
    // With no component to anchor on, the content is centred on the origin.
    let hole = b.graphics.iter().find(|g| g.uuid == "g-hole").unwrap();
    let GraphicGeom::Simple(Shape::Circle { center, .. }) = hole.geom else { panic!("{:?}", hole.geom) };
    let track = b.tracks.iter().next().unwrap();
    assert_eq!(center - track.endpoints().0, mm(2.0, 2.0), "relative placement is kept");
    assert!(center.x.abs() < 10_000_000 && center.y.abs() < 10_000_000, "{center:?}");
}

// req: REQ_BRD_171
#[test]
fn req_brd_171_selection_saved_as_block_in_library() {
    let dir = Temp::new("selection");
    let (r, mut e) = open(&dir);
    let none = save(&r, &mut e, "Reuse:Channel", &[]);
    assert!(none.is_error && none.text.contains("nothing selected"), "{}", none.text);
    assert!(!dir.0.join("Reuse.kicad_blocks").exists());

    let grouped = r.invoke(&mut e, "group.create", Params::new().text("name", "silk").text("items", "R1-fp g-silk"));
    assert!(!grouped.is_error, "{}", grouped.text);
    let group = e.board().unwrap().groups.iter().next().unwrap().uuid.clone();
    // Locked objects are read, not changed, so they are saved like any others.
    let locked = r.invoke(&mut e, "edit.lock", Params::new().text("items", "R1-fp t-mid-1"));
    assert!(!locked.is_error, "{}", locked.text);
    r.selection().clear();
    r.selection().add(group);
    r.selection().add("t-mid-1".to_owned());
    let reply = saved(&r, &mut e, "Reuse:Channel", &[]);
    assert!(reply.contains("revision 1"), "{reply}");

    let lib = library(&dir);
    assert_eq!(lib.list().unwrap(), vec!["Channel".to_owned()]);
    assert!(dir.0.join("Reuse.kicad_blocks/Channel.kicad_block/Channel.kicad_pcb").is_file());
    assert!(dir.0.join("Reuse.kicad_blocks/Channel.kicad_block/Channel.json").is_file());
    let b = block_board(&lib.load("Channel").unwrap());
    assert_eq!((b.footprints.len(), b.graphics.len(), b.tracks.len(), b.groups.len()), (1, 1, 1, 1));

    // The new library is listed in the project's design block library table, and found by it.
    let table = std::fs::read_to_string(dir.0.join(blocks::BLOCK_LIB_TABLE)).unwrap();
    assert!(table.starts_with("(design_block_lib_table") && table.contains("${KIPRJMOD}/Reuse.kicad_blocks"), "{table}");
    let located = blocks::locate(Some(&dir.0.join("main.kicad_pcb")), "Reuse").unwrap();
    assert!(!located.unlisted);
    assert_eq!(located.library.list().unwrap(), vec!["Channel".to_owned()]);

    let pad = save(&r, &mut e, "Reuse:Pad", &[("items", "R1.1")]);
    assert!(pad.is_error && pad.text.contains("component"), "{}", pad.text);
    let bad = save(&r, &mut e, "Channel", &[("items", "R1")]);
    assert!(bad.is_error && bad.text.contains("library:name"), "{}", bad.text);
    let escape = save(&r, &mut e, "Reuse:../x", &[("items", "R1")]);
    assert!(escape.is_error, "{}", escape.text);
}

// req: REQ_LIB_187
#[test]
fn req_lib_187_saving_again_updates_block_and_revision() {
    let dir = Temp::new("update");
    let (r, mut e) = open(&dir);
    saved(&r, &mut e, "Reuse:Channel", &[("items", CHANNEL), ("description", "First"), ("keywords", "rc"), ("anchor", "R1")]);
    let block_dir = dir.0.join("Reuse.kicad_blocks/Channel.kicad_block");
    // Another tool's additions survive an update.
    let json = block_dir.join("Channel.json");
    let mut info: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    info["fields"] = serde_json::json!({ "owner": "power" });
    std::fs::write(&json, info.to_string()).unwrap();
    std::fs::write(block_dir.join("Channel.kicad_sch"), "(kicad_sch)").unwrap();

    let reply = saved(&r, &mut e, "Reuse:Channel", &[("items", "R1,C1,t-mid-1,t-mid-2")]);
    assert!(reply.contains("updated") && reply.contains("revision 2"), "{reply}");
    let block = library(&dir).load("Channel").unwrap();
    assert_eq!(block.info.revision, 2);
    assert_eq!(block.info.keywords, "rc");
    assert_eq!(block.info.extra["fields"]["owner"], "power");
    assert_eq!(block.info.anchor.as_deref(), Some("R1"), "the anchor stays where it was");
    // The note about partial copper follows the content, without piling up.
    assert!(block.info.partial_nets.is_empty());
    assert_eq!(block.info.description, "First");
    let b = block_board(&block);
    assert_eq!((b.tracks.len(), b.vias.len(), b.zones.len()), (2, 0, 0));
    assert_eq!(std::fs::read_to_string(block_dir.join("Channel.kicad_sch")).unwrap(), "(kicad_sch)");

    saved(&r, &mut e, "Reuse:Channel", &[("items", CHANNEL), ("description", "Second")]);
    saved(&r, &mut e, "Reuse:Channel", &[("items", CHANNEL)]);
    let info = library(&dir).load("Channel").unwrap().info;
    assert_eq!(info.revision, 4);
    assert!(info.description.starts_with("Second\n"), "{}", info.description);
    assert_eq!(info.description.matches("Partial copper").count(), 1, "{}", info.description);
    assert_eq!(library(&dir).list().unwrap().len(), 1);
    let leftovers: Vec<_> = std::fs::read_dir(&block_dir).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(leftovers.len(), 3, "{leftovers:?}");
}

#[test]
fn block_board_file_opens_as_ordinary_board() {
    let dir = Temp::new("opens");
    let (r, mut e) = open(&dir);
    saved(&r, &mut e, "Reuse:Channel", &[("items", CHANNEL)]);
    let file = dir.0.join("Reuse.kicad_blocks/Channel.kicad_block/Channel.kicad_pcb");
    let mut other = Engine::default();
    let opened = r.invoke(&mut other, "board.open", Params::new().text("path", &file.display().to_string()));
    assert!(!opened.is_error, "{}", opened.text);
    let b = other.board().unwrap();
    assert_eq!((b.footprints.len(), b.tracks.len(), b.vias.len(), b.zones.len()), (2, 2, 1, 2));
    // Without an anchor named, the first component by reference is at the origin.
    assert_eq!(library(&dir).load("Channel").unwrap().info.anchor.as_deref(), Some("C1"));
    assert_eq!(b.footprints.iter().find(|f| f.reference == "C1").unwrap().pos, Point::ZERO);

    // KiCad reads it too, where it is installed.
    let copy = dir.0.join("kicad-check.kicad_pcb");
    std::fs::copy(&file, &copy).unwrap();
    let pos = dir.0.join("kicad-check.pos");
    let run = std::process::Command::new("kicad-cli")
        .args(["pcb", "export", "pos", "--format", "csv", "--units", "mm", "--side", "both", "-o"])
        .arg(&pos)
        .arg(&copy)
        .output();
    if let Ok(out) = run {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(&pos).unwrap();
        assert!(text.contains("R1") && text.contains("C1"), "{text}");
    }
}

#[test]
fn block_library_reads_and_deletes_blocks_of_other_tools() {
    let dir = Temp::new("foreign");
    let lib = library(&dir);
    assert!(lib.list().is_err(), "a library that does not exist is not empty");
    let other = dir.0.join("Reuse.kicad_blocks/Sch.kicad_block");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("Sch.json"), r#"{ "description": "schematic only", "keywords": "k" }"#).unwrap();
    std::fs::write(other.join("Sch.kicad_sch"), "(kicad_sch)").unwrap();
    assert_eq!(lib.list().unwrap(), vec!["Sch".to_owned()]);
    let block = lib.load("Sch").unwrap();
    assert_eq!((block.info.name.as_str(), block.info.revision, block.board.as_str()), ("Sch", 0, ""));
    assert_eq!(block.info.schematic.as_deref(), Some("Sch.kicad_sch"));
    assert!(lib.load("Missing").is_err());
    lib.delete("Sch").unwrap();
    assert!(lib.list().unwrap().is_empty() && !Path::new(&other).exists());
}
