use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::fab::{self, EdgeConnector, FabParams};
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (39 "F.Mask" user))
	(setup
		(stackup
			(layer "F.SilkS" (type "Top Silk Screen") (color "White"))
			(layer "F.Mask" (type "Top Solder Mask") (color "Green") (thickness 0.01))
			(layer "F.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 1" (type "core") (thickness 1.51) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02))
			(layer "B.Cu" (type "copper") (thickness 0.035))
			(copper_finish "ENIG")
			(dielectric_constraints no)
			(castellated_pads yes)
		)
		(pad_to_mask_clearance 0)
	)
	(net 0 "")
)
"#;

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-fabparams-{}-{name}", std::process::id()));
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

fn open(name: &str, text: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, text).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

fn set_stack(b: &mut Board, finish: &str, mask: &str, legend: &str) {
    b.stack.copper_finish = finish.into();
    b.stack.layer_mut("F.Mask").unwrap().slab.color = mask.into();
    b.stack.layer_mut("F.SilkS").unwrap().slab.color = legend.into();
}

// req: REQ_OUT_181
#[test]
fn req_out_181_fabrication_parameters_stored_with_board() {
    let (mut s, p, _dir) = open("181", BOARD);
    // The file's own values are read into the board.
    assert_eq!(fab::surface_finish(&s.board), Some("ENIG"));
    assert_eq!(fab::mask_colour(&s.board), Some("Green"));
    assert_eq!(fab::legend_colour(&s.board), Some("White"));
    assert_eq!(s.board.fab.castellation, Some(true));
    assert_eq!(s.board.fab.plated_edge, None);
    assert_eq!(s.board.fab.edge_connector, None);
    // Change the stack and the fabrication parameters in one session, save, reload.
    set_stack(&mut s.board, "HASL", "Black", "Yellow");
    s.board.fab = FabParams {
        plated_edge: Some(true),
        castellation: Some(false),
        press_fit: Some(true),
        edge_connector: Some(EdgeConnector::Bevelled { angle_deg: Some(45) }),
    };
    let b = reload(&mut s, &p);
    assert_eq!(b.fab, s.board.fab);
    assert_eq!(fab::surface_finish(&b), Some("HASL"));
    assert_eq!(fab::mask_colour(&b), Some("Black"));
    assert_eq!(fab::legend_colour(&b), Some("Yellow"));
    // KiCad reads the same values from its own nodes.
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(copper_finish \"HASL\")"), "{text}");
    assert!(text.contains("(color \"Black\")"), "{text}");
    assert!(text.contains("(color \"Yellow\")"), "{text}");
    assert!(text.contains("(edge_plating yes)"), "{text}");
    assert!(text.contains("(castellated_pads no)"), "{text}");
    assert!(text.contains("(edge_connector bevelled)"), "{text}");
    assert!(text.contains("fab_edge_bevel_deg"), "{text}");
    assert!(text.contains("fab_press_fit"), "{text}");
    // Unset parameters write nothing: clearing them removes what was written.
    s.board.fab = FabParams::default();
    let b2 = reload(&mut s, &p);
    assert_eq!(b2.fab, FabParams::default());
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("edge_plating"), "{text}");
    assert!(!text.contains("castellated_pads"), "{text}");
    assert!(!text.contains("edge_connector"), "{text}");
    assert!(!text.contains("fab_edge_bevel_deg"), "{text}");
    assert!(!text.contains("fab_press_fit"), "{text}");
    // The stack values are untouched by the fab edit.
    assert_eq!(fab::surface_finish(&b2), Some("HASL"));
}

// req: REQ_OUT_181
#[test]
fn req_out_181_plain_edge_connector_and_unknown_angle() {
    let (mut s, p, _dir) = open("181b", BOARD);
    s.board.fab.edge_connector = Some(EdgeConnector::Plain);
    let b = reload(&mut s, &p);
    assert_eq!(b.fab.edge_connector, Some(EdgeConnector::Plain));
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(edge_connector yes)"), "{text}");
    // A bevel with no angle is written as the node alone.
    s.board.fab.edge_connector = Some(EdgeConnector::Bevelled { angle_deg: None });
    let b = reload(&mut s, &p);
    assert_eq!(b.fab.edge_connector, Some(EdgeConnector::Bevelled { angle_deg: None }));
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(edge_connector bevelled)"), "{text}");
    assert!(!text.contains("fab_edge_bevel_deg"), "{text}");
}

// req: REQ_OUT_181
#[test]
fn req_out_181_kicad_nodes_read_into_fab_params() {
    let text = BOARD.replace("(castellated_pads yes)", "(castellated_pads no)\n\t\t\t(edge_plating yes)\n\t\t\t(edge_connector bevelled)");
    let (s, _p, _dir) = open("181c", &text);
    assert_eq!(s.board.fab.plated_edge, Some(true));
    assert_eq!(s.board.fab.castellation, Some(false));
    assert_eq!(s.board.fab.edge_connector, Some(EdgeConnector::Bevelled { angle_deg: None }));
}
