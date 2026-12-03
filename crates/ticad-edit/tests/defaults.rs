//! T2.422 command tests: `setup.sizes`, `setup.set defaults.*`, `text.add`, `object.add`
//! taking layer-class and dimension defaults.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::TextOrientation;
use ticad_model::numeric::LengthUnit;
use ticad_model::LayerId;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (17 "Dwgs.User" user))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_edit_defaults_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(dir: &Path) -> Engine {
    let path = dir.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    e.set_dispatch(Arc::new(registry()));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

#[test]
fn commands_setup_sizes_and_item_defaults() {
    let dir = TempDir::new("cmds");
    let mut e = open(&dir.0);

    // setup.sizes add / list / remove
    let r = call(&mut e, "setup.sizes", &[("action", "add"), ("kind", "track"), ("value", "0.33mm")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.board().unwrap().sizes.track_widths, vec![330_000]);

    let r = call(&mut e, "setup.sizes", &[("action", "list"), ("kind", "track")]);
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("0.33"), "{}", r.text);

    let r = call(&mut e, "setup.sizes", &[("action", "remove"), ("kind", "track"), ("value", "0.33mm")]);
    assert!(!r.is_error, "{}", r.text);
    assert!(e.board().unwrap().sizes.track_widths.is_empty());

    // text.add and object.add take layer-class defaults
    let r = call(&mut e, "setup.set", &[("name", "defaults.copper.text_size"), ("value", "1.7mm 2.1mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "setup.set", &[("name", "defaults.copper.text_thickness"), ("value", "0.28mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "setup.set", &[("name", "defaults.copper.italic"), ("value", "true")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "setup.set", &[("name", "defaults.copper.line_width"), ("value", "0.42mm")]);
    assert!(!r.is_error, "{}", r.text);

    let r = call(&mut e, "text.add", &[("text", "CU_LBL"), ("layer", "F.Cu")]);
    assert!(!r.is_error, "{}", r.text);
    let uuid = r.text.rsplit(' ').next().unwrap().to_string();
    let t = e.board().unwrap().texts.iter().find(|t| t.uuid == uuid).unwrap();
    assert_eq!(t.layer, LayerId::F_CU);
    assert_eq!(t.size, (1_700_000, 2_100_000));
    assert_eq!(t.thickness, 280_000);
    assert!(t.style.italic);

    let r = call(&mut e, "object.add", &[("kind", "graphic"), ("props", "Layer=F.Cu")]);
    assert!(!r.is_error, "{}", r.text);
    let uuid = r.text.rsplit(' ').next().unwrap().to_string();
    let g = e.board().unwrap().graphics.iter().find(|g| g.uuid == uuid).unwrap();
    assert_eq!(g.width, 420_000);

    // object.add dimension takes dimension.ext_offset too
    let r = call(&mut e, "setup.set", &[("name", "dimension.unit"), ("value", "mil")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "setup.set", &[("name", "dimension.ext_offset"), ("value", "0.75mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "setup.set", &[("name", "dimension.text_orientation"), ("value", "horizontal")]);
    assert!(!r.is_error, "{}", r.text);

    let r = call(&mut e, "object.add", &[("kind", "dimension")]);
    assert!(!r.is_error, "{}", r.text);
    let uuid = r.text.rsplit(' ').next().unwrap().to_string();
    let d = e.board().unwrap().dimensions.iter().find(|d| d.uuid == uuid).unwrap();
    assert_eq!(d.style.unit, LengthUnit::Mil);
    assert_eq!(d.style.ext_offset, 750_000);
    assert_eq!(d.style.text_orientation, TextOrientation::Horizontal);
}
