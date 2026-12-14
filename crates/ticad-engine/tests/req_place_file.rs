//! T3.023: placement from and to a file (REQ_BRD_132, REQ_BRD_133, REQ_LIB_150).

use std::path::{Path, PathBuf};

use ticad_engine::command::Params;
use ticad_engine::place_auto::table::{unit_mm, TableOptions};
use ticad_engine::Engine;
use ticad_model::{LayerId, Point};

struct BoardCopy {
    dir: PathBuf,
    board: PathBuf,
}

impl BoardCopy {
    fn new(tag: &str) -> Option<BoardCopy> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        if !src.join("pic_programmer.kicad_pcb").exists() {
            eprintln!("corpus board not available, skipping");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("ticad-place-file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["kicad_pcb", "kicad_pro"] {
            let f = src.join(format!("pic_programmer.{ext}"));
            if f.exists() {
                std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
            }
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        Some(BoardCopy { dir, board })
    }

    fn open(&self) -> Engine {
        let mut e = Engine::new();
        e.open(&self.board).unwrap();
        e
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pose(e: &Engine, r: &str) -> (Point, f64, LayerId) {
    let f = e.board().unwrap().footprint(r).unwrap_or_else(|| panic!("no {r}"));
    (f.pos, f.angle, f.layer)
}

fn history(e: &Engine) -> usize {
    e.s().unwrap().history().len()
}

// req: REQ_BRD_132
#[test]
fn req_brd_132_place_from_csv_moves_rotates_and_flips() {
    let Some(t) = BoardCopy::new("csv") else { return };
    let mut e = t.open();
    let before: Vec<_> = ["U1", "R3", "C9"].iter().map(|r| pose(&e, r)).collect();
    assert_eq!(before[1].2, LayerId::F_CU);
    let csv = t.file(
        "pos.csv",
        "Designator,Mid X,Mid Y,Rotation,Layer\nU1,150,120,90,top\nR3,160.5,125.25,180,bottom\nX99,1,2,0,top\nC9,abc,1,0,top\nC9,140,110,45,sideways\n",
    );
    let h = history(&e);
    let msg = e.place_from_file(&csv, &TableOptions::default()).unwrap();
    assert!(msg.starts_with("placed 2 footprint(s)"), "{msg}");
    for want in ["row 4: no footprint X99", "row 5: bad x/y for C9", "row 6: bad side 'sideways' for C9"] {
        assert!(msg.contains(want), "{want} in {msg}");
    }
    assert_eq!(history(&e), h + 1, "one undo step");
    assert_eq!(pose(&e, "U1"), (Point::mm(150.0, 120.0), 90.0, LayerId::F_CU));
    let (pos, angle, layer) = pose(&e, "R3");
    assert_eq!((pos, angle, layer), (Point::mm(160.5, 125.25), 180.0, LayerId::B_CU), "moved, rotated and flipped");
    assert_eq!(pose(&e, "C9"), before[2], "bad rows are left out, not half-applied");

    // A locked footprint is reported; the other rows still go in one commit.
    let mut c9 = e.board().unwrap().footprint("C9").unwrap().clone();
    c9.locked = true;
    e.apply(vec![ticad_core::Op::Replace(ticad_model::Item::Footprint(c9))]).unwrap();
    let csv = t.file("locked.csv", "ref,x,y\nC9,140,110\nU1,151,121\n");
    let msg = e.place_from_file(&csv, &TableOptions::default()).unwrap();
    assert!(msg.contains("row 2: C9 is locked"), "{msg}");
    assert_eq!(pose(&e, "U1").0, Point::mm(151.0, 121.0));

    // Undo restores the board.
    e.undo().unwrap();
    e.undo().unwrap();
    e.undo().unwrap();
    let after: Vec<_> = ["U1", "R3", "C9"].iter().map(|r| pose(&e, r)).collect();
    assert_eq!(after, before);
}

// req: REQ_BRD_133
#[test]
fn req_brd_133_export_then_import_is_identity() {
    let Some(t) = BoardCopy::new("identity") else { return };
    let mut e = t.open();
    // Give the board a flipped and an oddly rotated part first.
    let csv = t.file("setup.csv", "ref,x,y,rot,side\nR3,160.123456,125.000001,33.3,bottom\n");
    e.place_from_file(&csv, &TableOptions::default()).unwrap();
    let before = ticad_testkit::saved_bytes(&mut e);
    for (name, o) in [
        ("plain.csv", TableOptions::default()),
        ("mcad.csv", TableOptions { unit_mm: unit_mm("in").unwrap(), origin: (100.0, 150.0), y_up: true, columns: None }),
        ("mil.csv", TableOptions { unit_mm: unit_mm("mil").unwrap(), origin: (-3.5, 7.25), y_up: false, columns: None }),
    ] {
        let out = t.dir.join(name);
        let msg = e.place_to_file(&out, &o).unwrap();
        let n = e.board().unwrap().footprints.iter().filter(|f| !f.reference.is_empty()).count();
        assert!(msg.starts_with(&format!("wrote {n} footprint position(s)")), "{msg}");
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("ref,x,y,rot,side\n"));
        assert!(text.contains("R3,") && text.lines().any(|l| l.starts_with("R3,") && l.ends_with(",bottom")), "{text}");
        let msg = e.place_from_file(&out, &o).unwrap();
        assert!(msg.starts_with(&format!("placed {n} footprint(s)")) && !msg.contains("not placed"), "{msg}");
        assert!(ticad_testkit::saved_bytes(&mut e) == before, "{name}: export then import changed the board");
    }
}

// req: REQ_LIB_150
#[test]
fn req_lib_150_mcad_text_file_with_origin_and_units() {
    let Some(t) = BoardCopy::new("mcad") else { return };
    let mut e = t.open();
    // An MCAD export: whitespace-separated, no header, inches, y upwards from the board origin
    // at (100, 150) mm, with an extra column (the part name) to skip.
    let txt = t.file("mcad.txt", "# placement from MCAD\nU1   DIP8  1.0   0.5   270  top\nR3   R0805 2.0  -0.25  90   bottom\n");
    let o = TableOptions {
        columns: Some(["ref", "-", "x", "y", "rot", "side"].map(String::from).to_vec()),
        unit_mm: unit_mm("in").unwrap(),
        origin: (100.0, 150.0),
        y_up: true,
    };
    let msg = e.place_from_file(&txt, &o).unwrap();
    assert!(msg.starts_with("placed 2 footprint(s)"), "{msg}");
    assert_eq!(pose(&e, "U1"), (Point::mm(125.4, 137.3), -90.0, LayerId::F_CU));
    assert_eq!(pose(&e, "R3"), (Point::mm(150.8, 156.35), 90.0, LayerId::B_CU));

    // The same through the command, with its options as words.
    let Some(t2) = BoardCopy::new("mcad-cmd") else { return };
    let mut e2 = t2.open();
    let reg = ticad_edit::commands::registry();
    let txt2 = t2.file("mcad.txt", &std::fs::read_to_string(&txt).unwrap());
    let r = reg.invoke(
        &mut e2,
        "place.from_file",
        Params::new()
            .text("path", txt2.to_str().unwrap())
            .text("columns", "ref,-,x,y,rot,side")
            .text("unit", "in")
            .text("origin", "100,150")
            .with("y_up", ticad_engine::command::Value::Bool(true)),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(ticad_testkit::saved_bytes(&mut e2) == ticad_testkit::saved_bytes(&mut e));
    let r = reg.invoke(&mut e2, "place.from_file", Params::new().text("path", txt2.to_str().unwrap()).text("unit", "furlong"));
    assert!(r.is_error && r.text.contains("unknown unit 'furlong'"), "{}", r.text);
}

#[test]
fn place_table_tl_and_mcp_unchanged() {
    let reg = ticad_edit::commands::registry();
    let spec = reg.iter().find(|s| s.id == "place.table").expect("place.table is still registered");
    assert_eq!(spec.mcp_name.as_deref(), Some("place_table"));
    assert_eq!(spec.tl_short.as_deref(), Some("place"));
    assert!(spec.aliases.iter().any(|a| a == "place_table"));
    let csv_text = "ref,x,y,rot\nU1,150,120,90\nR3,160,125,0\n";

    let Some(t1) = BoardCopy::new("tbl-reg") else { return };
    let mut e = t1.open();
    let csv = t1.file("p.csv", csv_text);
    let r = reg.invoke(&mut e, "place.table", Params::new().text("path", csv.to_str().unwrap()));
    assert!(!r.is_error && r.text.starts_with("placed 2 footprint(s)"), "{}", r.text);
    assert_eq!(pose(&e, "U1"), (Point::mm(150.0, 120.0), 90.0, LayerId::F_CU));
    let by_registry = ticad_testkit::saved_bytes(&mut e);

    let Some(t2) = BoardCopy::new("tbl-tl") else { return };
    let mut e = t2.open();
    let csv = t2.file("p.csv", csv_text);
    let r = ticad_dsl::exec_line(&mut e, &format!("place {}", csv.display())).unwrap().reply;
    assert!(!r.is_error, "{}", r.text);
    let by_tl = ticad_testkit::saved_bytes(&mut e);

    let Some(t3) = BoardCopy::new("tbl-mcp") else { return };
    let e = t3.open();
    let csv = t3.file("p.csv", csv_text);
    let handle = ticad_mcp::spawn_engine(e);
    let server = ticad_mcp::TicadServer::shared(handle.clone());
    let mut args = serde_json::Map::new();
    args.insert("path".into(), serde_json::Value::String(csv.display().to_string()));
    let v = serde_json::to_value(server.call_generated("place_table", Some(&args)).expect("the MCP tool place_table")).unwrap();
    assert!(!v["isError"].as_bool().unwrap_or(false), "{v}");
    let by_mcp = ticad_testkit::handle_saved_bytes(&handle);
    let _ = handle.close_clean();

    assert!(by_tl == by_registry, "tl and registry boards differ");
    assert!(by_mcp == by_registry, "MCP and registry boards differ");
}
