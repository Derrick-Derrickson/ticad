#![cfg(feature = "python")]
//! Footprint generator plug-ins (T3.154, REQ_LIB_065, ARCH_LIB_004, ARCH_API_005): a plug-in
//! registers generators with `@ticad.footprint_generator`, `lib.generate` runs them, errors name
//! the plug-in's file and line, and the documented example runs. Each test works in its own
//! temporary directory, removed when the test ends.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_edit::commands::registry_with;
use ticad_edit::commands::script::PluginState;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::r#gen::{self as fpgen, ParamKind, ParamValue};
use ticad_model::{Footprint, GraphicGeom, LayerId, PadKind, PadShape, Shape};

const MM: i64 = 1_000_000;

/// A plug-in path and a project with one library, deleted on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_genplugin_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("plugins")).expect("create plugin path");
        fs::create_dir_all(d.join("project/T3154Gen.pretty")).expect("create library");
        fs::write(
            d.join("project/fp-lib-table"),
            "(fp_lib_table\n  (lib (name \"T3154Gen\") (type \"KiCad\") (uri \"${KIPRJMOD}/T3154Gen.pretty\") (options \"\") (descr \"\"))\n)\n",
        )
        .expect("library table");
        fs::write(
            d.join("project/board.kicad_pcb"),
            "(kicad_pcb (version 20241229) (generator \"test\")\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)))\n",
        )
        .expect("board");
        Scratch(d)
    }

    fn plugin(&self, name: &str, source: &str) -> PathBuf {
        let dir = self.0.join("plugins").join(name);
        fs::create_dir_all(&dir).expect("create plugin directory");
        let file = dir.join("plugin.py");
        fs::write(&file, source).expect("write plugin.py");
        file
    }

    fn registry(&self) -> Registry {
        registry_with(PluginState::new(vec![self.0.join("plugins")]))
    }

    /// An engine with the plug-ins loaded and the project's board open.
    fn engine(&self) -> Engine {
        let mut e = Engine::new();
        e.set_dispatch(Arc::new(self.registry()));
        let board = self.0.join("project/board.kicad_pcb");
        let reply = e.invoke("board.open", Params::new().text("path", &board.display().to_string()));
        assert!(!reply.is_error, "board.open: {}", reply.text);
        e
    }

    fn library_file(&self, name: &str) -> PathBuf {
        self.0.join("project/T3154Gen.pretty").join(format!("{name}.kicad_mod"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn generate(e: &mut Engine, id: &str, params: &str) -> Reply {
    e.invoke("lib.generate", Params::new().text("id", id).text("params", params))
}

fn footprint(e: &mut Engine, id: &str, params: &str) -> Footprint {
    let reply = generate(e, id, params);
    assert!(!reply.is_error, "lib.generate {id}: {}", reply.text);
    ticad_model::read::read_footprint_file(&reply.text).expect("generated footprint parses").0
}

const ROW: &str = r#"import ticad

@ticad.footprint_generator("test_row", "Test row", description="A row of pads.", params=[
    {"name": "pins", "type": "int", "default": 2, "doc": "Number of pads"},
    {"name": "pitch", "type": "length", "default": 1.27},
])
def test_row(fp, pins, pitch):
    print("building", pins)
    fp.name = "ROW_%d" % pins
    fp.pad_row(range(1, pins + 1), at=(0, 0), step=(pitch, 0), size=(0.6, 1.0))
"#;

// req: REQ_LIB_065
#[test]
fn req_lib_065_python_generator_registers_and_generates() {
    let s = Scratch::new("generates");
    s.plugin("rows", ROW);

    let registry = s.registry();
    let generator = registry.generators().find("test_row").expect("registered");
    assert_eq!((generator.name(), generator.description()), ("Test row", "A row of pads."));
    let schema = generator.params();
    let kinds: Vec<(&str, ParamKind)> = schema.params.iter().map(|p| (p.name.as_str(), p.kind)).collect();
    assert_eq!(kinds, [("pins", ParamKind::Int), ("pitch", ParamKind::Length)]);
    // The declaration gives lengths in millimetres.
    assert_eq!(schema.params[1].default, Some(ParamValue::Length(1_270_000)));
    assert_eq!(schema.params[0].doc, "Number of pads");

    let mut e = s.engine();
    let listed = e.invoke("lib.generators", Params::new()).text;
    assert!(listed.contains("test_row: A row of pads."), "{listed}");
    assert!(listed.contains("pins (int, default 2): Number of pads"), "{listed}");
    let plugins = e.invoke("plugin.list", Params::new()).text;
    assert!(plugins.contains("rows\tloaded") && plugins.contains("test_row"), "{plugins}");

    let fp = footprint(&mut e, "test_row", "pins=3 pitch=2mm");
    assert_eq!(fp.lib_id, "ROW_3");
    let pads: Vec<(&str, i64, i64)> = fp.pads.iter().map(|p| (p.number.as_str(), p.pos.x, p.pos.y)).collect();
    assert_eq!(pads, [("1", -2 * MM, 0), ("2", 0, 0), ("3", 2 * MM, 0)]);
    assert!(fp.pads.iter().all(|p| p.kind == PadKind::Smd && p.size == (600_000, MM)));

    let reply = e.invoke("lib.generate", Params::new().text("id", "test_row").text("to", "T3154Gen"));
    assert!(!reply.is_error, "{}", reply.text);
    let saved = fs::read_to_string(s.library_file("ROW_2")).expect("saved to the library");
    assert_eq!(ticad_model::read::read_footprint_file(&saved).expect("parses").0.pads.len(), 2);

    // A changed plug-in is read again by plugin.reload.
    s.plugin("rows", &ROW.replace("\"ROW_%d\"", "\"NEW_%d\""));
    let reply = e.invoke("plugin.reload", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(footprint(&mut e, "test_row", "").lib_id, "NEW_2");
}

const EVERYTHING: &str = r#"import ticad

@ticad.footprint_generator("everything", "Everything", params=[
    {"name": "label", "type": "text", "default": "hello \"world\""},
    {"name": "style", "type": "text", "default": "round", "choices": ["round", "square"]},
    {"name": "thermal", "type": "bool", "default": True},
    {"name": "tilt", "type": "angle", "default": 30},
    {"name": "scale", "type": "number", "default": 2},
    {"name": "names", "type": "text_list", "default": "A, B"},
    {"name": "sizes", "type": "number_list", "default": "0.5, 0.75"},
    {"name": "corners", "type": "point_list", "default": "0,0 1,0 1,1"},
    {"name": "extra", "type": "length", "optional": True},
])
def everything(fp, label, style, thermal, tilt, scale, names, sizes, corners, extra=None):
    assert thermal is True and scale == 2.0 and extra is None
    assert names == ["A", "B"] and sizes == [0.5, 0.75]
    assert corners == [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]
    fp.description = label
    fp.keywords = style
    fp.pad("A1", at=(-3, 0), size=(1.5, 1.5), shape="circle", drill=0.8)
    fp.pad("B1", at=(3, 0), size=(1, 0.6), shape="roundrect", angle=tilt)
    fp.pad("", at=(0, 3), size=(1, 1), shape="circle", drill=1, kind="np_thru_hole")
    fp.pad_grid(2, 2, at=(0, -4), pitch=(1, 1), size=(0.5, 0.5), numbers=["G1", None, "G3", "G4"])
    fp.line((-1, -1), (1, -1), layer="F.SilkS", width=0.15)
    fp.arc((-1, 1), (0, 2), (1, 1), layer="F.Fab")
    fp.circle((0, 0), 0.5, layer="F.Fab", filled=True)
    fp.rect((-2, -2), (2, 2), layer="Dwgs.User")
    fp.polygon(corners, layer="Cmts.User", filled=True)
    fp.text(label, at=(0, 5), layer="F.Fab", size=0.8, thickness=0.12, angle=90)
    fp.silkscreen_outline((-3, -1), (3, 1))
    fp.assembly_outline((-4, -2), (4, 2), pin1="A1")
    fp.pin1_mark((-4, -2), (4, 2), pad="A1")
    fp.courtyard(excess=0.5, grid=0.1)
"#;

// req: REQ_LIB_065
#[test]
fn req_lib_065_drawing_interface_builds_every_item() {
    let s = Scratch::new("everything");
    s.plugin("all", EVERYTHING);
    let mut e = s.engine();
    let fp = footprint(&mut e, "everything", "");

    assert_eq!((fp.lib_id.as_str(), fp.description.as_str(), fp.keywords.as_str()), ("everything", "hello \"world\"", "round"));
    let numbers: Vec<&str> = fp.pads.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["A1", "B1", "", "G1", "G3", "G4"]);
    assert_eq!((fp.pads[0].kind, &fp.pads[0].shape), (PadKind::ThruHole, &PadShape::Circle));
    assert_eq!(fp.pads[0].drill.as_ref().map(|d| d.size), Some((800_000, 800_000)));
    assert_eq!((fp.pads[1].kind, fp.pads[1].angle), (PadKind::Smd, 30.0));
    assert_eq!(fp.pads[2].kind, PadKind::NpThruHole);

    let has = |layer: LayerId, want: fn(&GraphicGeom) -> bool| fp.graphics.iter().any(|g| g.layer == layer && want(&g.geom));
    assert!(has(LayerId::F_SILKS, |g| matches!(g, GraphicGeom::Simple(Shape::Segment { .. }))));
    assert!(has(LayerId::F_FAB, |g| matches!(g, GraphicGeom::Simple(Shape::Arc { .. }))));
    assert!(has(LayerId::F_FAB, |g| matches!(g, GraphicGeom::Simple(Shape::Circle { .. }))));
    assert!(has(LayerId::F_SILKS, |g| matches!(g, GraphicGeom::Simple(Shape::Circle { .. }))), "pin 1 mark");
    assert!(has(LayerId::DWGS_USER, |g| matches!(g, GraphicGeom::Simple(Shape::Rect { .. }))));
    assert!(has(LayerId::CMTS_USER, |g| matches!(g, GraphicGeom::Poly(_))));
    assert!(has(LayerId::F_FAB, |g| matches!(g, GraphicGeom::Text { item, .. } if item.text == "hello \"world\"")));
    assert!(has(LayerId::F_CRTYD, |g| matches!(g, GraphicGeom::Simple(Shape::Rect { .. }))));

    // The same parameters give the same file.
    assert_eq!(generate(&mut e, "everything", "").text, generate(&mut e, "everything", "").text);
}

// req: REQ_LIB_065
#[test]
fn req_lib_065_documented_example_runs() {
    let doc = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/api/footprint_generators.md"))
        .expect("the generator interface is documented");
    let blocks: Vec<&str> = doc
        .split("\n```python\n")
        .skip(1)
        .map(|rest| rest.split("\n```\n").next().expect("closed block"))
        .collect();
    assert_eq!(blocks.len(), 1, "one complete example");

    // Every function of the drawing interface and every parameter type is documented.
    for name in [
        "pad(", "pad_row(", "pad_grid(", "line(", "arc(", "circle(", "rect(", "polygon(", "text(", "courtyard(",
        "silkscreen_outline(", "assembly_outline(", "pin1_mark(",
    ] {
        assert!(doc.contains(&format!("fp.{name}")), "fp.{name} is not documented");
    }
    for kind in ["text", "int", "number", "bool", "length", "angle", "text_list", "number_list", "point_list"] {
        assert!(doc.contains(&format!("`{kind}`")), "parameter type {kind} is not documented");
    }

    let s = Scratch::new("example");
    s.plugin("pin_row", blocks[0]);
    let mut e = s.engine();
    let plugins = e.invoke("plugin.list", Params::new()).text;
    assert!(plugins.contains("pin_row\tloaded"), "{plugins}");

    let fp = footprint(&mut e, "pin_row", "pins=6 pitch=2.54mm");
    assert_eq!(fp.lib_id, "PinRow_1x06_P2.54mm");
    assert_eq!(fp.pads.len(), 6);
    assert!(fp.pads.iter().all(|p| p.kind == PadKind::ThruHole && p.pos.x == 0));
    assert_eq!(fp.pads[1].pos.y - fp.pads[0].pos.y, 2_540_000);
    for layer in [LayerId::F_SILKS, LayerId::F_FAB, LayerId::F_CRTYD] {
        assert!(fp.graphics.iter().any(|g| g.layer == layer), "nothing on {layer}");
    }
    let reply = e.invoke("lib.generate", Params::new().text("id", "pin_row").text("to", "T3154Gen"));
    assert!(!reply.is_error, "{}", reply.text);
    assert!(s.library_file("PinRow_1x04_P2.54mm").is_file());
}

const BROKEN: &str = r#"import ticad

def check(n):
    if n > 4:
        raise ValueError("at most 4 pads")

@ticad.footprint_generator("broken", "Broken", params=[{"name": "n", "type": "int", "default": 1}])
def broken(fp, n):
    check(n)
    if n == 2:
        fp.line((0, 0), (1, 1), layer="No.Such")
    if n == 3:
        fp.pad("1", at=(0, 0), size=(float("nan"), 1))
    if n == 4:
        raise SystemExit(3)
    fp.pad("1", at=(0, 0), size=(1, 1))
"#;

// req: REQ_LIB_065
#[test]
fn plugin_error_reported_with_file_and_line() {
    let s = Scratch::new("errors");
    let file = s.plugin("broken", BROKEN);
    s.plugin("syntax", "import ticad\n\n\ndef oops(:\n    pass\n");
    s.plugin("twice", "import ticad\n\n@ticad.footprint_generator(\"broken\", \"Again\")\ndef again(fp):\n    pass\n");
    s.plugin("badtype", "import ticad\n\n@ticad.footprint_generator(\"bt\", \"Bad\", params=[{\"name\": \"n\", \"type\": \"colour\"}])\ndef bt(fp, n):\n    pass\n");
    let mut e = s.engine();

    let file = file.display().to_string();
    // In a helper of the plug-in, the innermost line of the plug-in's file is named.
    for (n, line, why) in [(9, 5, "at most 4 pads"), (2, 11, "No.Such"), (3, 13, "finite"), (4, 15, "SystemExit")] {
        let reply = generate(&mut e, "broken", &format!("n={n}"));
        assert!(reply.is_error, "n={n}: {}", reply.text);
        for part in ["broken", file.as_str(), &format!("line {line}"), why, "plugin.reload"] {
            assert!(reply.text.contains(part), "n={n}: '{part}' missing in: {}", reply.text);
        }
    }
    // A failure leaves the generator usable.
    assert_eq!(footprint(&mut e, "broken", "n=1").pads.len(), 1);

    let plugins = e.invoke("plugin.list", Params::new()).text;
    assert!(plugins.contains("syntax\tfailed") && plugins.contains("plugin.py\", line 4"), "{plugins}");
    assert!(plugins.contains("twice\tfailed") && plugins.contains("generator 'broken' is registered already"), "{plugins}");
    assert!(plugins.contains("badtype\tfailed") && plugins.contains("colour") && plugins.contains("line 3"), "{plugins}");
}

// req: REQ_LIB_065
#[test]
fn req_lib_065_superseded_generator_run_is_stopped() {
    let s = Scratch::new("cancel");
    s.plugin(
        "slow",
        "import ticad\n\n@ticad.footprint_generator(\"slow\", \"Slow\")\ndef slow(fp):\n    while True:\n        pass\n",
    );
    let registry = s.registry();
    let generator = registry.generators().find("slow").expect("registered");
    let start = Instant::now();
    let cancelled = || start.elapsed() > Duration::from_millis(200);
    let err = generator.generate_cancellable(&fpgen::Params::new(), &cancelled).expect_err("stopped");
    assert!(err.contains("cancelled"), "{err}");
    assert!(start.elapsed() < Duration::from_secs(10), "took {:?}", start.elapsed());
}
