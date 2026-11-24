use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::fab::FabParams;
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

fn open(name: &str, text: &str) -> (Session, PathBuf) {
    let d = std::env::temp_dir().join(format!("ticad-fabparams-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("b.kicad_pcb");
    std::fs::write(&p, text).unwrap();
    (Session::open(&p).unwrap(), p)
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

// req: REQ_OUT_181
#[test]
fn req_out_181_fabrication_parameters_stored_with_board() {
    let (mut s, p) = open("181", BOARD);
    // The file's own values are read into the board.
    assert_eq!(s.board.fab.surface_finish.as_deref(), Some("ENIG"));
    assert_eq!(s.board.fab.mask_colour.as_deref(), Some("Green"));
    assert_eq!(s.board.fab.legend_colour.as_deref(), Some("White"));
    assert_eq!(s.board.fab.castellation, Some(true));
    assert_eq!(s.board.fab.plated_edge, None);
    // Set each parameter, save, reload.
    s.board.fab = FabParams {
        surface_finish: Some("HASL".into()),
        mask_colour: Some("Black".into()),
        legend_colour: Some("Yellow".into()),
        plated_edge: Some(true),
        castellation: Some(false),
        press_fit: Some(true),
        edge_bevel_deg: Some(45),
    };
    let b = reload(&mut s, &p);
    assert_eq!(b.fab, s.board.fab);
    // Unset parameters write nothing: clearing them removes what was written.
    s.board.fab = FabParams { surface_finish: Some("HASL".into()), ..FabParams::default() };
    let b2 = reload(&mut s, &p);
    assert_eq!(b2.fab.plated_edge, None);
    assert_eq!(b2.fab.edge_bevel_deg, None);
    assert_eq!(b2.fab.castellation, None);
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:fab_plated_edge"));
    assert!(!text.contains("castellated_pads"));
}
