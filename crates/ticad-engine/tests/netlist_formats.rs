//! Tests for T2.448: third-party netlist readers (generic keyword ASCII and Telesis)
//! for `REQ_LIB_158`.

use std::path::{Path, PathBuf};
use ticad_interop::import::netlist::read_ascii::parse_ascii;
use ticad_interop::import::netlist::read_telesis::parse_telesis;
use ticad_engine::eco::PlanOptions;
use ticad_engine::structure::parse_netlist;
use ticad_engine::Engine;

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const FP_2PAD: &str = r#"(footprint "FP_2PAD"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const NATIVE_EQUIV: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_2PAD"))
    (comp (ref "C1") (value "100nF") (footprint "Custom:FP_2PAD")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "C1") (pin "1")))
    (net (code "2") (name "GND")
      (node (ref "R1") (pin "2"))
      (node (ref "C1") (pin "2"))))
)
"#;

const ASCII_NETLIST: &str = r#"*PADS-PCB*
*PART*
R1 Custom:FP_2PAD 10k
C1 Custom:FP_2PAD 100nF
*NET*
*SIGNAL* VCC
R1.1 C1.1
*SIGNAL* GND
R1.2 C1.2
*END*
"#;

const TELESIS_NETLIST: &str = r#"$PACKAGES
Custom:FP_2PAD! 10k; R1
Custom:FP_2PAD! 100nF; C1
$NETS
VCC; R1.1,
     C1.1
GND; R1.2 C1.2
$END
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-nl-fmt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn setup_board(dir: &Path) -> (PathBuf, Vec<PathBuf>) {
    let lib = dir.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP_2PAD.kicad_mod"), FP_2PAD).unwrap();
    let board = dir.join("b.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    (board, vec![dir.join("libs")])
}

fn assert_same_netlist_core(actual: &ticad_engine::structure::Netlist, expected: &ticad_engine::structure::Netlist) {
    assert_eq!(actual.comps.len(), expected.comps.len());
    for (a, e) in actual.comps.iter().zip(expected.comps.iter()) {
        assert_eq!(a.reference, e.reference);
        assert_eq!(a.value, e.value);
        assert_eq!(a.footprint, e.footprint);
    }
    assert_eq!(actual.pins, expected.pins);
}

// req: REQ_LIB_158
#[test]
fn req_lib_158_generic_keyword_ascii_netlist_imported() {
    let native = parse_netlist(NATIVE_EQUIV).unwrap();
    let ascii = parse_netlist(ASCII_NETLIST).unwrap();
    assert_same_netlist_core(&ascii, &native);

    // Also verify PARTS/NETS/NET/END keyword style.
    let alt_ascii = "\
PARTS
R1 Custom:FP_2PAD 10k
C1 Custom:FP_2PAD 100nF
NETS
NET VCC R1.1 C1.1
NET GND R1.2 C1.2
END
";
    let parsed_alt = parse_netlist(alt_ascii).unwrap();
    assert_same_netlist_core(&parsed_alt, &native);

    let d = Scratch::new("ascii");
    let (board_path, libs) = setup_board(&d);
    let nl_path = d.join("design.asc");
    std::fs::write(&nl_path, ASCII_NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board_path).unwrap();
    let summary = e
        .plan_netlist_with_options(
            &nl_path,
            PlanOptions {
                libs,
                board_path: Some(board_path),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(summary.contains("R1") && summary.contains("C1"), "summary: {summary}");
    e.apply_netlist(&[]).unwrap();

    let b = e.board().unwrap();
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    let c1 = b.footprints.iter().find(|f| f.reference == "C1").unwrap();
    assert_eq!(r1.value, "10k");
    assert_eq!(c1.value, "100nF");
    assert_eq!(b.net_name(r1.pads[0].net), "VCC");
    assert_eq!(b.net_name(r1.pads[1].net), "GND");
    assert_eq!(b.net_name(c1.pads[0].net), "VCC");
    assert_eq!(b.net_name(c1.pads[1].net), "GND");
}

// req: REQ_LIB_158
#[test]
fn req_lib_158_telesis_netlist_imported() {
    let native = parse_netlist(NATIVE_EQUIV).unwrap();
    let telesis = parse_netlist(TELESIS_NETLIST).unwrap();
    assert_same_netlist_core(&telesis, &native);

    let d = Scratch::new("telesis");
    let (board_path, libs) = setup_board(&d);
    let nl_path = d.join("design.tel");
    std::fs::write(&nl_path, TELESIS_NETLIST).unwrap();

    let mut e = Engine::new();
    e.open(&board_path).unwrap();
    let summary = e
        .plan_netlist_with_options(
            &nl_path,
            PlanOptions {
                libs,
                board_path: Some(board_path),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(summary.contains("R1") && summary.contains("C1"), "summary: {summary}");
    e.apply_netlist(&[]).unwrap();

    let b = e.board().unwrap();
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    let c1 = b.footprints.iter().find(|f| f.reference == "C1").unwrap();
    assert_eq!(r1.value, "10k");
    assert_eq!(c1.value, "100nF");
    assert_eq!(b.net_name(r1.pads[0].net), "VCC");
    assert_eq!(b.net_name(r1.pads[1].net), "GND");
    assert_eq!(b.net_name(c1.pads[0].net), "VCC");
    assert_eq!(b.net_name(c1.pads[1].net), "GND");
}

#[test]
fn malformed_file_gives_line_numbered_error() {
    // ASCII: missing footprint on line 3
    let bad_ascii_part = "*PART*\nR1 Custom:FP_2PAD 10k\nC1\n*NET*\n*SIGNAL* VCC\nR1.1\n*END*\n";
    let err = parse_netlist(bad_ascii_part).unwrap_err().0;
    assert!(err.contains("line 3"), "expected line 3 in error: {err}");

    // ASCII: malformed pin node on line 6
    let bad_ascii_pin = "*PART*\nR1 Custom:FP_2PAD 10k\n*NET*\n*SIGNAL* VCC\nR1.1\nBADNODE\n*END*\n";
    let err = parse_netlist(bad_ascii_pin).unwrap_err().0;
    assert!(err.contains("line 6"), "expected line 6 in error: {err}");

    // Telesis: missing ';' on line 3
    let bad_tel_pkg = "$PACKAGES\nCustom:FP_2PAD! 10k; R1\nCustom:FP_2PAD 100nF C1\n$NETS\nVCC; R1.1\n$END\n";
    let err = parse_netlist(bad_tel_pkg).unwrap_err().0;
    assert!(err.contains("line 3"), "expected line 3 in error: {err}");

    // Telesis: malformed pin node on line 6
    let bad_tel_pin = "$PACKAGES\nCustom:FP_2PAD! 10k; R1\n$NETS\nVCC; R1.1\nGND; R1.\n$END\n";
    let err = parse_netlist(bad_tel_pin).unwrap_err().0;
    assert!(err.contains("line 5"), "expected line 5 in error: {err}");

    // Unrecognized format
    let err = parse_netlist("not a valid netlist\n").unwrap_err().0;
    assert!(err.contains("line 1"), "expected line 1 in error: {err}");
}

#[test]
fn truncated_inputs_never_panic() {
    for sample in [ASCII_NETLIST, TELESIS_NETLIST] {
        let lines: Vec<&str> = sample.lines().collect();
        for k in 0..=lines.len() {
            let cut = lines[..k].join("\n");
            let _ = parse_netlist(&cut);
            let _ = parse_ascii(&cut);
            let _ = parse_telesis(&cut);
        }
    }
}
