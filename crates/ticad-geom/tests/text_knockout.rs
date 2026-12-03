//! T1.043 review: a knocked-out text is a background with holes where the strokes are.

use ticad_geom::poly::{contains, ring_area};
use ticad_geom::prim::P;
use ticad_geom::text::{background, knockout};
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

fn knock_text(s: &str) -> TextItem {
    TextItem {
        uuid: "k".into(),
        text: s.into(),
        at: Point::mm(10.0, 10.0),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (2_000_000, 2_000_000),
        thickness: 200_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle { knockout: true, ..TextStyle::default() },
        frame: None,
        font: None,
        outline: None,
    }
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_knockout_is_background_with_letter_holes() {
    let l = knock_text("I").layout(Point::ZERO, 0.0);
    let bg = background(&l);
    let ko = knockout(&l);

    // The background is one outer ring; the knockout adds a hole for the letter.
    assert_eq!(bg.len(), 1);
    assert!(ko.len() >= 2, "expected a hole for the letter, got {} rings", ko.len());
    let areas: Vec<f64> = ko.rings().iter().map(|r| ring_area(r)).collect();
    assert!(areas.iter().any(|a| *a > 0.0) && areas.iter().any(|a| *a < 0.0), "outer ring and hole have opposite orientation");

    // A point on a stroke's first point is ink (a hole), so it is not in the knockout; a point
    // just outside the text's bounding box is background, so it is in the knockout.
    let on_stroke = l.strokes.iter().flatten().next().copied().unwrap();
    assert!(!contains(&ko, P::from(on_stroke)));
    let pen = l.pen as f64;
    let outside = P::new(l.bbox[0].x as f64 - pen / 2.0, l.bbox[0].y as f64 - pen / 2.0);
    assert!(contains(&ko, outside));
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_knockout_of_blank_text_is_the_background() {
    let l = knock_text(" ").layout(Point::ZERO, 0.0);
    let ko = knockout(&l);
    assert_eq!(ko.len(), background(&l).len());
}

#[test]
fn knockout_text_prims_margin_matches_kicad() {
    use ticad_geom::index::text_prims;
    use ticad_geom::prim::Prim;

    let bbox_extents = |t: &TextItem| {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for prim in text_prims(t) {
            if let Prim::Poly { pts } = prim {
                for p in pts {
                    min_x = min_x.min(p.x);
                    max_x = max_x.max(p.x);
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
        }
        (min_x, max_x, min_y, max_y)
    };

    // Case 1: size 1.0 mm, pen 0.15 mm -> margin = max(0.075, 1/9) = 1/9 mm (~111_111 nm).
    let mut t = knock_text("ot6");
    t.size = (1_000_000, 1_000_000);
    t.thickness = 150_000;
    let l = t.layout(Point::ZERO, 0.0);
    let (min_x, max_x, min_y, max_y) = bbox_extents(&t);
    let expected = 1_000_000.0 / 9.0;
    assert!(((l.bbox[0].x as f64 - min_x) - expected).abs() < 10.0);
    assert!(((max_x - l.bbox[2].x as f64) - expected).abs() < 10.0);
    assert!(((l.bbox[0].y as f64 - min_y) - expected).abs() < 10.0);
    assert!(((max_y - l.bbox[2].y as f64) - expected).abs() < 10.0);

    // Case 2: size 1.0 mm, pen 0.25 mm -> margin = max(0.125, 1/9) = 0.125 mm (125_000 nm).
    t.thickness = 250_000;
    let l2 = t.layout(Point::ZERO, 0.0);
    let (min_x, max_x, min_y, max_y) = bbox_extents(&t);
    let expected2 = 125_000.0;
    assert!(((l2.bbox[0].x as f64 - min_x) - expected2).abs() < 10.0);
    assert!(((max_x - l2.bbox[2].x as f64) - expected2).abs() < 10.0);
    assert!(((l2.bbox[0].y as f64 - min_y) - expected2).abs() < 10.0);
    assert!(((max_y - l2.bbox[2].y as f64) - expected2).abs() < 10.0);
}
