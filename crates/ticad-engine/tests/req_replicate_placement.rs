//! Acceptance tests for multi-channel placement replication (T3.081, REQ_BRD_167).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::reuse::replicate::{replicate_placement, Replication, ReplicationRequest, ReplicationSource};
use ticad_engine::reuse::PartialMapping;
use ticad_engine::Engine;
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_req_replicate_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One two-pad part of a synthetic board.
struct P {
    reference: &'static str,
    lib: &'static str,
    /// The sheet instance, "" for a flat board.
    sheet: &'static str,
    /// The symbol within the sheet.
    symbol: &'static str,
    at: (f64, f64),
    angle: f64,
    back: bool,
    locked: bool,
    /// Position of the reference text in the footprint's frame.
    text: (f64, f64),
    nets: [&'static str; 2],
}

fn part(reference: &'static str, lib: &'static str, sheet: &'static str, at: (f64, f64)) -> P {
    P { reference, lib, sheet, symbol: lib, at, angle: 0.0, back: false, locked: false, text: (0.0, -2.0), nets: ["", ""] }
}

fn pcb(parts: &[P]) -> String {
    let mut nets: Vec<&str> = Vec::new();
    let mut body = String::new();
    for (i, p) in parts.iter().enumerate() {
        let (cu, silk) = if p.back { ("B.Cu", "B.SilkS") } else { ("F.Cu", "F.SilkS") };
        let mirror = if p.back { "(justify mirror)" } else { "" };
        let locked = if p.locked { "(locked yes)" } else { "" };
        body += &format!(
            "(footprint \"l:{}\" {locked} (layer \"{cu}\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {} {} {})\n\
             (property \"Reference\" \"{}\" (at {} {} {}) (layer \"{silk}\") (effects (font (size 1 1) (thickness 0.15)) {mirror}))\n\
             (property \"Value\" \"v\" (at 0 2 {}) (layer \"{silk}\") (hide yes) (effects (font (size 1 1) (thickness 0.15)) {mirror}))\n",
            p.lib, p.at.0, p.at.1, p.angle, p.reference, p.text.0, p.text.1, p.angle, p.angle
        );
        if !p.sheet.is_empty() {
            body += &format!("(path \"/sheet-{}/sym-{}\") (sheetname \"/{}/\")\n", p.sheet, p.symbol, p.sheet);
        }
        for (n, net) in p.nets.iter().enumerate() {
            let id = if net.is_empty() {
                0
            } else {
                match nets.iter().position(|x| x == net) {
                    Some(at) => at + 1,
                    None => {
                        nets.push(net);
                        nets.len()
                    }
                }
            };
            let x = if n == 0 { -0.8 } else { 0.8 };
            body += &format!(
                "(pad \"{}\" smd rect (at {x} 0 {}) (size 0.8 0.9) (layers \"{cu}\") (net {id} \"{net}\"))\n",
                n + 1,
                p.angle
            );
        }
        body += ")\n";
    }
    let decl: String = nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")\n", i + 1)).collect();
    format!(
        "(kicad_pcb (version 20241229) (generator \"ticad\")\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user) (37 \"F.SilkS\" user))\n\
         (net 0 \"\")\n{decl}{body})\n"
    )
}

fn open(tag: &str, parts: &[P]) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, pcb(parts)).expect("write board");
    let mut e = Engine::new();
    e.open(&path).expect("open board");
    (dir, e)
}

fn run(e: &Engine, source: ReplicationSource, anchor: &str, targets: Option<&str>, map: &str) -> Replication {
    let snapshot = e.snapshot().expect("snapshot");
    let request = ReplicationRequest { source, anchor, targets, map };
    replicate_placement(&snapshot, &request).expect("replicate")
}

fn text_of(e: &Engine) -> String {
    e.s().expect("session").to_kicad_string()
}

fn fp<'a>(b: &'a Board, reference: &str) -> &'a Footprint {
    b.footprint(reference).unwrap_or_else(|| panic!("no {reference}"))
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    !(1e-6..=360.0 - 1e-6).contains(&d)
}

fn assert_pose(b: &Board, reference: &str, x: f64, y: f64, angle: f64, layer: LayerId) {
    let f = fp(b, reference);
    assert_eq!(f.pos, Point::new(mm_f64(x), mm_f64(y)), "{reference} position");
    assert!(same_angle(f.angle, angle), "{reference} angle {} want {angle}", f.angle);
    assert_eq!(f.layer, layer, "{reference} side");
}

/// Where the reference text of `reference` is, relative to its footprint's origin, on the board.
fn text_offset(b: &Board, reference: &str) -> Point {
    let f = fp(b, reference);
    f.field("Reference").expect("reference field").position.rotated(f.angle)
}

/// Sheet A is the reference channel; B is turned 90 degrees, C is on the other side and D has a
/// locked part.
fn channels() -> Vec<P> {
    vec![
        part("U1", "U", "A", (20.0, 20.0)),
        P { angle: 90.0, text: (0.0, -3.0), ..part("R1", "R", "A", (25.0, 20.0)) },
        P { back: true, ..part("C1", "C", "A", (20.0, 24.0)) },
        P { angle: 90.0, ..part("U11", "U", "B", (60.0, 50.0)) },
        part("R11", "R", "B", (80.0, 80.0)),
        part("C11", "C", "B", (81.0, 82.0)),
        P { back: true, ..part("U21", "U", "C", (100.0, 20.0)) },
        part("R21", "R", "C", (110.0, 80.0)),
        P { back: true, ..part("C21", "C", "C", (112.0, 81.0)) },
        part("U31", "U", "D", (60.0, 90.0)),
        P { locked: true, ..part("R31", "R", "D", (90.0, 90.0)) },
        part("C31", "C", "D", (95.0, 95.0)),
    ]
}

// req: REQ_BRD_167
#[test]
fn req_brd_167_channels_copy_reference_placement_about_anchor() {
    let (dir, mut e) = open("anchor", &channels());
    let before = text_of(&e);
    let done = run(&e, ReplicationSource::Sheet("/A/"), "U1", None, "");
    assert!(done.partial.is_empty(), "{}", done.text);
    assert_eq!(done.locked, ["R31"], "{}", done.text);
    assert!(done.text.contains("R31"), "{}", done.text);
    e.apply(done.ops).expect("apply");
    let after = text_of(&e);

    let check = |b: &Board| {
        // The reference channel is not touched.
        assert_pose(b, "U1", 20.0, 20.0, 0.0, LayerId::F_CU);
        assert_pose(b, "R1", 25.0, 20.0, 90.0, LayerId::F_CU);
        assert_pose(b, "C1", 20.0, 24.0, 0.0, LayerId::B_CU);
        // B: the anchor stays where it is, turned; the rest turns with it.
        assert_pose(b, "U11", 60.0, 50.0, 90.0, LayerId::F_CU);
        assert_pose(b, "R11", 60.0, 45.0, 180.0, LayerId::F_CU);
        assert_pose(b, "C11", 64.0, 50.0, 90.0, LayerId::B_CU);
        // C: the anchor is on the back, so the copy is mirrored and every side changes.
        assert_pose(b, "U21", 100.0, 20.0, 0.0, LayerId::B_CU);
        assert_pose(b, "R21", 105.0, 20.0, -90.0, LayerId::B_CU);
        assert_pose(b, "C21", 100.0, 16.0, 0.0, LayerId::F_CU);
        // D: the locked part is left; the other is placed.
        assert_pose(b, "R31", 90.0, 90.0, 0.0, LayerId::F_CU);
        assert_pose(b, "C31", 60.0, 94.0, 0.0, LayerId::B_CU);
        // Pads follow their footprint and change side with it.
        let r21 = fp(b, "R21");
        assert!(r21.pads.iter().all(|p| p.layers.contains(LayerId::B_CU) && p.pos.x == r21.pos.x));

        // The reference text takes the source's place about its component.
        let source = text_offset(b, "R1");
        assert_eq!(source, Point::new(mm_f64(-3.0), 0));
        assert_eq!(text_offset(b, "R11"), source.rotated(90.0));
        assert_eq!(text_offset(b, "R21"), Point::new(source.x, -source.y));
        let layer = |r: &str| fp(b, r).field("Reference").expect("field").layer;
        assert_eq!(layer("R11"), layer("R1"));
        assert_ne!(layer("R21"), layer("R1"));
        assert_eq!(layer("C11"), layer("C1"));
        // And the drawn text is where the field says.
        for reference in ["R11", "R21"] {
            let f = fp(b, reference);
            let at = f.pos + text_offset(b, reference);
            assert!(
                f.graphics.iter().any(|g| matches!(
                    &g.geom,
                    ticad_model::board::GraphicGeom::Text { item, .. } if item.text == reference && item.at == at
                )),
                "{reference} text is not drawn at {at:?}"
            );
        }
    };
    check(e.board().expect("board"));

    // What is saved reads back the same.
    let path = dir.0.join("saved.kicad_pcb");
    std::fs::write(&path, &after).expect("write");
    check(&ticad_model::read::load(Path::new(&path)).expect("reload").0);

    // One undo step.
    e.undo().expect("undo");
    assert_eq!(text_of(&e), before);

    // Replicating again changes nothing.
    e.redo().expect("redo");
    let again = run(&e, ReplicationSource::Sheet("A"), "U1", None, "");
    assert!(again.ops.is_empty(), "{:?}", again.ops);
}

/// The multichannel corpus board, copied with its project files.
fn mixer(tag: &str) -> (TempDir, Engine) {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel");
    let dir = TempDir::new(tag);
    for name in ["multichannel_mixer.kicad_pcb", "multichannel_mixer.kicad_pro"] {
        let to = dir.0.join(name);
        std::fs::write(&to, std::fs::read(source.join(name)).expect("corpus file")).expect("copy");
    }
    let mut e = Engine::new();
    e.open(&dir.0.join("multichannel_mixer.kicad_pcb")).expect("open");
    (dir, e)
}

type Pose = (Point, f64, LayerId, Point);

/// Per sheet, the pose of each component by its symbol, with its reference text position.
fn poses(b: &Board) -> BTreeMap<String, BTreeMap<String, (String, Pose)>> {
    let mut out: BTreeMap<String, BTreeMap<String, (String, Pose)>> = BTreeMap::new();
    for f in b.footprints.iter() {
        let symbol = f.symbol_path.rsplit('/').next().unwrap_or("").to_owned();
        let text = f.field("Reference").expect("reference field").position;
        out.entry(f.sheet_path.clone())
            .or_default()
            .insert(symbol, (f.reference.clone(), (f.pos, f.angle, f.layer, text)));
    }
    out
}

// req: REQ_BRD_167
#[test]
fn req_brd_167_matching_by_hierarchy_on_multichannel_board() {
    let (_dir, mut e) = mixer("mixer");
    let original = poses(e.board().expect("board"));

    // Scatter the other channels, all but their anchors (the instances of IC2), and turn the
    // anchor of channel 4 half way round.
    let b = e.board().expect("board");
    let anchor_symbol = fp(b, "IC2").symbol_path.rsplit('/').next().expect("symbol").to_owned();
    let mut ops = Vec::new();
    for sheet in ["/CH2/", "/CH3/", "/CH4/"] {
        for (i, (symbol, (reference, (pos, angle, ..)))) in original[sheet].iter().enumerate() {
            if *symbol == anchor_symbol {
                if sheet == "/CH4/" {
                    ops.push(Op::PlaceFootprint { reference: reference.clone(), pos: *pos, angle: angle + 180.0 });
                }
                continue;
            }
            if i % 3 == 0 {
                ops.push(Op::FlipFootprint {
                    reference: reference.clone(),
                    axis: ticad_core::ops::FlipAxis::TopBottom,
                });
            }
            let to = *pos + Point::new(mm_f64(7.0 + i as f64), mm_f64(-13.0));
            ops.push(Op::PlaceFootprint { reference: reference.clone(), pos: to, angle: angle + 90.0 });
        }
    }
    e.apply(ops).expect("scatter");
    let scattered = text_of(&e);

    let done = run(&e, ReplicationSource::Sheet("CH1"), "IC2", None, "");
    assert!(done.partial.is_empty(), "{}", done.text);
    assert!(done.locked.is_empty(), "{}", done.text);
    assert_eq!(done.channels, 3, "{}", done.text);
    e.apply(done.ops).expect("replicate");

    let now = poses(e.board().expect("board"));
    assert_eq!(now["/CH1/"], original["/CH1/"], "the reference channel is not touched");
    for sheet in ["/CH2/", "/CH3/"] {
        for (symbol, (reference, want)) in &original[sheet] {
            let (_, got) = &now[sheet][symbol];
            assert_eq!(got.0, want.0, "{reference} position");
            assert!(same_angle(got.1, want.1), "{reference} angle {} want {}", got.1, want.1);
            assert_eq!(got.2, want.2, "{reference} side");
        }
    }
    let about = original["/CH4/"][&anchor_symbol].1 .0;
    for (symbol, (reference, want)) in &original["/CH4/"] {
        let (_, got) = &now["/CH4/"][symbol];
        assert_eq!(got.0, about + (want.0 - about).rotated(180.0), "{reference} position");
        assert!(same_angle(got.1, want.1 + 180.0), "{reference} angle {}", got.1);
        assert_eq!(got.2, want.2, "{reference} side");
    }
    for sheet in ["/CH2/", "/CH3/", "/CH4/"] {
        for (symbol, (reference, got)) in &now[sheet] {
            assert_eq!(got.3, original["/CH1/"][symbol].1 .3, "{reference} text");
        }
    }

    e.undo().expect("undo");
    assert_eq!(text_of(&e), scattered);

    // A selection of the reference channel finds the same instances by hierarchy.
    let uuids: Vec<String> = e
        .board()
        .expect("board")
        .footprints
        .iter()
        .filter(|f| f.sheet_path == "/CH1/")
        .map(|f| f.uuid.clone())
        .collect();
    let by_selection = run(&e, ReplicationSource::Items(&uuids), "IC2", None, "");
    let by_sheet = run(&e, ReplicationSource::Sheet("/CH1/"), "IC2", None, "");
    assert_eq!(by_selection.channels, 3);
    assert_eq!(by_selection.ops, by_sheet.ops);
}

/// A flat board: two resistors in parallel cannot be told apart by connectivity.
fn parallel() -> Vec<P> {
    let on = |reference, lib, at, a, b| P { nets: [a, b], ..part(reference, lib, "", at) };
    vec![
        on("U1", "U", (20.0, 20.0), "A1", "B1"),
        on("R1", "R", (25.0, 20.0), "A1", "B1"),
        on("R2", "R", (25.0, 24.0), "A1", "B1"),
        on("U11", "U", (60.0, 20.0), "A2", "B2"),
        on("R11", "R", (80.0, 70.0), "A2", "B2"),
        on("R12", "R", (85.0, 70.0), "A2", "B2"),
        on("U21", "U", (60.0, 50.0), "A3", "B3"),
        on("R21", "R", (90.0, 70.0), "A3", "B3"),
        on("R22", "R", (95.0, 70.0), "A3", "B3"),
    ]
}

// req: REQ_BRD_167
#[test]
fn req_brd_167_unmatched_channel_returns_partial_mapping() {
    let (_dir, mut e) = open("partial", &parallel());
    let before = text_of(&e);
    let uuids: Vec<String> =
        ["U1", "R1", "R2"].iter().map(|r| fp(e.board().expect("board"), r).uuid.clone()).collect();
    let targets = Some("U11,R11,R12;U21,R21,R22");
    let source = || ReplicationSource::Items(&uuids);

    let partial = run(&e, source(), "U1", targets, "");
    assert!(partial.ops.is_empty(), "nothing is changed: {:?}", partial.ops);
    let sets = PartialMapping::from_reply(&partial.text);
    assert_eq!(sets, partial.partial);
    assert_eq!(sets.len(), 2);
    assert_eq!(sets[0].source, ["R1", "R2", "U1"]);
    assert_eq!(sets[0].candidates, ["R11", "R12", "U11"]);
    assert_eq!(sets[0].map, "U1:U11", "the pairs made so far");
    assert!(partial.text.contains("R1"), "{}", partial.text);

    // One complete set does not let the command move anything.
    let half = run(&e, source(), "U1", targets, "R1:R11,R2:R12");
    assert!(half.ops.is_empty(), "{:?}", half.ops);
    assert_eq!(half.partial.len(), 2);
    assert_eq!(half.partial[0].map, "R1:R11,R2:R12,U1:U11");
    assert_eq!(text_of(&e), before);

    // The completed mapping replicates.
    let done = run(&e, source(), "U1", targets, "R1:R11,R2:R12;R1:R21,R2:R22");
    assert!(done.partial.is_empty(), "{}", done.text);
    e.apply(done.ops).expect("apply");
    let b = e.board().expect("board");
    assert_pose(b, "R11", 65.0, 20.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R12", 65.0, 24.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R21", 65.0, 50.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R22", 65.0, 54.0, 0.0, LayerId::F_CU);
}

/// Refusals that name what is wrong. Infrastructure, no requirement.
#[test]
fn replicate_placement_refuses_bad_requests() {
    let (_dir, e) = open("refused", &parallel());
    let snapshot = e.snapshot().expect("snapshot");
    let uuids: Vec<String> =
        ["U1", "R1", "R2"].iter().map(|r| fp(&snapshot.board, r).uuid.clone()).collect();
    let fails = |source: ReplicationSource, anchor: &str, targets: Option<&str>, map: &str| {
        let request = ReplicationRequest { source, anchor, targets, map };
        replicate_placement(&snapshot, &request).expect_err("refused").0
    };
    let items = || ReplicationSource::Items(&uuids);
    let empty: Vec<String> = Vec::new();
    assert!(fails(ReplicationSource::Items(&empty), "U1", None, "").contains("selected"));
    assert!(fails(ReplicationSource::Sheet("Nowhere"), "U1", None, "").contains("Nowhere"));
    assert!(fails(items(), "U11", None, "").contains("U11"), "the anchor is not in the source");
    assert!(fails(items(), "U1", None, "").contains("targets"), "a flat board needs targets");
    assert!(fails(items(), "U1", Some("U11,ZZ9"), "").contains("ZZ9"));
    // One target component for two channels, and one for two source parts.
    let twice = fails(items(), "U1", Some("U11,R11,R12;U11,R21,R22"), "R1:R11,R2:R12;R1:R21,R2:R22");
    assert!(twice.contains("U11"), "{twice}");
    let shared = fails(items(), "U1", Some("U11,R11,R12"), "R1:R11,R2:R11");
    assert!(shared.contains("R11"), "{shared}");
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_replication_leaves_mechanically_owned_targets() {
    let (_dir, mut e) = open("owned", &channels());
    let b = e.board().expect("board");
    let item = ItemRef::new(ItemKind::Footprint, fp(b, "R21").uuid.clone());
    let flag = ticad_core::mech_owner::set_owned_op(b, &[item], true).expect("flag").expect("a change");
    e.apply(vec![flag]).expect("apply flag");

    let done = run(&e, ReplicationSource::Sheet("/A/"), "U1", None, "");
    assert_eq!(done.owned, ["R21"], "{}", done.text);
    assert!(done.text.contains("mechanically owned and left: R21"), "{}", done.text);
    e.apply(done.ops).expect("the others are placed");
    let b = e.board().expect("board");
    assert_pose(b, "R21", 110.0, 80.0, 0.0, LayerId::F_CU);
    assert_pose(b, "C21", 100.0, 16.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R11", 60.0, 45.0, 180.0, LayerId::F_CU);
}
