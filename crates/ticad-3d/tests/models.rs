//! 3D models on footprints and wire bonds in the scene (T4.087, ARCH_3D_002).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_3d::models::Models;
use ticad_3d::{NodeKey, Scene3d};
use ticad_core::{ChangeSet, Op};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::{LayerId, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_3d_models_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The corners of a box from the origin to (1, 2, 0.5) model units of 0.1 inch: in millimetres
/// 2.54 by 5.08 by 1.27.
const CORNERS: &str = "0 0 0, 1 0 0, 1 2 0, 0 2 0, 0 0 0.5, 1 0 0.5, 1 2 0.5, 0 2 0.5";
const FACES: &str = "0 3 2 1 -1 4 5 6 7 -1 0 1 5 4 -1 1 2 6 5 -1 2 3 7 6 -1 3 0 4 7 -1";

fn wrl() -> String {
    format!(
        "#VRML V2.0 utf8\nShape {{ appearance Appearance {{ material Material {{ diffuseColor 1 0 0 transparency 0.2 }} }} \
         geometry IndexedFaceSet {{ coord Coordinate {{ point [ {CORNERS} ] }} coordIndex [ {FACES} ] }} }}\n"
    )
}

fn x3d() -> String {
    format!(
        "<?xml version=\"1.0\"?><X3D version=\"3.3\"><Scene><Shape><IndexedFaceSet coordIndex=\"{FACES}\">\
         <Coordinate point=\"{CORNERS}\"/></IndexedFaceSet></Shape></Scene></X3D>"
    )
}

fn model(path: &str, extra: &str, offset: &str, scale: &str, rotate: &str) -> String {
    format!("(model \"{path}\" {extra} (offset (xyz {offset})) (scale (xyz {scale})) (rotate (xyz {rotate})))")
}

fn plain(path: &str) -> String {
    model(path, "", "0 0 0", "1 1 1", "0 0 0")
}

fn footprint(uuid: &str, reference: &str, layer: &str, at: &str, body: &str) -> String {
    format!(
        "(footprint \"Parts:P\" (layer \"{layer}\") (uuid \"{uuid}\") (at {at}) \
         (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.SilkS\")) {body})"
    )
}

fn board(items: &[String]) -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\")\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user))\n\
         (net 0 \"\") (net 1 \"N1\") (net 2 \"N2\")\n\
         (gr_rect (start 0 0) (end 60 40) (layer \"Edge.Cuts\") (width 0.1) (uuid \"edge\"))\n\
         (segment (start 1 1) (end 2 1) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"track-f\"))\n\
         (segment (start 1 1) (end 2 1) (width 0.25) (layer \"B.Cu\") (net 1) (uuid \"track-b\"))\n{})\n",
        items.join("\n")
    )
}

fn open(path: &Path) -> Engine {
    let mut engine = Engine::new();
    engine.open(path).unwrap();
    engine
}

fn models(engine: &Engine) -> Arc<Models> {
    Arc::new(Models::for_board(engine.board_path().as_deref()))
}

fn scene(engine: &Engine) -> Scene3d {
    Scene3d::build_with(&engine.snapshot().unwrap(), models(engine))
}

fn run(engine: &mut Engine, command: &str, params: Params) {
    let reply = registry().invoke(engine, command, params);
    assert!(!reply.is_error, "{command}: {}", reply.text);
}

fn set(engine: &mut Engine, target: &str, props: &str) {
    run(engine, "object.set", Params::new().text("target", target).text("props", props));
}

fn get(engine: &mut Engine, target: &str, prop: &str) -> String {
    let params = Params::new().with("target", Value::Text(target.into())).with("prop", Value::Text(prop.into()));
    let reply = registry().invoke(engine, "object.get", params);
    assert!(!reply.is_error, "{}", reply.text);
    reply.text
}

/// Brings `scene` up to date with every change since `changes` was subscribed.
fn drain(scene: &mut Scene3d, engine: &Engine, changes: &std::sync::mpsc::Receiver<Arc<ChangeSet>>) {
    while let Ok(c) = changes.try_recv() {
        scene.update(&engine.snapshot().unwrap(), &c);
    }
}

fn bounds(scene: &Scene3d, key: NodeKey) -> ([f64; 3], [f64; 3]) {
    scene.nodes().get(&key).unwrap_or_else(|| panic!("no node {key:?}")).bounds().unwrap()
}

#[track_caller]
fn assert_bounds(scene: &Scene3d, key: NodeKey, min: [f64; 3], max: [f64; 3]) {
    let (lo, hi) = bounds(scene, key);
    for i in 0..3 {
        assert!(
            (lo[i] - min[i]).abs() < 1e-3 && (hi[i] - max[i]).abs() < 1e-3,
            "bounds {lo:?}..{hi:?}, expected {min:?}..{max:?}"
        );
    }
}

fn model_keys(scene: &Scene3d) -> Vec<NodeKey> {
    scene.nodes().keys().filter(|k| matches!(k, NodeKey::Model(..))).copied().collect()
}

/// The top of the copper on the front face and the bottom of that on the back.
fn faces(scene: &Scene3d) -> (f64, f64) {
    let z = |l| scene.nodes()[&NodeKey::Layer(l)].z;
    (z(LayerId::F_CU).1 as f64 / 1e6, z(LayerId::B_CU).0 as f64 / 1e6)
}

// req: REQ_LIB_114
#[test]
fn req_lib_114_footprint_references_models_in_step_stpz_iges_wrl_x3d_by_relative_or_variable_path() {
    let dir = TempDir::new("formats");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    for (from, to) in [("unit_cube.step", "models/cube.step"), ("unit_cube.stpz", "shared/cube.stpz"), ("unit_cube.igs", "models/cube.igs")] {
        std::fs::create_dir_all(dir.0.join(to).parent().unwrap()).unwrap();
        std::fs::copy(data.join(from), dir.0.join(to)).unwrap();
    }
    dir.write("parts.pretty/in_library.wrl", &wrl());
    dir.write("shared/box.x3d", &x3d());
    dir.write("shared/copy.wrl", &wrl());
    dir.write("models/broken.wrl", "not a model");
    dir.write("ticad.toml", &format!("[paths]\nTEST_3D = \"{}\"\n", dir.0.join("shared").display()));
    dir.write("fp-lib-table", "(fp_lib_table (lib (name \"Parts\") (type \"KiCad\") (uri \"${KIPRJMOD}/parts.pretty\")))\n");
    let paths = [
        "models/cube.step",           // relative to the board
        "${TEST_3D}/cube.stpz",       // a project path variable
        "${KIPRJMOD}/models/cube.igs",
        "in_library.wrl",             // relative to the footprint's library
        "${TEST_3D}/box.x3d",
        "${TEST_3D}/copy.wrl",        // the same content as in_library.wrl
        "models/none.wrl",
        "${NO_SUCH_VARIABLE}/a.wrl",
        "models/broken.wrl",
    ];
    let body: String = paths.iter().map(|p| plain(p)).collect();
    let pcb = dir.write("b.kicad_pcb", &board(&[footprint("fp-1", "U1", "F.Cu", "10 20", &body)]));
    let engine = open(&pcb);
    let scene = scene(&engine);

    let solids = if ticad_3d::solid::available() { vec![0, 1, 2] } else { vec![] };
    let loaded: Vec<u32> = solids.iter().copied().chain([3, 4, 5]).collect();
    assert_eq!(model_keys(&scene), loaded.iter().map(|&i| NodeKey::Model(0, i)).collect::<Vec<_>>());
    for &i in &loaded {
        let node = &scene.nodes()[&NodeKey::Model(0, i)];
        assert_eq!(node.parts.keys().collect::<Vec<_>>(), ["fp-1"], "the footprint's uuid selects the model");
        assert!(node.sources.contains("fp-1"));
    }
    let (top, _) = faces(&scene);
    for i in [3, 4, 5] {
        assert_bounds(&scene, NodeKey::Model(0, i), [10.0, -20.0, top], [12.54, -14.92, top + 1.27]);
    }
    for &i in &solids {
        assert_bounds(&scene, NodeKey::Model(0, i), [10.0, -20.0, top], [11.0, -19.0, top + 1.0]);
    }
    // Cached by content: the same bytes under two names are one mesh.
    let mesh = |i| scene.nodes()[&NodeKey::Model(0, i)].parts["fp-1"].clone();
    assert!(Arc::ptr_eq(&mesh(3), &mesh(5)));

    // What cannot be shown is listed, with the reason, and is not fatal.
    let missing: Vec<(&str, usize)> = scene.missing_models().iter().map(|m| (m.path.as_str(), m.index)).collect();
    let absent: Vec<usize> = (0..3).filter(|i| !solids.contains(&(*i as u32))).chain([6, 7, 8]).collect();
    assert_eq!(missing, absent.iter().map(|&i| (paths[i], i)).collect::<Vec<_>>());
    for m in scene.missing_models() {
        assert_eq!((m.footprint.as_str(), m.reference.as_str()), ("fp-1", "U1"));
        assert!(!m.reason.is_empty());
        if m.index < 3 {
            assert!(m.reason.contains("occt"), "{}", m.reason);
        }
    }
    assert!(scene.missing_models().iter().any(|m| m.reason.contains("NO_SUCH_VARIABLE")));
}

// req: REQ_LIB_115
#[test]
fn req_lib_115_model_offset_rotation_scale_opacity_visibility() {
    let dir = TempDir::new("pose");
    dir.write("box.wrl", &wrl());
    // As the file gives them: offset, then scale, then a quarter turn (clockwise seen from the
    // front, as KiCad turns models) of the second model; the third is hidden.
    let body = [
        model("box.wrl", "", "1 2 3", "2 1 1", "0 0 0"),
        model("box.wrl", "(opacity 0.5)", "0 0 0", "1 1 1", "0 0 90"),
        model("box.wrl", "(hide yes)", "0 0 0", "1 1 1", "0 0 0"),
    ]
    .join("");
    let items = [
        footprint("fp-front", "U1", "F.Cu", "10 20", &body),
        footprint("fp-turned", "U2", "F.Cu", "30 20 90", &plain("box.wrl")),
        footprint("fp-back", "U3", "B.Cu", "50 20", &plain("box.wrl")),
    ];
    let pcb = dir.write("b.kicad_pcb", &board(&items));
    let mut engine = open(&pcb);
    let changes = engine.s_mut().unwrap().subscribe();
    let mut scene = scene(&engine);
    let (top, bottom) = faces(&scene);
    let front = |i| NodeKey::Model(0, i);

    assert_eq!(model_keys(&scene), [front(0), front(1), NodeKey::Model(1, 0), NodeKey::Model(2, 0)], "a hidden model is absent");
    assert_bounds(&scene, front(0), [11.0, -18.0, top + 3.0], [16.08, -12.92, top + 4.27]);
    assert_bounds(&scene, front(1), [10.0, -22.54, top], [15.08, -20.0, top + 1.27]);
    assert_bounds(&scene, NodeKey::Model(1, 0), [24.92, -20.0, top], [30.0, -17.46, top + 1.27]);
    // On the back the model is turned over about x.
    assert_bounds(&scene, NodeKey::Model(2, 0), [50.0, -25.08, bottom - 1.27], [52.54, -20.0, bottom]);
    let opacity = |s: &Scene3d, k| s.nodes()[&k].finish.as_ref().unwrap().opacity;
    assert_eq!((opacity(&scene, front(0)), opacity(&scene, front(1))), (1.0, 0.5));
    let surface = &scene.nodes()[&front(0)].finish.as_ref().unwrap().surface;
    assert_eq!(surface.materials[0].diffuse, [1.0, 0.0, 0.0]);
    assert_eq!(surface.triangle_materials.len(), 12);

    // The properties hold one entry per model.
    assert_eq!(get(&mut engine, "fp-front", "Model_Offset"), "1,2,3; 0,0,0; 0,0,0");
    assert_eq!(get(&mut engine, "fp-front", "Model_Rotation"), "0,0,0; 0,0,90; 0,0,0");
    assert_eq!(get(&mut engine, "fp-front", "Model_Scale"), "2,1,1; 1,1,1; 1,1,1");
    assert_eq!(get(&mut engine, "fp-front", "Model_Opacity"), "1; 0.5; 1");
    assert_eq!(get(&mut engine, "fp-front", "Model_Visible"), "true; true; false");

    set(&mut engine, "fp-front", "Model_Offset=0,0,0; 0,0,0.5mm; 0,0,0");
    set(&mut engine, "fp-front", "Model_Rotation=90,0,0; 0,90,0; 0,0,0");
    set(&mut engine, "fp-front", "Model_Scale=1,1,1; 1,1,2; 1,1,1");
    set(&mut engine, "fp-front", "Model_Opacity=0.25; 1; 1");
    set(&mut engine, "fp-front", "Model_Visible=true; false; yes");
    drain(&mut scene, &engine, &changes);
    assert_eq!(model_keys(&scene), [front(0), front(2), NodeKey::Model(1, 0), NodeKey::Model(2, 0)]);
    assert_bounds(&scene, front(0), [10.0, -20.0, top - 5.08], [12.54, -18.73, top]);
    assert_eq!(opacity(&scene, front(0)), 0.25);
    assert_bounds(&scene, front(2), [10.0, -20.0, top], [12.54, -14.92, top + 1.27]);
    set(&mut engine, "fp-front", "Model_Visible=true");
    drain(&mut scene, &engine, &changes);
    // Turned about y, and scaled in z before the turn: the height becomes a length along -x.
    assert_bounds(&scene, front(1), [7.46, -20.0, top + 0.5], [10.0, -14.92, top + 3.04]);

    // Several footprints at once, and undo.
    run(&mut engine, "edit.set", Params::new().text("name", "Model_Opacity").text("value", "0.75").text("items", "fp-turned fp-back"));
    drain(&mut scene, &engine, &changes);
    assert_eq!((opacity(&scene, NodeKey::Model(1, 0)), opacity(&scene, NodeKey::Model(2, 0))), (0.75, 0.75));
    run(&mut engine, "edit.undo", Params::new());
    drain(&mut scene, &engine, &changes);
    assert_eq!(opacity(&scene, NodeKey::Model(2, 0)), 1.0);
    assert_eq!(scene, self::scene(&engine), "an updated scene is the scene built afresh");

    // Bad values are refused and change nothing.
    for bad in ["Model_Scale=1,1", "Model_Opacity=2", "Model_Visible=maybe", "Model_Offset=0,0,0; 0,0,0", "Model_Rotation=a,0,0"] {
        let params = Params::new().text("target", "fp-front").text("props", bad);
        assert!(registry().invoke(&mut engine, "object.set", params).is_error, "{bad}");
    }

    // Saved in the file's own (model ...) nodes.
    let saved = dir.0.join("saved.kicad_pcb");
    run(&mut engine, "board.save", Params::new().text("path", &saved.display().to_string()));
    let mut again = open(&saved);
    for prop in ["Model_Offset", "Model_Rotation", "Model_Scale", "Model_Opacity", "Model_Visible"] {
        for fp in ["fp-front", "fp-turned", "fp-back"] {
            assert_eq!(get(&mut again, fp, prop), get(&mut engine, fp, prop), "{fp} {prop}");
        }
    }
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains("(opacity 0.25)"), "{text}");
    assert_eq!(model_keys(&self::scene(&again)), model_keys(&scene));
}

/// A die footprint with two bond pads and a substrate footprint with two fingers.
fn bonded_board() -> String {
    let pad = |name: &str, uuid: &str, x: f64, net: u32| {
        format!("(pad \"{name}\" smd rect (at {x} 0) (size 0.2 0.2) (layers \"F.Cu\") (net {net} \"N{net}\") (uuid \"{uuid}\"))")
    };
    let die = [pad("1", "die-1", 0.0, 1), pad("2", "die-2", 0.5, 2)].join("");
    let fingers = [pad("1", "finger-1", 0.0, 1), pad("2", "finger-2", 0.5, 2)].join("");
    board(&[footprint("fp-die", "U1", "F.Cu", "10 10", &die), footprint("fp-fingers", "J1", "F.Cu", "12 10", &fingers)])
}

// req: REQ_RUL_220
#[test]
fn wire_bonds_drawn_as_loops_from_die_pad_to_bond_finger() {
    let dir = TempDir::new("bonds");
    let pcb = dir.write("b.kicad_pcb", &bonded_board());
    let mut engine = open(&pcb);
    let bond = |die: &str, finger: &str| Params::new().text("die_pad", die).text("finger_pad", finger).text("diameter", "0.04mm");
    run(&mut engine, "place.wire_bond", bond("die-1", "finger-1").text("loop", "standard:0.3mm"));
    run(&mut engine, "place.wire_bond", bond("die-2", "finger-2").text("material", "copper"));
    set(&mut engine, "fp-die", "Height_Max=0.4mm");
    let uuids: Vec<String> = engine.board().unwrap().wire_bonds.iter().map(|w| w.uuid.clone()).collect();

    let changes = engine.s_mut().unwrap().subscribe();
    let mut scene = scene(&engine);
    let (top, _) = faces(&scene);
    let die_top = top + 0.4;
    for (i, uuid) in uuids.iter().enumerate() {
        let node = &scene.nodes()[&NodeKey::WireBond(i as u32)];
        assert_eq!(node.parts.keys().collect::<Vec<_>>(), [uuid]);
        assert!(node.sources.contains(uuid));
    }
    // A wire of radius 0.02 from the die pad over an apex 0.3 above it down to the finger.
    let (lo, hi) = bounds(&scene, NodeKey::WireBond(0));
    assert!((hi[2] - (die_top + 0.3 + 0.02)).abs() < 1e-3, "apex {hi:?}");
    assert!((lo[2] - (top - 0.02)).abs() < 0.01, "finger end {lo:?}");
    assert!((lo[0] - 10.0).abs() < 0.03 && (hi[0] - 12.0).abs() < 0.03, "{lo:?} {hi:?}");
    assert!((hi[1] - lo[1] - 0.04).abs() < 1e-3, "a straight wire is one diameter wide: {lo:?} {hi:?}");
    // Each end is where its pad is: at x = 10 the wire is at the die's height, at x = 12 on the finger.
    let near = |s: &Scene3d, x: f64| -> (f64, f64) {
        let node = &s.nodes()[&NodeKey::WireBond(0)];
        let z: Vec<f64> = node.parts[&uuids[0]].positions.iter().filter(|p| (f64::from(p[0]) - x).abs() < 0.021).map(|p| f64::from(p[2])).collect();
        (z.iter().copied().fold(f64::MAX, f64::min), z.iter().copied().fold(f64::MIN, f64::max))
    };
    assert!(near(&scene, 10.0).0 > die_top - 0.025, "{:?}", near(&scene, 10.0));
    assert!(near(&scene, 12.0).0 < top, "{:?}", near(&scene, 12.0));

    let colour = |s: &Scene3d, i| s.nodes()[&NodeKey::WireBond(i)].finish.as_ref().unwrap().surface.materials[0].diffuse;
    assert_ne!(colour(&scene, 0), colour(&scene, 1), "gold and copper");

    // A moved die takes its end of the wire with it.
    engine.apply(vec![Op::PlaceFootprint { reference: "U1".into(), pos: Point::mm(8.0, 10.0), angle: 0.0 }]).unwrap();
    drain(&mut scene, &engine, &changes);
    let (lo, hi) = bounds(&scene, NodeKey::WireBond(0));
    assert!((lo[0] - 8.0).abs() < 0.03 && (hi[0] - 12.0).abs() < 0.03, "{lo:?} {hi:?}");
    assert_eq!(scene, self::scene(&engine));
}
