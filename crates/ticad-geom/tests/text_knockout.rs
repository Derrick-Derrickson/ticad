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
