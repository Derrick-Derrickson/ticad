//! T3.093: a footprint opened as a board (REQ_LIB_044, REQ_LIB_054, ARCH_LIB_002, ARCH_UI_002).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_core::Snapshot;
use ticad_edit::{GuideSnapSource, Modifiers, ObjectHotspotSource, Registry, SnapContext, Snapper};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_lib::fpdoc::FootprintDoc;
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, Point, Shape};
use ticad_ui::app::HeadlessShell;
use ticad_ui::testkit::Screenshot;

const SIZE: [u32; 2] = [1280, 800];

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_ui_fpdoc_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn silk_line(layer: &str) -> String {
    format!(
        "\t(fp_line\n\t\t(start -3 0)\n\t\t(end 3 0)\n\t\t(stroke\n\t\t\t(width 0.2)\n\t\t\t(type solid)\n\t\t)\n\t\t(layer \"{layer}\")\n\t\t(uuid \"11111111-0000-4000-8000-000000000001\")\n\t)\n"
    )
}

/// Two SMD pads at x = -2 and 2, a courtyard, a user text and `extra` nodes.
fn footprint_text(name: &str, head: &str, extra: &str) -> String {
    let pad = |n: u32, x: i32| {
        format!(
            "\t(pad \"{n}\" smd rect\n\t\t(at {x} 0)\n\t\t(size 1.2 1.2)\n\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")\n\t\t(uuid \"22222222-0000-4000-8000-00000000000{n}\")\n\t)\n"
        )
    };
    format!(
        "(footprint \"{name}\"\n\t(version 20241229)\n\t(generator \"pcbnew\")\n\t(layer \"F.Cu\")\n{head}\t(property \"Reference\" \"REF**\"\n\t\t(at 0 -4 0)\n\t\t(layer \"F.Fab\")\n\t\t(uuid \"33333333-0000-4000-8000-000000000001\")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1 1)\n\t\t\t\t(thickness 0.15)\n\t\t\t)\n\t\t)\n\t)\n\t(attr smd)\n\t(fp_rect\n\t\t(start -4 -2)\n\t\t(end 4 2)\n\t\t(stroke\n\t\t\t(width 0.05)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill no)\n\t\t(layer \"F.CrtYd\")\n\t\t(uuid \"11111111-0000-4000-8000-000000000002\")\n\t)\n\t(fp_text user \"${{REFERENCE}}\"\n\t\t(at 0 3 0)\n\t\t(layer \"F.Fab\")\n\t\t(uuid \"11111111-0000-4000-8000-000000000003\")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1 1)\n\t\t\t\t(thickness 0.15)\n\t\t\t)\n\t\t)\n\t)\n{extra}{}{})\n",
        pad(1, -2),
        pad(2, 2)
    )
}

/// A library `TestLib.pretty` under `dir` holding one footprint; returns the file.
fn write_library(dir: &Path, name: &str, head: &str, extra: &str) -> PathBuf {
    let lib = dir.join("TestLib.pretty");
    std::fs::create_dir_all(&lib).expect("library dir");
    let path = lib.join(format!("{name}.kicad_mod"));
    std::fs::write(&path, footprint_text(name, head, extra)).expect("write footprint");
    path
}

fn pump_until(shell: &mut HeadlessShell, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut i = 0u64;
    while !pred(shell) {
        assert!(Instant::now() < deadline, "timed out waiting for the shell");
        std::thread::sleep(Duration::from_millis(10));
        i += 1;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(i * 16));
    }
}

/// A shell whose document is the footprint file `path`, opened by the command `board.open`.
fn open_in_shell(path: &Path) -> HeadlessShell {
    let mut shell = HeadlessShell::new(None, SIZE).expect("start shell");
    shell.render_initial();
    shell
        .shell
        .state
        .send_command("board.open", Params::new().text("path", &path.to_string_lossy()));
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(path)
            && s.shell.state.snapshot.as_ref().is_some_and(|sn| !sn.board.footprints.is_empty())
    });
    shell
}

fn run(shell: &HeadlessShell, line: &str) -> String {
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, line).expect("a command");
    assert!(!r.reply.is_error, "{line}: {}", r.reply.text);
    r.reply.text
}

fn board_of(shell: &HeadlessShell) -> Board {
    shell.shell.state.handle.read(|e| e.board().expect("board").clone())
}

fn open_doc(path: &Path) -> Board {
    let mut e = ticad_dsl::front_end_engine();
    let r = e.invoke("board.open", Params::new().text("path", &path.to_string_lossy()));
    assert!(!r.is_error, "{}", r.text);
    e.board().expect("board").clone()
}

/// The geometry, layer, width and fill of a graphic, sortable.
fn key(g: &Graphic) -> String {
    format!("{:?} {} {} {}", g.geom, g.layer, g.width, g.filled)
}

fn graphic_keys(b: &Board) -> Vec<String> {
    let mut v: Vec<String> = b.graphics.iter().map(key).collect();
    v.sort();
    v
}

fn on_layer(b: &Board, layer: LayerId) -> Vec<&Graphic> {
    b.graphics.iter().filter(|g| g.layer == layer).collect()
}

// req: REQ_LIB_044
#[test]
fn req_lib_044_each_primitive_drawn_saved_and_reloaded_in_footprint() {
    let tmp = TempDir::new("primitives");
    let path = write_library(&tmp.0, "Part", "", "");
    let original = std::fs::read_to_string(&path).unwrap();
    let shell = open_in_shell(&path);
    let before = board_of(&shell);
    assert_eq!(before.footprints.len(), 1);
    assert_eq!(before.footprints.iter().next().unwrap().pos, Point::ZERO);
    assert_eq!(before.graphics.len(), 1, "the courtyard is a graphic of the document");

    // Saving untouched content leaves the file as it was.
    run(&shell, "board.save");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

    run(&shell, "draw.line F.Fab -3,-1 3,-1 width=0.1");
    run(&shell, "draw.arc F.SilkS -3,1 0,2 3,1 width=0.12");
    run(&shell, "draw.circle Dwgs.User 0,0 1.5 width=0.1");
    run(&shell, "draw.rect F.Fab -3,-1.5 3,1.5 width=0.1");
    run(&shell, "draw.polygon F.SilkS points=\"-1,-3 1,-3 0,-2.5\" width=0.1");
    run(&shell, "draw.bezier Cmts.User -3,3 -1,5 1,5 3,3 width=0.1");
    run(&shell, "draw.rect Eco1.User 5,5 6,6 width=0.1");
    let filled = on_layer(&board_of(&shell), LayerId::from_name("Eco1.User").unwrap())[0].uuid.clone();
    run(&shell, &format!("object.set {filled} Filled=true"));
    run(&shell, "dimension.add kind=aligned from=REF**.1 to=REF**.2 height=5");
    run(&shell, "snap_point.add P1 1 -1");
    run(&shell, "table.add rows=2 cols=2 x=8mm y=0mm");
    run(&shell, "text.add text=PIN1 x=-5mm y=0mm");
    run(&shell, "zone.keepout F.Cu rect=5,-6,7,-4");
    let drawn = board_of(&shell);
    assert_eq!(drawn.dimensions.len(), 1);
    assert_eq!(drawn.tables.len(), 1);
    assert_eq!(drawn.guides.points.len(), 1);
    assert!(drawn.graphics.len() > 8, "a Bezier curve is several segments");
    run(&shell, "board.save");

    let reloaded = open_doc(&path);
    assert_eq!(graphic_keys(&reloaded), graphic_keys(&drawn));
    for wanted in [
        |g: &Graphic| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. })),
        |g: &Graphic| matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. })),
        |g: &Graphic| matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. })),
        |g: &Graphic| matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. })),
        |g: &Graphic| matches!(g.geom, GraphicGeom::Poly(_)),
        |g: &Graphic| g.filled,
    ] {
        assert!(reloaded.graphics.iter().any(wanted));
    }
    assert_eq!(reloaded.dimensions.len(), 1);
    let (d, r) = (drawn.dimensions.iter().next().unwrap(), reloaded.dimensions.iter().next().unwrap());
    assert_eq!((r.kind, r.layer, r.height, &r.a, &r.b), (d.kind, d.layer, d.height, &d.a, &d.b));
    assert_eq!(r.measure(&reloaded), Some(4_000_000));
    assert_eq!(reloaded.tables.len(), 1);
    let (t, u) = (drawn.tables.iter().next().unwrap(), reloaded.tables.iter().next().unwrap());
    assert_eq!((u.at, &u.column_widths, &u.row_heights), (t.at, &t.column_widths, &t.row_heights));
    assert_eq!(reloaded.guides.points, drawn.guides.points);
    assert_eq!(reloaded.texts.len(), 2, "the user texts");

    // The file is a footprint any reader of the library can load, with the graphics inside it.
    let lib = PrettyLibrary::open(path.parent().unwrap());
    let fp = lib.load("Part").expect("load");
    assert_eq!(fp.graphics.iter().filter(|g| !matches!(g.geom, GraphicGeom::Text { .. })).count(), drawn.graphics.len());
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.zones.len(), 1);
    assert_eq!(reloaded.zones.len(), 1, "the footprint's keepout is a zone of the document");

    // Deleting what was drawn takes it out of the file again.
    let extra: Vec<String> = reloaded
        .graphics
        .iter()
        .filter(|g| g.uuid != "11111111-0000-4000-8000-000000000002")
        .map(|g| g.uuid.clone())
        .chain(reloaded.texts.iter().map(|t| t.uuid.clone()))
        .chain(reloaded.dimensions.iter().map(|d| d.uuid.clone()))
        .chain(reloaded.tables.iter().map(|t| t.uuid.clone()))
        .chain(reloaded.zones.iter().map(|z| z.uuid.clone()))
        .collect();
    let again = open_in_shell(&path);
    for uuid in extra {
        run(&again, &format!("object.remove {uuid}"));
    }
    run(&again, "snap_point.delete P1");
    run(&again, "board.save");
    let emptied = open_doc(&path);
    assert_eq!(emptied.graphics.len(), 1);
    assert_eq!((emptied.texts.len(), emptied.dimensions.len(), emptied.tables.len()), (0, 0, 0));
    assert!(emptied.guides.points.is_empty());
    assert!(emptied.zones.is_empty() && emptied.footprints.iter().all(|f| f.zones.is_empty()));
}

// req: REQ_LIB_044
#[test]
fn req_lib_044_snapping_same_as_board_editor() {
    let tmp = TempDir::new("snapping");
    let path = write_library(&tmp.0, "Part", "", "");
    let footprint = open_in_shell(&path);
    run(&footprint, "draw.line Dwgs.User -3.3,-1.1 3.7,-1.1 width=0.1");
    run(&footprint, "draw.circle Dwgs.User 5.55,4.45 1.25 width=0.1");
    run(&footprint, "snap_point.add P1 -6.9 -5.2");

    // The same footprint placed at the origin of a board, with the same graphics drawn on it.
    let board_path = tmp.0.join("board.kicad_pcb");
    let mut board = HeadlessShell::new(None, SIZE).expect("start shell");
    board.render_initial();
    board
        .shell
        .state
        .send_command("board.new", Params::new().text("path", &board_path.to_string_lossy()));
    pump_until(&mut board, |s| s.shell.state.snapshot.is_some());
    let text = std::fs::read_to_string(&path).unwrap();
    board.shell.state.handle.invoke_wait("edit.paste", Params::new().text("text", &text));
    if board_of(&board).footprints.is_empty() {
        let netlist = tmp.0.join("part.net");
        std::fs::write(&netlist, NETLIST).unwrap();
        run(&board, &format!("netlist.import {}", netlist.display()));
    }
    let at = board_of(&board).footprints.iter().next().expect("placed").reference.clone();
    run(&board, &format!("place.move {at} x=0 y=0 rotation=0"));
    run(&board, "draw.line Dwgs.User -3.3,-1.1 3.7,-1.1 width=0.1");
    run(&board, "draw.circle Dwgs.User 5.55,4.45 1.25 width=0.1");
    run(&board, "snap_point.add P1 -6.9 -5.2");

    // The snapper the drawing tools use: the grid, object hotspots and reference points.
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(ObjectHotspotSource::new()));
    snapper.add_source(Box::new(GuideSnapSource::new()));
    let snap = |shell: &mut HeadlessShell, raw: Point, modifiers: Modifiers| {
        pump_until(shell, |s| {
            s.shell.state.snapshot.as_ref().is_some_and(|sn| sn.board.graphics.len() >= 2 && !sn.board.guides.points.is_empty())
        });
        let snapshot: Arc<Snapshot> = shell.shell.state.snapshot.clone().unwrap();
        let ctx = SnapContext { modifiers, ..Default::default() };
        let r = snapper.snap(raw, &ctx, &snapshot);
        // The hotspot and guide sources are those of the app; the grid one is the editor's.
        let grid = shell.shell.state.editor.snap(raw, &ctx, &snapshot);
        (r.point, r.kind, grid.point)
    };
    let mut footprint = footprint;
    let mut kinds = BTreeMap::new();
    for (x, y) in [
        (-2.04, 0.03),
        (1.97, -0.02),
        (-3.28, -1.12),
        (3.69, -1.08),
        (0.21, -1.13),
        (5.57, 4.42),
        (6.81, 4.47),
        (-6.93, -5.17),
        (0.031, 0.017),
    ] {
        let raw = Point::mm(x, y);
        let in_footprint = snap(&mut footprint, raw, Modifiers::default());
        let on_board = snap(&mut board, raw, Modifiers::default());
        assert_eq!(in_footprint, on_board, "snap of {x},{y}");
        kinds.insert(format!("{:?}", in_footprint.1), ());
    }
    assert!(kinds.len() > 1, "more than grid snapping was compared: {kinds:?}");
}

const NETLIST: &str = "(export (version \"E\")\n  (design (source \"t\") (date \"\") (tool \"t\"))\n  (components\n    (comp (ref \"U1\") (value \"Part\") (footprint \"TestLib:Part\") (tstamps \"44444444-0000-4000-8000-000000000001\")))\n  (nets))\n";

// req: REQ_LIB_044
#[test]
fn footprint_document_undo_and_tl_work() {
    let tmp = TempDir::new("undo");
    let path = write_library(&tmp.0, "Part", "", "");
    let mut e = ticad_dsl::front_end_engine();
    let exec = |e: &mut Engine, line: &str| {
        let r = ticad_dsl::exec_line(e, line).expect("a command");
        assert!(!r.reply.is_error, "{line}: {}", r.reply.text);
        r.reply.text
    };
    exec(&mut e, &format!("board.open {}", path.display()));
    let start = graphic_keys(e.board().unwrap());
    exec(&mut e, "draw.line F.Fab 0,0 2,0");
    exec(&mut e, "draw.circle F.SilkS 0,0 1");
    let drawn = graphic_keys(e.board().unwrap());
    assert_eq!(drawn.len(), start.len() + 2);
    exec(&mut e, "undo");
    exec(&mut e, "undo");
    assert_eq!(graphic_keys(e.board().unwrap()), start);
    exec(&mut e, "redo");
    exec(&mut e, "redo");
    assert_eq!(graphic_keys(e.board().unwrap()), drawn);
    exec(&mut e, "undo");
    let uuid = on_layer(e.board().unwrap(), LayerId::from_name("F.Fab").unwrap())[0].uuid.clone();
    exec(&mut e, &format!("edit.move +0,+1 items={uuid}"));
    exec(&mut e, "save");
    let back = open_doc(&path);
    let line = on_layer(&back, LayerId::from_name("F.Fab").unwrap())[0];
    assert!(matches!(line.geom, GraphicGeom::Simple(Shape::Segment { a, b }) if a == Point::mm(0.0, 1.0) && b == Point::mm(2.0, 1.0)));
    assert_eq!(back.graphics.len(), start.len() + 1);
    // A footprint document is checked by the footprint checker, not by the board checks.
    let report = exec(&mut e, "drc");
    assert!(report.starts_with("DRC 0 violations"), "{report}");
    let uuid = on_layer(&back, LayerId::F_CRTYD)[0].uuid.clone();
    exec(&mut e, &format!("object.remove {uuid}"));
    let report = exec(&mut e, "drc");
    assert!(report.starts_with("DRC 1 violations"), "{report}");
    let found = e.drc_violations(None).expect("check");
    assert_eq!(found.iter().map(|v| v.rule.as_str()).collect::<Vec<_>>(), ["footprint has no courtyard"]);

    // `footprint.open` finds the footprint through the library tables.
    let board = tmp.0.join("b.kicad_pcb");
    exec(&mut e, &format!("board.new {}", board.display()));
    exec(&mut e, &format!("lib.table_add TestLib {}", path.parent().unwrap().display()));
    exec(&mut e, "footprint.open TestLib:Part");
    assert_eq!(e.board_path().as_deref(), Some(path.as_path()));
    assert_eq!(e.board().unwrap().footprints.len(), 1);
}

/// `text` without its uuid nodes, as the footprints of KiCad's own libraries have pads and the
/// footprint itself.
fn without_uuids(text: &str) -> String {
    text.lines().filter(|l| !l.trim_start().starts_with("(uuid ")).map(|l| format!("{l}\n")).collect()
}

// req: REQ_LIB_044
#[test]
fn footprint_without_uuids_is_edited_and_saved_without_made_up_ones() {
    let tmp = TempDir::new("no_uuid");
    let value = "\t(property \"Value\" \"Part\"\n\t\t(at 0 4 0)\n\t\t(layer \"F.Fab\")\n\t)\n";
    let path = write_library(&tmp.0, "Part", value, "");
    let text = without_uuids(&std::fs::read_to_string(&path).unwrap());
    assert!(!text.contains("uuid"));
    std::fs::write(&path, &text).unwrap();

    let mut e = ticad_dsl::front_end_engine();
    let exec = |e: &mut Engine, line: &str| {
        let r = ticad_dsl::exec_line(e, line).expect("a command");
        assert!(!r.reply.is_error, "{line}: {}", r.reply.text);
        r.reply.text
    };
    exec(&mut e, &format!("board.open {}", path.display()));
    exec(&mut e, "save");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "untouched content");

    let pads = |b: &Board| {
        let mut v: Vec<Point> = b.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.pos)).collect();
        v.sort_by_key(|p| (p.x, p.y));
        v
    };
    let start = pads(e.board().unwrap());
    exec(&mut e, "select.all");
    exec(&mut e, "edit.move +1,+1");
    assert_ne!(pads(e.board().unwrap()), start);
    exec(&mut e, "edit.rotate items=REF**");
    exec(&mut e, "edit.flip items=REF**");
    exec(&mut e, "edit.move +1,+0 items=REF**");
    assert!(exec(&mut e, "object.get REF**").contains("REF**"));
    exec(&mut e, "select.all");
    exec(&mut e, "edit.rotate");
    exec(&mut e, "edit.flip");
    exec(&mut e, "text.hide REF**");
    let edited = pads(e.board().unwrap());
    let graphics = e.board().unwrap().graphics.len();
    exec(&mut e, "save");

    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("f007"), "a made-up uuid is in the file: {saved}");
    let back = open_doc(&path);
    assert_eq!(pads(&back), edited);
    assert_eq!(back.graphics.len(), graphics);
    let fp = back.footprints.iter().next().expect("footprint");
    assert!(!fp.field("Reference").expect("reference").visible);

    // Written to a file that is not there yet, the document's made-up uuids stay out of it too.
    let other = path.with_file_name("Other.kicad_mod");
    let doc = FootprintDoc::open_file(&path).expect("open");
    ticad_lib::fpdoc::save_document(&doc.board, &path.with_file_name("Gone.kicad_mod"), &other).expect("save");
    let copy = std::fs::read_to_string(&other).unwrap();
    assert!(!copy.contains("f007"), "{copy}");
}

// req: REQ_LIB_044
#[test]
fn footprint_document_reverts_to_saved_file() {
    let tmp = TempDir::new("revert");
    let path = write_library(&tmp.0, "Part", "", "");
    let original = std::fs::read_to_string(&path).unwrap();
    let mut e = ticad_dsl::front_end_engine();
    let exec = |e: &mut Engine, line: &str| {
        let r = ticad_dsl::exec_line(e, line).expect("a command");
        assert!(!r.reply.is_error, "{line}: {}", r.reply.text);
        r.reply.text
    };
    exec(&mut e, &format!("board.open {}", path.display()));
    let start = graphic_keys(e.board().unwrap());
    exec(&mut e, "draw.line F.Fab 0,0 2,0");
    let drawn = graphic_keys(e.board().unwrap());
    exec(&mut e, "file.revert");
    assert_eq!(graphic_keys(e.board().unwrap()), start);
    assert!(e.is_footprint_document());
    assert_eq!(e.board().unwrap().footprints.len(), 1);
    exec(&mut e, "undo");
    assert_eq!(graphic_keys(e.board().unwrap()), drawn);
    exec(&mut e, "redo");
    exec(&mut e, "save");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

// req: REQ_LIB_044
#[test]
fn commands_not_applicable_are_disabled_not_hidden() {
    let tmp = TempDir::new("disabled");
    let path = write_library(&tmp.0, "Part", "", "");
    let shell = open_in_shell(&path);
    let off = ["route.begin", "route.auto_layers", "zone.fill_all", "zone.fill", "netlist.import", "netlist.apply", "via.place", "place.move", "stack.set_copper_count", "footprint.change", "block.save"];
    let on = ["draw.line", "dimension.add", "edit.undo", "board.save", "check.drc", "zone.add", "select.all"];
    shell.shell.state.handle.read(|e| {
        let dispatch = e.dispatcher().expect("registry");
        let reg = dispatch.as_any().downcast_ref::<Registry>().expect("registry");
        let listed = ticad_edit::palette::search(reg, "", e);
        let menu = ticad_edit::MenuModel::new(reg);
        let menu = format!("{:?}", menu.tree());
        for id in off {
            let spec = reg.get(id).expect(id);
            let why = reg.enabled(id, e).expect_err(id);
            assert!(why.contains("footprint"), "{id}: {why}");
            let shown = listed.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("{id} is hidden"));
            assert!(!shown.enabled, "{id}");
            assert!(shown.disabled_reason.as_deref().is_some_and(|r| r.contains("footprint")), "{id}");
            if spec.menu.is_some() {
                assert!(menu.contains(&format!("\"{id}\"")), "{id} left the menu");
            }
        }
        for id in on {
            assert!(!reg.enabled(id, e).err().is_some_and(|r| r.contains("footprint document")), "{id}");
        }
    });
    let r = shell.shell.state.handle.invoke_wait("route.begin", Params::new().text("from", "REF**.1"));
    assert!(r.is_error && r.text.contains("footprint document"), "{}", r.text);

    // On a board they are enabled again.
    let board = tmp.0.join("b.kicad_pcb");
    let mut e = ticad_dsl::front_end_engine();
    let r = e.invoke("board.new", Params::new().text("path", &board.to_string_lossy()));
    assert!(!r.is_error, "{}", r.text);
    let dispatch = e.dispatcher().expect("registry");
    let reg = dispatch.as_any().downcast_ref::<Registry>().expect("registry");
    for id in off {
        assert!(!reg.enabled(id, &e).err().is_some_and(|r| r.contains("footprint document")), "{id}");
    }
}

/// The F.SilkS Gerber of `board`, without the lines that carry dates.
fn silk_gerber(board: &Path, out: &Path) -> Vec<String> {
    let mut e = ticad_dsl::front_end_engine();
    let r = e.invoke("board.open", Params::new().text("path", &board.to_string_lossy()));
    assert!(!r.is_error, "{}", r.text);
    let r = e.invoke("fab.export", Params::new().text("path", &out.to_string_lossy()));
    assert!(!r.is_error, "{}", r.text);
    let file = std::fs::read_dir(out)
        .expect("fab output")
        .map(|f| f.unwrap().path())
        .find(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
            n.contains("f_silk") || n.ends_with(".gto")
        })
        .expect("front silkscreen gerber");
    std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .filter(|l| !l.contains("CreationDate") && !l.contains("date") && !l.starts_with("G04") && !l.starts_with("%TF"))
        .map(str::to_owned)
        .collect()
}

struct Placed {
    board: PathBuf,
    silk: Vec<String>,
    drc: String,
    canvas: Screenshot,
}

/// The footprint of the library under `dir` placed on a new board there.
fn place(dir: &Path) -> Placed {
    let board = dir.join("board.kicad_pcb");
    let netlist = dir.join("part.net");
    std::fs::write(&netlist, NETLIST).unwrap();
    let mut e = ticad_dsl::front_end_engine();
    let exec = |e: &mut Engine, line: String| {
        let r = ticad_dsl::exec_line(e, &line).expect("a command");
        assert!(!r.reply.is_error, "{line}: {}", r.reply.text);
        r.reply.text
    };
    exec(&mut e, format!("board.new {} outline=-10,-10,10,10", board.display()));
    exec(&mut e, format!("netlist.import {}", netlist.display()));
    exec(&mut e, "place.move U1 x=0 y=0 rotation=0".to_owned());
    exec(&mut e, "save".to_owned());
    let drc = exec(&mut e, "drc".to_owned());
    drop(e);
    let silk = silk_gerber(&board, &dir.join("fab"));
    let mut shell = HeadlessShell::new(Some(board.clone()), SIZE).expect("start shell");
    shell.render_initial();
    pump_until(&mut shell, |s| s.shell.state.snapshot.is_some());
    let canvas = canvas_of(&mut shell);
    Placed { board, silk, drc, canvas }
}

/// The canvas after the view is put on the footprint.
fn canvas_of(shell: &mut HeadlessShell) -> Screenshot {
    run(shell, "view.zoom_rect x1=-6 y1=-4 x2=6 y2=4");
    for i in 0..30u64 {
        std::thread::sleep(Duration::from_millis(10));
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(5_000 + i * 16));
    }
    Screenshot::from_rgba(SIZE[0], SIZE[1], shell.screenshot_rgba()).crop(shell.shell.regions.canvas.expect("canvas"))
}

fn differing(a: &Screenshot, b: &Screenshot) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.rgba.chunks(4).zip(b.rgba.chunks(4)).filter(|(x, y)| x != y).count()
}

// req: REQ_LIB_054
#[test]
fn req_lib_054_private_layer_graphics_visible_only_in_footprint_editor() {
    let head = "\t(private_layers \"F.SilkS\")\n";
    // The same footprint with the line private, with it public, and without it.
    let cases = [("private", head, silk_line("F.SilkS")), ("public", "", silk_line("F.SilkS")), ("none", head, String::new())];
    let tmp = TempDir::new("private");
    let mut files = BTreeMap::new();
    let mut placed = BTreeMap::new();
    for (tag, head, extra) in &cases {
        let dir = tmp.0.join(tag);
        files.insert(*tag, write_library(&dir, "Part", head, extra));
        placed.insert(*tag, place(&dir));
    }
    let (private, public, none) = (&placed["private"], &placed["public"], &placed["none"]);

    // On the board: not on the canvas, not checked, not in the Gerber.
    assert!(differing(&private.canvas, &none.canvas) < 50, "the private line is on the board canvas");
    assert!(differing(&public.canvas, &none.canvas) > 200, "the control line is not visible");
    assert_eq!(private.silk, none.silk);
    assert_ne!(public.silk, none.silk);
    assert!(public.drc.contains("silk_over_copper"), "control: {}", public.drc);
    assert!(!private.drc.contains("silk_over_copper"), "{}", private.drc);

    // In the footprint document: a graphic like any other, on its layer, drawn and editable.
    let mut doc = open_in_shell(&files["private"]);
    let b = board_of(&doc);
    assert!(b.layers.iter().any(|l| l.id == LayerId::F_SILKS), "the layer list has the private layer");
    let line = on_layer(&b, LayerId::F_SILKS)[0].uuid.clone();
    let without = canvas_of(&mut open_in_shell(&files["none"]));
    assert!(differing(&canvas_of(&mut doc), &without) > 200, "the private line is not drawn");
    run(&doc, &format!("edit.move +0,+0.5 items={line}"));
    run(&doc, "board.save");
    let text = std::fs::read_to_string(&files["private"]).unwrap();
    assert!(text.contains("(private_layers \"F.SilkS\")"), "{text}");
    let back = open_doc(&files["private"]);
    assert!(matches!(on_layer(&back, LayerId::F_SILKS)[0].geom, GraphicGeom::Simple(Shape::Segment { a, .. }) if a == Point::mm(-3.0, 0.5)));

    // The placed footprint, opened in the editor, has it again.
    let on_board = open_doc(&private.board);
    let fp = on_board.footprints.iter().next().expect("placed");
    assert!(fp.private_layers.contains(&LayerId::F_SILKS), "the board file keeps the private layer");
    let lib = PrettyLibrary::open(files["private"].parent().unwrap());
    let opened = FootprintDoc::from_footprint(&lib, "Part", fp);
    let mut engine = ticad_dsl::front_end_engine();
    engine.open_footprint_document(opened).expect("open the placed footprint");
    let b = engine.board().expect("board");
    assert_eq!(on_layer(b, LayerId::F_SILKS).len(), 1);
    assert!(matches!(on_layer(b, LayerId::F_SILKS)[0].geom, GraphicGeom::Simple(Shape::Segment { a, .. }) if a == Point::mm(-3.0, 0.0)));
}
