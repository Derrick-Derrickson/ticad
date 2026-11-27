//! T1.043: board text and knockout text reach the scene through the one layout.
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::layer::LayerId;
use ticad_model::units::Point;
use ticad_model::Board;
use ticad_render::{Scene, SceneLayer};

fn text(knockout: bool) -> TextItem {
    TextItem {
        uuid: "t".into(),
        text: "KO".into(),
        at: Point::mm(10.0, 10.0),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (2_000_000, 2_000_000),
        thickness: 200_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style: TextStyle { knockout, ..TextStyle::default() },
        frame: None,
        font: None,
        outline: None,
    }
}

// req: REQ_LIB_049
#[test]
fn req_lib_049_knockout_text_is_drawn_as_a_polygon_not_strokes() {
    let mut plain = Board::new();
    plain.texts.push(text(false));
    let s_plain = Scene::build(&plain, &ticad_model::font::FontDb::none());
    let lp = &s_plain.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    assert!(!lp.caps.is_empty());
    assert!(lp.tris.is_empty());

    let mut ko = Board::new();
    ko.texts.push(text(true));
    let s_ko = Scene::build(&ko, &ticad_model::font::FontDb::none());
    let lk = &s_ko.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    // The knockout is a filled background with holes: triangles, and no stroke capsules.
    assert!(!lk.tris.is_empty());
    assert!(lk.caps.is_empty());
}
