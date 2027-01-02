//! Basic 3D primitive bodies of footprints (T4.090, ARCH_3D_002).

use std::collections::HashMap;
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use ticad_3d::mesh::Mesh;
use ticad_3d::primitive::{mesh, PrimitiveBody, PrimitiveShape};
use ticad_3d::{NodeKey, Scene3d};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::library::Library;
use ticad_lib::pretty::PrettyLibrary;
use ticad_model::body3d::of_footprint;
use ticad_model::integrity::check_integrity;
use ticad_model::{LayerId, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_3d_primitive_{}_{tag}", std::process::id()));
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

fn footprint(uuid: &str, reference: &str, layer: &str, at: &str) -> String {
    format!(
        "(footprint \"Parts:P\" (layer \"{layer}\") (uuid \"{uuid}\") (at {at}) \
         (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.SilkS\")))"
    )
}

/// U1 on the front at (10, 20), U2 on the back at (30, 20) turned a quarter.
fn board() -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\")\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\
         (net 0 \"\")\n\
         (gr_rect (start 0 0) (end 60 40) (layer \"Edge.Cuts\") (width 0.1) (uuid \"edge\"))\n{}\n{})\n",
        footprint("fp-u1", "U1", "F.Cu", "10 20"),
        footprint("fp-u2", "U2", "B.Cu", "30 20 90")
    )
}

fn open_board(dir: &TempDir) -> (Engine, PathBuf) {
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, board()).unwrap();
    (open(&path), path)
}

fn open(path: &Path) -> Engine {
    let mut engine = Engine::new();
    engine.open(path).unwrap();
    engine
}

fn invoke(engine: &mut Engine, command: &str, params: Params) -> Reply {
    registry().invoke(engine, command, params)
}

fn run(engine: &mut Engine, command: &str, params: Params) {
    let reply = invoke(engine, command, params);
    assert!(!reply.is_error, "{command}: {}", reply.text);
}

fn text(pairs: &[(&str, &str)]) -> Params {
    pairs.iter().fold(Params::new(), |p, (name, value)| p.text(name, value))
}

fn bodies(engine: &Engine, reference: &str) -> Vec<PrimitiveBody> {
    of_footprint(engine.board().unwrap().footprint(reference).unwrap())
}

/// An L of 6 mm2 (clockwise or not makes no difference), a cylinder and a sphere.
fn add_three(engine: &mut Engine, reference: &str) {
    let l = [("ref", reference), ("points", "0,0 4,0 4,1 1,1 1,3 0,3"), ("height", "2"), ("standoff", "0.5"), ("colour", "#ff8000"), ("opacity", "0.5")];
    run(engine, "body.add_extrusion", text(&l));
    let cylinder = [("ref", reference), ("radius", "1.5"), ("height", "3"), ("x", "5"), ("y", "2"), ("standoff", "0.2")];
    run(engine, "body.add_cylinder", text(&cylinder));
    let sphere = [("ref", reference), ("radius", "1"), ("x", "-3"), ("standoff", "0.1")];
    run(engine, "body.add_sphere", text(&sphere));
}

/// The enclosed volume, positive when the triangles wind outwards.
fn volume(m: &Mesh) -> f64 {
    m.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
        })
        .sum()
}

/// Every edge is used once each way, no two vertices coincide and no triangle is flat.
#[track_caller]
fn assert_watertight(m: &Mesh) {
    let mut at: HashMap<[u64; 3], u32> = HashMap::new();
    for (i, p) in m.positions.iter().enumerate() {
        assert_eq!(at.insert(p.map(|v| (v + 0.0).to_bits()), i as u32), None, "two vertices at {p:?}");
    }
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        assert!(n.iter().map(|x| x * x).sum::<f64>() > 0.0, "flat triangle {a:?} {b:?} {c:?}");
        for k in 0..3 {
            *edges.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &edges {
        assert_eq!((n, edges.get(&(b, a))), (1, Some(&1)), "edge {a}-{b} is open or doubled");
    }
    assert_eq!(m.triangle_materials.len(), m.triangles.len());
}

fn extent(m: &Mesh) -> ([f64; 3], [f64; 3]) {
    let first = (m.positions[0], m.positions[0]);
    m.positions.iter().fold(first, |(lo, hi), p| (std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))))
}

#[track_caller]
fn assert_box(found: ([f64; 3], [f64; 3]), min: [f64; 3], max: [f64; 3]) {
    for i in 0..3 {
        assert!(
            (found.0[i] - min[i]).abs() < 1e-4 && (found.1[i] - max[i]).abs() < 1e-4,
            "bounds {found:?}, expected {min:?}..{max:?}"
        );
    }
}

fn node_box(scene: &Scene3d, key: NodeKey) -> ([f64; 3], [f64; 3]) {
    scene.nodes().get(&key).unwrap_or_else(|| panic!("no node {key:?}")).bounds().unwrap()
}

/// The top of the front copper and the bottom of the back copper.
fn faces(scene: &Scene3d) -> (f64, f64) {
    let z = |l| scene.nodes().get(&NodeKey::Layer(l)).map(|n| n.z);
    let body = scene.nodes()[&NodeKey::Body(0)].z;
    let front = z(LayerId::F_CU).map_or(body.1, |z| z.1);
    let back = z(LayerId::B_CU).map_or(body.0, |z| z.0);
    (front as f64 / 1e6, back as f64 / 1e6)
}

// req: REQ_LIB_118
#[test]
fn req_lib_118_extruded_polygon_cylinder_and_sphere_bodies() {
    let dir = TempDir::new("accept");
    let (mut engine, path) = open_board(&dir);
    // A pad-less board has no copper nodes: draw a track on each face so that they are known.
    for layer in ["F.Cu", "B.Cu"] {
        let props = format!("Start=50mm 30mm End=55mm 30mm Width=0.25mm Layer={layer}");
        run(&mut engine, "object.add", text(&[("kind", "track"), ("props", &props)]));
    }
    add_three(&mut engine, "U1");
    add_three(&mut engine, "U2");

    let made = bodies(&engine, "U1");
    assert_eq!(made.len(), 3);
    assert!(matches!(&made[0].shape, PrimitiveShape::Extrusion { points, height: 2_000_000 } if points.len() == 6));
    assert_eq!((made[0].standoff, made[0].colour, made[0].opacity), (500_000, [255, 128, 0], 500));
    assert_eq!(made[1].shape, PrimitiveShape::Cylinder { centre: Point::mm(5.0, 2.0), radius: 1_500_000, height: 3_000_000 });
    assert_eq!(made[2].shape, PrimitiveShape::Sphere { centre: Point::mm(-3.0, 0.0), radius: 1_000_000 });

    // The meshes are in the footprint's 3D frame: y is the footprint's y negated.
    let meshes: Vec<Mesh> = made.iter().map(mesh).collect();
    for m in &meshes {
        assert_watertight(m);
    }
    assert!((volume(&meshes[0]) - 12.0).abs() < 1e-9, "{}", volume(&meshes[0]));
    assert_box(extent(&meshes[0]), [0.0, -3.0, 0.5], [4.0, 0.0, 2.5]);
    let cylinder = PI * 1.5 * 1.5 * 3.0;
    assert!((volume(&meshes[1]) / cylinder - 1.0).abs() < 0.005, "{}", volume(&meshes[1]));
    assert_box(extent(&meshes[1]), [3.5, -3.5, 0.2], [6.5, -0.5, 3.2]);
    let sphere = 4.0 / 3.0 * PI;
    assert!((volume(&meshes[2]) / sphere - 1.0).abs() < 0.01, "{}", volume(&meshes[2]));
    assert_box(extent(&meshes[2]), [-4.0, -1.0, 0.1], [-2.0, 1.0, 2.1]);
    let material = meshes[0].materials[0];
    assert_eq!((material.diffuse, material.transparency), ([1.0, 128.0 / 255.0, 0.0], 0.5));

    // Shown in the scene, on the face the footprint is on.
    let scene = Scene3d::build(&engine.snapshot().unwrap());
    let (front, back) = faces(&scene);
    assert_box(node_box(&scene, NodeKey::Primitive(0, 0)), [10.0, -23.0, front + 0.5], [14.0, -20.0, front + 2.5]);
    assert_box(node_box(&scene, NodeKey::Primitive(0, 1)), [13.5, -23.5, front + 0.2], [16.5, -20.5, front + 3.2]);
    assert_box(node_box(&scene, NodeKey::Primitive(0, 2)), [6.0, -21.0, front + 0.1], [8.0, -19.0, front + 2.1]);
    // On the back, turned over (y mirrored) and then turned a quarter with the footprint.
    assert_box(node_box(&scene, NodeKey::Primitive(1, 0)), [27.0, -20.0, back - 2.5], [30.0, -16.0, back - 0.5]);

    // Round trip through the board file.
    run(&mut engine, "board.save", Params::new());
    let reopened = open(&path);
    assert_eq!(bodies(&reopened, "U1"), made);
    assert_eq!(bodies(&reopened, "U2"), bodies(&engine, "U2"));

    // Round trip through the footprint file.
    let library = PrettyLibrary::open(dir.0.join("Bodies.pretty"));
    std::fs::create_dir_all(library.dir()).unwrap();
    let footprint = engine.board().unwrap().footprint("U1").unwrap().clone();
    library.save("P", &footprint).unwrap();
    let file = library.dir().join("P.kicad_mod");
    let written = std::fs::read(&file).unwrap();
    let loaded = library.load("P").unwrap();
    assert_eq!(of_footprint(&loaded), made);
    assert_eq!(of_footprint(&loaded).iter().map(mesh).collect::<Vec<_>>(), meshes);
    assert!(loaded.user_fields().next().is_none(), "the bodies are not a user field");
    library.save("P", &loaded).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), written);
}

#[test]
fn primitive_body_commands_refuse_bad_input_and_change_nothing() {
    let dir = TempDir::new("refuse");
    let (mut engine, _) = open_board(&dir);
    let extrusion = |points: &str, height: &str| text(&[("ref", "U1"), ("points", points), ("height", height)]);
    let square = "0,0 1,0 1,1 0,1";
    let refused: [(&str, Params); 10] = [
        ("body.add_extrusion", extrusion("0,0 1,0", "1")),
        ("body.add_extrusion", extrusion("0,0 2,2 2,0 0,2", "1")),
        ("body.add_extrusion", extrusion("0,0 1,0 2,0", "1")),
        ("body.add_extrusion", extrusion("0,0 1,0 one,1", "1")),
        ("body.add_extrusion", extrusion(square, "0")),
        ("body.add_extrusion", extrusion(square, "1").text("colour", "red")),
        ("body.add_extrusion", extrusion(square, "1").text("opacity", "2")),
        ("body.add_extrusion", text(&[("ref", "U9"), ("points", square), ("height", "1")])),
        ("body.add_cylinder", text(&[("ref", "U1"), ("radius", "-1"), ("height", "1")])),
        ("body.add_sphere", text(&[("ref", "U1"), ("radius", "0")])),
    ];
    let before = engine.snapshot().unwrap().rev;
    for (command, params) in refused {
        let reply = invoke(&mut engine, command, params.clone());
        assert!(reply.is_error, "{command} {params:?}: {}", reply.text);
    }
    assert_eq!(engine.snapshot().unwrap().rev, before);
    assert!(bodies(&engine, "U1").is_empty());
}

#[test]
fn primitive_bodies_follow_undo_in_the_scene() {
    let dir = TempDir::new("undo");
    let (mut engine, _) = open_board(&dir);
    let changes = engine.s_mut().unwrap().subscribe();
    let mut scene = Scene3d::build(&engine.snapshot().unwrap());
    let drain = |scene: &mut Scene3d, engine: &Engine| {
        while let Ok(c) = changes.try_recv() {
            scene.update(&engine.snapshot().unwrap(), &c);
        }
    };
    let count = |scene: &Scene3d| scene.nodes().keys().filter(|k| matches!(k, NodeKey::Primitive(..))).count();

    // A closed polygon may repeat its first point, and may have points along a straight edge.
    let points = "0,0 1,0 2,0 2,1 1,1 1,2 0,2 0,1 0,0";
    run(&mut engine, "body.add_extrusion", text(&[("ref", "U1"), ("points", points), ("height", "1")]));
    drain(&mut scene, &engine);
    assert_eq!(count(&scene), 1);
    let m = mesh(&bodies(&engine, "U1")[0]);
    assert_watertight(&m);
    assert!((volume(&m) - 3.0).abs() < 1e-9);

    run(&mut engine, "edit.undo", Params::new());
    drain(&mut scene, &engine);
    assert_eq!(count(&scene), 0);
    assert!(bodies(&engine, "U1").is_empty());
}

#[test]
fn primitive_bodies_are_footprint_data_not_text_or_a_user_field() {
    let dir = TempDir::new("data");
    let (mut engine, _) = open_board(&dir);
    let library = PrettyLibrary::open(dir.0.join("Parts.pretty"));
    std::fs::create_dir_all(library.dir()).unwrap();
    let u1 = |engine: &Engine| engine.board().unwrap().footprint("U1").unwrap().clone();
    let plain = u1(&engine);
    let findings = |engine: &Engine| check_integrity(engine.board().unwrap());
    let found = findings(&engine);
    run(&mut engine, "body.add_sphere", text(&[("ref", "U1"), ("radius", "1")]));
    run(&mut engine, "body.add_sphere", text(&[("ref", "U2"), ("radius", "1")]));
    let own = bodies(&engine, "U1");

    // The board defines no Fab layer: the hidden field that holds the bodies is not an item on one.
    assert_eq!(findings(&engine), found);

    // Not a user field, nor one that outputs list.
    let resolved = ticad_model::variant::resolve_footprint(&u1(&engine), None);
    assert_eq!(resolved.fields.keys().collect::<Vec<_>>(), ["Reference"]);
    assert!(u1(&engine).user_fields().next().is_none());

    // Neither searched nor replaced as text.
    run(&mut engine, "find.text", text(&[("pattern", "sphere")]));
    let _ = invoke(&mut engine, "find.replace_all", text(&[("text", "cube")]));
    assert_eq!(bodies(&engine, "U1"), own);

    // A library item without bodies leaves the instance's; one with bodies gives its own.
    let path = library.dir().display().to_string();
    run(&mut engine, "lib.table_add", text(&[("nickname", "Parts"), ("path", &path)]));
    library.save("P", &plain).unwrap();
    run(&mut engine, "footprint.update", Params::new());
    assert_eq!(bodies(&engine, "U1"), own);

    run(&mut engine, "body.add_cylinder", text(&[("ref", "U2"), ("radius", "1"), ("height", "2")]));
    let mut item = plain.clone();
    let cylinder = bodies(&engine, "U2").remove(1);
    ticad_model::body3d::add(&mut item, &cylinder).unwrap();
    library.save("P", &item).unwrap();
    run(&mut engine, "footprint.update", text(&[("scope", "reference"), ("match", "U1")]));
    assert_eq!(bodies(&engine, "U1"), vec![cylinder]);
}
