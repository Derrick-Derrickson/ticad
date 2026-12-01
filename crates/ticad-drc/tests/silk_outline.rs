//! T1.154: silkscreen text in an outline font is checked with the outline the board file's render
//! cache gives (KiCad's own shape), not with the stroke font ticad draws it with.

use std::path::Path;

use ticad_geom::prim::Prim;
use ticad_geom::index::text_prims;
use ticad_model::units::{Point, Rect};

fn load(name: &str) -> ticad_model::Board {
    // Searched upwards, so a worktree under the main checkout finds the corpus too.
    let rel = format!("corpus/boards/{name}.kicad_pcb");
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(&rel)).find(|p| p.exists()).expect("corpus board");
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

// req: REQ_BRD_230
// A footprint text's render cache is in absolute board coordinates: its outline bbox is the
// cache polygons' own bbox, not offset by the text's anchor.
#[test]
fn footprint_text_outline_is_in_board_coordinates() {
    let b = load("tiny_tapeout/tinytapeout-demo");
    let src = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("corpus/boards/tiny_tapeout/tinytapeout-demo.kicad_pcb")).find(|p| p.exists()).unwrap(),
    )
    .unwrap();
    // The cache's polygon points, read from the file text.
    let at = src.find("(fp_text user \"ES0000??\"").expect("fp_text");
    let rc = at + src[at..].find("(render_cache").unwrap();
    let end = rc + src[rc..].find("\n\t\t)").expect("end of the fp_text");
    let mut r = Rect::EMPTY;
    let mut n = 0;
    for part in src[rc..end].split("(xy ").skip(1) {
        let mut it = part.split(|c: char| c == ' ' || c == ')');
        let x: f64 = it.next().unwrap().parse().unwrap();
        let y: f64 = it.next().unwrap().parse().unwrap();
        r.add_point(Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64));
        n += 1;
    }
    assert!(n > 8);
    let mut found = 0;
    for f in b.footprints.iter() {
        for g in &f.graphics {
            if let ticad_model::GraphicGeom::Text { item, .. } = &g.geom {
                if item.text == "ES0000??" && item.outline.is_some() {
                    found += 1;
                    let l = item.layout(Point::ZERO, 0.0);
                    let mut o = Rect::EMPTY;
                    for p in l.outline.iter().flatten() {
                        o.add_point(*p);
                    }
                    assert_eq!((o.min, o.max), (r.min, r.max));
                    assert!(text_prims(item).iter().any(|p| matches!(p, Prim::Poly { .. })));
                }
            }
        }
    }
    assert_eq!(found, 1);
}
