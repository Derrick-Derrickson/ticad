//! The panel document: instances of source boards and `Panel::flatten` (ARCH_OUT_008).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use ticad_doc::{Panel, Transform, panel_file};
use ticad_model::{Board, GraphicGeom, LayerId, Point, Rect, Shape, fmt_mm, load};

/// A temporary directory, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("ticad-panel-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies a corpus board and its project file into `dir`. Fails when the corpus is missing, unless
/// `TICAD_NO_CORPUS` is set, in which case the test skips.
fn corpus_board(dir: &Dir, rel: &str) -> Option<String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(rel);
    if !src.is_file() {
        assert!(std::env::var_os("TICAD_NO_CORPUS").is_some(), "no corpus board {rel}; set TICAD_NO_CORPUS=1 to skip");
        return None;
    }
    let name = src.file_name().unwrap().to_str().unwrap().to_owned();
    for (from, to) in [(src.clone(), name.clone()), (src.with_extension("kicad_pro"), name.replace("kicad_pcb", "kicad_pro"))] {
        if from.is_file() {
            // A new file, so that the copy does not take the corpus's read-only mode.
            std::fs::write(dir.0.join(to), std::fs::read(from).unwrap()).unwrap();
        }
    }
    Some(name)
}

const ECC83: &str = "ecc83/ecc83-pp.kicad_pcb";
const MIXER: &str = "multichannel/multichannel_mixer.kicad_pcb";
const PIC: &str = "pic_programmer/pic_programmer.kicad_pcb";

/// The box of the board's outline centre lines, computed here rather than by the panel.
fn outline(b: &Board) -> Rect {
    let mut r = Rect::EMPTY;
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) | GraphicGeom::Simple(Shape::Rect { a, b }) => {
                r.add_point(*a);
                r.add_point(*b);
            }
            other => panic!("the test boards have straight outlines, not {other:?}"),
        }
    }
    assert!(!r.is_empty(), "no outline");
    r
}

fn mirrored_layer(l: LayerId) -> LayerId {
    match l {
        LayerId::F_CU => LayerId::B_CU,
        LayerId::B_CU => LayerId::F_CU,
        other => other,
    }
}

// req: REQ_OUT_130
#[test]
fn req_out_130_panel_step_and_repeat() {
    let dir = Dir::new("array");
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    let bytes = std::fs::read(dir.0.join(&name)).unwrap();
    let source = load(dir.0.join(&name)).unwrap().0;
    let size = outline(&source);
    let (w, h) = (size.max.x - size.min.x, size.max.y - size.min.y);
    let spacing = Point::new(2_000_000, 3_000_000);
    let origin = Point::new(10_000_000, 20_000_000);

    let mut panel = Panel::new(&dir.0);
    let ids = panel.array(&name, 2, 3, spacing, origin).unwrap();
    assert_eq!(ids.len(), 6);
    // The second row is turned half way round, and the last copy of the first row is mirrored.
    for &id in &ids[3..] {
        panel.orient(id, 180.0, false).unwrap();
    }
    panel.orient(ids[2], 0.0, true).unwrap();
    let flat = panel.flatten();

    assert_eq!(flat.footprints.len(), 6 * source.footprints.len());
    assert_eq!(flat.tracks.len(), 6 * source.tracks.len());
    assert_eq!(flat.vias.len(), 6 * source.vias.len());
    assert_eq!(flat.zones.len(), 6 * source.zones.len());
    assert_eq!(flat.graphics.len(), 6 * source.graphics.len());

    for (n, id) in ids.iter().enumerate() {
        let (row, col) = (n as i64 / 3, n as i64 % 3);
        let cell = Point::new(origin.x + col * (w + spacing.x), origin.y + row * (h + spacing.y));
        let (turned, mirrored) = (row == 1, n == 2);
        let at = |p: Point| {
            let (dx, dy) = (p.x - size.min.x, p.y - size.min.y);
            let (dx, dy) = if turned { (w - dx, h - dy) } else { (dx, dy) };
            let dx = if mirrored { w - dx } else { dx };
            Point::new(cell.x + dx, cell.y + dy)
        };
        let layer = |l: LayerId| if mirrored { mirrored_layer(l) } else { l };
        for f in &source.footprints {
            let copy = flat.footprint(&format!("{}_{id}", f.reference)).unwrap_or_else(|| panic!("{}_{id}", f.reference));
            assert_eq!(copy.pos, at(f.pos), "{}_{id}", f.reference);
            assert_eq!(copy.layer, layer(f.layer));
            assert_eq!(copy.pads.len(), f.pads.len());
            // The printed texts are the board's own, not the panel's names.
            let texts = |g: &[ticad_model::Graphic]| {
                g.iter()
                    .filter_map(|g| match &g.geom {
                        GraphicGeom::Text { item, .. } => Some(ticad_model::annot::vars::resolved_text(&source, Some(f), item).text.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(texts(&copy.graphics), texts(&f.graphics));
            // Each footprint text is drawn where the source draws it, keep-upright or not.
            for (g, c) in f.graphics.iter().zip(&copy.graphics) {
                if let (GraphicGeom::Text { item: was, .. }, GraphicGeom::Text { item: now, .. }) = (&g.geom, &c.geom) {
                    let drawn = |i: &ticad_model::annot::TextItem| {
                        let item = ticad_model::annot::vars::resolved_text(&source, Some(f), i).into_owned();
                        item.layout(Point::ZERO, 0.0).bbox
                    };
                    let (a, b) = (drawn(was).map(&at), drawn(now));
                    let middle = |q: [Point; 4]| Point::new(q.iter().map(|p| p.x).sum::<i64>() / 4, q.iter().map(|p| p.y).sum::<i64>() / 4);
                    let d = middle(a) - middle(b);
                    assert!(d.x.abs() <= 1_000 && d.y.abs() <= 1_000, "{} text {} is off by {d:?}", copy.reference, was.text);
                }
            }
            for (p, q) in f.pads.iter().zip(&copy.pads) {
                assert_eq!(q.pos, at(p.pos), "pad {}.{}", copy.reference, p.number);
                let net = source.net_name(p.net);
                let expected = if net.is_empty() { String::new() } else { format!("P{id}:{net}") };
                assert_eq!(flat.net_name(q.net), expected);
            }
        }
        for (t, c) in source.tracks.iter().zip(flat.tracks.iter().skip(n * source.tracks.len())) {
            let (a, b) = t.endpoints();
            assert_eq!(c.endpoints(), (at(a), at(b)));
            assert_eq!(c.layer, layer(t.layer));
        }
        // The copy's outline fills its grid cell.
        assert_eq!(panel.outline(*id), Some(Rect { min: cell, max: Point::new(cell.x + w, cell.y + h) }), "{}", fmt_mm(cell.x));
    }

    let uuids: Vec<&str> = flat
        .footprints
        .iter()
        .flat_map(|f| std::iter::once(f.uuid.as_str()).chain(f.pads.iter().map(|p| p.uuid.as_str())))
        .chain(flat.tracks.iter().map(|t| t.uuid.as_str()))
        .chain(flat.graphics.iter().map(|g| g.uuid.as_str()))
        .collect();
    assert_eq!(uuids.len(), uuids.iter().collect::<HashSet<_>>().len(), "uuids repeat");
    assert!(source.footprints.iter().all(|f| !uuids.contains(&f.uuid.as_str())));

    // The source file and the panel's copy of the source are as they were.
    assert_eq!(std::fs::read(dir.0.join(&name)).unwrap(), bytes);
    let held = panel.source(&name).unwrap();
    assert!(held.footprints.iter().eq(source.footprints.iter()));
    assert!(held.graphics.iter().eq(source.graphics.iter()));
}

// req: REQ_OUT_130
#[test]
fn req_out_130_panel_of_two_different_boards() {
    let dir = Dir::new("two");
    let (Some(a), Some(b)) = (corpus_board(&dir, ECC83), corpus_board(&dir, PIC)) else { return };
    let first = load(dir.0.join(&a)).unwrap().0;
    let second = load(dir.0.join(&b)).unwrap().0;

    let mut panel = Panel::new(&dir.0);
    let one = panel.add_instance(&a, Transform::default()).unwrap();
    let two = panel.add_instance(&b, Transform { offset: Point::new(300_000_000, 0), rotation: 90.0, mirror: false }).unwrap();
    let flat = panel.flatten();

    assert_eq!(flat.footprints.len(), first.footprints.len() + second.footprints.len());
    assert_eq!(flat.tracks.len(), first.tracks.len() + second.tracks.len());
    assert_eq!(flat.zones.len(), first.zones.len() + second.zones.len());
    for f in &second.footprints {
        let copy = flat.footprint(&format!("{}_{two}", f.reference)).unwrap();
        // A quarter turn counter-clockwise on screen (y down), then the offset.
        assert_eq!(copy.pos, Point::new(f.pos.y + 300_000_000, -f.pos.x));
        assert_eq!(copy.value, f.value);
    }
    assert!(first.footprints.iter().all(|f| flat.footprint(&format!("{}_{one}", f.reference)).is_some()));

    // Every net keeps the class values it had on its own board, under its new name.
    for (id, source) in [(one, &first), (two, &second)] {
        for name in source.nets.iter().filter(|n| !n.is_empty()) {
            let net = flat.net(&format!("P{id}:{name}")).unwrap_or_else(|| panic!("P{id}:{name}"));
            let was = source.net(name).unwrap();
            assert_eq!(flat.net_clearance(net), source.net_clearance(was), "{name}");
            assert_eq!(flat.net_track_width(net), source.net_track_width(was), "{name}");
        }
    }
    let findings = |b: &Board| ticad_model::integrity::check_integrity(b).len();
    assert_eq!(findings(&flat), findings(&first) + findings(&second));
}

// req: REQ_OUT_130
#[test]
fn panel_flatten_is_deterministic() {
    let dir = Dir::new("same");
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    let mut panel = Panel::new(&dir.0);
    let ids = panel.array(&name, 1, 2, Point::new(1_000_000, 1_000_000), Point::ZERO).unwrap();
    panel.orient(ids[1], 37.5, true).unwrap();

    let path = dir.0.join("p.ticad_panel");
    panel_file::save(&panel, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let again = panel_file::load(&path).unwrap();
    assert_eq!(again.instances(), panel.instances());
    assert_eq!(panel_file::to_text(&again), text, "the file is not stable");

    let contents = |b: &Board| {
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
            b.nets,
            b.footprints.iter().collect::<Vec<_>>(),
            b.tracks.iter().collect::<Vec<_>>(),
            b.zones.iter().collect::<Vec<_>>(),
            b.graphics.iter().collect::<Vec<_>>(),
            b.texts.iter().collect::<Vec<_>>(),
        )
    };
    let flat = contents(&panel.flatten());
    assert_eq!(contents(&panel.flatten()), flat);
    assert_eq!(contents(&again.flatten()), flat);
}

#[test]
fn panel_flatten_adds_no_drc_violation_kinds() {
    let dir = Dir::new("drc");
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    let source = load(dir.0.join(&name)).unwrap().0;
    let mut panel = Panel::new(&dir.0);
    let ids = panel.array(&name, 1, 2, Point::new(5_000_000, 5_000_000), Point::ZERO).unwrap();
    panel.orient(ids[1], 180.0, true).unwrap();
    let count = |b: &Board| {
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for v in ticad_drc::run_board(b, &ticad_drc::DrcOptions::default()) {
            *kinds.entry(format!("{:?}", v.kind)).or_default() += 1;
        }
        kinds
    };
    let twice: BTreeMap<String, usize> = count(&source).into_iter().map(|(k, n)| (k, 2 * n)).collect();
    assert_eq!(count(&panel.flatten()), twice);
}

#[test]
fn panel_refuses_what_it_cannot_flatten() {
    let dir = Dir::new("refuse");
    let mut panel = Panel::new(&dir.0);
    assert!(panel.add_instance("absent.kicad_pcb", Transform::default()).is_err());
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    assert!(panel.array(&name, 0, 2, Point::ZERO, Point::ZERO).is_err());
    assert!(panel.array(&name, 1, 2, Point::new(-1, 0), Point::ZERO).is_err());
    assert!(panel.add_instance(&name, Transform { rotation: f64::NAN, ..Transform::default() }).is_err());
    assert!(panel.orient(7, 0.0, false).is_err());
    assert!(panel.instances().is_empty());
    assert!(panel_file::parse("(ticad_panel (version 2))", &dir.0).is_err());
    let twice = format!("(ticad_panel (version 1) {0} {0})", format!("(instance (id 1) (board \"{name}\") (offset 0 0) (rotation 0) (mirror no))"));
    assert!(panel_file::parse(&twice, &dir.0).is_err());
}

#[test]
fn panel_mirrored_copy_reverses_the_inner_layers() {
    let dir = Dir::new("inner");
    let board = r#"(kicad_pcb (version 20241229) (generator "test")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)
    (5 "F.SilkS" user) (7 "B.SilkS" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_text "T" (at 2 3) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000002") (effects (font (size 1 1) (thickness 0.15))))
  (segment (start 1 1) (end 5 1) (width 0.2) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000003"))
  (gr_text "K" (at 4 4) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000005") (effects (font (face "Absent") (size 1 1) (thickness 0.15)))
    (render_cache "K" 0 (polygon (pts (xy 4 4) (xy 5 4) (xy 5 3)))))
  (via blind (at 5 1) (size 0.6) (drill 0.3) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000004"))
)"#;
    std::fs::write(dir.0.join("four.kicad_pcb"), board).unwrap();
    let mut panel = Panel::new(&dir.0);
    panel.add_instance("four.kicad_pcb", Transform { mirror: true, ..Transform::default() }).unwrap();
    let flat = panel.flatten();

    let track = flat.tracks.iter().next().unwrap();
    assert_eq!(track.layer.name(), "In2.Cu");
    assert_eq!(track.endpoints(), (Point::mm(-1.0, 1.0), Point::mm(-5.0, 1.0)));
    let via = flat.vias.iter().next().unwrap();
    assert_eq!((via.layers.0.name(), via.layers.1.name()), ("In2.Cu".to_owned(), "B.Cu".to_owned()));
    let text = flat.texts.iter().next().unwrap();
    assert_eq!((text.layer.name(), text.at, text.style.mirrored), ("B.SilkS".to_owned(), Point::mm(-2.0, 3.0), true));
    let glyphs = flat.texts.iter().find(|t| t.text == "K").unwrap().layout(Point::ZERO, 0.0).outline;
    assert_eq!(glyphs, vec![vec![Point::mm(-4.0, 4.0), Point::mm(-5.0, 4.0), Point::mm(-5.0, 3.0)]]);
}

/// What the board prints from its footprints' texts, sorted.
fn printed(b: &Board) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = b
        .footprints
        .iter()
        .flat_map(|f| {
            f.graphics.iter().filter_map(|g| match &g.geom {
                GraphicGeom::Text { item, .. } => Some((g.layer.name(), ticad_model::annot::vars::resolved_text(b, Some(f), item).text.clone())),
                _ => None,
            })
        })
        // The board writer shows a new footprint's hidden footprint filters on Dwgs.User.
        .filter(|(layer, _)| layer != "Dwgs.User")
        .collect();
    out.sort();
    out
}

#[test]
fn panel_flattened_board_saves_and_reads_back() {
    let dir = Dir::new("save");
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    let (source, tree) = load(dir.0.join(&name)).unwrap();
    let mut panel = Panel::new(&dir.0);
    let ids = panel.array(&name, 1, 2, Point::new(5_000_000, 5_000_000), Point::ZERO).unwrap();
    panel.orient(ids[1], 90.0, true).unwrap();
    let flat = panel.flatten();

    let out = dir.0.join("flat.kicad_pcb");
    std::fs::write(&out, ticad_sexpr::to_compact(&ticad_core::save::update_tree(&tree, &source, &flat))).unwrap();
    let again = load(&out).unwrap().0;
    assert_eq!(again.footprints.len(), flat.footprints.len());
    assert_eq!(again.tracks.len(), flat.tracks.len());
    assert_eq!(again.graphics.len(), flat.graphics.len());
    // Each copy prints what the source prints: no panel reference beside the board's own.
    let mut twice: Vec<(String, String)> = printed(&source);
    twice.extend(printed(&source).into_iter().map(|(layer, text)| (layer.replace("F.", "?.").replace("B.", "F.").replace("?.", "B."), text)));
    twice.sort();
    assert_eq!(printed(&again), twice);
    for f in &source.footprints {
        assert!(again.footprint(&format!("{}_{}", f.reference, ids[1])).is_some());
    }
}

#[test]
fn panel_mirrored_zone_fills_keep_their_connection_widths() {
    let dir = Dir::new("fills");
    let Some(name) = corpus_board(&dir, MIXER) else { return };
    let mut panel = Panel::new(&dir.0);
    panel.add_instance(&name, Transform { mirror: true, ..Transform::default() }).unwrap();
    let narrow = |b: &Board| ticad_drc::run_board(b, &ticad_drc::DrcOptions::default()).iter().filter(|v| v.kind == "connection_width").count();
    assert_eq!(narrow(&panel.flatten()), narrow(&load(dir.0.join(&name)).unwrap().0));
}

#[test]
fn panel_gives_repeated_source_uuids_their_own() {
    let dir = Dir::new("repeat");
    let line = r#"(gr_line (start 0 0) (end 20 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))"#;
    let board = format!(r#"(kicad_pcb (version 20241229) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) (net 0 "") {line} {line})"#);
    std::fs::write(dir.0.join("twice.kicad_pcb"), board).unwrap();
    let mut panel = Panel::new(&dir.0);
    panel.add_instance("twice.kicad_pcb", Transform::default()).unwrap();
    let flat = panel.flatten();
    let uuids: HashSet<&str> = flat.graphics.iter().map(|g| g.uuid.as_str()).collect();
    assert_eq!(uuids.len(), 2);
}

#[test]
fn panel_refuses_bad_positions_and_a_file_beside_other_boards() {
    let dir = Dir::new("place");
    let elsewhere = Dir::new("elsewhere");
    let Some(name) = corpus_board(&dir, ECC83) else { return };
    let mut panel = Panel::new(&dir.0);
    assert!(panel.array(&name, 2, 2, Point::ZERO, Point::new(i64::MAX, i64::MIN)).is_err());
    panel.add_instance(&name, Transform::default()).unwrap();
    assert!(panel_file::save(&panel, &elsewhere.0.join("p.ticad_panel")).is_err());
}

#[test]
fn panel_drill_placement_and_flashes_are_those_of_the_sources_moved() {
    let dir = Dir::new("outputs");
    let Some(name) = corpus_board(&dir, PIC) else { return };
    let source = load(dir.0.join(&name)).unwrap().0;
    // Offsets in mm, with a quarter turn on one copy and a mirror on the other.
    let copies = [(400.0, 0.0, 90.0, false), (800.0, 0.0, 0.0, true)];
    let mut panel = Panel::new(&dir.0);
    for &(x, y, rotation, mirror) in &copies {
        panel.add_instance(&name, Transform { offset: Point::mm(x, y), rotation, mirror }).unwrap();
    }
    let files = |b: &Board| ticad_fab::framework::fab_files(b, "b");
    let (before, after) = (files(&source), files(&panel.flatten()));
    let text = |set: &[ticad_fab::framework::FabFile], suffix: &str| {
        set.iter().find(|f| f.name.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix} in {:?}", set.iter().map(|f| &f.name).collect::<Vec<_>>())).text.clone()
    };
    // Output files have y upward; a point is kept in whole micrometres.
    let um = |mm: f64| (mm * 1000.0).round() as i64;
    let moved = |(x, y): (i64, i64), (dx, dy, rotation, mirror): (f64, f64, f64, bool)| {
        let x = if mirror { -x } else { x };
        let (x, y) = if rotation == 90.0 { (-y, x) } else { (x, y) };
        (x + um(dx), y - um(dy))
    };
    let holes = |drill: &str| {
        let mut out = Vec::new();
        for line in drill.lines().filter(|l| l.starts_with('X')) {
            // A slot is `X..Y..G85X..Y..`: both its ends.
            for end in line.split("G85") {
                let (x, y) = end.trim_start_matches('X').split_once('Y').unwrap();
                out.push((um(x.parse().unwrap()), um(y.parse().unwrap())));
            }
        }
        out.sort();
        out
    };
    let expect = |points: &[(i64, i64)], copy: (f64, f64, f64, bool)| points.iter().map(|&p| moved(p, copy)).collect::<Vec<_>>();
    let mut drills = 0;
    for f in before.iter().filter(|f| f.name.ends_with(".drl")) {
        let once = holes(&f.text);
        drills += once.len();
        let mut want: Vec<_> = copies.iter().flat_map(|&c| expect(&once, c)).collect();
        want.sort();
        assert_eq!(holes(&text(&after, &f.name)), want, "{}", f.name);
    }
    assert!(drills > 0, "the source has holes");

    let flashes = |gerber: &str| ticad_fab::gerber_read::read_flashes(gerber).iter().map(|f| (um(f.x_mm), um(f.y_mm))).collect::<Vec<_>>();
    for (layer, partner) in [("F_Cu.gbr", "B_Cu.gbr"), ("B_Cu.gbr", "F_Cu.gbr"), ("F_Mask.gbr", "B_Mask.gbr")] {
        let (same, other) = (flashes(&text(&before, layer)), flashes(&text(&before, partner)));
        assert!(!same.is_empty() && !other.is_empty(), "{layer}");
        let mut want = expect(&same, copies[0]);
        want.extend(expect(&other, copies[1]));
        want.sort();
        let mut got = flashes(&text(&after, layer));
        got.sort();
        assert_eq!(got, want, "{layer}");
    }

    // One placement row for each copy of each part, on the copy's side and at its position.
    let rows = |csv: &str| {
        csv.lines()
            .skip(1)
            .map(|l| {
                // A quoted value may hold commas, so the last columns are counted from the end.
                let c: Vec<&str> = l.rsplit(',').collect();
                let reference = l.split(',').next().unwrap().trim_matches('"').to_owned();
                (reference, (um(c[3].parse().unwrap()), um(c[2].parse().unwrap())), c[0].to_owned())
            })
            .collect::<Vec<_>>()
    };
    let once = rows(&text(&before, "pos.csv"));
    assert!(!once.is_empty());
    let mut want = Vec::new();
    for (id, &copy) in copies.iter().enumerate() {
        for (reference, at, side) in &once {
            let side = match (copy.3, side.as_str()) {
                (true, "top") => "bottom",
                (true, _) => "top",
                (false, s) => s,
            };
            want.push((format!("{reference}_{}", id + 1), moved(*at, copy), side.to_owned()));
        }
    }
    want.sort();
    let mut got = rows(&text(&after, "pos.csv"));
    got.sort();
    assert_eq!(got, want);
}
