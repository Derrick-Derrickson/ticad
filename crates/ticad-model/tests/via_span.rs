//! T1.080: permitted via spans on the layer stack.
//!
//! Spans name their layers by identity, so they stay valid when layers are reordered or renamed,
//! and they survive a save and a fresh load. The command surface that edits them is T1.1xx.

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::stack::{LayerUid, SpanError, StackKind, StackLayer, ViaKind, ViaSpan};
use ticad_model::*;

/// An 8-copper-layer board with no stackup node, so the default stack is used.
const BOARD8: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (8 "In3.Cu" signal) (10 "In4.Cu" signal) (12 "In5.Cu" signal) (14 "In6.Cu" signal) (2 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-via-span-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn uid(s: &Session, name: &str) -> LayerUid {
    s.board.stack.layer(name).unwrap().uid
}

fn span(name: &str, kind: ViaKind, from: LayerUid, to: LayerUid) -> ViaSpan {
    ViaSpan { name: name.to_owned(), kind, from, to }
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// req: REQ_BRD_040
#[test]
fn req_brd_040_permitted_via_spans() {
    let dir = Tmp::new("040");
    let p = dir.board();
    std::fs::write(&p, BOARD8).unwrap();
    let mut s = Session::open(&p).unwrap();
    let f = uid(&s, "F.Cu");
    let b = uid(&s, "B.Cu");
    let i1 = uid(&s, "In1.Cu");
    let i2 = uid(&s, "In2.Cu");
    let i3 = uid(&s, "In3.Cu");
    let i4 = uid(&s, "In4.Cu");
    let i5 = uid(&s, "In5.Cu");
    let i6 = uid(&s, "In6.Cu");
    let st = &mut s.board.stack;

    // One span of each kind, on an 8-layer stack (F.Cu, In1..In6, B.Cu from top to bottom).
    assert_eq!(st.add_span(span("through", ViaKind::Through, f, b)), Ok(()));
    assert_eq!(st.add_span(span("blind", ViaKind::Blind, f, i3)), Ok(()));
    assert_eq!(st.add_span(span("buried", ViaKind::Buried, i2, i5)), Ok(()));
    assert_eq!(st.add_span(span("micro", ViaKind::Micro, b, i6)), Ok(()));
    assert_eq!(st.add_span(span("stacked", ViaKind::StackedMicro, f, i2)), Ok(()));
    assert_eq!(st.add_span(span("staggered", ViaKind::StaggeredMicro, b, i5)), Ok(()));
    assert_eq!(st.spans.len(), 6);

    // Allowed spans answer in either order; the kind comes back with them.
    assert!(st.span_allowed(f, b));
    assert!(st.span_allowed(b, f));
    let through = st.spans_between(b, f);
    assert_eq!(through.len(), 1);
    assert_eq!((through[0].name.as_str(), through[0].kind), ("through", ViaKind::Through));
    assert_eq!(st.spans_between(i5, b)[0].kind, ViaKind::StaggeredMicro);

    // Pairs with no defined span are refused, including ones the geometry would allow.
    assert!(!st.span_allowed(f, i1));
    assert!(st.spans_between(i1, i4).is_empty());

    // Refused at definition time: wrong layer position for the kind, same layer, layers not in
    // the stack, a non-copper layer, a repeated name.
    assert_eq!(st.add_span(span("t2", ViaKind::Through, f, i3)), Err(SpanError::Geometry));
    assert_eq!(st.add_span(span("b2", ViaKind::Buried, f, i2)), Err(SpanError::Geometry));
    assert_eq!(st.add_span(span("m2", ViaKind::Micro, f, i2)), Err(SpanError::Geometry));
    assert_eq!(st.add_span(span("bl2", ViaKind::Blind, i1, i2)), Err(SpanError::Geometry));
    assert_eq!(st.add_span(span("same", ViaKind::Micro, f, f)), Err(SpanError::SameLayer));
    assert_eq!(st.add_span(span("gone", ViaKind::Blind, f, LayerUid(999))), Err(SpanError::MissingLayer));
    let silk = st.layer("F.SilkS").unwrap().uid;
    assert_eq!(st.add_span(span("silk", ViaKind::Blind, f, silk)), Err(SpanError::NotCopper));
    assert_eq!(st.add_span(span("through", ViaKind::Through, f, b)), Err(SpanError::DuplicateName));
    assert_eq!(st.spans.len(), 6);
    assert!(st.span_allowed(f, i3));

    // Round trip: saved, reloaded, and the same spans answer for the same layers.
    let saved = reload(&mut s, &p);
    let rs = &saved.stack.spans;
    assert_eq!(rs.len(), 6);
    let rf = saved.stack.layer("F.Cu").unwrap().uid;
    let rb = saved.stack.layer("B.Cu").unwrap().uid;
    let r_i5 = saved.stack.layer("In5.Cu").unwrap().uid;
    assert_eq!(saved.stack.spans_between(rb, rf)[0].kind, ViaKind::Through);
    assert_eq!(saved.stack.spans_between(r_i5, rb)[0].kind, ViaKind::StaggeredMicro);
    assert_eq!(rs.iter().map(|s| (s.name.clone(), s.kind)).collect::<Vec<_>>(), s.board.stack.spans.iter().map(|s| (s.name.clone(), s.kind)).collect::<Vec<_>>());

    // Identity: reordering and renaming layers keeps the spans on the same layers.
    let mut moved = saved.stack.clone();
    moved.layers.reverse();
    let mf = moved.layer("F.Cu").unwrap().uid;
    let mb = moved.layer("B.Cu").unwrap().uid;
    assert!(moved.span_allowed(mf, mb));
    moved.layer_mut("In2.Cu").unwrap().name = "Inner2".into();
    let i2_new = moved.layer("Inner2").unwrap().uid;
    assert!(moved.span_allowed(mf, i2_new));
    assert_eq!(moved.spans_between(mf, i2_new)[0].name, "stacked");
    assert_eq!(moved.spans.len(), 6);
}

// req: REQ_BRD_040
#[test]
fn req_brd_040_layers_added_by_api_have_identity_and_invalid_spans_survive_reload() {
    let dir = Tmp::new("040b");
    let p = dir.board();
    std::fs::write(&p, BOARD8).unwrap();
    let mut s = Session::open(&p).unwrap();
    // A layer added through the API gets an identity, and a span can name it.
    let extra = s.board.stack.insert_layer(0, StackLayer::new("F.Cu2", StackKind::Copper, 35_000));
    assert_ne!(extra, LayerUid(0));
    assert_eq!(s.board.stack.layer_by_uid(extra).unwrap().name, "F.Cu2");
    assert!(s.board.stack.layer_by_uid(LayerUid(0)).is_none());
    let b = uid(&s, "B.Cu");
    assert_eq!(s.board.stack.add_span(span("ext", ViaKind::Through, extra, b)), Ok(()));
    let saved = reload(&mut s, &p);
    assert_eq!(saved.stack.spans.len(), 1);
    assert!(saved.stack.invalid_spans().is_empty());
    let f2 = saved.stack.layer("F.Cu2").unwrap().uid;
    let sb = saved.stack.layer("B.Cu").unwrap().uid;
    assert!(saved.stack.span_allowed(f2, sb));
    // Moving B.Cu inward (identity kept) makes the through span no longer fit. The span is kept
    // and reported as invalid, and it no longer answers for the pair.
    let mut moved = saved.stack.clone();
    let idx = moved.layers.iter().position(|l| l.name == "B.Cu").unwrap();
    let bl = moved.layers.remove(idx);
    moved.layers.insert(5, bl);
    assert_eq!(moved.spans.len(), 1);
    assert!(moved.invalid_spans().iter().any(|(s, e)| s.name == "ext" && *e == SpanError::Geometry));
    assert!(!moved.span_allowed(f2, sb));
}
