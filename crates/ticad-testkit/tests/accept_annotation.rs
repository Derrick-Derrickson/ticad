//! T1.143 acceptance: text, dimensions, tables and barcodes placed by command. Each test runs
//! its command through the parity kit (registry, tl and MCP must save the same board) on a copy
//! of a corpus board in a temporary directory, which is removed when the test ends.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_core::Op;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::annot::{Anchor, ArrowKind, DimKind, TextOrientation};
use ticad_model::board::Board;
use ticad_model::units::Point;
use ticad_testkit::{corpus, parity};

/// A temporary directory, removed with its contents when the guard drops.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_accept_annot_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the corpus board `name` in `dir`, with `extra` inserted before the closing
/// parenthesis of the board (board-level items the corpus does not have).
fn copy_board(dir: &TempDir, name: &str, extra: &str) -> PathBuf {
    let text = std::fs::read_to_string(corpus(name)).expect("corpus board readable");
    let close = text.rfind(')').expect("board ends with a parenthesis");
    let text = format!("{}{extra}{}", &text[..close], &text[close..]);
    let path = dir.0.join(format!("{name}.kicad_pcb"));
    std::fs::write(&path, text).expect("copy written");
    path
}

/// A circle on Edge.Cuts with a fixed uuid, added to the board copy.
const CIRCLE_UUID: &str = "5a1c0e11-2b3d-4c5e-8f60-718293a4b5c6";
fn circle() -> String {
    format!("(gr_circle (center 150 100) (end 155 100) (stroke (width 0.1) (type default)) (fill none) (layer \"Edge.Cuts\") (uuid \"{CIRCLE_UUID}\"))")
}

fn open(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(path)
        .unwrap_or_else(|err| panic!("open {}: {}", path.display(), err.0));
    e.set_dispatch(Arc::new(registry()));
    e
}

/// The first footprint with two pads: its reference and the numbers of its first two pads.
fn two_pads(e: &Engine) -> (String, String, String) {
    let b = e.board().expect("board open");
    let f = b
        .footprints
        .iter()
        .find(|f| f.pads.len() >= 2)
        .expect("a footprint with two pads");
    (
        f.reference.clone(),
        f.pads[0].number.clone(),
        f.pads[1].number.clone(),
    )
}

/// Two footprints with different references, each with a pad: (reference, pad number) of each.
fn two_footprints(e: &Engine) -> (String, String, String, String) {
    let b = e.board().expect("board open");
    let mut found: Vec<(String, String)> = Vec::new();
    for f in b.footprints.iter() {
        if let Some(p) = f.pads.first() {
            if !found.iter().any(|(r, _)| *r == f.reference) {
                found.push((f.reference.clone(), p.number.clone()));
            }
        }
        if found.len() == 2 {
            break;
        }
    }
    assert_eq!(found.len(), 2, "two footprints with pads");
    let (r1, n1) = found[0].clone();
    let (r2, n2) = found[1].clone();
    (r1, n1, r2, n2)
}

/// The position of pad `number` of the footprint `reference`.
fn pad_pos(b: &Board, reference: &str, number: &str) -> Point {
    let f = b
        .footprints
        .iter()
        .find(|f| f.reference == reference)
        .expect("the footprint");
    f.pads
        .iter()
        .find(|p| p.number == number)
        .expect("the pad")
        .pos
}

/// The uuid of the first board graphic on Edge.Cuts (a line, whose vertex 0 is an outline corner).
fn outline_uuid(e: &Engine) -> String {
    let b = e.board().expect("board open");
    let layer = e.layer("Edge.Cuts").expect("Edge.Cuts layer");
    b.graphics
        .iter()
        .find(|g| g.layer == layer && !g.uuid.is_empty())
        .expect("an outline graphic")
        .uuid
        .clone()
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn mm(v: f64) -> Value {
    Value::Length((v * 1_000_000.0) as i64)
}

fn invoke_ok(e: &mut Engine, id: &str, p: Params) -> String {
    let r = e.invoke(id, p);
    assert!(!r.is_error, "{id} refused: {}", r.text);
    r.text
}

// req: REQ_BRD_230
#[test]
fn req_brd_230_place_text_and_table_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let text_params = Params::new()
        .with("text", text("REV A"))
        .with("x", mm(10.0))
        .with("y", mm(5.0))
        .with("layer", text("Cmts.User"));
    parity(&path, "text.add", text_params.clone());
    let table_params = Params::new()
        .with("rows", Value::Int(3))
        .with("cols", Value::Int(2))
        .with("x", mm(20.0))
        .with("y", mm(5.0))
        .with("layer", text("Dwgs.User"));
    parity(&path, "table.add", table_params.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "text.add", text_params);
    invoke_ok(&mut e, "table.add", table_params);
    let b = e.board().expect("board open");
    let t = b
        .texts
        .iter()
        .find(|t| t.text == "REV A")
        .expect("the added text");
    assert_eq!(
        e.layer("Cmts.User").unwrap(),
        t.layer,
        "the text is on the requested layer"
    );
    let tb = b.tables.iter().next().expect("the added table");
    assert_eq!(
        (tb.rows(), tb.columns()),
        (3, 2),
        "the table has the requested rows and columns"
    );
}

// req: REQ_OUT_101
#[test]
fn req_out_101_place_linear_dimension_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let (ref1, n1, ref2, n2) = two_footprints(&open(&path));
    for kind in ["aligned", "horizontal", "vertical"] {
        let p = Params::new()
            .with("kind", text(kind))
            .with("from", text(&format!("{ref1}.{n1}")))
            .with("to", text(&format!("{ref2}.{n2}")))
            .with("height", mm(2.0));
        parity(&path, "dimension.add", p.clone());

        let mut e = open(&path);
        invoke_ok(&mut e, "dimension.add", p);
        let (before, moved_to) = {
            let b = e.board().expect("board open");
            let d = b.dimensions.iter().next().expect("the added dimension");
            assert_eq!(d.kind, kind_of(kind), "{kind}: the requested kind");
            assert!(d.layout(b).anchored, "{kind}: both ends resolve");
            let fp = b.footprints.iter().find(|f| f.reference == ref2).expect("second footprint");
            (
                check_measure(b, kind, &ref1, &n1, &ref2, &n2),
                (fp.pos, fp.angle),
            )
        };
        // Move the second footprint by 1 mm in x and 2 mm in y: the dimension follows its pad.
        let (pos, angle) = moved_to;
        let new_pos = Point::new(pos.x + 1_000_000, pos.y + 2_000_000);
        e.apply(vec![Op::PlaceFootprint { reference: ref2.clone(), pos: new_pos, angle }])
            .expect("the footprint moves");
        let b = e.board().expect("board open");
        let after = check_measure(b, kind, &ref1, &n1, &ref2, &n2);
        assert_ne!(before, after, "{kind}: the measurement follows the moved pad");
    }
}

fn kind_of(name: &str) -> DimKind {
    match name {
        "aligned" => DimKind::Aligned,
        "horizontal" => DimKind::Horizontal,
        _ => DimKind::Vertical,
    }
}

/// The value the dimension shows now, checked against the pad positions it measures.
fn check_measure(b: &Board, kind: &str, r1: &str, n1: &str, r2: &str, n2: &str) -> i64 {
    let d = b.dimensions.iter().next().expect("the dimension");
    let m = d.measure(b).expect("both ends resolve");
    let (p1, p2) = (pad_pos(b, r1, n1), pad_pos(b, r2, n2));
    let (dx, dy) = ((p2.x - p1.x).abs(), (p2.y - p1.y).abs());
    let want = match kind {
        "horizontal" => dx,
        "vertical" => dy,
        _ => ((dx as f64).hypot(dy as f64)).round() as i64,
    };
    assert!((m - want).abs() <= 1, "{kind} measures {m} nm, the pads are {want} nm apart");
    m
}

// req: REQ_BRD_223
#[test]
fn req_brd_223_place_radius_dimension_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", &circle());
    let p = Params::new()
        .with("kind", text("radius"))
        .with("from", text(&format!("{CIRCLE_UUID}.centre")));
    parity(&path, "dimension.add", p.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "dimension.add", p);
    let b = e.board().expect("board open");
    let d = b.dimensions.iter().next().expect("the added dimension");
    assert_eq!(d.kind, ticad_model::annot::DimKind::Radius);
    assert!(d.layout(b).anchored, "the radius follows its circle");
}

// req: REQ_BRD_223
#[test]
fn req_brd_223_place_diameter_dimension_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", &circle());
    let p = Params::new()
        .with("kind", text("diameter"))
        .with("from", text(&format!("{CIRCLE_UUID}.centre")));
    parity(&path, "dimension.add", p.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "dimension.add", p);
    let b = e.board().expect("board open");
    let d = b.dimensions.iter().next().expect("the added dimension");
    assert_eq!(d.kind, DimKind::Diameter);
    // The circle has a 5 mm radius; the default rim lies on it, so the diameter is 10 mm to
    // within a micrometre.
    let m = d.measure(b).expect("the diameter measures");
    assert!(
        (m - 10_000_000).abs() <= 1_000,
        "diameter {m} nm is 10 mm"
    );
    assert!(d.layout(b).anchored, "the diameter follows its circle");
}

// req: REQ_OUT_110
#[test]
fn req_out_110_place_centre_mark_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", &circle());
    let p = Params::new().with("centre", text(&format!("{CIRCLE_UUID}.centre")));
    parity(&path, "dimension.centre_mark", p.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "dimension.centre_mark", p);
    let b = e.board().expect("board open");
    let d = b.dimensions.iter().next().expect("the centre mark");
    assert_eq!(d.kind, ticad_model::annot::DimKind::CentreMark);
}

// req: REQ_OUT_114
#[test]
fn req_out_114_place_ordinate_dimensions_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let (datum, reference, a) = {
        let e = open(&path);
        let (reference, a, _) = two_pads(&e);
        (outline_uuid(&e), reference, a)
    };
    for kind in ["ordinate_x", "ordinate_y"] {
        let p = Params::new()
            .with("kind", text(kind))
            .with("from", text(&format!("{datum}.0")))
            .with("to", text(&format!("{reference}.{a}")));
        parity(&path, "dimension.add", p.clone());

        let mut e = open(&path);
        invoke_ok(&mut e, "dimension.add", p);
        let b = e.board().expect("board open");
        let d = b.dimensions.iter().next().expect("the ordinate dimension");
        let want_kind = if kind == "ordinate_x" { DimKind::OrdinateX } else { DimKind::OrdinateY };
        assert_eq!(d.kind, want_kind, "{kind}: the requested kind");
        // The value is the pad's distance from the datum (the outline corner), signed, on the
        // chosen axis.
        let origin = Anchor::Vertex { uuid: datum.clone(), index: 0 }
            .resolve(b)
            .expect("the datum corner");
        let pad = pad_pos(b, &reference, &a);
        let want = if kind == "ordinate_x" { pad.x - origin.x } else { pad.y - origin.y };
        assert_eq!(d.measure(b), Some(want), "{kind} measures from the datum");
    }
}

// req: REQ_OUT_103
#[test]
fn req_out_103_set_dimension_units_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let (reference, a, c) = two_pads(&open(&path));
    let add = Params::new()
        .with("kind", text("aligned"))
        .with("from", text(&format!("{reference}.{a}")))
        .with("to", text(&format!("{reference}.{c}")));
    let uuid = {
        let mut e = open(&path);
        let r = invoke_ok(&mut e, "dimension.add", add.clone());
        r.rsplit(' ').next().expect("the uuid").to_owned()
    };
    // Both the dimension and its settings are changed through object.set, on a copy that already
    // holds the dimension.
    let with_dim = {
        let mut e = open(&path);
        e.invoke("dimension.add", add);
        let saved = ticad_testkit::saved_bytes(&mut e);
        let p2 = dir.0.join("with_dim.kicad_pcb");
        std::fs::write(&p2, saved).expect("copy written");
        p2
    };
    let set = Params::new()
        .with("target", text(&uuid))
        .with("props", text("Unit=mil Precision=2 Prefix=R Suffix=mm"));
    parity(&with_dim, "object.set", set.clone());

    let mut e = open(&with_dim);
    invoke_ok(&mut e, "object.set", set);
    let b = e.board().expect("board open");
    let d = b
        .dimensions
        .iter()
        .find(|d| d.uuid == uuid)
        .expect("the dimension");
    assert_eq!(d.style.unit, ticad_model::numeric::LengthUnit::Mil);
    assert_eq!(d.style.precision, Some(2));
    assert_eq!(
        (d.style.prefix.as_str(), d.style.suffix.as_str()),
        ("R", "mm")
    );
}

// req: REQ_BRD_232
#[test]
fn req_brd_232_place_barcode_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    for layer in ["F.SilkS", "F.Cu"] {
        let p = Params::new()
            .with("kind", text("qrcode"))
            .with("content", text("REV-1"))
            .with("x", mm(2.0))
            .with("y", mm(2.0))
            .with("layer", text(layer));
        parity(&path, "barcode.add", p.clone());
        let mut e = open(&path);
        invoke_ok(&mut e, "barcode.add", p);
        let b = e.board().expect("board open");
        let bc = b.barcodes.iter().next().expect("the added barcode");
        assert_eq!(
            bc.layer,
            e.layer(layer).unwrap(),
            "the barcode is on {layer}"
        );
    }
}

// req: REQ_OUT_126
#[test]
fn req_out_126_place_qr_code_with_variable_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let p = Params::new()
        .with("kind", text("qrcode"))
        .with("content", text("SN-${REVISION}"))
        .with("x", mm(2.0))
        .with("y", mm(2.0));
    parity(&path, "barcode.add", p.clone());
    let mut e = open(&path);
    invoke_ok(&mut e, "barcode.add", p);
    let b = e.board().expect("board open");
    let bc = b.barcodes.iter().next().expect("the added barcode");
    assert_eq!(
        bc.content, "SN-${REVISION}",
        "the content keeps its variable"
    );
}

// req: REQ_OUT_106
#[test]
fn req_out_106_set_default_dimension_style_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let set = Params::new().with("target", text("design")).with(
        "props",
        text("dimension.unit=mil dimension.precision=3 dimension.prefix=R dimension.arrow=tick dimension.arrow_size=2mm dimension.text_size=3mm dimension.text_offset=0.5mm dimension.text_orientation=horizontal"),
    );
    parity(&path, "object.set", set.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "object.set", set);
    // A dimension added afterwards takes the new defaults, text and arrow included.
    let added = invoke_ok(
        &mut e,
        "object.add",
        Params::new().with("kind", text("dimension")),
    );
    let uuid = added.rsplit(' ').next().expect("the uuid").to_owned();
    let b = e.board().expect("board open");
    let d = b
        .dimensions
        .iter()
        .find(|d| d.uuid == uuid)
        .expect("the added dimension");
    assert_eq!(d.style.unit, ticad_model::numeric::LengthUnit::Mil);
    assert_eq!(d.style.precision, Some(3));
    assert_eq!(d.style.prefix, "R");
    assert_eq!(d.style.arrow, ArrowKind::Tick, "the arrow kind");
    assert_eq!(d.style.arrow_size, 2_000_000, "the arrow size");
    assert_eq!(d.style.text_size, 3_000_000, "the text size");
    assert_eq!(d.style.text_offset, 500_000, "the text offset");
    assert_eq!(d.style.text_orientation, TextOrientation::Horizontal, "the text orientation");
}

// req: REQ_OUT_106
#[test]
fn req_out_106_radial_and_centre_mark_take_default_style() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", &circle());
    let set = Params::new()
        .with("target", text("design"))
        .with("props", text("dimension.unit=mil dimension.arrow=tick"));
    let radius = Params::new()
        .with("kind", text("radius"))
        .with("from", text(&format!("{CIRCLE_UUID}.centre")));
    let mark = Params::new().with("centre", text(&format!("{CIRCLE_UUID}.centre")));
    let mut e = open(&path);
    invoke_ok(&mut e, "object.set", set);
    invoke_ok(&mut e, "dimension.add", radius);
    invoke_ok(&mut e, "dimension.centre_mark", mark);
    let b = e.board().expect("board open");
    assert_eq!(b.dimensions.iter().count(), 2, "the radius and the centre mark");
    for d in b.dimensions.iter() {
        assert_eq!(d.style.unit, ticad_model::numeric::LengthUnit::Mil, "{:?} takes the unit", d.kind);
        assert_eq!(d.style.arrow, ArrowKind::Tick, "{:?} takes the arrow", d.kind);
    }
}

// req: REQ_BRD_226
#[test]
fn req_brd_226_place_leader_by_command() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let (reference, a, _) = two_pads(&open(&path));
    let p = Params::new()
        .with("target", text(&format!("{reference}.{a}")))
        .with("text", text("Pin 1"))
        .with("x", mm(30.0))
        .with("y", mm(30.0));
    parity(&path, "leader.add", p.clone());

    let mut e = open(&path);
    invoke_ok(&mut e, "leader.add", p);
    let b = e.board().expect("board open");
    let l = b.leaders.iter().next().expect("the added leader");
    assert_eq!(l.callout_text(b), "Pin 1", "the callout text");
    let lay = l.layout(b);
    assert!(lay.anchored, "the arrow is anchored to the pad");
    assert!(!lay.lines.is_empty(), "the arrow is drawn");
    assert_eq!(
        l.target.as_ref().and_then(|t| t.resolve(b)),
        Some(pad_pos(b, &reference, &a)),
        "the arrow tip is the pad centre"
    );
}

#[test]
fn table_add_generated_creates_table_with_source() {
    let dir = TempDir::new();
    let path = copy_board(&dir, "pic_programmer", "");
    let p = Params::new()
        .with("source", text("stack"))
        .with("x", mm(20.0))
        .with("y", mm(30.0));
    parity(&path, "table.add_generated", p.clone());
    let mut e = open(&path);
    invoke_ok(&mut e, "table.add_generated", p);
    let b = e.board().expect("board open");
    let t = b.tables.iter().next().expect("the generated table");
    assert_eq!(t.source, ticad_model::annot::TableSource::LayerStack);
}
