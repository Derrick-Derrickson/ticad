//! T1.092: outline-font text reaches the scene through the injected font database, keeps the
//! text-box frame, falls back for knockout, and renders to the committed golden image.
use std::path::PathBuf;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::font::FontDb;
use ticad_model::layer::LayerId;
use ticad_model::units::Point;
use ticad_model::Board;
use ticad_render::*;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/outline-text-software.png");

fn fixture_db() -> FontDb {
    FontDb::new(vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ticad-model/tests/fixtures/test-font.ttf")])
}

fn text(font: Option<&str>, style: TextStyle, frame: Option<(i64, i64)>) -> TextItem {
    TextItem {
        uuid: "t".into(),
        text: "HELLO".into(),
        at: Point::mm(10.0, 10.0),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (3_000_000, 3_000_000),
        thickness: 300_000,
        h: HAlign::Left,
        v: VAlign::Top,
        style,
        frame,
        font: font.map(String::from),
        outline: None,
    }
}

fn board(t: TextItem) -> Board {
    let mut b = Board::new();
    b.texts.push(t);
    b
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_outline_text_is_filled_polygons_in_the_scene() {
    let s = Scene::build(&board(text(Some("Lato"), TextStyle::default(), None)), &fixture_db());
    let l = &s.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    assert!(!l.tris.is_empty(), "glyph polygons are filled");
    assert!(l.caps.is_empty(), "no stroke capsules for an outline font");
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_missing_font_draws_the_stroke_font() {
    let s = Scene::build(&board(text(Some("No Such Family Zz"), TextStyle::default(), None)), &fixture_db());
    let l = &s.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    assert!(!l.caps.is_empty());
    assert!(l.tris.is_empty());
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_outline_text_box_keeps_its_frame() {
    let s = Scene::build(&board(text(Some("Lato"), TextStyle::default(), Some((20_000_000, 8_000_000)))), &fixture_db());
    let l = &s.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    assert!(!l.tris.is_empty(), "the glyphs");
    assert_eq!(l.caps.len(), 4, "the four frame edges");
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_knockout_outline_text_is_drawn_as_the_stroke_knockout() {
    let style = TextStyle { knockout: true, ..TextStyle::default() };
    let s = Scene::build(&board(text(Some("Lato"), style, None)), &fixture_db());
    let l = &s.layers[&SceneLayer::Board(LayerId::F_SILKS)];
    assert!(!l.tris.is_empty(), "the knockout background");
    assert!(l.caps.is_empty(), "no strokes: the knockout is one polygon with holes");
}

// req: REQ_LIB_048
#[test]
fn req_lib_048_outline_text_renders_to_the_golden_image() {
    let gpu = match Gpu::new(Some("software")) {
        Ok(g) => g,
        Err(e) => {
            assert!(std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(), "no software adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1");
            return;
        }
    };
    let mut b = board(text(Some("Lato"), TextStyle::default(), None));
    b.texts.push(text(None, TextStyle::default(), None));
    b.texts[1].at = Point::mm(10.0, 20.0);
    let scene = Scene::build(&b, &fixture_db());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&b, &TokenModel::default());
    let png_bytes = gpu.render(&gs, &view).to_png();
    if std::env::var("TICAD_UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(std::path::Path::new(GOLDEN).parent().unwrap()).unwrap();
        std::fs::write(GOLDEN, &png_bytes).unwrap();
    }
    let (w, h, gold) = decode(&std::fs::read(GOLDEN).expect("golden image (run with TICAD_UPDATE_GOLDEN=1)"));
    let (w2, h2, got) = decode(&png_bytes);
    assert_eq!((w, h), (w2, h2));
    let bg = [got[0], got[1], got[2]];
    assert!(got.as_chunks::<3>().0.iter().any(|p| p != &bg), "image is blank");
    let sum: u64 = gold.iter().zip(&got).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = sum as f64 / gold.len() as f64;
    let bad = gold.as_chunks::<3>().0.iter().zip(got.as_chunks::<3>().0).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 48)).count();
    assert!(mean < 2.0, "mean channel difference {mean}");
    assert!((bad as f64) < 0.01 * (w * h) as f64, "{bad} pixels differ strongly");
}

fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("png header");
    let mut buf = vec![0; r.output_buffer_size().expect("png size")];
    let info = r.next_frame(&mut buf).expect("png frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}
