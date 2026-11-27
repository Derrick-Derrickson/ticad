//! T1.154: silkscreen text in an outline font is checked with the outline the board file's render
//! cache gives (KiCad's own shape), not with the stroke font ticad draws it with.

use std::path::Path;

use ticad_geom::prim::Prim;
use ticad_geom::index::text_prims;
use ticad_model::units::{Point, Rect};

fn load(name: &str) -> ticad_model::Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(format!("{name}.kicad_pcb"));
    ticad_model::load(&p).unwrap().0
}

// req: REQ_BRD_230
// req: REQ_LIB_049
#[test]
fn silk_text_outline_uses_render_cache() {
    let b = load("tiny_tapeout/tinytapeout-demo");
    let cached: Vec<_> = b.texts.iter().filter(|t| t.outline.is_some()).collect();
    assert!(!cached.is_empty(), "tinytapeout has board texts with a render cache");
    for t in cached {
        let l = t.layout(Point::ZERO, 0.0);
        assert!(!l.outline.is_empty());
        // The text's bbox is the bbox of the render cache's polygons.
        let mut r = Rect::EMPTY;
        for p in l.outline.iter().flatten() {
            r.add_point(*p);
        }
        assert_eq!(l.bbox, [Point::new(r.min.x, r.min.y), Point::new(r.max.x, r.min.y), Point::new(r.max.x, r.max.y), Point::new(r.min.x, r.max.y)], "{}", t.text);
        // Silk checks take the same shape: filled polygons, not the stroke font's pen lines.
        let prims = text_prims(t);
        assert!(prims.iter().any(|p| matches!(p, Prim::Poly { .. })), "{}", t.text);
        assert!(!prims.iter().any(|p| matches!(p, Prim::Cap { .. })), "{}", t.text);
    }
}
