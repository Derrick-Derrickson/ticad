//! Terse route replies: an accepted step is a 28x28 image and nothing else; a rejection keeps
//! its full text.
use std::path::Path;
use ticad_engine::Engine;

fn png_size(png: &[u8]) -> (u32, u32) {
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    (be(16), be(20))
}

#[test]
fn accepted_steps_are_a_tiny_image_only() {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.route_image.terse = true;
    e.rip_net("/DATA-RB7").unwrap();
    e.route_begin("U1.5", Some("F.Cu"), None, None).unwrap();
    // Down the free channel beside U6.8.
    let r = e.route_to(188.73, 118.0).unwrap();
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.is_empty(), "accepted step has text: {}", r.text);
    assert_eq!(png_size(r.png.as_ref().expect("image")), (28, 28));
    if let Some(p) = std::env::var_os("TERSE_DUMP") {
        std::fs::write(p, r.png.as_ref().unwrap()).unwrap();
    }
    // Straight through another net's pad: rejected, with the reason in text.
    let r = e.route_to(186.69, 120.65).unwrap();
    assert!(r.is_error);
    assert!(r.text.contains("REJECT") && r.text.contains("furthest legal point"), "{}", r.text);
    // Full replies come back when terse is off.
    e.route_image.terse = false;
    let r = e.route_to(188.73, 121.9).unwrap();
    assert!(r.text.starts_with("ACCEPT"), "{}", r.text);
}

#[test]
fn route_begin_reuses_pipeline_copper_index() {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let ix = e.item_index().unwrap();
    e.route_begin("U1.5", Some("F.Cu"), None, None).unwrap();
    let route = e.route.as_ref().expect("active route");
    let snap = route.snapshot().expect("route has attached snapshot");
    let snap_idx = snap.index().expect("snapshot has Part::Index attached");
    assert!(
        std::sync::Arc::ptr_eq(snap_idx, &ix.copper_arc()),
        "route_begin must reuse pipeline's CopperIndex without rebuilding"
    );
    assert!(snap.connectivity().is_some(), "snapshot has Part::Connectivity attached");
}
