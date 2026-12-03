use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::{palette, tl};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Footprint;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_structure_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(tag: &str, name: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards").join(name))
        .find(|p| p.is_dir())
        .unwrap_or_else(|| panic!("corpus board '{name}' not found"));
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join(format!("{name}.kicad_pcb"));
    (dir, board)
}

fn setup_corpus(tag: &str, name: &str) -> (TempDir, PathBuf, Arc<ticad_edit::Registry>, Engine) {
    let (dir, board) = copy_corpus_board(tag, name);
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, board, reg, engine)
}

fn setup_inline(tag: &str, pcb_text: &str) -> (TempDir, PathBuf, Arc<ticad_edit::Registry>, Engine) {
    let dir = TempDir::new(tag);
    let board = dir.0.join("board.kicad_pcb");
    std::fs::write(&board, pcb_text).unwrap();
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, board, reg, engine)
}

fn call(engine: &mut Engine, id: &str, params: Params) -> Reply {
    engine.invoke(id, params)
}

fn selected_set(reg: &ticad_edit::Registry) -> BTreeSet<String> {
    reg.selection().items().into_iter().collect()
}

fn expected_footprint_items(fp: &Footprint) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    out.insert(fp.uuid.clone());
    for p in &fp.pads {
        out.insert(p.uuid.clone());
    }
    for g in &fp.graphics {
        out.insert(g.uuid.clone());
    }
    for bc in &fp.barcodes {
        out.insert(bc.uuid.clone());
    }
    for z in &fp.zones {
        out.insert(z.uuid.clone());
    }
    out
}

fn hierarchy_board_sexpr() -> &'static str {
    r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (footprint "R_0603" (layer "F.Cu") (uuid "fp-top")
    (at 10 10)
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "f1"))
    (property "Value" "10k" (at 0 0 0) (layer "F.Fab") (uuid "f2"))
    (sheetname "/Top/")
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu") (uuid "pad-top-1"))
  )
  (footprint "R_0603" (layer "F.Cu") (uuid "fp-child")
    (at 20 10)
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (uuid "f3"))
    (property "Value" "10k" (at 0 0 0) (layer "F.Fab") (uuid "f4"))
    (sheetname "/Top/Child/")
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu") (uuid "pad-child-1"))
  )
  (footprint "R_0603" (layer "F.Cu") (uuid "fp-grandchild")
    (at 30 10)
    (property "Reference" "R3" (at 0 0 0) (layer "F.SilkS") (uuid "f5"))
    (property "Value" "10k" (at 0 0 0) (layer "F.Fab") (uuid "f6"))
    (sheetname "/Top/Child/Grandchild/")
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu") (uuid "pad-grand-1"))
  )
  (footprint "R_0603" (layer "F.Cu") (uuid "fp-sibling")
    (at 40 10)
    (property "Reference" "R4" (at 0 0 0) (layer "F.SilkS") (uuid "f7"))
    (property "Value" "10k" (at 0 0 0) (layer "F.Fab") (uuid "f8"))
    (sheetname "/Top2/")
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu") (uuid "pad-sib-1"))
  )
)
"#
}

// req: REQ_UI_119
#[test]
fn req_ui_119_select_footprint_group_block() {
    let (_dir, _path, reg, mut engine) = setup_corpus("ui119", "complex_hierarchy");
    let snap = engine.snapshot().unwrap();
    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.pads.is_empty() && !f.graphics.is_empty())
        .expect("footprint with pads and graphics");
    let first_pad = fp.pads[0].uuid.clone();
    let expected_fp_items = expected_footprint_items(fp);

    // Selecting a pad then invoking `select.footprint_items` selects all items of that footprint.
    let r = call(&mut engine, "select.set", Params::new().text("items", &first_pad));
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut engine, "select.footprint_items", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected_fp_items);

    // Passing `footprint` by reference also works.
    let r = call(&mut engine, "select.set", Params::new().text("items", ""));
    assert!(!r.is_error, "{}", r.text);
    let r = call(
        &mut engine,
        "select.footprint_items",
        Params::new().text("footprint", &fp.reference),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected_fp_items);

    // `select.group` expands nested groups from either a selected member or group name.
    let mut fps = snap.board.footprints.iter();
    let f1 = fps.next().unwrap().uuid.clone();
    let f2 = fps.next().unwrap().uuid.clone();
    let f3 = fps.next().unwrap().uuid.clone();
    assert!(!call(
        &mut engine,
        "group.create",
        Params::new()
            .text("name", "inner")
            .text("items", &format!("{f1} {f2}")),
    )
    .is_error);
    let inner_uuid = engine
        .snapshot()
        .unwrap()
        .board
        .groups
        .iter()
        .find(|g| g.name == "inner")
        .unwrap()
        .uuid
        .clone();
    assert!(!call(
        &mut engine,
        "group.create",
        Params::new()
            .text("name", "outer")
            .text("items", &format!("{inner_uuid} {f3}")),
    )
    .is_error);

    let r = call(&mut engine, "select.set", Params::new().text("items", &f1));
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut engine, "select.group", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), BTreeSet::from([f1.clone(), f2.clone()]));

    let r = call(&mut engine, "select.group", Params::new().text("group", "outer"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), BTreeSet::from([f1, f2, f3]));

    // `select.block` selects a hierarchical block and its nested child blocks.
    let (_hdir, _hpath, hreg, mut hengine) = setup_inline("ui119_hier", hierarchy_board_sexpr());
    let r = call(&mut hengine, "select.block", Params::new().text("name", "/Top/"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        selected_set(&hreg),
        BTreeSet::from([
            "fp-top".to_string(),
            "fp-child".to_string(),
            "fp-grandchild".to_string(),
        ])
    );
}

// req: REQ_BRD_129
#[test]
fn req_brd_129_select_by_sheet() {
    let (_dir, _path, reg, mut engine) = setup_corpus("brd129", "complex_hierarchy");
    let snap = engine.snapshot().unwrap();

    let expected_horiz: BTreeSet<String> = snap
        .board
        .footprints
        .iter()
        .filter(|f| f.sheet_path().as_deref() == Some("/ampli_ht_horizontal/"))
        .map(|f| f.uuid.clone())
        .collect();
    assert!(!expected_horiz.is_empty());

    let expected_vert: BTreeSet<String> = snap
        .board
        .footprints
        .iter()
        .filter(|f| f.sheet_path().as_deref() == Some("/ampli_ht_vertical/"))
        .map(|f| f.uuid.clone())
        .collect();
    assert!(!expected_vert.is_empty());

    let r = call(
        &mut engine,
        "select.sheet",
        Params::new().text("name", "/ampli_ht_horizontal/"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected_horiz);

    // Leading/trailing slashes are optional.
    let r = call(
        &mut engine,
        "select.sheet",
        Params::new().text("name", "ampli_ht_vertical"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected_vert);

    // `select.sheet` matches only the chosen sheet, not nested child sheets.
    let (_hdir, _hpath, hreg, mut hengine) = setup_inline("brd129_hier", hierarchy_board_sexpr());
    let r = call(&mut hengine, "select.sheet", Params::new().text("name", "/Top/"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&hreg), BTreeSet::from(["fp-top".to_string()]));
}

// req: REQ_BRD_130
#[test]
fn req_brd_130_select_by_hierarchical_block() {
    let (_dir, _path, reg, mut engine) = setup_corpus("brd130", "complex_hierarchy");
    let snap = engine.snapshot().unwrap();

    let all_fps: BTreeSet<String> = snap.board.footprints.iter().map(|f| f.uuid.clone()).collect();
    let expected_horiz: BTreeSet<String> = snap
        .board
        .footprints
        .iter()
        .filter(|f| f.sheet_path().as_deref() == Some("/ampli_ht_horizontal/"))
        .map(|f| f.uuid.clone())
        .collect();

    // Root block `/` includes all child sheets on complex_hierarchy.
    let r = call(&mut engine, "select.block", Params::new().text("name", "/"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), all_fps);

    let r = call(
        &mut engine,
        "select.block",
        Params::new().text("name", "/ampli_ht_horizontal/"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected_horiz);

    // Nested blocks include their children, without bleeding into similarly-named siblings (`/Top/` vs `/Top2/`).
    let (_hdir, _hpath, hreg, mut hengine) = setup_inline("brd130_hier", hierarchy_board_sexpr());
    let r = call(&mut hengine, "select.block", Params::new().text("name", "Top"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        selected_set(&hreg),
        BTreeSet::from([
            "fp-top".to_string(),
            "fp-child".to_string(),
            "fp-grandchild".to_string(),
        ])
    );
}

// req: REQ_BRD_131
#[test]
fn req_brd_131_select_by_component_class() {
    let (_dir, _path, reg, mut engine) = setup_corpus("brd131", "jetson-agx-thor-baseboard");
    let snap = engine.snapshot().unwrap();
    let expected: BTreeSet<String> = snap
        .board
        .footprints
        .iter()
        .filter(|f| f.component_class.iter().any(|c| c == "DCDC_20V"))
        .map(|f| f.uuid.clone())
        .collect();
    assert!(!expected.is_empty());

    let r = call(
        &mut engine,
        "select.component_class",
        Params::new().text("name", "DCDC_20V"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(selected_set(&reg), expected);
}

#[test]
fn structure_commands_complete_in_palette_and_tl() {
    let (_dir, _path, reg, mut engine) = setup_corpus("palette_tl", "complex_hierarchy");
    for id in [
        "select.footprint_items",
        "select.group",
        "select.block",
        "select.sheet",
        "select.component_class",
    ] {
        let matches = palette::search(&reg, id, &engine);
        assert!(
            matches.iter().any(|m| m.id == id),
            "command '{id}' missing from palette search"
        );
    }

    let (id, params) = tl::parse_line(&reg, "select.sheet /ampli_ht_horizontal/")
        .unwrap()
        .unwrap();
    let r = engine.invoke(&id, params);
    assert!(!r.is_error, "{}", r.text);
    assert!(!reg.selection().is_empty());
}
