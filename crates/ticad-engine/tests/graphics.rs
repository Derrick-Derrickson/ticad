//! T2.425: Graphic primitives on any layer (`draw.line`, `draw.arc`, `draw.circle`,
//! `draw.rect`, `draw.polygon`, `draw.bezier`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_engine::{Engine, Outline};
use ticad_geom::contour::chain;
use ticad_model::board::{GraphicGeom, Shape};
use ticad_model::layer::LayerId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_graphics_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_blank_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

fn assert_single_clean_outline(e: &Engine, label: &str) {
    let outline = chain(e.board().unwrap());
    assert!(
        outline.defects.is_empty(),
        "{label}: expected no outline defects, got {:?}",
        outline.defects
    );
    assert_eq!(
        outline.bodies.len(),
        1,
        "{label}: expected 1 closed body, got {}",
        outline.bodies.len()
    );
}

// req: REQ_BRD_001
#[test]
fn req_brd_001_outline_drawn_from_each_of_six_primitive_kinds() {
    // 1. Lines forming a closed rectangle on Edge.Cuts.
    {
        let (_dir, mut e) = new_blank_board("line");
        e.draw_line("Edge.Cuts", (0.0, 0.0), (40.0, 0.0), None).unwrap();
        e.draw_line("Edge.Cuts", (40.0, 0.0), (40.0, 30.0), None).unwrap();
        e.draw_line("Edge.Cuts", (40.0, 30.0), (0.0, 30.0), None).unwrap();
        e.draw_line("Edge.Cuts", (0.0, 30.0), (0.0, 0.0), None).unwrap();
        assert_single_clean_outline(&e, "line");
    }

    // 2. Arcs forming a closed circle/loop on Edge.Cuts, stored as true arcs.
    {
        let (_dir, mut e) = new_blank_board("arc");
        e.draw_arc("Edge.Cuts", (0.0, 10.0), (10.0, 0.0), (20.0, 10.0), None)
            .unwrap();
        e.draw_arc("Edge.Cuts", (20.0, 10.0), (10.0, 20.0), (0.0, 10.0), None)
            .unwrap();
        let arcs = e
            .board()
            .unwrap()
            .graphics
            .iter()
            .filter(|g| {
                g.layer == LayerId::EDGE_CUTS
                    && matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. }))
            })
            .count();
        assert_eq!(arcs, 2, "arcs must be stored as true Shape::Arc items");
        assert_single_clean_outline(&e, "arc");
    }

    // 3. Circle on Edge.Cuts.
    {
        let (_dir, mut e) = new_blank_board("circle");
        e.draw_circle("Edge.Cuts", (25.0, 25.0), 15.0, None).unwrap();
        assert_single_clean_outline(&e, "circle");
    }

    // 4. Rectangle on Edge.Cuts.
    {
        let (_dir, mut e) = new_blank_board("rect");
        e.draw_rect("Edge.Cuts", (5.0, 5.0), (55.0, 45.0), None).unwrap();
        assert_single_clean_outline(&e, "rect");
    }

    // 5. Polygon on Edge.Cuts.
    {
        let (_dir, mut e) = new_blank_board("polygon");
        e.draw_polygon(
            "Edge.Cuts",
            &[(0.0, 0.0), (30.0, 0.0), (35.0, 15.0), (15.0, 25.0), (0.0, 20.0)],
            None,
        )
        .unwrap();
        assert_single_clean_outline(&e, "polygon");
    }

    // 6. Bezier curves forming a closed outline on Edge.Cuts.
    {
        let (_dir, mut e) = new_blank_board("bezier");
        e.draw_bezier("Edge.Cuts", (0.0, 0.0), (10.0, -5.0), (20.0, -5.0), (30.0, 0.0), None)
            .unwrap();
        e.draw_bezier("Edge.Cuts", (30.0, 0.0), (35.0, 10.0), (35.0, 20.0), (30.0, 30.0), None)
            .unwrap();
        e.draw_bezier("Edge.Cuts", (30.0, 30.0), (20.0, 35.0), (10.0, 35.0), (0.0, 30.0), None)
            .unwrap();
        e.draw_bezier("Edge.Cuts", (0.0, 30.0), (-5.0, 20.0), (-5.0, 10.0), (0.0, 0.0), None)
            .unwrap();
        assert_single_clean_outline(&e, "bezier");
    }
}

#[test]
fn existing_outline_command_output_unchanged() {
    let (_dir, mut e) = new_blank_board("outline_unchanged");

    let msg_rect = e
        .set_outline(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 50.0,
            y1: 40.0,
            r: 0.0,
        })
        .unwrap();
    assert_eq!(
        msg_rect,
        "outline set: 50x40 mm rectangle at 0,0 (0 old Edge.Cuts item(s) removed; this cannot be undone: undo history and checkpoints are cleared, so save a copy first if you may want the old outline). Refill zones (fill) if any follow the outline."
    );
    assert_single_clean_outline(&e, "set_outline sharp rect");

    let msg_rounded = e
        .set_outline(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 50.0,
            y1: 40.0,
            r: 2.0,
        })
        .unwrap();
    assert_eq!(
        msg_rounded,
        "outline set: 50x40 mm rectangle at 0,0, corner radius 2 (1 old Edge.Cuts item(s) removed; this cannot be undone: undo history and checkpoints are cleared, so save a copy first if you may want the old outline). Refill zones (fill) if any follow the outline."
    );
    let edge_items: Vec<_> = e
        .board()
        .unwrap()
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .collect();
    assert_eq!(edge_items.len(), 8);
    assert!(edge_items.iter().all(|g| g.width == 50_000));
    assert_eq!(
        edge_items
            .iter()
            .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Arc { .. })))
            .count(),
        4
    );
    assert_single_clean_outline(&e, "set_outline rounded rect");

    let msg_poly = e
        .set_outline(Outline::Poly(vec![(0.0, 0.0), (30.0, 0.0), (30.0, 20.0)]))
        .unwrap();
    assert_eq!(
        msg_poly,
        "outline set: 3-sided polygon (8 old Edge.Cuts item(s) removed; this cannot be undone: undo history and checkpoints are cleared, so save a copy first if you may want the old outline). Refill zones (fill) if any follow the outline."
    );
    assert_single_clean_outline(&e, "set_outline poly");
}

#[test]
fn draw_primitives_on_any_layer_use_layer_class_default_widths() {
    let (_dir, mut e) = new_blank_board("layer_defaults");
    let defaults = e.board().unwrap().text_graphic_defaults.clone();

    e.draw_line("F.Cu", (0.0, 0.0), (10.0, 0.0), None).unwrap();
    e.draw_rect("F.SilkS", (0.0, 0.0), (10.0, 10.0), None).unwrap();
    e.draw_circle("F.Fab", (5.0, 5.0), 2.0, None).unwrap();
    e.draw_arc("F.CrtYd", (0.0, 0.0), (5.0, 2.0), (10.0, 0.0), None).unwrap();
    e.draw_polygon("Edge.Cuts", &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], None)
        .unwrap();
    e.draw_bezier("Dwgs.User", (0.0, 0.0), (2.0, 5.0), (8.0, 5.0), (10.0, 0.0), Some(350_000))
        .unwrap();

    let b = e.board().unwrap();
    let find_width = |layer: LayerId| -> i64 {
        b.graphics
            .iter()
            .find(|g| g.layer == layer)
            .expect("missing graphic on layer")
            .width
    };

    assert_eq!(find_width(LayerId::F_CU), defaults.copper.line_width);
    assert_eq!(find_width(LayerId::F_SILKS), defaults.silk.line_width);
    assert_eq!(find_width(LayerId::F_FAB), defaults.fab.line_width);
    assert_eq!(find_width(LayerId::F_CRTYD), defaults.courtyard_line_width);
    assert_eq!(find_width(LayerId::EDGE_CUTS), defaults.board_outline_line_width);
    assert_eq!(find_width(LayerId::DWGS_USER), 350_000);
}
