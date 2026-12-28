//! The 3D scene built from a snapshot (T4.007, ARCH_3D_001).

use std::sync::mpsc::Receiver;
use std::sync::Arc;

use ticad_3d::{Mesh, Node, NodeKey, Scene3d};
use ticad_core::*;
use ticad_model::*;

/// Two disjoint outlines, the first with a cut-out; on the first a footprint with an SMD pad and
/// a through-hole pad, a track, a via, silkscreen and a filled zone on the back.
const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (34 "B.Paste" user) (35 "F.Paste" user) (36 "B.SilkS" user) (37 "F.SilkS" user) (38 "B.Mask" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 -3) (layer "F.SilkS") (uuid "ref-1"))
    (property "Value" "10k" (at 0 3) (layer "F.Fab"))
    (fp_line (start -1 -2) (end 1 -2) (layer "F.SilkS") (width 0.12) (uuid "fpg-1"))
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "N1") (uuid "pad-1"))
    (pad "2" thru_hole circle (at 2 0) (size 2 2) (drill 1) (layers "*.Cu" "*.Mask") (net 1 "N1") (uuid "pad-2")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge-a"))
  (gr_circle (center 24 10) (end 26 10) (layer "Edge.Cuts") (width 0.1) (uuid "edge-hole"))
  (gr_rect (start 40 0) (end 50 10) (layer "Edge.Cuts") (width 0.1) (uuid "edge-b"))
  (gr_line (start 3 16) (end 12 16) (layer "B.SilkS") (width 0.15) (uuid "silk-b"))
  (segment (start 8 10) (end 5 14) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-1"))
  (via (at 5 14) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (zone (net 1) (net_name "N1") (layer "B.Cu") (uuid "zone-1") (hatch edge 0.5)
    (connect_pads (clearance 0.2)) (min_thickness 0.25)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 1 1) (xy 20 1) (xy 20 19) (xy 1 19)))
    (filled_polygon (layer "B.Cu") (pts (xy 1 1) (xy 20 1) (xy 20 19) (xy 1 19)))))
"#;

fn session() -> Session {
    open(PCB)
}

fn open(pcb: &str) -> Session {
    let dir = std::env::temp_dir().join(format!("ticad-3d-{}-{}", std::process::id(), new_uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.kicad_pcb");
    std::fs::write(&path, pcb).unwrap();
    let session = Session::open(&path).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    session
}

fn layer(l: LayerId) -> NodeKey {
    NodeKey::Layer(l)
}

/// The volume a mesh encloses, mm^3: positive when its triangles face outwards.
fn volume(mesh: &Mesh) -> f64 {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize].map(f64::from));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
        })
        .sum()
}

/// The area of a node's prisms, mm^2.
fn area(node: &Node) -> f64 {
    node.parts.values().map(|m| volume(m)).sum::<f64>() / ((node.z.1 - node.z.0) as f64 / 1e6)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn scene_build_has_one_node_per_layer_and_body() {
    let scene = Scene3d::build(&session().snapshot());
    let keys: Vec<NodeKey> = scene.nodes().keys().copied().collect();
    let mut expected = vec![NodeKey::Body(0), NodeKey::Body(1)];
    expected.extend(
        [LayerId::F_CU, LayerId::F_MASK, LayerId::B_CU, LayerId::B_MASK, LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_PASTE].map(layer),
    );
    expected.sort();
    assert_eq!(keys, expected);

    let node = |k| &scene.nodes()[&k];
    let pi = std::f64::consts::PI;
    // 30 x 20 less the 4 mm cut-out, the pad's 1 mm drill and the via's 0.4 mm drill. The outline
    // chainer approximates the circle, hence the tolerance.
    let (first, second) = (node(NodeKey::Body(0)), node(NodeKey::Body(1)));
    let drills = pi * (0.5 * 0.5 + 0.2 * 0.2);
    assert!((area(first) - (600.0 - 4.0 * pi - drills)).abs() < 0.5, "{}", area(first));
    assert!(close(area(second), 100.0), "{}", area(second));
    for uuid in ["edge-a", "edge-hole", "pad-2", "via-1"] {
        assert!(first.sources.contains(uuid), "{uuid}");
    }
    assert_eq!(second.sources.iter().collect::<Vec<_>>(), ["edge-b"]);

    // Objects keep their uuids, and drill holes are cut out of them.
    let front = node(layer(LayerId::F_CU));
    assert_eq!(front.parts.keys().collect::<Vec<_>>(), ["pad-1", "pad-2", "trk-1", "via-1"]);
    let annulus = volume(&front.parts["pad-2"]) / ((front.z.1 - front.z.0) as f64 / 1e6);
    assert!(close(annulus, pi * (1.0 - 0.25)), "{annulus}");
    assert!(node(layer(LayerId::B_CU)).parts.contains_key("zone-1"));
    assert!(node(layer(LayerId::F_SILKS)).parts.contains_key("fpg-1"));
    assert!(node(layer(LayerId::B_SILKS)).parts.contains_key("silk-b"));
    assert_eq!(node(layer(LayerId::F_PASTE)).parts.keys().collect::<Vec<_>>(), ["pad-1"]);

    // The mask is the board face with the pads opened.
    let mask = node(layer(LayerId::F_MASK));
    assert_eq!(mask.sources.iter().collect::<Vec<_>>(), ["pad-1", "pad-2"]);
    let bare = area(first) + area(second);
    // The via drill, the SMD opening, and the pad opening (which holds its own drill).
    let expected = bare - 1.5 * 1.5 - pi + pi * 0.25;
    assert!(close(area(mask), expected), "{} {expected}", area(mask));
}

/// A hole half over the edge, and a footprint whose two holes lie either side of a cut-out. Its
/// pads carry no uuid, so both holes are keyed by the footprint's.
const EDGE_HOLES: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "Lib:Holes" (layer "F.Cu") (uuid "fp-holes") (at 15 10)
    (pad "" np_thru_hole circle (at -10 0) (size 2 2) (drill 2) (layers "*.Cu"))
    (pad "" np_thru_hole circle (at 10 0) (size 2 2) (drill 2) (layers "*.Cu")))
  (footprint "Lib:Castellation" (layer "F.Cu") (uuid "fp-edge") (at 0 5)
    (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (uuid "castellation")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge"))
  (gr_rect (start 10 5) (end 20 15) (layer "Edge.Cuts") (width 0.1) (uuid "cut-out")))
"#;

#[test]
fn scene_body_is_drilled_where_a_hole_is_centred_off_it() {
    let scene = Scene3d::build(&open(EDGE_HOLES).snapshot());
    let body = &scene.nodes()[&NodeKey::Body(0)];
    let pi = std::f64::consts::PI;
    let expected = 600.0 - 100.0 - 2.0 * pi - pi * 0.25 / 2.0;
    assert!(close(area(body), expected), "{} {expected}", area(body));
    for uuid in ["fp-holes", "castellation"] {
        assert!(body.sources.contains(uuid), "{uuid}");
    }
}

#[test]
fn scene_layer_heights_follow_stack() {
    let mut session = session();
    let check = |scene: &Scene3d, board: &Board| {
        let t = |name: &str| board.stack.layer(name).unwrap().thickness();
        let z = |k| scene.nodes()[&k].z;
        let total = board.thickness();
        let (mask, copper) = (t("B.Mask"), t("B.Cu"));
        assert_eq!(z(layer(LayerId::B_MASK)), (0, mask));
        assert_eq!(z(layer(LayerId::B_CU)), (mask, mask + copper));
        assert_eq!(z(NodeKey::Body(0)), (mask + copper, total - t("F.Mask") - t("F.Cu")));
        assert_eq!(z(layer(LayerId::F_CU)), (total - t("F.Mask") - t("F.Cu"), total - t("F.Mask")));
        assert_eq!(z(layer(LayerId::F_MASK)), (total - t("F.Mask"), total));
        assert_eq!(z(layer(LayerId::F_SILKS)), (total, total + ticad_3d::scene::SILK_THICKNESS));
        assert_eq!(z(layer(LayerId::B_SILKS)), (-ticad_3d::scene::SILK_THICKNESS, 0));
        let front = total - t("F.Mask");
        assert_eq!(z(layer(LayerId::F_PASTE)), (front, front + ticad_3d::scene::PASTE_THICKNESS));
        // The meshes are at those heights.
        for node in scene.nodes().values() {
            for p in node.parts.values().flat_map(|m| &m.positions) {
                assert!(p[2] == (node.z.0 as f64 / 1e6) as f32 || p[2] == (node.z.1 as f64 / 1e6) as f32);
            }
        }
    };
    let mut scene = Scene3d::build(&session.snapshot());
    check(&scene, &session.board);

    // A thicker core moves everything above it.
    let rx = session.subscribe();
    let mut stack = session.board.stack.clone();
    assert!(stack.set_total_thickness(2_400_000));
    stack.layer_mut("B.Cu").unwrap().slab.thickness = 70_000;
    session.apply(vec![Op::SetBoardPart(ops::BoardPart::Stack(Box::new(stack)))]).unwrap();
    scene.update(&session.snapshot(), &rx.recv().unwrap());
    check(&scene, &session.board);
}

/// A repeatable pseudo-random sequence (xorshift).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn point(&mut self) -> Point {
        Point::mm(2.0 + self.below(24) as f64, 2.0 + self.below(16) as f64)
    }
}

/// One random edit of the board.
fn random_commit(session: &mut Session, rng: &mut Rng, n: usize) {
    let uuid = format!("new-{n}");
    let pick = |rng: &mut Rng, list: Vec<String>| (!list.is_empty()).then(|| list[rng.below(list.len() as u64) as usize].clone());
    let ops = match rng.below(10) {
        0 => vec![Op::AddTrack(Track {
            geom: TrackGeom::Segment { a: rng.point(), b: rng.point() },
            width: 250_000,
            layer: if rng.below(2) == 0 { LayerId::F_CU } else { LayerId::B_CU },
            net: NetId(1),
            locked: false,
            uuid,
        })],
        1 => vec![Op::AddVia(Via {
            pos: rng.point(),
            size: 900_000,
            drill: 500_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId(1),
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid,
            drill_info: Default::default(),
        })],
        2 => match pick(rng, session.board.tracks.iter().map(|t| t.uuid.clone()).collect()) {
            Some(uuid) => vec![Op::RemoveTrack { uuid }],
            None => return,
        },
        3 => match pick(rng, session.board.vias.iter().map(|v| v.uuid.clone()).collect()) {
            Some(uuid) => vec![Op::RemoveVia { uuid }],
            None => return,
        },
        4 => vec![Op::PlaceFootprint { reference: "R1".into(), pos: rng.point(), angle: 90.0 * rng.below(4) as f64 }],
        5 => vec![Op::FlipFootprint { reference: "R1".into(), axis: ops::FlipAxis::LeftRight }],
        6 => {
            let layers = [LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_MASK, LayerId::F_CU];
            vec![Op::Add(Item::Graphic(Graphic {
                geom: GraphicGeom::Simple(Shape::Segment { a: rng.point(), b: rng.point() }),
                layer: layers[rng.below(4) as usize],
                width: 500_000,
                filled: false,
                net: NetId::NONE,
                uuid,
            }))]
        }
        7 => {
            // Move or resize the cut-out.
            let mut g = session.board.graphics.iter().find(|g| g.uuid == "edge-hole").unwrap().clone();
            let center = Point::mm(22.0 + rng.below(5) as f64, 8.0 + rng.below(5) as f64);
            g.geom = GraphicGeom::Simple(Shape::Circle { center, radius: 1_000_000 + 500_000 * rng.below(3) as i64 });
            vec![Op::Replace(Item::Graphic(g))]
        }
        8 => {
            let (x, y) = (1.0, 1.0 + rng.below(5) as f64);
            let fill = vec![Point::mm(x, y), Point::mm(20.0, y), Point::mm(20.0, 19.0), Point::mm(x, 19.0)];
            vec![Op::SetZoneFills { uuid: "zone-1".into(), fills: Arc::new(vec![(LayerId::B_CU, fill)]) }]
        }
        _ => {
            session.undo();
            return;
        }
    };
    session.apply(ops).unwrap();
}

fn drain(scene: &mut Scene3d, session: &Session, rx: &Receiver<Arc<ChangeSet>>) {
    while let Ok(changes) = rx.try_recv() {
        scene.update(&session.snapshot(), &changes);
    }
}

#[test]
fn scene_update_equals_rebuild() {
    for seed in [1, 0x9e37_79b9, 12_345] {
        let mut session = session();
        let rx = session.subscribe();
        let mut scene = Scene3d::build(&session.snapshot());
        let mut rng = Rng(seed);
        for n in 0..40 {
            random_commit(&mut session, &mut rng, n);
            drain(&mut scene, &session, &rx);
            assert!(scene == Scene3d::build(&session.snapshot()), "seed {seed}, commit {n}");
        }
        // Several commits taken in one go, past a gap in the revisions.
        for n in 40..46 {
            random_commit(&mut session, &mut rng, n);
        }
        drain(&mut scene, &session, &rx);
        assert!(scene == Scene3d::build(&session.snapshot()), "seed {seed}, after a gap");
    }
}

#[test]
fn scene_update_keeps_the_meshes_it_need_not_rebuild() {
    let mut session = session();
    let rx = session.subscribe();
    let mut scene = Scene3d::build(&session.snapshot());
    let mesh = |s: &Scene3d, k, uuid: &str| s.nodes()[&k].parts[uuid].clone();
    let front = layer(LayerId::F_CU);
    let (pad, trk) = (mesh(&scene, front, "pad-1"), mesh(&scene, front, "trk-1"));
    let body = mesh(&scene, NodeKey::Body(0), "");

    let mut track = session.board.tracks.iter().next().unwrap().clone();
    track.width = 400_000;
    session.apply(vec![Op::Replace(Item::Track(track))]).unwrap();
    let scene_of = scene.spawn_update(session.snapshot(), rx.recv().unwrap());
    scene = scene_of.wait().unwrap();

    // The same allocation means the part was not extruded again.
    assert!(Arc::ptr_eq(&pad, &mesh(&scene, front, "pad-1")));
    assert!(Arc::ptr_eq(&body, &mesh(&scene, NodeKey::Body(0), "")));
    assert!(!Arc::ptr_eq(&trk, &mesh(&scene, front, "trk-1")));
}

#[test]
fn scene_build_is_deterministic() {
    let snapshot = session().snapshot();
    let on = |threads| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| Scene3d::build(&snapshot))
    };
    let one = on(1);
    assert!(one == on(8));
    assert!(one == Scene3d::spawn_build(snapshot.clone()).wait().unwrap());
}
