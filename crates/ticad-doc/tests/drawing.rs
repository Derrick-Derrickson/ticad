//! The drawing document: its file, its session and its views (ARCH_OUT_007).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::{Op, Session};
use ticad_doc::file::{self, drawing_path};
use ticad_doc::{Annotation, DocError, Drawing, DrawingSession, DrawingSheet, Scale, ViewItem, ViewRef, board_revision};
use ticad_model::annot::{
    Anchor, ArrowKind, Barcode, BarcodeKind, Cell, DimKind, DimStyle, Dimension, HAlign, Leader, Table, TableSource,
    TextItem, TextStyle, Tolerance, VAlign,
};
use ticad_model::guides::SnapPoint;
use ticad_model::numeric::LengthUnit;
use ticad_model::sheet::Sheet as Paper;
use ticad_model::{LayerId, Point, Rect, Track, TrackGeom};
use ticad_project::Project;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "00000000-0000-0000-0000-000000000001"))
)"#;

/// A temporary project directory, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(test: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("ticad-doc-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("amp.kicad_pcb"), BOARD).unwrap();
        Dir(d)
    }
    fn project(&self) -> Project {
        Project::open(self.0.join("amp.kicad_pcb")).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mm(x: i64, y: i64) -> Point {
    Point::new(x * 1_000_000, y * 1_000_000)
}

fn view(uuid: &str) -> ViewRef {
    ViewRef {
        uuid: uuid.to_owned(),
        at: mm(20, 30),
        region: Some(Rect { min: mm(0, 0), max: mm(50, 50) }),
        layers: [LayerId::F_CU, LayerId::EDGE_CUTS].into(),
        appearance: "{\"mode\":\"a \\\"quoted\\\" name\"}".to_owned(),
        scale: Scale { paper: 2, board: 1 },
    }
}

/// A drawing that uses every kind of entry, with the values that are easy to lose.
fn full_drawing() -> Drawing {
    let text = TextItem {
        uuid: "t1".into(),
        text: "Note:\n\"deburr\" \\ 10 µm".into(),
        at: Point::new(1, -2),
        angle: 12.5,
        layer: LayerId::CMTS_USER,
        h: HAlign::Left,
        v: VAlign::Bottom,
        style: TextStyle { bold: true, italic: true, mirrored: true, knockout: true, keep_upright: true },
        ..Default::default()
    };
    let boxed = TextItem { uuid: "t2".into(), text: "boxed".into(), frame: Some((5_000_000, 2_000_000)), ..Default::default() };
    let dimension = Dimension {
        uuid: "d1".into(),
        kind: DimKind::Angular,
        a: Some(Anchor::TrackEnd { uuid: "u1".into(), end: 1 }),
        b: Some(Anchor::Pad { uuid: "u2".into() }),
        c: Some(Anchor::Vertex { uuid: "u3".into(), index: 2 }),
        reflex: true,
        height: -3_000_000,
        last: [mm(1, 2), mm(3, 4)],
        last_c: mm(5, 6),
        style: DimStyle {
            unit: LengthUnit::Mil,
            precision: Some(3),
            prefix: "~".into(),
            suffix: " typ".into(),
            tolerance: Tolerance::Asymmetric { plus: 100_000, minus: 0 },
            second_unit: Some(LengthUnit::Um),
            arrow: ArrowKind::Tick,
            text_offset: -500_000,
            ..Default::default()
        },
        ..Default::default()
    };
    let leader = Leader {
        uuid: "l1".into(),
        target: Some(Anchor::ArcCentre { uuid: "u4".into() }),
        callout: TextItem { uuid: "l1t".into(), text: "hole".into(), ..Default::default() },
        last: mm(7, 8),
    };
    let barcode = Barcode { uuid: "b1".into(), kind: BarcodeKind::QrCode, content: "${REVISION}".into(), angle: 90.0, inverted: true, ..Default::default() };
    let table = Table {
        uuid: "tb1".into(),
        at: mm(100, 100),
        column_widths: vec![10_000_000, 20_000_000],
        row_heights: vec![3_000_000],
        cells: vec![Cell::new("Layer"), Cell::new("")],
        header_line: true,
        source: TableSource::Drills,
        ..Default::default()
    };
    let first = DrawingSheet {
        uuid: "s1".into(),
        name: "Fabrication".into(),
        paper: Paper::standard("A3", true).unwrap(),
        views: vec![view("v1"), ViewRef { uuid: "v2".into(), region: None, ..Default::default() }],
        annotations: vec![
            Annotation::Text(text),
            Annotation::Dimension(dimension),
            Annotation::Leader(leader),
            Annotation::Barcode(barcode),
            Annotation::Text(boxed),
            Annotation::RefPoint(SnapPoint { name: "datum".into(), pos: mm(0, 1), color: Some("red".into()) }),
        ],
        tables: vec![table],
        locked: ["b1", "d1", "l1", "t1", "tb1", "v1"].map(String::from).into(),
        extra: Vec::new(),
    };
    let second = DrawingSheet { uuid: "s2".into(), name: "Assembly".into(), paper: Paper::custom(300_000_000, 200_000_000, false).unwrap(), ..Default::default() };
    Drawing {
        board_revision: Some(board_revision(BOARD.as_bytes())),
        sheets: vec![Arc::new(first), Arc::new(second)],
        extra: Vec::new(),
    }
}

#[test]
fn drawing_file_round_trip_is_byte_identical() {
    let dir = Dir::new("round-trip");
    let project = dir.project();
    let drawing = full_drawing();
    file::save(&project, "fab", &drawing).unwrap();
    let path = drawing_path(&project, "fab").unwrap();
    assert_eq!(path, dir.0.join("fab.ticad_dwg"));
    let first = std::fs::read(&path).unwrap();

    let loaded = file::load(&project, "fab").unwrap();
    assert_eq!(loaded, drawing);
    file::save(&project, "again", &loaded).unwrap();
    assert_eq!(std::fs::read(drawing_path(&project, "again").unwrap()).unwrap(), first);
    assert!(!loaded.is_out_of_date(BOARD.as_bytes()));
    assert!(loaded.is_out_of_date(b"another board"));

    // What this version does not know is kept in the drawing and in a sheet, and refused inside
    // an entry, where it could not be written back.
    let text = String::from_utf8(first).unwrap();
    let newer = text.replace("(uuid \"s2\")", "(uuid \"s2\")\n\t\t(frame \"iso\")").replace("(version 1)", "(version 1)\n\t(revisions (rev \"A\"))");
    let kept = file::to_text(&file::parse(&newer).unwrap());
    assert!(kept.contains("(frame \"iso\")") && kept.contains("(rev \"A\")"), "{kept}");
    assert_eq!(file::to_text(&file::parse(&kept).unwrap()), kept);
    for (from, to) in [
        ("(uuid \"v1\")", "(uuid \"v1\") (hidden yes)"),
        ("(uuid \"d1\")", "(uuid \"d1\") (colour \"red\")"),
        ("(layer \"Cmts.User\"", "(layer \"No.Such\""),
        ("(version 1)", "(version 2)"),
    ] {
        assert!(text.contains(from), "{from}: {text}");
        assert!(file::parse(&text.replacen(from, to, 1)).is_err(), "{to}");
    }
    assert!(drawing_path(&project, "../fab").is_err());
}

#[test]
fn drawing_commit_and_undo() {
    let dir = Dir::new("commit");
    let project = dir.project();
    file::save(&project, "fab", &Drawing::default()).unwrap();
    let mut session = DrawingSession::open(&project, "fab").unwrap();
    let empty = session.snapshot();

    session
        .commit("sheet", |d| {
            d.sheets.push(Arc::new(DrawingSheet { uuid: "s1".into(), name: "One".into(), ..Default::default() }));
            Ok(())
        })
        .unwrap();
    let one_sheet = session.snapshot();
    session
        .commit("view", |d| {
            Arc::make_mut(&mut d.sheets[0]).views.push(view("v1"));
            Ok(())
        })
        .unwrap();
    let with_view = session.snapshot();
    assert_eq!((session.rev(), session.history()), (2, vec!["sheet", "view"]));
    assert!(session.unsaved());
    assert!(empty.sheets.is_empty() && one_sheet.sheets[0].views.is_empty(), "a snapshot never changes");

    assert!(session.undo());
    assert_eq!(session.snapshot(), one_sheet);
    assert!(session.undo());
    assert_eq!(session.snapshot(), empty);
    assert!(!session.undo());
    assert!(!session.unsaved());
    assert!(session.redo() && session.redo() && !session.redo());
    assert_eq!(session.snapshot(), with_view);

    // A failed edit, one the file cannot hold, and one that changes nothing make no commit.
    let rev = session.rev();
    let failed = session.commit("fails", |d| {
        d.sheets.clear();
        Err(DocError("no".into()))
    });
    assert!(failed.is_err());
    let repeated = session.commit("repeated id", |d| {
        Arc::make_mut(&mut d.sheets[0]).views.push(view("v1"));
        Ok(())
    });
    assert!(repeated.is_err());
    let not_a_number = session.commit("angle", |d| {
        let text = TextItem { uuid: "t".into(), angle: f64::NAN, ..Default::default() };
        Arc::make_mut(&mut d.sheets[0]).annotations.push(Annotation::Text(text));
        Ok(())
    });
    assert!(not_a_number.is_err());
    session.commit("nothing", |_| Ok(())).unwrap();
    assert_eq!((session.rev(), session.snapshot()), (rev, with_view.clone()));

    session.save(&project, "fab").unwrap();
    assert!(!session.unsaved());
    assert_eq!(DrawingSession::open(&project, "fab").unwrap().snapshot(), with_view);

    // A new commit after an undo discards what was undone.
    assert!(session.undo());
    session.commit("other", |d| {
        d.board_revision = Some("abc".into());
        Ok(())
    })
    .unwrap();
    assert!(!session.redo());
    assert_eq!(session.history(), ["sheet", "other"]);
}

#[test]
fn drawing_view_is_a_reference_not_a_copy() {
    let dir = Dir::new("view");
    let project = dir.project();
    let mut board = Session::open(dir.0.join("amp.kicad_pcb")).unwrap();
    let mut drawing = Drawing::default();
    drawing.sheets.push(Arc::new(DrawingSheet { uuid: "s1".into(), views: vec![view("v1")], ..Default::default() }));
    file::save(&project, "fab", &drawing).unwrap();
    let before = std::fs::read(drawing_path(&project, "fab").unwrap()).unwrap();

    let view = &drawing.sheets[0].views[0];
    let tracks = |b: &ticad_model::Board| -> Vec<(String, TrackGeom)> {
        view.resolve(b)
            .into_iter()
            .filter_map(|i| match i {
                ViewItem::Track(t) => Some((t.uuid.clone(), t.geom.clone())),
                _ => None,
            })
            .collect()
    };
    let old = board.snapshot();
    assert_eq!(tracks(&old.board).len(), 1);

    let add = |uuid: &str, a, b, layer| {
        Op::AddTrack(Track { geom: TrackGeom::Segment { a, b }, width: 250_000, layer, net: Default::default(), locked: false, uuid: uuid.into() })
    };
    board
        .apply(vec![
            add("in", mm(10, 20), mm(20, 20), LayerId::F_CU),
            add("outside", mm(100, 100), mm(110, 100), LayerId::F_CU),
            add("other-layer", mm(10, 30), mm(20, 30), LayerId::B_CU),
        ])
        .unwrap();
    let now = tracks(&board.snapshot().board);
    assert_eq!(now.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["00000000-0000-0000-0000-000000000001", "in"]);

    board.apply(vec![Op::RemoveTrack { uuid: "00000000-0000-0000-0000-000000000001".into() }]).unwrap();
    assert_eq!(tracks(&board.snapshot().board).len(), 1);
    // The same view still reads an older revision as it was, and its file never changed.
    assert_eq!(tracks(&old.board).len(), 1);
    file::save(&project, "fab", &drawing).unwrap();
    assert_eq!(std::fs::read(drawing_path(&project, "fab").unwrap()).unwrap(), before);
}

const PARTS: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (5 "F.SilkS" user))
  (net 0 "")
  (footprint "lib:part" (layer "F.Cu") (uuid "fp") (at 10 10)
    (private_layers "Cmts.User")
    (property "Reference" "LONG_REFERENCE_NAME" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "ref")
      (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "${REFERENCE}" (at 45 0 0) (layer "F.SilkS") (uuid "fp-text")
      (effects (font (size 1 1) (thickness 0.15))))
    (fp_line (start 0 0) (end 1 0) (stroke (width 0.1) (type solid)) (layer "F.SilkS") (uuid "fp-line"))
    (fp_line (start 0 1) (end 1 1) (stroke (width 0.1) (type solid)) (layer "Cmts.User") (uuid "private"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "pad")))
  (via (at 30 30) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "via"))
  (zone (net 0) (net_name "") (layer "F.Cu") (uuid "zone") (hatch edge 0.5)
    (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 40 40) (xy 45 40) (xy 45 45))))
  (gr_line (start 0 0) (end 50 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "edge"))
  (gr_text "note" (at 20 20 0) (layer "F.SilkS") (uuid "text") (effects (font (size 1 1) (thickness 0.15))))
)"#;

#[test]
fn drawing_view_resolves_every_kind_of_item() {
    let dir = Dir::new("kinds");
    std::fs::write(dir.0.join("amp.kicad_pcb"), PARTS).unwrap();
    let mut board = (*Session::open(dir.0.join("amp.kicad_pcb")).unwrap().snapshot().board).clone();
    let code = |uuid: &str| Barcode { uuid: uuid.into(), content: "A".into(), at: mm(5, 5), ..Default::default() };
    board.barcodes.push(code("board-code"));
    board.footprints[0].barcodes.push(code("fp-code"));

    let names = |view: &ViewRef, b: &ticad_model::Board| -> Vec<String> {
        view.resolve(b)
            .into_iter()
            .map(|i| match i {
                ViewItem::Via(v) => v.uuid.clone(),
                ViewItem::Pad(p) => p.uuid.clone(),
                ViewItem::Zone(z) => z.uuid.clone(),
                ViewItem::Graphic(g) => g.uuid.clone(),
                ViewItem::Text(t) => t.uuid.clone(),
                ViewItem::Barcode(c) => c.uuid.clone(),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    };
    let mut v = ViewRef {
        layers: [LayerId::F_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS, LayerId::CMTS_USER].into(),
        ..view("v")
    };
    // Footprint graphics on a private layer are not part of the board's outputs.
    assert_eq!(names(&v, &board), ["via", "pad", "zone", "edge", "fp-text", "fp-line", "text", "board-code", "fp-code"]);

    // A text is measured as it is shown: the reference, not the variable's name, reaches here.
    v.region = Some(Rect { min: mm(48, 8), max: mm(50, 12) });
    assert_eq!(names(&v, &board), ["fp-text"]);

    // An inner layer sees the through via only; an empty layer set sees nothing.
    v.region = None;
    v.layers = [LayerId::inner(1)].into();
    assert_eq!(names(&v, &board), ["via"]);
    v.layers.clear();
    assert!(names(&v, &board).is_empty());
}

#[test]
fn drawing_file_rejects_what_it_could_not_keep() {
    let text = file::to_text(&full_drawing());
    for (from, to) in [
        // Loads that would leave a session unable to commit.
        ("(uuid \"v2\")", "(uuid \"v1\")"),
        // Header values that would be dropped.
        ("(version 1)", "(version 1)\n\t(version 1)"),
        ("(uuid \"s2\")", "(uuid \"s2\")\n\t\t(uuid \"s3\")"),
        ("(name \"Assembly\")", "(name \"Assembly\" \"spare\")"),
        // Numbers that would overflow the geometry.
        ("(column_widths 10 20)", "(column_widths 9000000000000 9000000000000)"),
    ] {
        assert!(text.contains(from), "{from}: {text}");
        assert!(file::parse(&text.replacen(from, to, 1)).is_err(), "{to}");
    }
}
