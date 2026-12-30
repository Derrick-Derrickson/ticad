//! Saving a drawing (T4.049, REQ_OUT_092): what its file holds is kept, user locks included, and
//! anything else put on its canvas is refused rather than silently lost.

use std::path::{Path, PathBuf};

use ticad_edit::Registry;
use ticad_engine::{Engine, Reply};

/// A temporary directory, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("ticad-drawing-save-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = ticad_dsl::generated::parse_line(reg, line).expect("line parses").expect("line names a command");
    reg.invoke(e, &id, params)
}

fn ok(reg: &Registry, e: &mut Engine, line: &str) {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
}

/// A new drawing with two sheets, open in `e`.
fn new_drawing(reg: &Registry, e: &mut Engine, dir: &Dir) -> PathBuf {
    let path = dir.0.join("fab.ticad_dwg");
    ok(reg, e, &format!("drawing.new \"{}\"", path.display()));
    ok(reg, e, "drawing.add_sheet name=One");
    ok(reg, e, "drawing.add_sheet name=Two");
    path
}

fn reopen(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(path).expect("the drawing opens");
    e
}

/// The UUIDs of one of every kind of thing on a sheet that can be locked (a barcode cannot).
fn lockable(e: &Engine) -> Vec<String> {
    let b = e.board().unwrap();
    let view = b.generated.iter().find(|g| g.kind == "ticad_drawing_view").expect("a view");
    let mut out = vec![view.members[0].clone()];
    out.push(b.texts.iter().find(|t| t.text == "deburr").expect("the text").uuid.clone());
    out.extend(b.tables.iter().map(|t| t.uuid.clone()));
    out.extend(b.dimensions.iter().map(|x| x.uuid.clone()));
    out.extend(b.leaders.iter().map(|x| x.uuid.clone()));
    out
}

// req: REQ_OUT_092
#[test]
fn drawing_save_keeps_every_annotation_and_its_lock() {
    let dir = Dir::new("locks");
    let reg = ticad_testkit::standard_registry();
    let mut e = Engine::new();
    let path = new_drawing(&reg, &mut e, &dir);
    ok(&reg, &mut e, "drawing.place_view 2 30 40 region=0,0,20,10");
    ok(&reg, &mut e, "text.add text=deburr x=20mm y=150mm");
    ok(&reg, &mut e, "table.add rows=2 cols=2 x=60mm y=100mm");
    ok(&reg, &mut e, "table.add_generated characteristics x=120mm y=100mm");
    ok(&reg, &mut e, "barcode.add kind=qrcode content=SN1 x=30mm y=180mm");
    ok(&reg, &mut e, "snap_point.add datum 10 10");
    let view = lockable(&e)[0].clone();
    ok(&reg, &mut e, &format!("dimension.add kind=aligned from={view}.0 to={view}.1"));
    ok(&reg, &mut e, &format!("leader.add target={view}.0 text=datum x=25mm y=20mm"));
    ok(&reg, &mut e, "board.save");
    let unlocked = std::fs::read_to_string(&path).unwrap();
    assert!(!unlocked.contains("(locked"), "{unlocked}");

    let ids = lockable(&e);
    assert_eq!(ids.len(), 6, "{ids:?}");
    for id in &ids {
        ok(&reg, &mut e, &format!("edit.lock {id}"));
    }
    ok(&reg, &mut e, "board.save");
    assert!(!e.s().unwrap().unsaved());

    let mut again = reopen(&path);
    for id in &ids {
        assert!(again.board().unwrap().locks.contains(id), "the lock on {id} is lost");
    }
    let locked = std::fs::read_to_string(&path).unwrap();
    ok(&reg, &mut again, "board.save");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), locked, "saving what was opened");

    for id in &ids {
        ok(&reg, &mut again, &format!("edit.unlock {id}"));
    }
    ok(&reg, &mut again, "board.save");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), unlocked);
}

// req: REQ_OUT_092
#[test]
fn drawing_save_refuses_what_the_file_cannot_hold() {
    let dir = Dir::new("refused");
    let reg = ticad_testkit::standard_registry();
    let mut e = Engine::new();
    let path = new_drawing(&reg, &mut e, &dir);
    ok(&reg, &mut e, "text.add text=deburr x=20mm y=150mm");
    ok(&reg, &mut e, "board.save");
    let saved = std::fs::read_to_string(&path).unwrap();

    for (line, what) in [
        ("variant.add Prod", "variant"),
        ("region.add flex_tail flex 10,10,40,30", "region"),
        ("draw.line Dwgs.User 0,0 10,0", "graphic"),
        ("guide.add g1 horizontal 5", "guide line"),
        ("layer.pair F.Fab Cmts.User", "changes to layer pairs"),
        ("route.layer_pair sig F.Cu B.Cu", "routing layer pairs"),
        ("project.set_revision B2", "project revision"),
    ] {
        ok(&reg, &mut e, line);
        let r = run(&reg, &mut e, "board.save");
        assert!(r.is_error && r.text.contains(what), "{line}: {}", r.text);
        assert!(e.s().unwrap().unsaved(), "{line}: a refused save leaves the drawing unsaved");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved, "{line}");
        ok(&reg, &mut e, "edit.undo");
        ok(&reg, &mut e, "board.save");
    }

    // An edit of a sheet's name label is not a rename, and would be lost.
    let label = e.board().unwrap().texts.iter().find(|t| t.text == "One").expect("the name label").uuid.clone();
    ok(&reg, &mut e, &format!("edit.unlock {label}"));
    ok(&reg, &mut e, &format!("edit.set Text Other items={label}"));
    let r = run(&reg, &mut e, "board.save");
    assert!(r.is_error && r.text.contains("drawing.rename_sheet"), "{}", r.text);
}

/// What is rebuilt from the sheets, and editor settings, do not stand in the way of a save.
// req: REQ_OUT_092
#[test]
fn drawing_save_ignores_what_it_rebuilds() {
    let dir = Dir::new("derived");
    let reg = ticad_testkit::standard_registry();
    let mut e = Engine::new();
    let path = new_drawing(&reg, &mut e, &dir);
    let frame = e.board().unwrap().graphics.iter().next().expect("a sheet frame").uuid.clone();
    ok(&reg, &mut e, &format!("edit.unlock {frame}"));
    ok(&reg, &mut e, &format!("edit.move +0,+5 items={frame}"));
    ok(&reg, &mut e, "grid.add fine 0.05mm");
    ok(&reg, &mut e, "origin.set grid 5 5");
    ok(&reg, &mut e, "board.save");
    let again = reopen(&path);
    let names: Vec<String> = ticad_doc::commands::sheets(again.board().unwrap()).into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["One", "Two"]);
}

/// Puts one of every kind of annotation, a table and a snap point on the sheet whose left edge is
/// at `left` mm. The leader and the dimension hang from a view placed on it.
fn fill_sheet(reg: &Registry, e: &mut Engine, sheet: usize, left: i32) {
    ok(reg, e, &format!("drawing.place_view {sheet} 30 40 region=0,0,20,10"));
    let view = e.board().unwrap().generated.iter().find(|g| g.kind == "ticad_drawing_view").expect("a view").members[0].clone();
    ok(reg, e, &format!("text.add text=deburr x={}mm y=150mm", left + 20));
    ok(reg, e, &format!("table.add rows=2 cols=2 x={}mm y=100mm", left + 60));
    ok(reg, e, &format!("barcode.add kind=qrcode content=SN1 x={}mm y=180mm", left + 30));
    ok(reg, e, &format!("snap_point.add datum {} 10", left + 10));
    ok(reg, e, &format!("dimension.add kind=aligned from={view}.0 to={view}.1"));
    ok(reg, e, &format!("leader.add target={view}.0 text=datum x={}mm y=20mm", left + 25));
}

/// Where everything on a filled canvas stands, from the top left corner of the sheet `name`.
fn placed(e: &Engine, name: &str) -> Vec<(String, i64, i64)> {
    let b = e.board().unwrap();
    let origin = ticad_doc::commands::find_sheet(b, name).expect("the sheet").origin;
    let mut out: Vec<(String, i64, i64)> = Vec::new();
    let mut put = |what: &str, p: ticad_model::Point| out.push((what.to_owned(), p.x - origin.x, p.y - origin.y));
    for t in b.texts.iter().filter(|t| !t.uuid.ends_with("-name")) {
        put(&t.text, t.at);
    }
    for t in b.tables.iter() {
        put("table", t.at);
    }
    for c in b.barcodes.iter() {
        put("barcode", c.at);
    }
    for p in &b.guides.points {
        put("snap point", p.pos);
    }
    for d in b.dimensions.iter() {
        put("dimension start", d.last[0]);
        put("dimension end", d.last[1]);
    }
    for l in b.leaders.iter() {
        put("leader text", l.callout.at);
        put("leader tip", l.last);
    }
    out.sort();
    out
}

/// Removing a sheet leaves the later ones where they are on the canvas; their content still saves.
// req: REQ_OUT_092
#[test]
fn drawing_save_after_removing_an_earlier_sheet() {
    let dir = Dir::new("removed");
    let reg = ticad_testkit::standard_registry();
    let mut e = Engine::new();
    let path = new_drawing(&reg, &mut e, &dir);
    // Sheet Two starts after an A4 landscape sheet and the gap between sheets.
    fill_sheet(&reg, &mut e, 2, 317);
    ok(&reg, &mut e, "drawing.remove_sheet 1");
    ok(&reg, &mut e, "text.add text=later x=360mm y=50mm");
    let before = placed(&e, "Two");
    assert_eq!(before.len(), 9, "{before:?}");
    ok(&reg, &mut e, "board.save");
    assert!(!e.s().unwrap().unsaved());

    let again = reopen(&path);
    assert_eq!(ticad_doc::commands::find_sheet(again.board().unwrap(), "Two").unwrap().origin.x, 0);
    assert_eq!(placed(&again, "Two"), before);
}

/// Moving a sheet's frame leaves its content where it is; the file holds it from the new corner.
// req: REQ_OUT_092
#[test]
fn drawing_save_after_moving_a_sheet_with_content() {
    let dir = Dir::new("moved");
    let reg = ticad_testkit::standard_registry();
    let mut e = Engine::new();
    let path = new_drawing(&reg, &mut e, &dir);
    fill_sheet(&reg, &mut e, 2, 317);
    let frame = ticad_doc::commands::find_sheet(e.board().unwrap(), "Two").unwrap().uuid;
    ok(&reg, &mut e, &format!("edit.unlock {frame}"));
    ok(&reg, &mut e, &format!("edit.move +10,+5 items={frame}"));
    let before = placed(&e, "Two");
    assert_eq!(before.len(), 8, "{before:?}");
    ok(&reg, &mut e, "board.save");
    assert_eq!(placed(&reopen(&path), "Two"), before);
}
