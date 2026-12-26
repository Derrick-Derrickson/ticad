//! T4.035: the Review Markup layer. A reviewer's arrows, shapes and text go on a user layer whose
//! function marks it as review markup, and no fabrication output plots that layer. Boards are
//! written into a temp dir that is removed on drop: nothing here touches the corpus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::ops::{BoardPart, ItemRef, Op};
use ticad_edit::commands::registry;
use ticad_edit::markup::{self, is_markup_commit};
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_fab::framework::{Registry as Outputs, Settings, Snapshot};
use ticad_model::annot::{Dimension, Leader, Table, TextItem};
use ticad_model::group::Group;
use ticad_model::layerdefs::REVIEW_MARKUP_FUNCTION;
use ticad_model::{Board, Item, ItemKind, LayerId, Point};
use ticad_render::overlay::{GlyphKind, OverlayList, OverlayPrimitive, StrokePattern};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (uuid "pad-1"))
    (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-2")))
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "seg-1")))
"#;

/// One command per graphic tool: arrow, line, rectangle, circle, polygon and text.
const MARKUP: [(&str, &str); 6] = [
    ("markup.arrow", "markup.arrow 2,2 12,2"),
    ("markup.line", "markup.line 2,4 12,4"),
    ("markup.rect", "markup.rect 2,6 12,9"),
    ("markup.circle", "markup.circle 20,20 3"),
    ("markup.polygon", "markup.polygon \"25,25 30,25 30,28\""),
    ("markup.text", "markup.text \"check this\" 15mm 15mm"),
];

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_markup_{}_{tag}", std::process::id()));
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

fn open(path: &Path) -> (Arc<Registry>, Engine) {
    let reg = Arc::new(registry());
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    e.open(path).unwrap();
    (reg, e)
}

fn engine(tag: &str) -> (TempDir, PathBuf, Arc<Registry>, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let (reg, e) = open(&path);
    (dir, path, reg, e)
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> String {
    let (id, params) = ticad_edit::tl::parse_line(reg, line).unwrap_or_else(|x| panic!("{line}: {x}")).expect("a command line");
    let r = reg.invoke(e, &id, params);
    assert!(!r.is_error, "{line}: {}", r.text);
    r.text
}

fn board(e: &Engine) -> &Board {
    e.board().unwrap()
}

/// How many graphics and texts sit on `layer`.
fn on_layer(b: &Board, layer: LayerId) -> (usize, usize) {
    (b.graphics.iter().filter(|g| g.layer == layer).count(), b.texts.iter().filter(|t| t.layer == layer).count())
}

fn visible(reg: &Registry, layer: LayerId) -> bool {
    reg.appearance().get().is_layer_visible(layer)
}

// req: REQ_RUL_202
#[test]
fn req_rul_202_reviewer_draws_arrows_shapes_text_on_markup_layer_and_toggles_it() {
    let (_dir, path, reg, mut e) = engine("202");
    assert_eq!(board(&e).review_markup_layer(), None);
    for (_, line) in MARKUP {
        run(&reg, &mut e, line);
    }
    let layer = board(&e).review_markup_layer().expect("the first markup adds the layer");
    assert!(!layer.is_copper() && layer.0 > LayerId::RESCUE.0, "a user layer: {layer}");
    assert_eq!(board(&e).layer_name(layer), markup::LAYER_NAME);
    assert_eq!(board(&e).layers.iter().filter(|d| d.function.as_deref() == Some(REVIEW_MARKUP_FUNCTION)).count(), 1);
    // The arrow is a shaft and two head strokes; line, rectangle, circle and polygon are one each.
    assert_eq!(on_layer(board(&e), layer), (7, 1));
    assert!(visible(&reg, layer), "drawing shows the layer");

    // The general graphic and text tools draw on the layer too.
    run(&reg, &mut e, &format!("draw.line {} 1,1 2,2", layer.name()));
    run(&reg, &mut e, &format!("text.add text=note x=1mm y=1mm layer={}", layer.name()));
    assert_eq!(on_layer(board(&e), layer), (8, 2));

    // The layer is an ordinary board layer, which is what the layer panel lists and toggles; the
    // command does the same from tl and MCP.
    run(&reg, &mut e, "markup.toggle");
    assert!(!visible(&reg, layer));
    run(&reg, &mut e, "markup.toggle");
    assert!(visible(&reg, layer));
    run(&reg, &mut e, "markup.toggle false");
    assert!(!visible(&reg, layer));
    run(&reg, &mut e, "markup.toggle true");

    // Shape and stroke pattern mark it, not colour alone (UIG-045, UIG-133).
    let mut list = OverlayList::new();
    markup::overlay(board(&e), &reg.appearance().get(), &mut list);
    let dashed = |p: &OverlayPrimitive| {
        matches!(
            p,
            OverlayPrimitive::Line { pattern: StrokePattern::Dashed { .. }, .. }
                | OverlayPrimitive::Polyline { pattern: StrokePattern::Dashed { .. }, .. }
                | OverlayPrimitive::Rect { pattern: StrokePattern::Dashed { .. }, .. }
                | OverlayPrimitive::Circle { pattern: StrokePattern::Dashed { .. }, .. }
        )
    };
    assert_eq!(list.primitives.iter().filter(|p| dashed(p)).count(), 8);
    let glyphs = list.primitives.iter().filter(|p| matches!(p, OverlayPrimitive::GlyphMarker { kind: GlyphKind::Square, .. })).count();
    assert_eq!(glyphs, 2);
    assert_eq!(list.len(), 10);
    run(&reg, &mut e, "markup.toggle false");
    list.clear();
    markup::overlay(board(&e), &reg.appearance().get(), &mut list);
    assert!(list.is_empty(), "a hidden layer has no overlay");

    // The function is saved with the board.
    e.save(Some(&path)).unwrap();
    let (_, again) = open(&path);
    assert_eq!(board(&again).review_markup_layer(), Some(layer));
    assert_eq!(on_layer(board(&again), layer), (8, 2));
}

#[test]
fn markup_is_one_undo_step_and_takes_a_free_name() {
    let (_dir, _path, reg, mut e) = engine("undo");
    run(&reg, &mut e, "layer.add_user \"Review Markup\" note");
    let other = board(&e).layer_by_name(markup::LAYER_NAME).unwrap();
    run(&reg, &mut e, "markup.arrow 0,0 10,0");
    let layer = board(&e).review_markup_layer().unwrap();
    assert_ne!(layer, other, "a layer that only has the name is not the markup layer");
    assert_eq!(board(&e).layer_name(layer), "Review Markup 2");
    run(&reg, &mut e, "edit.undo");
    assert_eq!(board(&e).review_markup_layer(), None);
    assert_eq!(board(&e).graphics.iter().filter(|g| g.layer == layer).count(), 0);
}

#[test]
fn markup_refuses_bad_input() {
    let (_dir, _path, reg, mut e) = engine("bad");
    let before = board(&e).layers.clone();
    for (id, params) in [
        ("markup.arrow", Params::new().text("start", "1,1").text("end", "1,1")),
        ("markup.line", Params::new().text("start", "nowhere").text("end", "1,1")),
        ("markup.circle", Params::new().text("center", "1,1").with("radius", Value::Length(0))),
        ("markup.polygon", Params::new().text("points", "1,1 2,2")),
        ("markup.polygon", Params::new().text("points", "1,1 nan,2 3,4")),
        ("markup.line", Params::new().text("start", "nan,0").text("end", "1,1")),
        ("markup.arrow", Params::new().text("start", "-1e300,0").text("end", "1e300,0")),
        ("markup.text", Params::new().text("text", "")),
    ] {
        assert!(reg.invoke(&mut e, id, params).is_error, "{id} accepted bad input");
    }
    assert_eq!(board(&e).layers, before, "a refused command adds no layer");
    assert!(run(&reg, &mut e, "markup.toggle").contains("no review markup"));
}

/// Every file of every generator the engine registers, and the Gerbers again with the documentation layers
/// and with `extra` layers added to each file.
fn all_outputs(e: &Engine, b: &Board, extra: &[LayerId]) -> Vec<(String, Vec<u8>)> {
    let generators = e.output_registry(&[]).unwrap();
    let snapshot = Snapshot::new(Arc::new(b.clone()), "b");
    let mut runs: Vec<(String, Settings)> = generators.ids().map(|id| (id.to_owned(), Settings::new())).collect();
    for table in ["documentation = true".to_owned(), format!("add_to_all = [{}]", quoted(extra))] {
        let table: toml::Table = toml::from_str(&table).unwrap();
        runs.push(("gerber".into(), Settings::from_map(table.into_iter().collect())));
    }
    let mut out = Vec::new();
    for (i, (id, settings)) in runs.iter().enumerate() {
        let mut sink = Default::default();
        // A generator that needs settings of its own (a BOM template) refuses both boards alike.
        match generators.get(id).unwrap().generate(&snapshot, settings, &mut sink) {
            Ok(()) => out.extend(sink.into_files().into_iter().map(|f| (format!("{i}:{}", f.name), f.bytes))),
            Err(err) => out.push((format!("{i}:{id}:error"), err.into_bytes())),
        }
    }
    out
}

fn ext(exporter: &str) -> &'static str {
    ticad_interop::export::ExporterRegistry::with_builtins().get(exporter).unwrap().extension()
}

fn quoted(layers: &[LayerId]) -> String {
    layers.iter().map(|l| format!("\"{}\"", l.name())).collect::<Vec<_>>().join(", ")
}

#[test]
fn markup_layer_absent_from_every_fabrication_output() {
    let (_dir, _path, reg, mut e) = engine("fab");
    let plain = board(&e).clone();
    for (_, line) in MARKUP {
        run(&reg, &mut e, line);
    }
    let layer = board(&e).review_markup_layer().unwrap();
    // Renamed, to show that the function and not the name keeps it out.
    run(&reg, &mut e, &format!("layer.rename {} Fab-notes", layer.name()));
    let marked = board(&e).clone();

    let with = all_outputs(&e, &marked, &[layer]);
    let without = all_outputs(&e, &plain, &[layer]);
    let failed: Vec<&String> = with.iter().map(|f| &f.0).filter(|n| n.contains(":gerber") && n.ends_with(":error")).collect();
    assert!(failed.is_empty(), "a Gerber run compared nothing: {failed:?}");
    for id in ["altium", "pcad", "dsn"] {
        assert!(with.iter().any(|f| f.0.ends_with(&format!(":b.{}", ext(id)))), "{id} wrote no design file");
    }
    assert!(with.len() > 10, "{}", with.len());
    assert_eq!(with.iter().map(|f| &f.0).collect::<Vec<_>>(), without.iter().map(|f| &f.0).collect::<Vec<_>>());
    for (a, b) in with.iter().zip(&without) {
        assert_eq!(String::from_utf8_lossy(&a.1), String::from_utf8_lossy(&b.1), "{} holds markup", a.0);
    }
    assert_eq!(ticad_fab::gerber_layer(&marked, layer, "b"), ticad_fab::gerber_layer(&plain, layer, "b"));

    // A file composed of the markup layer alone is not written.
    let table: toml::Table = toml::from_str(&format!("files = [{{ name = \"m\", layers = [\"{}\"] }}]", layer.name())).unwrap();
    let settings = Settings::from_map(table.into_iter().collect());
    let mut sink = Default::default();
    let snapshot = Snapshot::new(Arc::new(marked.clone()), "b");
    Outputs::with_defaults().get("gerber").unwrap().generate(&snapshot, &settings, &mut sink).unwrap();
    assert!(sink.into_files().is_empty());

    // The control: the same drawing on a layer with another function is plotted.
    let mut note = marked;
    note.set_layer_function(layer, "note").unwrap();
    assert_ne!(ticad_fab::gerber_layer(&note, layer, "b"), ticad_fab::gerber_layer(&plain, layer, "b"));
}

/// Markup of the kinds the markup tools do not draw, put on the layer by hand: the output-job
/// exporters leave each one out too.
#[test]
fn markup_layer_absent_from_exporter_steps_whatever_is_drawn_on_it() {
    let (_dir, _path, reg, mut e) = engine("kinds");
    let plain = board(&e).clone();
    for (_, line) in MARKUP {
        run(&reg, &mut e, line);
    }
    let layer = board(&e).review_markup_layer().unwrap();
    let mut marked = board(&e).clone();
    let graphic = marked.graphics.iter().find(|g| g.layer == layer).unwrap().clone();
    let text = marked.texts.iter().find(|t| t.layer == layer).unwrap().clone();
    marked.dimensions.push(Dimension { uuid: "dim-m".into(), layer, last: [Point::ZERO, Point::new(5_000_000, 0)], ..Dimension::default() });
    marked.tables.push(Table { uuid: "table-m".into(), layer, ..Table::default() });
    let callout = TextItem { uuid: "leader-m".into(), ..text };
    marked.leaders.push(Leader { uuid: "leader-m".into(), target: None, callout, last: Point::ZERO });
    let ids: Vec<_> = marked.footprints.iter_ids().map(|(id, _)| id).collect();
    marked.footprints.for_each_mut(&ids, |_, fp| {
        fp.graphics.push(graphic.clone());
        fp.pads.iter_mut().for_each(|p| p.layers.insert(layer));
    });
    marked.add_group(Group { name: "review".into(), uuid: "group-m".into(), members: vec![graphic.uuid.clone()] }).unwrap();

    let exports = |b: &Board| -> Vec<(String, Vec<u8>)> {
        let generators = e.output_registry(&[]).unwrap();
        let snapshot = Snapshot::new(Arc::new(b.clone()), "b");
        let mut out = Vec::new();
        for id in ["altium", "pcad", "dsn"] {
            let mut sink = Default::default();
            generators.get(id).unwrap().generate(&snapshot, &Settings::new(), &mut sink).unwrap();
            out.extend(sink.into_files().into_iter().map(|f| (f.name, f.bytes)));
        }
        out
    };
    let (with, without) = (exports(&marked), exports(&plain));
    assert_eq!(with.iter().map(|f| &f.0).collect::<Vec<_>>(), without.iter().map(|f| &f.0).collect::<Vec<_>>());
    for (a, b) in with.iter().zip(&without) {
        assert_eq!(String::from_utf8_lossy(&a.1), String::from_utf8_lossy(&b.1), "{} holds markup", a.0);
    }
}

#[test]
fn markup_allowed_in_read_only_session_kind() {
    let (_dir, _path, reg, mut e) = engine("kind");
    let changes = e.s_mut().unwrap().subscribe();
    for (id, line) in MARKUP {
        let before = board(&e).clone();
        run(&reg, &mut e, line);
        let commits: Vec<_> = changes.try_iter().collect();
        assert!(!commits.is_empty(), "{id} made no commit");
        let ops: Vec<Op> = commits.iter().flat_map(|c| c.ops.iter().cloned()).collect();
        assert!(is_markup_commit(&before, &ops), "{id}: {ops:?}");
    }

    // Anything that touches the design is not of the review kind.
    let b = board(&e).clone();
    let markup_item = b.graphics.iter().find(|g| Some(g.layer) == b.review_markup_layer()).unwrap().clone();
    let mut moved = markup_item.clone();
    moved.layer = LayerId::F_SILKS;
    let mut layers = b.layers.clone();
    layers[0].user_name = Some("Top".into());
    let mut unmarked = b.layers.clone();
    unmarked.retain(|d| Some(d.id) != b.review_markup_layer());
    for op in [
        Op::Add(Item::Graphic(moved.clone())),
        Op::Replace(Item::Graphic(moved)),
        Op::Remove(ItemRef::new(ItemKind::Graphic, "edge-1")),
        Op::RemoveTrack { uuid: "seg-1".into() },
        Op::SetBoardPart(BoardPart::Layers(layers)),
        Op::SetBoardPart(BoardPart::Layers(unmarked)),
    ] {
        assert!(!is_markup_commit(&b, std::slice::from_ref(&op)), "{op:?}");
    }
    assert!(is_markup_commit(&b, &[Op::Remove(ItemRef::new(ItemKind::Graphic, &markup_item.uuid))]));

    // The markup commit path itself refuses a design edit.
    let edit = Op::RemoveTrack { uuid: "seg-1".into() };
    assert!(markup::commit(&mut e, vec![edit]).is_err());
    assert_eq!(board(&e).tracks.iter().count(), 1);

    // A read-only session accepts every markup command, its undo and redo, and no design edit.
    let (_dir, _path, reg, mut e) = engine("readonly");
    e.s_mut().unwrap().set_read_only();
    for (_, line) in MARKUP {
        run(&reg, &mut e, line);
    }
    run(&reg, &mut e, "markup.toggle");
    let marked = board(&e).graphics.len();
    let texts = board(&e).texts.len();
    run(&reg, &mut e, "edit.undo");
    assert_eq!(board(&e).texts.len(), texts - 1, "the last markup command added a text");
    run(&reg, &mut e, "edit.redo");
    assert_eq!(board(&e).texts.len(), texts);
    assert_eq!(board(&e).graphics.len(), marked);
    let line = "draw.line Dwgs.User 0,0 5,5";
    let (id, params) = ticad_edit::tl::parse_line(&reg, line).unwrap().unwrap();
    let refused = reg.invoke(&mut e, &id, params);
    assert!(refused.is_error && refused.text.contains(ticad_core::READ_ONLY_REASON), "{}", refused.text);
    assert_eq!(board(&e).graphics.len(), marked);
}
