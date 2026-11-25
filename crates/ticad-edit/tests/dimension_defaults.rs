//! T1.118 / REQ_OUT_106: a dimension added through `object.add` takes the board's default
//! text and arrow styles.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::object;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::{dimension, ArrowKind, DimStyle};
use ticad_model::read;
use ticad_sexpr::{parse, to_kicad_string, FormatMode};

fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

/// A temporary directory, removed (with its contents) when the guard drops.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the corpus board in `dir` whose board defaults for dimensions are `defaults`. The
/// copy is what the engine opens, so nothing can save over the corpus.
fn copy_with_defaults(dir: &Path, defaults: DimStyle) -> PathBuf {
    let text = std::fs::read_to_string(corpus_board()).unwrap();
    let mut root = parse(&text).unwrap();
    let mut b = read::from_sexpr(&root).unwrap();
    b.dim_defaults = defaults;
    dimension::write(&b, &mut root).unwrap();
    let path = dir.join("pic_programmer.kicad_pcb");
    std::fs::write(&path, to_kicad_string(&root, FormatMode::Normal)).unwrap();
    path
}

fn engine(path: &Path) -> Engine {
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(path).unwrap();
    e.set_dispatch(Arc::new(r));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

// req: REQ_OUT_106
#[test]
fn req_out_106_object_add_dimension_takes_board_defaults() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_dimdefaults_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let defaults = DimStyle { arrow: ArrowKind::Tick, precision: Some(3), prefix: "R".into(), ..DimStyle::default() };
    let path = copy_with_defaults(&dir.0, defaults.clone());
    let mut e = engine(&path);
    assert_eq!(e.board().unwrap().dim_defaults, defaults, "the defaults reach the opened board");

    let r = call(&mut e, "object.add", &[("kind", "dimension")]);
    assert!(!r.is_error, "{}", r.text);
    let uuid = r.text.rsplit(' ').next().unwrap().to_string();
    let added = e.board().unwrap().dimensions.iter().find(|d| d.uuid == uuid).expect("the added dimension");
    assert_eq!(added.style, defaults, "object.add gives a new dimension the board's defaults");
}
