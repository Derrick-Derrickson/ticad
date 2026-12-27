//! T1.139: acceptance tests of the native board file over the corpus and over a fixture board
//! that holds at least one item of every kind and every extension property this stage added.
//!
//! The fixture is built by [`build_fixture`] from a small seed board: every item kind is added
//! through the session's own operations, then the board is saved. `tests/fixtures/all_kinds.kicad_pcb`
//! is that saved output; [`fixture_file_is_helper_output`] keeps the committed copy in step.
//!
//! Tests that change the environment or that spawn processes which read it run their work in child
//! processes (the test binary re-run with `--exact` on a `*_child_*` test), so the parent never
//! calls `set_var` while other tests run.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ticad_core::*;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{
    Drill, DrillInfo, Keepout, NetId, PadKind, PadShape, UnusedLayers, Zone, ZoneConnection,
};
use ticad_model::fab::FabNote;
use ticad_model::footprint::{Footprint, FootprintOverrides};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::netgroup::{NetGroup, NetGroups};
use ticad_model::pad::{FabProperty, MaskPaste, Pad, SideSetting};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::{
    BackDrill, BackDrillCut, BackDrillStop, Face, LayerExtra, LayerShape, Padstack, PadstackMode,
    PostMachining, PostMachiningMode, Protection, SideProtection, TestPoint, TestPointKind,
};
use ticad_model::region::{BoardRegion, RegionKind};
use ticad_model::stack::{LayerStack, Stackup};
use ticad_model::units::Point;
use ticad_model::variant::{Overlay, Variant};
use ticad_model::{Board, Item, ItemKind};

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
    (pad "6" smd custom (at 6 3) (size 1 1) (layers "F.Cu") (net "") (uuid "p6")
      (options (clearance outline) (anchor circle))
      (primitives (gr_poly (pts (xy 0 -0.5) (xy 1 -0.5) (xy 1 0.5)) (width 0) (fill yes))))
  )
  (gr_text "NOTE" (at 5 5 0) (layer "F.SilkS") (uuid "tx1") (effects (font (size 1.5 1.5) (thickness 0.3))))
  (group "old" (id "g-old") (members "x1" "x2"))
)
"#;

/// A temporary directory, removed (with its contents) when the guard drops.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d =
            std::env::temp_dir().join(format!("ticad_native_file_{}_{name}", std::process::id()));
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
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(f)
}

/// Open `src`, save it to `dst` and return the bytes written.
fn save_once(src: &Path, dst: &Path) -> Vec<u8> {
    let mut s = Session::open(src).unwrap_or_else(|e| panic!("open {}: {e}", src.display()));
    s.save(Some(dst))
        .unwrap_or_else(|e| panic!("save {}: {e}", dst.display()));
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
        ItemKind::Generated => b.generated.len(),
        ItemKind::FabNote => b.fab_notes.len(),
        ItemKind::Region => b.regions.len(),
        ItemKind::Text => b.texts.len(),
        ItemKind::Dimension => b.dimensions.len(),
        ItemKind::Table => b.tables.len(),
        ItemKind::Barcode => b.barcodes.len(),
        ItemKind::Leader => b.leaders.len(),
        ItemKind::WireBond => b.wire_bonds.len(),
    }
}

/// A padstack in `FrontInnerBack` mode with every per-layer and per-side property set to a
/// non-default value: per-layer shapes, anti-pad and thermal overrides, a stub back drill,
/// a counterbore and a test point.
fn stacked_padstack(uuid: &str) -> Padstack {
    Padstack {
        uuid: uuid.into(),
        mode: PadstackMode::FrontInnerBack,
        layers: vec![
            (
                LayerId::F_CU,
                LayerShape {
                    shape: PadShape::RoundRect { rratio: 0.25 },
                    size: (1_000_000, 1_000_000),
                },
            ),
            (
                LayerId::inner(1),
                LayerShape {
                    shape: PadShape::Oval,
                    size: (800_000, 1_200_000),
                },
            ),
            (
                LayerId::B_CU,
                LayerShape {
                    shape: PadShape::Rect,
                    size: (1_000_000, 1_000_000),
                },
            ),
        ],
        extra: vec![(
            LayerId::F_CU,
            LayerExtra {
                anti_pad: Some(LayerShape {
                    shape: PadShape::Circle,
                    size: (1_400_000, 1_400_000),
                }),
                thermal: Some(LayerShape {
                    shape: PadShape::Rect,
                    size: (1_600_000, 1_600_000),
                }),
                keepout: None,
            },
        )],
        back_drill: BackDrill {
            top: None,
            bottom: Some(BackDrillCut {
                stop: BackDrillStop::Stub(200_000),
                size: 300_000,
            }),
        },
        post_machining: vec![PostMachining {
            face: Face::Top,
            mode: PostMachiningMode::Counterbore,
            size: 2_000_000,
            depth: 1_000_000,
            angle: 0.0,
        }],
        // Side protection is a via property (KiCad's tenting and covering nodes belong to vias).
        test_point: Some(TestPoint {
            kind: TestPointKind::Assembly,
            layer: LayerId::B_CU,
        }),
        ..Default::default()
    }
}

/// A via padstack in `Custom` mode: one shape per copper layer, with the via's own pad sizes.
fn custom_via_padstack() -> Padstack {
    Padstack {
        mode: PadstackMode::Custom,
        layers: vec![
            (
                LayerId::F_CU,
                LayerShape {
                    shape: PadShape::Circle,
                    size: (900_000, 900_000),
                },
            ),
            (
                LayerId::inner(2),
                LayerShape {
                    shape: PadShape::Circle,
                    size: (500_000, 500_000),
                },
            ),
            (
                LayerId::B_CU,
                LayerShape {
                    shape: PadShape::Circle,
                    size: (1_100_000, 1_100_000),
                },
            ),
        ],
        protection: Protection {
            top: Some(SideProtection {
                open: false,
                covered: false,
                plugged: false,
                filled: true,
                capped: false,
            }),
            bottom: None,
        },
        ..Default::default()
    }
}

/// Build the all-kinds fixture in `dir` and return its path. Every kind of [`ItemKind::ALL`] is
/// added through [`Session::apply`] or changed on the seed, then the board is saved. The helper
/// asserts that the saved board holds at least one item of every kind.
fn build_fixture(dir: &TempDir) -> PathBuf {
    let seed = dir.file("seed.kicad_pcb");
    std::fs::write(&seed, SEED).unwrap();
    let mut s = Session::open(&seed).unwrap();

    // The seed footprint, pad and via, changed field by field: each pad, footprint and via property
    // the stage added is set to a non-default value.
    let mut fp: Footprint = s
        .board
        .footprints
        .iter()
        .find(|f| f.uuid == "fp1")
        .expect("seed footprint")
        .clone();
    fp.overrides = FootprintOverrides {
        clearance: Some(150_000),
        mask_margin: Some(50_000),
        paste_margin: Some(-20_000),
        zone_connect: Some(ZoneConnection::Full),
    };
    fp.mask_paste = MaskPaste {
        paste_margin: Some(30_000),
        paste_ratio: Some(0.25),
        mask_on: SideSetting {
            front: Some(false),
            back: Some(true),
        },
        paste_on: SideSetting {
            front: Some(true),
            back: None,
        },
    };
    let p1: &mut Pad = &mut fp.pads[0];
    p1.clearance = Some(120_000);
    p1.mask_margin = Some(40_000);
    p1.mask_paste = MaskPaste {
        paste_margin: Some(10_000),
        paste_ratio: Some(0.5),
        ..Default::default()
    };
    p1.unused = UnusedLayers {
        remove: true,
        keep_end_layers: true,
        zone_connections: LayerSet::single(LayerId::B_CU),
    };
    p1.padstack = stacked_padstack("");
    p1.zone_connect = Some(ZoneConnection::ThtThermal);
    p1.thermal_gap = Some(300_000);
    p1.thermal_bridge_width = Some(250_000);
    p1.thermal_bridge_angle = Some(45.0);
    p1.pin_function = Some("A".into());
    p1.pin_type = Some("passive".into());
    p1.pad_to_die = Some(500_000);
    p1.fab_property = FabProperty::TestPoint;
    // A through-hole pad with a slot drill offset from the pad centre.
    fp.pads.push(Pad {
        number: "2".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Oval,
        pos: Point::mm(2.0, 0.0),
        angle: 0.0,
        size: (1_600_000, 1_000_000),
        drill: Some(Drill {
            size: (600_000, 1_000_000),
            offset: Point::mm(0.1, 0.0),
            info: DrillInfo {
                tolerance: Some((50_000, 50_000)),
                symbol: String::new(),
            },
        }),
        layers: LayerSet::all_copper(),
        net: NetId(0),
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: "p2".into(),
    });
    // Pads whose shape carries content: chamfer ratio and corner bits, an absolute radius, a
    // trapezoid delta; the custom pad (anchor plus a polygon primitive) is in the seed, since a
    // custom shape can be kept but not created by a save.
    let smd = |n: &str, x: f64, shape: PadShape| Pad {
        number: n.into(),
        kind: PadKind::Smd,
        shape,
        pos: Point::mm(x, 3.0),
        size: (1_200_000, 900_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        uuid: format!("p{n}"),
        ..fp.pads.iter().find(|p| p.uuid == "p2").expect("p2").clone()
    };
    let shaped = vec![
        smd(
            "3",
            0.0,
            PadShape::ChamferedRect {
                rratio: 0.2,
                chamfer_ratio: 0.3,
                corners: 0b0101,
            },
        ),
        smd("4", 2.0, PadShape::RoundRectAbs { radius: 150_000 }),
        smd(
            "5",
            4.0,
            PadShape::Trapezoid {
                delta: Point::mm(0.0, 0.2),
            },
        ),
    ];
    fp.pads.extend(shaped);
    let mut via = s
        .board
        .vias
        .iter()
        .find(|v| v.uuid == "v1")
        .expect("seed via")
        .clone();
    via.padstack = custom_via_padstack();
    via.unused = UnusedLayers {
        remove: true,
        ..Default::default()
    };

    // The rule area: a keep-out zone with the uuid of the area item (RuleArea reads it from there).
    let base: Zone = s
        .board
        .zones
        .iter()
        .find(|z| z.uuid == "z1")
        .expect("seed zone")
        .clone();
    let area_zone = Zone {
        uuid: "ar1".into(),
        name: "Keep-out".into(),
        keepout: Some(Keepout {
            tracks: true,
            vias: true,
            pads: false,
            copperpour: false,
            footprints: true,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        outline: vec![vec![
            Point::mm(20.0, 2.0),
            Point::mm(38.0, 2.0),
            Point::mm(38.0, 18.0),
            Point::mm(20.0, 18.0),
        ]],
        fills: Default::default(),
        ..base
    };

    let mut region_stack = LayerStack::default();
    region_stack.via_plating = 30_000;
    region_stack.copper_finish = "ENIG".into();
    region_stack.dielectric_constraints = true;

    let ops = vec![
        Op::Add(Item::Stackup(Stackup {
            uuid: "stk1".into(),
        })),
        // The standalone padstack item keeps its layers and mode; the back drill, post machining,
        // protection and test point of a padstack are held on the pads and vias that use them.
        Op::Add(Item::Padstack(Padstack {
            uuid: "ps1".into(),
            mode: PadstackMode::FrontInnerBack,
            layers: stacked_padstack("").layers,
            ..Default::default()
        })),
        Op::Add(Item::PadShape(PadShapeDef {
            uuid: "sh1".into(),
        })),
        Op::Add(Item::Zone(area_zone)),
        Op::Add(Item::Area(Area { uuid: "ar1".into() })),
        Op::Add(Item::Variant(Variant {
            uuid: "va1".into(),
            name: "Alt".into(),
            active: true,
            overlay: BTreeMap::from([(
                "fp1".to_owned(),
                Overlay {
                    fitted: Some(false),
                    fields: BTreeMap::from([("Value".to_owned(), "10k".to_owned())]),
                },
            )]),
        })),
        Op::Add(Item::FabNote(FabNote {
            uuid: "fn1".into(),
        })),
        Op::Add(Item::Generated(ticad_model::group::Generated {
            uuid: "gen1".into(),
            kind: "split_plane".into(),
            name: "split_plane:B.Cu".into(),
            params: Vec::new(),
            members: vec!["z1".into()],
        })),
        Op::Add(Item::Region(BoardRegion {
            uuid: "rg1".into(),
            name: "Rule area".into(),
            kind: RegionKind::Flex,
            outline: vec![
                Point::mm(0.0, 0.0),
                Point::mm(10.0, 0.0),
                Point::mm(10.0, 8.0),
                Point::mm(0.0, 8.0),
            ],
            stack: region_stack,
        })),
        Op::Add(Item::Text(TextItem {
            uuid: "tx2".into(),
            text: "REV A".into(),
            ..Default::default()
        })),
        Op::Add(Item::Dimension(Dimension {
            uuid: "dm1".into(),
            ..Default::default()
        })),
        Op::Add(Item::Table(Table {
            uuid: "tb1".into(),
            ..Default::default()
        })),
        Op::Add(Item::Barcode(Barcode {
            uuid: "bc1".into(),
            content: "TICAD".into(),
            ..Default::default()
        })),
        Op::Add(Item::Leader(Leader {
            uuid: "ld1".into(),
            target: None,
            callout: TextItem::default(),
            last: Point::mm(1.0, 1.0),
        })),
        Op::Add(Item::WireBond(ticad_model::wire_bond::WireBond {
            uuid: "wb1".into(),
            die_pad: "p1".into(),
            finger_pad: "p6".into(),
            ..Default::default()
        })),
        Op::Replace(Item::Footprint(fp)),
        Op::Replace(Item::Via(via)),
        Op::SetNetGroups(NetGroups {
            groups: vec![NetGroup {
                name: "BUS".into(),
                members: Vec::new(),
            }],
            matched: Vec::new(),
        }),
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
    assert_eq!(
        std::fs::read(&built).unwrap(),
        std::fs::read(committed_fixture()).unwrap()
    );
}

/// The extension properties of the fixture survive a reload: the fixture exercises them, so a
/// save that dropped one would make the byte tests below pass vacuously.
#[test]
fn fixture_extension_properties_survive_reload() {
    let s = Session::open(committed_fixture()).unwrap();
    let b = &s.board;
    let ps = b
        .padstacks
        .iter()
        .find(|p| p.uuid == "ps1")
        .expect("padstack ps1");
    assert_eq!(ps.mode, PadstackMode::FrontInnerBack);
    assert!(ps.layer_shape(LayerId::inner(1)).is_some());
    let fp = b
        .footprints
        .iter()
        .find(|f| f.uuid == "fp1")
        .expect("footprint fp1");
    assert!(fp.overrides.clearance.is_some() && fp.overrides.zone_connect.is_some());
    assert!(fp.overrides.paste_margin.is_some() && fp.mask_paste.paste_ratio.is_some());
    let p1 = fp.pads.iter().find(|p| p.uuid == "p1").expect("pad p1");
    assert!(
        p1.padstack.mode == PadstackMode::FrontInnerBack && p1.padstack.back_drill.bottom.is_some()
    );
    assert!(
        !p1.padstack.post_machining.is_empty()
            && p1.padstack.test_point.is_some()
            && !p1.padstack.extra.is_empty()
    );
    assert!(p1.thermal_gap.is_some() && p1.pad_to_die.is_some());
    assert!(p1.thermal_bridge_angle.is_some() && p1.pin_function.is_some() && p1.unused.remove);
    assert!(
        p1.fab_property == FabProperty::TestPoint
            && p1.zone_connect == Some(ZoneConnection::ThtThermal)
    );
    let p2 = fp.pads.iter().find(|p| p.uuid == "p2").expect("pad p2");
    assert!(p2
        .drill
        .as_ref()
        .is_some_and(|d| d.offset != Point::mm(0.0, 0.0)));
    let v = b.vias.iter().find(|v| v.uuid == "v1").expect("via v1");
    assert_eq!(v.padstack.mode, PadstackMode::Custom);
    assert!(v.unused.remove && v.padstack.protection.top.is_some());
    let area = b
        .zones
        .iter()
        .find(|z| z.uuid == "ar1")
        .expect("rule area zone");
    assert!(area.keepout.is_some());
    let va = b
        .variants
        .iter()
        .find(|v| v.uuid == "va1")
        .expect("variant");
    assert!(
        va.active
            && va
                .overlay
                .get("fp1")
                .is_some_and(|o| o.fitted == Some(false) && !o.fields.is_empty())
    );
    assert!(!b.regions.is_empty());
}

// req: REQ_UI_242
#[test]
fn req_ui_242_board_file_is_text() {
    let dir = TempDir::new("text");
    let fixture = build_fixture(&dir);
    let saved = save_once(&fixture, &dir.file("out.kicad_pcb"));
    let text = std::str::from_utf8(&saved).expect("board file is UTF-8");
    assert!(
        text.starts_with("(kicad_pcb"),
        "board file starts with the S-expression root"
    );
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
            assert_eq!(
                a,
                b,
                "{} changed on the second save ({threads} threads)",
                src.display()
            );
            match &first_bytes {
                None => first_bytes = Some(a),
                Some(f) => assert!(
                    f == &a,
                    "{} differs between 1 and {threads} threads",
                    src.display()
                ),
            }
            let _ = std::fs::remove_file(&once);
            let _ = std::fs::remove_file(&twice);
        }
    }
}

/// The child of [`req_ui_259_board_file_bytes_independent_of_platform_inputs`]: saves the board
/// named by `TICAD_T139_SRC` to `TICAD_T139_DST` on `TICAD_T139_THREADS` threads (default 1).
/// Does nothing when run as a plain test.
#[test]
fn native_file_child_save() {
    let (Some(src), Some(dst)) = (
        std::env::var_os("TICAD_T139_SRC"),
        std::env::var_os("TICAD_T139_DST"),
    ) else {
        return;
    };
    let Some(decimal) = ticad_platform::apply_environment_locale() else {
        println!("LOCALE_NOT_INSTALLED");
        return;
    };
    println!("LOCALE_DECIMAL={decimal}");
    let threads: usize = std::env::var("TICAD_T139_THREADS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(1);
    with_threads(threads, || save_once(Path::new(&src), Path::new(&dst)));
}

/// The civil year of the current UTC date (days since the epoch, proleptic Gregorian calendar).
fn current_year() -> i64 {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        / 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + i64::from(m <= 2)
}

// Platform inputs that could change the bytes of a saved board, and how this test excludes or
// varies each one. Every child is a separate process, so each one starts with its own environment,
// its own working directory and its own hash seeds.
//
// | input                    | how it is handled                                                        |
// |--------------------------|--------------------------------------------------------------------------|
// | locale (LC_ALL, LANG)    | varied: C, de_DE.UTF-8, en_US.UTF-8                                      |
// | time zone (TZ)           | varied: UTC, Asia/Tokyo, America/New_York                                |
// | clock                    | the children start at least 1.1 s apart, so a seconds-resolution stamp  |
// |                          | would differ; the text is also checked for no year and no 10+ digit run  |
// | working directory        | varied: '/', the temp dir, '/tmp'                                        |
// | absolute paths          | the text holds no temp-dir path, no '/tmp', no '/home/' path            |
// | user name                | USER and LOGNAME set to a marker; the text must not contain it           |
// | host name                | HOSTNAME set to a marker and the kernel host name checked absent         |
// | line endings             | the text holds no CR                                                     |
// | thread count             | varied: 1, 4, 8 threads per child                                        |
// | HashMap iteration order  | RandomState is seeded per process, so each child differs in hash order   |
// | kicad-cli, fonts, colours| not read by the save                                                     |
// | library paths            | not read by the save; REQ_LIB_112 covers the library inputs              |
//
// Linux only (ARCH_PLAT_001): the other platforms' inputs (APPDATA, drive letters, CRLF checkouts)
// are not exercised here.
fn run_child_save(
    exe: &Path,
    src: &Path,
    dst: &Path,
    lc: &str,
    tz: &str,
    cwd: &str,
    threads: usize,
) -> Option<String> {
    let out = Command::new(exe)
        .args(["--exact", "native_file_child_save", "--nocapture", "--test-threads=1"])
        .env("LC_ALL", lc)
        .env("LANG", lc)
        .env("TZ", tz)
        .env("USER", "t139user")
        .env("LOGNAME", "t139user")
        .env("HOSTNAME", "t139host")
        .env("TICAD_T139_SRC", src)
        .env("TICAD_T139_DST", dst)
        .env("TICAD_T139_THREADS", threads.to_string())
        .current_dir(cwd)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "child save failed under LC_ALL={lc} TZ={tz} in {cwd}: {stdout}"
    );
    if stdout.contains("LOCALE_NOT_INSTALLED") {
        return None;
    }
    Some(stdout.into_owned())
}

// req: REQ_UI_259
#[test]
fn req_ui_259_board_file_bytes_independent_of_platform_inputs() {
    const COMMA_LOCALES: &[&str] = &[
        "de_DE.UTF-8",
        "en_DK.utf8",
        "en_DK.UTF-8",
        "fr_FR.UTF-8",
        "es_ES.UTF-8",
        "it_IT.UTF-8",
    ];
    let dir = TempDir::new("platform");
    let fixture = build_fixture(&dir);
    let exe = std::env::current_exe().unwrap();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let host = host.trim().to_owned();
    let tmp = dir.0.to_str().unwrap().to_owned();
    let mut outputs: Vec<Vec<u8>> = Vec::new();

    // Run 0: C locale, UTC, '/', 1 thread.
    let dst0 = dir.file("platform0.kicad_pcb");
    let out0 = run_child_save(&exe, &fixture, &dst0, "C", "UTC", "/", 1)
        .expect("C locale must be installed");
    assert!(
        out0.contains("LOCALE_DECIMAL=."),
        "LC_ALL=C: unexpected decimal point: {out0}"
    );
    outputs.push(std::fs::read(&dst0).unwrap());

    // Run 1: comma-decimal locale, Asia/Tokyo, temp dir, 8 threads.
    std::thread::sleep(Duration::from_millis(1100));
    let dst1 = dir.file("platform1.kicad_pcb");
    let mut ran_comma = false;
    for lc in COMMA_LOCALES {
        if let Some(out1) = run_child_save(&exe, &fixture, &dst1, lc, "Asia/Tokyo", &tmp, 8) {
            assert!(
                out1.contains("LOCALE_DECIMAL=,"),
                "LC_ALL={lc}: expected comma decimal point: {out1}"
            );
            outputs.push(std::fs::read(&dst1).unwrap());
            ran_comma = true;
            break;
        }
    }
    if !ran_comma {
        if std::env::var("TICAD_ALLOW_NO_LOCALE").as_deref() == Ok("1") {
            eprintln!(
                "SKIPPED REQ_UI_259 comma-decimal leg: no comma-decimal locale installed (TICAD_ALLOW_NO_LOCALE=1)"
            );
        } else {
            panic!(
                "no comma-decimal locale installed (tried {COMMA_LOCALES:?}); install one (e.g. locale-gen de_DE.UTF-8) or set TICAD_ALLOW_NO_LOCALE=1"
            );
        }
    }

    // Run 2: en_US.UTF-8, America/New_York, '/tmp', 4 threads.
    std::thread::sleep(Duration::from_millis(1100));
    let dst2 = dir.file("platform2.kicad_pcb");
    let out2 = run_child_save(&exe, &fixture, &dst2, "en_US.UTF-8", "America/New_York", "/tmp", 4)
        .expect("en_US.UTF-8 locale must be installed");
    assert!(
        out2.contains("LOCALE_DECIMAL=."),
        "LC_ALL=en_US.UTF-8: unexpected decimal point: {out2}"
    );
    outputs.push(std::fs::read(&dst2).unwrap());
    for bytes in &outputs[1..] {
        assert!(
            bytes == &outputs[0],
            "board bytes depend on locale, time zone, clock, working directory or thread count"
        );
    }
    let text = std::str::from_utf8(&outputs[0]).unwrap();
    assert!(!text.contains('\r'), "CR bytes in the board file");
    assert!(!text.contains(&tmp), "absolute temp path in the board file");
    assert!(
        !text.contains("/tmp") && !text.contains("/home/"),
        "absolute path in the board file"
    );
    assert!(
        !text.contains("t139user") && !text.contains("t139host"),
        "user or host name marker in the board file"
    );
    assert!(
        host.is_empty() || !text.contains(&host),
        "host name in the board file"
    );
    // The clock: no year (this year, last or next) and no unix time (a run of 10 or more digits)
    // anywhere in the file.
    let year = current_year();
    let years = [
        (year - 1).to_string(),
        year.to_string(),
        (year + 1).to_string(),
    ];
    for run in text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
    {
        assert!(
            run.len() < 10,
            "a number of {} digits (a time stamp?) in the board file: {run}",
            run.len()
        );
        assert!(
            !years.iter().any(|y| y == run),
            "a year ({run}) in the board file"
        );
    }
}

/// The library variables inherited from the environment: every name that KiCad or ticad reads as a
/// library directory. They are read here and removed in the child's environment, never set or
/// unset in this process.
fn inherited_library_vars() -> Vec<String> {
    std::env::vars()
        .map(|(k, _)| k)
        .filter(|k| k.starts_with("KICAD") || k == "KISYSMOD")
        .collect()
}

/// The child of [`req_lib_112_board_opens_and_fabricates_without_libraries`]. `TICAD_T139_BOARDS`
/// lists board copies (one path per line); for board `i` it writes `TICAD_T139_OUT/<i>/loaded.txt`
/// (the loaded footprints and padstacks) and the fabrication files into `TICAD_T139_OUT/<i>/fab`.
#[test]
fn native_file_child_libs() {
    let (Some(list), Some(out)) = (
        std::env::var_os("TICAD_T139_BOARDS"),
        std::env::var_os("TICAD_T139_OUT"),
    ) else {
        return;
    };
    let list = list.to_string_lossy().into_owned();
    for (i, src) in list.lines().enumerate() {
        let s = Session::open(Path::new(src)).unwrap_or_else(|e| panic!("open {src}: {e}"));
        let dir = Path::new(&out).join(i.to_string());
        std::fs::create_dir_all(dir.join("fab")).unwrap();
        std::fs::write(dir.join("loaded.txt"), loaded_parts(&s.board)).unwrap();
        ticad_fab::write_fab(&s.board, &dir.join("fab"), "board").unwrap();
    }
}

/// The loaded footprints and padstacks of `b`, as text: the parts a footprint library could supply.
fn loaded_parts(b: &Board) -> String {
    let mut out = String::new();
    for f in b.footprints.iter() {
        out.push_str(&format!("{f:?}\n"));
    }
    for p in b.padstacks.iter() {
        out.push_str(&format!("{p:?}\n"));
    }
    out
}

/// A footprint library holding `R` with a pad size that differs from the board's copy.
fn write_library(pretty: &Path) {
    std::fs::create_dir_all(pretty).unwrap();
    std::fs::write(
        pretty.join("R.kicad_mod"),
        "(footprint \"R\" (version 20240108) (generator \"test\") (layer \"F.Cu\")\n  (pad \"1\" smd rect (at -1 0) (size 2.5 2.5) (layers \"F.Cu\" \"F.Mask\"))\n  (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\"))\n)\n",
    )
    .unwrap();
}

// Two cases, each a child process with the same boards and the same output names:
// - without: no library anywhere. HOME and XDG_CONFIG_HOME point at an empty directory, every
//   KICAD*_FOOTPRINT_DIR and KISYSMOD names a missing directory (so the fallback to the system
//   share directory never applies), the board's directory holds no fp-lib-table, and every
//   inherited library variable is removed.
// - with: an fp-lib-table beside each board naming a `Lib` library whose R.kicad_mod differs from
//   the copy in the board, and a KICAD_FOOTPRINT_DIR / KISYSMOD directory with another such library.
// Both cases must load the same footprints and padstacks and write the same fabrication files.
//
// Scope: ticad-core does not depend on ticad-engine, so the library lookup in `FootprintLibs` is not
// called from here. What this test shows is that opening a board and writing its fabrication does
// not read libraries at all, with or without them. The one hard-coded fallback, the system share
// directory in `FootprintLibs::find`, is not reachable by environment and is not disabled here.
// req: REQ_LIB_112
#[test]
fn req_lib_112_board_opens_and_fabricates_without_libraries() {
    let dir = TempDir::new("libs");
    let fixture = build_fixture(&dir);
    let mut inputs = corpus_boards();
    inputs.push(fixture);
    let exe = std::env::current_exe().unwrap();
    let inherited = inherited_library_vars();
    const DIR_VARS: [&str; 8] = [
        "KICAD_FOOTPRINT_DIR",
        "KICAD5_FOOTPRINT_DIR",
        "KICAD6_FOOTPRINT_DIR",
        "KICAD7_FOOTPRINT_DIR",
        "KICAD8_FOOTPRINT_DIR",
        "KICAD9_FOOTPRINT_DIR",
        "KICAD10_FOOTPRINT_DIR",
        "KISYSMOD",
    ];
    type SaveSnapshot = (String, Vec<u8>, Vec<(String, Vec<u8>)>);
    let mut results: Vec<Vec<SaveSnapshot>> = Vec::new();
    for case in ["without", "with"] {
        let root = dir.file(case);
        let home = root.join("home");
        let cfg = root.join("config");
        let missing = root.join("missing");
        let sys = root.join("sys");
        let out = root.join("out");
        for d in [&home, &cfg, &out] {
            std::fs::create_dir_all(d).unwrap();
        }
        let mut list = String::new();
        for (i, src) in inputs.iter().enumerate() {
            let bdir = root.join(i.to_string());
            std::fs::create_dir_all(&bdir).unwrap();
            let copy = bdir.join("board.kicad_pcb");
            std::fs::copy(src, &copy).unwrap();
            if case == "with" {
                std::fs::write(
                    bdir.join("fp-lib-table"),
                    format!("(fp_lib_table\n  (version 7)\n  (lib (name \"Lib\") (type \"KiCad\") (uri \"{}\") (options \"\") (descr \"\"))\n)\n", bdir.join("Lib.pretty").display()),
                )
                .unwrap();
                write_library(&bdir.join("Lib.pretty"));
            }
            list.push_str(&copy.to_string_lossy());
            list.push('\n');
        }
        let lib_dir = if case == "with" {
            write_library(&sys.join("Lib.pretty"));
            sys.clone()
        } else {
            missing.clone()
        };
        let mut cmd = Command::new(&exe);
        cmd.args(["--exact", "native_file_child_libs", "--test-threads=1"]);
        for v in &inherited {
            cmd.env_remove(v);
        }
        for v in DIR_VARS {
            cmd.env(v, &lib_dir);
        }
        cmd.env("HOME", &home)
            .env("XDG_CONFIG_HOME", &cfg)
            .env("TICAD_T139_BOARDS", &list)
            .env("TICAD_T139_OUT", &out);
        let st = cmd.status().unwrap();
        assert!(st.success(), "{case}: child failed");
        let mut per_board = Vec::new();
        for (i, src) in inputs.iter().enumerate() {
            let od = out.join(i.to_string());
            let loaded = std::fs::read(od.join("loaded.txt")).unwrap();
            let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(od.join("fab"))
                .unwrap()
                .map(|e| {
                    let p = e.unwrap().path();
                    (
                        p.file_name().unwrap().to_string_lossy().into_owned(),
                        std::fs::read(&p).unwrap(),
                    )
                })
                .collect();
            files.sort();
            assert!(!files.is_empty(), "{}: no fabrication files", src.display());
            per_board.push((src.display().to_string(), loaded, files));
        }
        results.push(per_board);
    }
    for (without, with) in results[0].iter().zip(&results[1]) {
        let name = &without.0;
        assert!(
            without.1 == with.1,
            "{name}: loaded footprints or padstacks differ with libraries present"
        );
        assert_eq!(
            without.2.iter().map(|f| &f.0).collect::<Vec<_>>(),
            with.2.iter().map(|f| &f.0).collect::<Vec<_>>(),
            "{name}: different fabrication file sets"
        );
        for (a, b) in without.2.iter().zip(&with.2) {
            assert!(
                a.1 == b.1,
                "{name}: fabrication output {} differs with libraries present",
                a.0
            );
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
