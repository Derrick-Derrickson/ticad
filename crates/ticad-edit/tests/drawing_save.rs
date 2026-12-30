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
