//! T1.139: acceptance tests of the native board file over the corpus and over a fixture board
//! that holds at least one item of every kind (and the extension properties this stage added).
//!
//! The fixture is built by [`build_fixture`] from a small seed board: every item kind is added
//! through the session's own commands, then the board is saved. `tests/fixtures/all_kinds.kicad_pcb`
//! is that saved output; [`fixture_file_is_helper_output`] keeps the committed copy in step.
use std::path::{Path, PathBuf};
use std::process::Command;

use ticad_core::*;
use ticad_model::annot::{Barcode, Dimension, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::fab::FabNote;
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::region::BoardRegion;
use ticad_model::stack::Stackup;
use ticad_model::variant::Variant;
use ticad_model::netgroup::{NetGroup, NetGroups};
use ticad_model::*;

/// A board with a track, via, footprint with a pad, zone, board graphic, board text and group.
/// Modern (KiCad 8) net syntax, as in the save tests.
const SEED: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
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

/// A temporary directory, removed (with its contents) when the guard drops.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("ticad_native_file_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `f` on a rayon pool of `threads` threads.
fn with_threads<T: Send>(threads: usize, f: impl FnOnce() -> T + Send) -> T {
    rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(f)
}

/// Open `src`, save it to `dst` and return the bytes written.
fn save_once(src: &Path, dst: &Path) -> Vec<u8> {
    let mut s = Session::open(src).unwrap_or_else(|e| panic!("open {}: {e}", src.display()));
    s.save(Some(dst)).unwrap_or_else(|e| panic!("save {}: {e}", dst.display()));
    std::fs::read(dst).unwrap()
}

/// The corpus boards (`corpus/boards/**/*.kicad_pcb`), searched upwards from this crate so that a
/// worktree finds the main checkout's corpus. `TICAD_CORPUS` names the boards directory instead.
/// They are read-only: tests copy them before opening them for save.
fn corpus_boards() -> Vec<PathBuf> {
    let root = match std::env::var_os("TICAD_CORPUS") {
        Some(r) => PathBuf::from(r),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .map(|a| a.join("corpus/boards"))
            .find(|p| p.is_dir())
            .expect("corpus/boards not found"),
    };
    let mut out = Vec::new();
    let mut todo = vec![root];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "kicad_pcb") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Copy a corpus board into `dir` (the corpus file itself is never opened for save).
fn copy_board(dir: &TempDir, src: &Path, name: &str) -> PathBuf {
    let dst = dir.file(name);
    std::fs::copy(src, &dst).unwrap();
    dst
}

/// The number of items of `kind` on `b`.
fn count(b: &Board, kind: ItemKind) -> usize {
    match kind {
        ItemKind::Track => b.tracks.len(),
        ItemKind::Via => b.vias.len(),
        ItemKind::Pad => b.footprints.iter().map(|f| f.pads.len()).sum(),
        ItemKind::Footprint => b.footprints.len(),
        ItemKind::Zone => b.zones.len(),
        ItemKind::Graphic => b.graphics.len(),
        ItemKind::Stackup => b.stackups.len(),
        ItemKind::Padstack => b.padstacks.len(),
        ItemKind::PadShape => b.pad_shapes.len(),
        ItemKind::Area => b.areas.len(),
        ItemKind::Variant => b.variants.len(),
        ItemKind::Group => b.groups.len(),
        ItemKind::FabNote => b.fab_notes.len(),
        ItemKind::Region => b.regions.len(),
        ItemKind::Text => b.texts.len(),
        ItemKind::Dimension => b.dimensions.len(),
        ItemKind::Table => b.tables.len(),
        ItemKind::Barcode => b.barcodes.len(),
    }
}

/// Build the all-kinds fixture in `dir` and return its path. Every kind of [`ItemKind::ALL`] is
/// added through [`Session::apply`], then the board is saved; the helper asserts that the saved
/// board holds at least one item of every kind.
fn build_fixture(dir: &TempDir) -> PathBuf {
    let seed = dir.file("seed.kicad_pcb");
    std::fs::write(&seed, SEED).unwrap();
    let mut s = Session::open(&seed).unwrap();
    let ops = vec![
        Op::Add(Item::Stackup(Stackup { uuid: "stk1".into(), ..Default::default() })),
        Op::Add(Item::Padstack(Padstack { uuid: "ps1".into(), ..Default::default() })),
        Op::Add(Item::PadShape(PadShapeDef { uuid: "sh1".into(), ..Default::default() })),
        Op::Add(Item::Area(Area { uuid: "ar1".into(), ..Default::default() })),
        Op::Add(Item::Variant(Variant { uuid: "va1".into(), name: "Alt".into(), ..Default::default() })),
        Op::Add(Item::FabNote(FabNote { uuid: "fn1".into(), ..Default::default() })),
        Op::Add(Item::Region(BoardRegion { uuid: "rg1".into(), name: "Rule area".into(), ..Default::default() })),
        Op::Add(Item::Text(TextItem { uuid: "tx2".into(), text: "REV A".into(), ..Default::default() })),
        Op::Add(Item::Dimension(Dimension { uuid: "dm1".into(), ..Default::default() })),
        Op::Add(Item::Table(Table { uuid: "tb1".into(), ..Default::default() })),
        Op::Add(Item::Barcode(Barcode { uuid: "bc1".into(), content: "TICAD".into(), ..Default::default() })),
        Op::SetNetGroups(NetGroups { groups: vec![NetGroup { name: "BUS".into(), members: Vec::new() }], matched: Vec::new() }),
    ];
    s.apply(ops).unwrap();
    let out = dir.file("all_kinds.kicad_pcb");
    s.save(Some(&out)).unwrap();
    let saved = Session::open(&out).unwrap();
    for k in ItemKind::ALL {
        assert!(count(&saved.board, k) > 0, "fixture has no {k:?}");
    }
    out
}

/// The fixture as committed under `tests/fixtures`.
fn committed_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/all_kinds.kicad_pcb")
}

#[test]
fn fixture_file_is_helper_output() {
    let dir = TempDir::new("fixture_file");
    let built = build_fixture(&dir);
    assert_eq!(std::fs::read(&built).unwrap(), std::fs::read(committed_fixture()).unwrap());
}

// req: REQ_UI_242
#[test]
fn req_ui_242_board_file_is_text() {
    let dir = TempDir::new("text");
    let fixture = build_fixture(&dir);
    let saved = save_once(&fixture, &dir.file("out.kicad_pcb"));
    let text = std::str::from_utf8(&saved).expect("board file is UTF-8");
    assert!(text.starts_with("(kicad_pcb"), "board file starts with the S-expression root");
    ticad_sexpr::parse(text).expect("board file parses as S-expressions");
    match Command::new("kicad-cli").arg("version").output() {
        Ok(_) => {
            let st = Command::new("kicad-cli")
                .args(["pcb", "export", "svg", "--layers", "F.Cu", "-o"])
                .arg(dir.file("out.svg"))
                .arg(dir.file("out.kicad_pcb"))
                .status()
                .unwrap();
            assert!(st.success(), "kicad-cli rejected the saved board");
        }
        Err(_) => eprintln!("kicad-cli not installed; KiCad load check skipped"),
    }
}

// req: REQ_UI_243
#[test]
fn req_ui_243_unchanged_board_saves_byte_identical() {
    let dir = TempDir::new("identical");
    let mut inputs = corpus_boards();
    let fixture = build_fixture(&dir);
    inputs.push(fixture);
    for (i, src) in inputs.iter().enumerate() {
        let copy = copy_board(&dir, src, &format!("in{i}.kicad_pcb"));
        let mut first_bytes: Option<Vec<u8>> = None;
        for threads in [1, 8] {
            let once = dir.file(&format!("once{i}_{threads}.kicad_pcb"));
            let twice = dir.file(&format!("twice{i}_{threads}.kicad_pcb"));
            let (a, b) = with_threads(threads, || {
                let a = save_once(&copy, &once);
                let b = save_once(&once, &twice);
                (a, b)
            });
            assert_eq!(a, b, "{} changed on the second save ({threads} threads)", src.display());
            match &first_bytes {
                None => first_bytes = Some(a),
                Some(f) => assert!(f == &a, "{} differs between 1 and {threads} threads", src.display()),
            }
            let _ = std::fs::remove_file(&once);
            let _ = std::fs::remove_file(&twice);
        }
    }
}

/// The child process of [`req_ui_259_board_file_bytes_independent_of_platform_inputs`]: saves the
/// board named by `TICAD_T139_SRC` to `TICAD_T139_DST`. Does nothing when run as a plain test.
#[test]
fn native_file_child_save() {
    let (Some(src), Some(dst)) = (std::env::var_os("TICAD_T139_SRC"), std::env::var_os("TICAD_T139_DST")) else { return };
    save_once(Path::new(&src), Path::new(&dst));
}

// req: REQ_UI_259
#[test]
fn req_ui_259_board_file_bytes_independent_of_platform_inputs() {
    let dir = TempDir::new("platform");
    let fixture = build_fixture(&dir);
    let exe = std::env::current_exe().unwrap();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let envs: [(&str, &str, &str); 3] = [
        ("C", "UTC", "/"),
        ("de_DE.UTF-8", "Asia/Tokyo", dir.0.as_path().to_str().unwrap()),
        ("en_US.UTF-8", "America/New_York", "/tmp"),
    ];
    let mut outputs: Vec<Vec<u8>> = Vec::new();
    for (n, (lc, tz, cwd)) in envs.iter().enumerate() {
        let dst = dir.file(&format!("platform{n}.kicad_pcb"));
        let st = Command::new(&exe)
            .args(["--exact", "native_file_child_save", "--test-threads=1"])
            .env("LC_ALL", lc)
            .env("TZ", tz)
            .env("USER", "t139user")
            .env("LOGNAME", "t139user")
            .env("HOSTNAME", "t139host")
            .env("TICAD_T139_SRC", &fixture)
            .env("TICAD_T139_DST", &dst)
            .current_dir(cwd)
            .status()
            .unwrap();
        assert!(st.success(), "child save failed under LC_ALL={lc} TZ={tz}");
        outputs.push(std::fs::read(&dst).unwrap());
    }
    for bytes in &outputs[1..] {
        assert!(bytes == &outputs[0], "board bytes depend on locale, time zone or working directory");
    }
    let text = std::str::from_utf8(&outputs[0]).unwrap();
    assert!(!text.contains('\r'), "CR bytes in the board file");
    assert!(!text.contains(dir.0.to_str().unwrap()), "absolute path in the board file");
    assert!(!text.contains("t139user") && !text.contains("t139host"), "user or host name in the board file");
    assert!(!host.trim().is_empty() && !text.contains(host.trim()), "host name in the board file");
    assert!(!text.contains("/home/"), "home directory path in the board file");
}

// req: REQ_LIB_112
#[test]
fn req_lib_112_board_opens_and_fabricates_without_libraries() {
    let dir = TempDir::new("libs");
    let fixture = build_fixture(&dir);
    let mut inputs = corpus_boards();
    inputs.push(fixture);
    // Every path variable that can name a library directory.
    let vars: Vec<String> = std::env::vars().map(|(k, _)| k).filter(|k| k.starts_with("KICAD") || k == "KISYSMOD").collect();
    // SAFETY: this test is the only one in this binary that changes the environment.
    for v in &vars {
        unsafe { std::env::remove_var(v) };
    }
    let empty_libs = dir.file("libs");
    std::fs::create_dir_all(&empty_libs).unwrap();
    for (i, src) in inputs.iter().enumerate() {
        let copy = copy_board(&dir, src, &format!("lib{i}.kicad_pcb"));
        let s = Session::open(&copy).unwrap();
        for f in s.board.footprints.iter() {
            for p in &f.pads {
                assert!(!p.padstack.layers.is_empty() || p.size.0 > 0, "{}: pad without a padstack", src.display());
            }
        }
        let without = dir.file(&format!("fab_without{i}"));
        let with_dir = dir.file(&format!("fab_with{i}"));
        std::fs::create_dir_all(&without).unwrap();
        std::fs::create_dir_all(&with_dir).unwrap();
        ticad_fab::write_fab(&s.board, &without, "board").unwrap();
        // The same export with the library variables set to an empty directory.
        for v in &vars {
            unsafe { std::env::set_var(v, &empty_libs) };
        }
        let s2 = Session::open(&copy).unwrap();
        ticad_fab::write_fab(&s2.board, &with_dir, "board").unwrap();
        for v in &vars {
            unsafe { std::env::remove_var(v) };
        }
        let mut a: Vec<_> = std::fs::read_dir(&without).unwrap().map(|e| e.unwrap().path()).collect();
        let mut b: Vec<_> = std::fs::read_dir(&with_dir).unwrap().map(|e| e.unwrap().path()).collect();
        a.sort();
        b.sort();
        assert_eq!(a.len(), b.len(), "{}: different fabrication file sets", src.display());
        for (x, y) in a.iter().zip(&b) {
            assert!(std::fs::read(x).unwrap() == std::fs::read(y).unwrap(), "{}: fabrication output differs", x.display());
        }
    }
}

/// Regenerates tests/fixtures/all_kinds.kicad_pcb from build_fixture. Run with
/// `cargo test -p ticad-core --test native_file -- --ignored write_committed_fixture`.
#[test]
#[ignore]
fn write_committed_fixture() {
    let dir = TempDir::new("write_fixture");
    let built = build_fixture(&dir);
    std::fs::create_dir_all(committed_fixture().parent().unwrap()).unwrap();
    std::fs::copy(&built, committed_fixture()).unwrap();
}
