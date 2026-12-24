//! Fiducial placement and assembly flagging (T3.030, REQ_BRD_214, REQ_BRD_215).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_engine::mech::fiducial::{place_fiducial, FiducialKind, FiducialOptions};
use ticad_engine::Engine;
use ticad_fab::framework::{Generator, OutputSink, Settings, Snapshot};
use ticad_fab::outputs::{render_output, OutputSpec};
use ticad_fab::placement::PositionGenerator;
use ticad_model::pad::FabProperty;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Board, Footprint, LayerId};

/// A temporary directory, removed on drop.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `U1` on the front and `U2` on the back, one SMD pad each.
const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (31 "F.CrtYd" user) (29 "B.CrtYd" user))
(net 0 "")
(footprint "Lib:IC" (layer "F.Cu") (uuid "00000000-0000-4000-8000-000000000001") (at 20 20)
  (property "Reference" "U1") (property "Value" "ic") (attr smd)
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "00000000-0000-4000-8000-000000000002")))
(footprint "Lib:IC" (layer "B.Cu") (uuid "00000000-0000-4000-8000-000000000003") (at 40 20)
  (property "Reference" "U2") (property "Value" "ic") (attr smd)
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu" "B.Mask") (uuid "00000000-0000-4000-8000-000000000004")))
)
"#;

fn open(tag: &str) -> (TmpDir, PathBuf, Engine) {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-fiducial-{}-{tag}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

fn place(e: &mut Engine, opts: &FiducialOptions) -> String {
    let snap = e.snapshot().unwrap();
    let placed = place_fiducial(&snap.board, opts).unwrap();
    e.apply(placed.ops).unwrap();
    placed.reference
}

fn footprint<'a>(b: &'a Board, reference: &str) -> &'a Footprint {
    b.footprints.iter().find(|f| f.reference == reference).unwrap()
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mm_f64(x), mm_f64(y))
}

fn spec(skip: &str) -> OutputSpec {
    toml::from_str(&format!(
        "file = \"p.csv\"\nkind = \"placement\"\nskip = [{skip}]\ncolumns = [[\"Ref\", \"{{ref}}\"], [\"Type\", \"{{type}}\"]]"
    ))
    .unwrap()
}

// req: REQ_BRD_214
#[test]
fn req_brd_214_fiducial_has_mask_opening_and_rule_area() {
    let (_dir, path, mut e) = open("global");
    let r = place(&mut e, &FiducialOptions::new(FiducialKind::Global, at(5.0, 5.0)));
    assert_eq!(r, "FID1");
    assert_eq!(place(&mut e, &FiducialOptions::new(FiducialKind::Global, at(55.0, 5.0))), "FID2");
    e.save(None).unwrap();
    let mut again = Engine::new();
    again.open(&path).unwrap();

    for engine in [&mut e, &mut again] {
        let b = engine.board().unwrap();
        let f = footprint(b, "FID1");
        assert!(f.is_board_only() && f.attrs.exclude_from_bom && !f.attrs.exclude_from_pos_files);
        assert_eq!(f.pads.len(), 1);
        let p = &f.pads[0];
        assert_eq!(p.fab_property, FabProperty::GlobalFiducial);
        assert_eq!((p.pos, p.size), (at(5.0, 5.0), (mm_f64(1.0), mm_f64(1.0))));
        assert!(p.net.is_none());
        assert!(p.layers.contains(LayerId::F_CU) && p.layers.contains(LayerId::F_MASK) && !p.layers.contains(LayerId::F_PASTE));
        // A 2 mm opening around 1 mm of copper.
        assert_eq!(p.mask_margin, Some(mm_f64(0.5)));

        let area = b.areas().into_iter().find(|a| a.uuid == f.zones[0].uuid).unwrap();
        assert!(area.layers.contains(LayerId::F_CU) && !area.layers.contains(LayerId::B_CU));
        assert!(area.forbids.track && area.forbids.via && area.forbids.zone);
        assert!(!area.forbids.pad && !area.forbids.footprint);
        // The area covers the whole opening and no more, around each fiducial's own centre.
        for (reference, x) in [("FID1", 5.0), ("FID2", 55.0)] {
            let zone = &footprint(b, reference).zones[0].uuid;
            let outline = b.areas().into_iter().find(|a| a.uuid == *zone).unwrap().outline;
            assert!(
                outline[0].iter().all(|v| (1e6..=1.01e6).contains(&((v.x - mm_f64(x)) as f64).hypot((v.y - mm_f64(5.0)) as f64))),
                "{reference}: {outline:?}"
            );
        }
        // The fiducial does not violate its own keep-out. (A bare pad does get the warning that
        // it has no paste opening, which is intended: a fiducial is not soldered.)
        let own = f.pads[0].uuid.clone();
        let violations = engine.drc_violations(None).unwrap();
        assert!(violations.iter().filter(|v| v.item_uuids.contains(&own)).all(|v| v.kind == "missing_paste_opening"), "{violations:?}");
    }
}

// req: REQ_BRD_214
#[test]
fn req_brd_214_local_fiducial_bound_to_component() {
    let (_dir, path, mut e) = open("local");
    let mut opts = FiducialOptions::new(FiducialKind::Local, at(38.0, 18.0));
    let snap = e.snapshot().unwrap();
    assert!(place_fiducial(&snap.board, &opts).is_err(), "a local fiducial needs a component");
    opts.for_ref = Some("U9".into());
    assert!(place_fiducial(&snap.board, &opts).is_err(), "unknown component");
    opts.for_ref = Some("U2".into());
    let mut global = opts.clone();
    global.kind = FiducialKind::Global;
    assert!(place_fiducial(&snap.board, &global).is_err(), "a global fiducial has no component");
    for (diameter, mask) in [(0, 2_000_000), (2_000_000, 2_000_000), (1_000_000, i64::MAX)] {
        let bad = FiducialOptions { diameter, mask, ..opts.clone() };
        assert!(place_fiducial(&snap.board, &bad).is_err(), "diameter {diameter}, mask {mask}");
    }

    let r = place(&mut e, &opts);
    e.save(None).unwrap();
    let mut again = Engine::new();
    again.open(&path).unwrap();
    let b = again.board().unwrap();
    let f = footprint(b, &r);
    assert_eq!(f.prop(ticad_engine::mech::fiducial::FOR_FIELD), Some(footprint(b, "U2").uuid.as_str()));
    // It follows the component's side.
    assert_eq!(f.layer, LayerId::B_CU);
    assert_eq!(f.pads[0].fab_property, FabProperty::LocalFiducial);
    assert!(f.pads[0].layers.contains(LayerId::B_CU) && f.pads[0].layers.contains(LayerId::B_MASK));
    assert!(f.zones[0].layers.contains(LayerId::B_CU) && !f.zones[0].layers.contains(LayerId::F_CU));
}

// req: REQ_BRD_215
#[test]
fn req_brd_215_fiducial_flagged_in_placement_file() {
    let (_dir, _path, mut e) = open("outputs");
    let before = ticad_fab::position_csv(e.board().unwrap());
    assert!(before.starts_with("Ref,Val,Package,PosX,PosY,Rot,Side\n"), "{before}");

    place(&mut e, &FiducialOptions::new(FiducialKind::Global, at(5.0, 5.0)));
    let mut local = FiducialOptions::new(FiducialKind::Local, at(18.0, 18.0));
    local.for_ref = Some("U1".into());
    place(&mut e, &local);
    let b = e.board().unwrap();

    let csv = ticad_fab::position_csv(b);
    assert!(csv.starts_with("Ref,Val,Package,PosX,PosY,Rot,Side,Type\n"), "{csv}");
    let row = |r: &str| csv.lines().find(|l| l.starts_with(&format!("\"{r}\","))).unwrap().to_owned();
    assert!(row("FID1").ends_with(",top,global_fiducial"), "{csv}");
    assert!(row("FID2").ends_with(",top,local_fiducial"), "{csv}");
    assert!(row("U1").ends_with(",top,"), "{csv}");

    // The position generator, which writes the files of a fab run, flags them too. Columns the
    // user chose are written as chosen.
    let generate = |columns: Option<&[&str]>| {
        let mut settings = Settings::new();
        if let Some(c) = columns {
            settings.set("columns", toml::Value::Array(c.iter().map(|&s| toml::Value::from(s)).collect()));
        }
        let mut sink = OutputSink::new();
        PositionGenerator.generate(&Snapshot::new(Arc::new(b.clone()), "p".to_owned()), &settings, &mut sink).unwrap();
        String::from_utf8(sink.into_files().remove(0).bytes).unwrap()
    };
    assert_eq!(generate(None), csv);
    assert_eq!(generate(Some(&["ref"])), "Ref\n\"U2\"\n\"FID1\"\n\"FID2\"\n\"U1\"\n");
    assert!(generate(Some(&["ref", "type"])).contains("\"FID2\",local_fiducial\n"));

    // Templates mark, leave out or list fiducials.
    let render = |skip: &str| render_output(b, "board", &spec(skip)).unwrap().1;
    assert_eq!(render(""), "Ref,Type\nFID1,global_fiducial\nFID2,local_fiducial\nU1,\nU2,\n");
    assert_eq!(render("\"fiducial\""), "Ref,Type\nU1,\nU2,\n");
    assert_eq!(render("\"not_fiducial\""), "Ref,Type\nFID1,global_fiducial\nFID2,local_fiducial\n");
}
