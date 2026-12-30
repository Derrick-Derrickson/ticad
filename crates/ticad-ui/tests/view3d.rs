//! The interactive 3D view in the board view (T4.088, REQ_LIB_120, REQ_BRD_017).
//!
//! The preset views are compared with the images in `tests/golden/view3d`. Run with
//! `TICAD_UPDATE_GOLDEN=1` to write them again after a change meant to alter the picture.

mod common;

use std::path::{Path, PathBuf};

use common::{compare_screenshots, CompareTolerance, Screenshot, UiTestKit};
use ticad_3d::{Camera, NodeKey, Preset, Scene3d, View2d};
use ticad_edit::view::{ViewState, ViewportSize};
use ticad_model::{Board, LayerId, Point};

const LAYERS: &str = r#"(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (34 "B.Paste" user) (35 "F.Paste" user) (36 "B.SilkS" user) (37 "F.SilkS" user) (38 "B.Mask" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))"#;

/// A 30 x 20 mm board: R1 with a component model, a bare SMD pad with paste, a through-hole pad,
/// a track under the mask and silkscreen on both sides.
fn board() -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  {LAYERS}
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 8 7)
    (property "Reference" "R1" (at 0 -4) (layer "F.SilkS") hide (uuid "ref-1"))
    (property "Value" "10k" (at 0 3) (layer "F.Fab"))
    (model "box.wrl" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))
  (footprint "Lib:P" (layer "F.Cu") (uuid "fp-2") (at 22 7)
    (property "Reference" "P1" (at 0 -4) (layer "F.SilkS") hide (uuid "ref-2"))
    (pad "1" smd rect (at 0 0) (size 3 3) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "N1") (uuid "pad-smd"))
    (pad "2" thru_hole circle (at 0 7) (size 3 3) (drill 1) (layers "*.Cu" "*.Mask") (net 1 "N1") (uuid "pad-th")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge"))
  (gr_line (start 3 17) (end 14 17) (layer "F.SilkS") (width 0.6) (uuid "silk-f"))
  (gr_line (start 3 3) (end 14 3) (layer "B.SilkS") (width 0.6) (uuid "silk-b"))
  (segment (start 3 13) (end 16 13) (width 1.2) (layer "F.Cu") (net 1) (uuid "trk")))
"#
    )
}

/// A blue box 2.54 x 2.54 x 1.27 mm standing on the board (a model unit is 0.1 inch).
const BOX_WRL: &str = r#"#VRML V2.0 utf8
Shape {
  appearance Appearance { material Material { diffuseColor 0.1 0.2 0.95 } }
  geometry IndexedFaceSet {
    coord Coordinate { point [ -0.5 -0.5 0, 0.5 -0.5 0, 0.5 0.5 0, -0.5 0.5 0, -0.5 -0.5 0.5, 0.5 -0.5 0.5, 0.5 0.5 0.5, -0.5 0.5 0.5 ] }
    coordIndex [ 0 3 2 1 -1, 4 5 6 7 -1, 0 1 5 4 -1, 1 2 6 5 -1, 2 3 7 6 -1, 3 0 4 7 -1 ]
  }
}
"#;

/// A temporary directory with a board in it, removed on drop.
struct TempBoard {
    dir: PathBuf,
    pcb: PathBuf,
}

impl TempBoard {
    fn new(tag: &str, text: &str) -> TempBoard {
        let dir = std::env::temp_dir().join(format!("ticad-view3d-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let pcb = dir.join("board.kicad_pcb");
        std::fs::write(&pcb, text).expect("write board");
        std::fs::write(dir.join("box.wrl"), BOX_WRL).expect("write model");
        TempBoard { dir, pcb }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(board: &TempBoard) -> UiTestKit {
    let mut kit = UiTestKit::new(Some(&board.pcb), [1280, 800]).expect("headless shell on lavapipe");
    kit.render_initial();
    kit.settle();
    kit
}

fn run(kit: &mut UiTestKit, line: &str) -> String {
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("tl line");
    assert!(!res.reply.is_error, "'{line}' failed: {}", res.reply.text);
    kit.settle();
    res.reply.text
}

/// Puts the 2D view at a fixed place and scale, so that pictures do not depend on the layout.
fn place(kit: &mut UiTestKit) {
    run(kit, "view.zoom 400%");
    run(kit, "view.goto 15,10");
}

fn open_3d(kit: &mut UiTestKit) {
    place(kit);
    run(kit, "view3d.open");
}

/// The 2D picture with no pointer over it.
fn flat_picture(kit: &mut UiTestKit) -> Screenshot {
    kit.feed_event(egui::Event::PointerGone);
    kit.settle();
    centre_of_view(kit)
}

fn camera(kit: &UiTestKit) -> Camera {
    kit.shell().state.view_handle().expect("view").camera3d().expect("the view is in 3D")
}

fn is_3d(kit: &UiTestKit) -> bool {
    kit.shell().state.view_handle().expect("view").camera3d().is_some()
}

fn canvas(kit: &UiTestKit) -> egui::Rect {
    kit.shell().regions.canvas.expect("canvas region")
}

/// The window pixel on which the world point (board mm, height mm) is drawn.
fn on_screen(kit: &UiTestKit, x: f64, y: f64, z: f64) -> egui::Pos2 {
    let rect = canvas(kit);
    let size = (f64::from(rect.width()), f64::from(rect.height()));
    let (sx, sy) = camera(kit).project([x, -y, z], size).expect("before the eye");
    egui::pos2(rect.min.x + sx as f32, rect.min.y + sy as f32)
}

fn color_at(kit: &UiTestKit, x: f64, y: f64) -> [u8; 3] {
    let at = on_screen(kit, x, y, 1.6);
    let [r, g, b, _] = kit.screenshot().pixel(at.x as u32, at.y as u32);
    [r, g, b]
}

fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

/// The component's blue, whichever way it is lit.
fn is_component(c: [u8; 3]) -> bool {
    u16::from(c[2]) > 2 * u16::from(c[0]) + 30 && u16::from(c[2]) > 2 * u16::from(c[1])
}

/// The middle 400 x 300 pixels of the board view, clear of its buttons.
fn centre_of_view(kit: &UiTestKit) -> Screenshot {
    let c = canvas(kit).center().round();
    kit.screenshot_region(egui::Rect::from_center_size(c, egui::vec2(400.0, 300.0)))
}

fn check_golden(kit: &UiTestKit, name: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/view3d").join(format!("{name}.png"));
    let actual = centre_of_view(kit);
    if std::env::var_os("TICAD_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).expect("golden dir");
        std::fs::write(&path, actual.to_png()).expect("write golden");
        return;
    }
    let golden = Screenshot::from_png(&std::fs::read(&path).expect("stored image")).expect("png");
    // Software rasterisers of different versions differ at edges.
    let tolerance = CompareTolerance { max_channel_diff: 8, max_diff_fraction: 0.02 };
    let result = compare_screenshots(&actual, &golden, &tolerance);
    assert!(result.matches, "{name} differs from {}: {result:?}", path.display());
}

fn button(kit: &mut UiTestKit, pos: egui::Pos2, button: egui::PointerButton, pressed: bool) {
    kit.feed_event(egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE });
}

fn drag(kit: &mut UiTestKit, which: egui::PointerButton, by: egui::Vec2) {
    let start = canvas(kit).center();
    kit.feed_event(egui::Event::PointerMoved(start));
    button(kit, start, which, true);
    for i in 1..=4 {
        kit.feed_event(egui::Event::PointerMoved(start + by * (i as f32 / 4.0)));
    }
    button(kit, start + by, which, false);
    kit.settle();
}

fn key(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    kit.settle();
}

fn wheel(kit: &mut UiTestKit, lines: f32, modifiers: egui::Modifiers) {
    kit.feed_event(egui::Event::PointerMoved(canvas(kit).center()));
    kit.feed_event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        modifiers,
        source: egui::MouseWheelSource::Wheel,
    });
    kit.settle();
}

// req: REQ_LIB_120
#[test]
fn req_lib_120_3d_view_renders_board_layers_components_with_orbit_pan_zoom_presets_and_live_update() {
    use egui::{Key, Modifiers, PointerButton};
    let board = TempBoard::new("layers", &board());
    let mut kit = start(&board);
    place(&mut kit);
    let flat = flat_picture(&mut kit);
    run(&mut kit, "view3d.open");
    assert_ne!(centre_of_view(&kit), flat, "the 3D picture replaces the 2D one");

    // Opening looks straight down, orthographically, at what the 2D view showed.
    let rect = canvas(&kit);
    let shown = camera(&kit)
        .to_view2d((f64::from(rect.width()), f64::from(rect.height())))
        .expect("the opening pose is the 2D view");
    let two_d = kit.shell().state.view_handle().unwrap().state();
    assert_eq!(shown.center, two_d.center);
    assert!((shown.nm_per_px - two_d.nm_per_px).abs() < 1e-6 && !shown.mirrored);

    // Board body, mask, copper, silkscreen, paste and the component, from above.
    run(&mut kit, "view3d.preset top");
    let background = color_at(&kit, -2.0, 10.0);
    let mask = color_at(&kit, 17.0, 10.0);
    assert!(!near(mask, background, 20), "board: {mask:?} on {background:?}");
    let track = color_at(&kit, 9.0, 13.0);
    assert!(!near(track, mask, 12), "copper shows through the mask: {track:?} {mask:?}");
    let pad = color_at(&kit, 23.0, 14.0);
    assert!(pad[0] > 150 && pad[1] < 90 && pad[2] < 90, "exposed copper: {pad:?}");
    let silk = color_at(&kit, 9.0, 17.0);
    assert!(near(silk, [229, 224, 153], 20), "silkscreen: {silk:?}");
    let paste = color_at(&kit, 22.0, 7.0);
    assert!(near(paste, [170, 151, 146], 20), "paste: {paste:?}");
    assert!(is_component(color_at(&kit, 8.0, 7.0)), "component: {:?}", color_at(&kit, 8.0, 7.0));
    check_golden(&kit, "top");

    // Every preset looks from its own side.
    for preset in [Preset::Bottom, Preset::Front, Preset::Back, Preset::Left, Preset::Right, Preset::Isometric] {
        run(&mut kit, &format!("view3d.preset {}", preset.name()));
        let mut want = camera(&kit);
        want.set_preset(preset);
        assert_eq!(camera(&kit), want);
        check_golden(&kit, preset.name());
    }
    run(&mut kit, "view3d.preset bottom");
    // From below, the back's silkscreen is seen and the component is hidden by the board.
    let silk = color_at(&kit, 9.0, 3.0);
    assert!(near(silk, [219, 169, 158], 24), "back silkscreen: {silk:?}");
    assert!(!is_component(color_at(&kit, 8.0, 7.0)));

    // Orbit, pan and zoom with the pointer.
    run(&mut kit, "view3d.preset top");
    let (top, top_picture) = (camera(&kit), centre_of_view(&kit));
    drag(&mut kit, PointerButton::Primary, egui::vec2(60.0, -80.0));
    let turned = camera(&kit);
    assert!(turned.elevation_deg < 70.0 && turned.azimuth_deg != 0.0, "{turned:?}");
    assert_eq!(turned.target, top.target);
    assert_ne!(centre_of_view(&kit), top_picture);

    run(&mut kit, "view3d.preset top");
    let before = on_screen(&kit, 15.0, 10.0, 0.0);
    drag(&mut kit, PointerButton::Middle, egui::vec2(50.0, 30.0));
    let after = on_screen(&kit, 15.0, 10.0, 0.0);
    assert!(after.x - before.x > 30.0 && after.y - before.y > 15.0, "{before:?} {after:?}");
    assert_eq!(camera(&kit).elevation_deg, 90.0);

    let panned = camera(&kit);
    wheel(&mut kit, 2.0, Modifiers::NONE);
    assert!(camera(&kit).distance < panned.distance, "the wheel zooms in");
    let zoomed = camera(&kit);
    wheel(&mut kit, 2.0, Modifiers::SHIFT);
    assert_eq!(camera(&kit).distance, zoomed.distance);
    assert_ne!(camera(&kit).target.y, zoomed.target.y, "Shift+wheel pans");
    assert_eq!(camera(&kit).target.x, zoomed.target.x);

    // The keyboard.
    key(&mut kit, Key::Home, Modifiers::NONE);
    let framed = camera(&kit);
    assert_eq!(framed.target, Point::mm(15.0, 10.0));
    key(&mut kit, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(camera(&kit).azimuth_deg, 15.0);
    key(&mut kit, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(camera(&kit).elevation_deg, 75.0);
    key(&mut kit, Key::ArrowRight, Modifiers::SHIFT);
    assert_ne!(camera(&kit).target, framed.target);
    key(&mut kit, Key::Minus, Modifiers::NONE);
    assert!(camera(&kit).distance > framed.distance);

    // The buttons over the view.
    kit.click_by_name("Front").expect("preset button");
    assert_eq!(camera(&kit).elevation_deg, 0.0);
    kit.click_by_name("2D").expect("button back to 2D");
    assert!(!is_3d(&kit));
    assert_eq!(flat_picture(&mut kit), flat, "2D is as it was");
    run(&mut kit, "view3d.open");
    key(&mut kit, Key::Escape, Modifiers::NONE);
    assert!(!is_3d(&kit), "Escape returns to 2D");

    // The other commands.
    run(&mut kit, "view3d.open");
    let start = camera(&kit);
    run(&mut kit, "view3d.orbit azimuth=30 elevation=-20");
    assert_eq!((camera(&kit).azimuth_deg, camera(&kit).elevation_deg), (30.0, 70.0));
    // An angle left out is no turn; with neither, the azimuth takes one step.
    run(&mut kit, "view3d.orbit elevation=-10");
    assert_eq!((camera(&kit).azimuth_deg, camera(&kit).elevation_deg), (30.0, 60.0));
    run(&mut kit, "view3d.orbit");
    assert_eq!((camera(&kit).azimuth_deg, camera(&kit).elevation_deg), (45.0, 60.0));
    run(&mut kit, "view3d.zoom 2");
    assert!((camera(&kit).distance - start.distance / 2.0).abs() < 1.0);
    run(&mut kit, "view3d.fit");
    run(&mut kit, "view3d.preset top");

    // Live update: the moved footprint is drawn where it now is.
    assert!(is_component(color_at(&kit, 8.0, 7.0)));
    assert!(!is_component(color_at(&kit, 17.0, 10.0)));
    run(&mut kit, "edit.move 17,10 items=R1");
    assert!(is_component(color_at(&kit, 17.0, 10.0)), "{:?}", color_at(&kit, 17.0, 10.0));
    assert!(!is_component(color_at(&kit, 8.0, 7.0)));
    run(&mut kit, "undo");
    assert!(is_component(color_at(&kit, 8.0, 7.0)));
}

// req: REQ_LIB_120
#[test]
fn view3d_redraws_only_on_change() {
    let board = TempBoard::new("redraw", &board());
    let mut kit = start(&board);
    open_3d(&mut kit);

    let draws = kit.shell().state.view3d_draws;
    assert!(draws > 0);
    for _ in 0..20 {
        assert!(!kit.step_frame(), "no frame without input or change");
    }
    assert_eq!(kit.shell().state.view3d_draws, draws);

    // Input that changes nothing the picture shows draws a frame of the window only.
    let at = canvas(&kit).center();
    assert!(kit.feed_event(egui::Event::PointerMoved(at)));
    kit.settle();
    assert_eq!(kit.shell().state.view3d_draws, draws);
    run(&mut kit, "view3d.preset top");
    assert_eq!(kit.shell().state.view3d_draws, draws, "the view was already from the top");

    run(&mut kit, "view3d.orbit azimuth=10");
    assert_eq!(kit.shell().state.view3d_draws, draws + 1);
    assert!(!kit.step_frame());

    // A change of the design draws the new scene.
    run(&mut kit, "edit.move 17,10 items=R1");
    assert_eq!(kit.shell().state.view3d_draws, draws + 2);
    assert!(!kit.step_frame());

    // In 2D nothing is drawn in 3D.
    run(&mut kit, "view3d.open off");
    run(&mut kit, "edit.move 8,7 items=R1");
    assert_eq!(kit.shell().state.view3d_draws, draws + 2);
}

/// Two boards in one file, each with a track close to the edge that faces the other. The first
/// has a rectangular cut-out.
fn two_boards() -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  {LAYERS}
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 12 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge-a"))
  (gr_rect (start 18 0) (end 30 20) (layer "Edge.Cuts") (width 0.1) (uuid "edge-b"))
  (gr_rect (start 2 2) (end 5 5) (layer "Edge.Cuts") (width 0.1) (uuid "cutout-a"))
  (segment (start 11.7 5) (end 11.7 15) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-a"))
  (segment (start 18.3 5) (end 18.3 15) (width 0.25) (layer "F.Cu") (net 2) (uuid "trk-b")))
"#
    )
}

/// The end points (mm, board coordinates) of the draws of a Gerber layer in format 4.6.
fn gerber_points(gerber: &str) -> Vec<(f64, f64)> {
    gerber
        .lines()
        .filter_map(|l| {
            let (x, rest) = l.strip_prefix('X')?.split_once('Y')?;
            let y = &rest[..rest.find(['D', 'I'])?];
            let mm = |v: &str| v.parse::<i64>().ok().map(|v| v as f64 / 1e6);
            Some((mm(x)?, -mm(y)?))
        })
        .collect()
}

// req: REQ_BRD_017
#[test]
fn req_brd_017_disjoint_outlines_are_separate_bodies_in_drc_3d_view_and_fabrication_outputs() {
    let temp = TempBoard::new("outlines", &two_boards());
    let mut kit = start(&temp);
    let snapshot = kit.shell().state.snapshot.clone().expect("board open");
    let board: &Board = &snapshot.board;
    let ranges = [(0.0, 12.0), (18.0, 30.0)];

    // The 3D scene: two bodies, and nothing at all between them.
    let scene = Scene3d::build(&snapshot);
    let bodies: Vec<&NodeKey> = scene.nodes().keys().filter(|k| matches!(k, NodeKey::Body(_))).collect();
    assert_eq!(bodies.len(), 2);
    for (i, (lo, hi)) in ranges.into_iter().enumerate() {
        let (min, max) = scene.nodes()[&NodeKey::Body(i)].bounds().expect("body mesh");
        assert!((min[0] - lo).abs() < 0.01 && (max[0] - hi).abs() < 0.01, "body {i}: {min:?} {max:?}");
    }
    for (key, node) in scene.nodes() {
        for mesh in node.parts.values() {
            for t in mesh.indices.chunks(3) {
                let x: Vec<f32> = t.iter().map(|&i| mesh.positions[i as usize][0]).collect();
                let on_one = ranges.iter().any(|(lo, hi)| x.iter().all(|&x| f64::from(x) > lo - 0.1 && f64::from(x) < hi + 0.1));
                assert!(on_one, "{key:?} spans the gap: {x:?}");
            }
        }
    }

    // And so it is in the view.
    open_3d(&mut kit);
    run(&mut kit, "view3d.preset top");
    let background = color_at(&kit, -2.0, 10.0);
    assert!(near(color_at(&kit, 15.0, 10.0), background, 0), "between the boards");
    assert!(!near(color_at(&kit, 6.0, 10.0), background, 20));
    assert!(!near(color_at(&kit, 24.0, 10.0), background, 20));
    run(&mut kit, "view3d.preset isometric");
    assert_eq!(color_at(&kit, 15.0, 10.0), background);

    // Edge clearance is checked against each outline, the facing edges included.
    let check = |board: &Board| {
        let index = ticad_geom::CopperIndex::build(board);
        ticad_drc::run(board, &index, &ticad_drc::DrcOptions::default())
            .into_iter()
            .filter(|v| format!("{v:?}").contains("copper_edge_clearance"))
            .map(|v| format!("{v:?}"))
            .collect::<Vec<_>>()
    };
    let found = check(board);
    for uuid in ["trk-a", "trk-b"] {
        assert!(found.iter().any(|v| v.contains(uuid)), "{uuid}: {found:#?}");
    }
    assert_eq!(found.len(), 2, "{found:#?}");

    // Both outlines are in the outline Gerber.
    let gerber = ticad_fab::gerber_layer(board, LayerId::EDGE_CUTS, "Edge.Cuts");
    let points = gerber_points(&gerber);
    for (lo, hi) in ranges {
        for corner in [(lo, 0.0), (hi, 0.0), (lo, 20.0), (hi, 20.0)] {
            assert!(points.contains(&corner), "{corner:?} not in {points:?}");
        }
    }
    assert!(points.iter().all(|p| ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&p.0))));
    for corner in [(2.0, 2.0), (5.0, 2.0), (2.0, 5.0), (5.0, 5.0)] {
        assert!(points.contains(&corner), "{corner:?} not in {points:?}");
    }

    // Both are bodies in the IPC-2581 file, and neither is a cut-out of the other.
    let input = ticad_fab::framework::Snapshot::new(snapshot.board.clone(), "outlines");
    for revision in ["B", "C"] {
        let mut settings = ticad_fab::framework::Settings::new();
        settings.set("revision", revision.into());
        let mut bytes = Vec::new();
        ticad_fab::ipc2581::export(&input, &settings, &mut bytes).expect("IPC-2581");
        let xml = String::from_utf8(bytes).expect("UTF-8");
        let outlines = x_ranges(&xml, "Polygon", "Profile");
        assert_eq!(outlines, ranges, "revision {revision}: the outline of each body\n{xml}");
        assert_eq!(x_ranges(&xml, "Cutout", "Profile"), [(2.0, 5.0)], "revision {revision}\n{xml}");
    }
}

/// The least and greatest X (mm) of each `tag` contour inside the `parent` elements of `xml`.
fn x_ranges(xml: &str, tag: &str, parent: &str) -> Vec<(f64, f64)> {
    fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        xml.split(&open).skip(1).map(|t| t.split(&close).next().expect("end tag")).collect()
    }
    let mut out: Vec<(f64, f64)> = blocks(xml, parent)
        .into_iter()
        .flat_map(|p| blocks(p, tag))
        .map(|ring| {
            ring.split(" x=\"")
                .skip(1)
                .map(|t| t.split('"').next().and_then(|x| x.parse::<f64>().ok()).expect("x"))
                .fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// A repeatable pseudo-random sequence (xorshift), in `0.0..1.0`.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

// req: REQ_LIB_120
#[test]
fn camera_top_down_orthographic_equals_2d_view_transform() {
    let mut rng = Rng(0x0004_0880_1234_5678);
    for case in 0..2000 {
        let nm = |rng: &mut Rng| ((rng.next() - 0.5) * 4e8) as i64;
        let view = ViewState {
            center: Point::new(nm(&mut rng), nm(&mut rng)),
            nm_per_px: 100.0 * 10f64.powf(rng.next() * 4.0),
            // Quarter turns, which are exact, among the free angles.
            rotation_deg: match case % 3 {
                0 => 90.0 * (rng.next() * 4.0).floor(),
                _ => rng.next() * 360.0,
            },
            mirrored: case % 2 == 1,
        };
        let size = (200.0 + (rng.next() * 3000.0).floor(), 150.0 + (rng.next() * 2000.0).floor());
        let viewport = ViewportSize::new(size.0, size.1);
        let camera = Camera::from_view2d(&View2d::from(&view), size);

        for _ in 0..16 {
            // A point on or near the screen.
            let at = view.screen_to_board(
                ticad_edit::view::ScreenPoint::new(rng.next() * size.0 * 1.5, rng.next() * size.1 * 1.5),
                viewport,
            );
            let want = view.board_to_screen(at, viewport);
            // Height does not move a point seen straight on.
            for z in [0.0, 1.6, -12.0] {
                let (x, y) = camera.project([at.x as f64 / 1e6, -at.y as f64 / 1e6, z], size).unwrap();
                assert!(
                    (x - want.x).abs() < 1e-6 && (y - want.y).abs() < 1e-6,
                    "case {case} {view:?} {at:?}: ({x}, {y}) != {want:?}"
                );
            }
        }

        let back = ViewState::from(camera.to_view2d(size).expect("a top-down orthographic pose"));
        assert_eq!((back.center, back.mirrored), (view.center, view.mirrored), "case {case}");
        assert!((back.nm_per_px / view.nm_per_px - 1.0).abs() < 1e-12, "case {case}");
        let turned = (back.rotation_deg - view.rotation_deg).rem_euclid(360.0);
        assert!(turned.min(360.0 - turned) < 1e-9, "case {case}: {back:?} {view:?}");

        let mut tilted = camera;
        tilted.orbit(0.0, if view.mirrored { 1.0 } else { -1.0 });
        assert_eq!(tilted.to_view2d(size), None);
        let mut perspective = camera;
        perspective.perspective = 1.0;
        assert_eq!(perspective.to_view2d(size), None);
    }
}
