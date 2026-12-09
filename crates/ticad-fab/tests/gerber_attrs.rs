//! Acceptance tests for T2.559 Gerber X2 attributes and net attributes selectable
//! (REQ_OUT_002, REQ_OUT_003, ARCH_OUT_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::rasterise;
use ticad_model::Board;

fn test_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG_A")
  (net 2 "VCC,3V3*1%\\2")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 2 2) (end 12 2) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (footprint "R_0603" (layer "F.Cu") (at 20 15)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1.2 1.0) (layers "F.Cu" "F.Mask") (net 1 "SIG_A") (pinfunction "IN"))
    (pad "2" smd circle (at 1 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 2 "VCC,3V3*1%\\2") (property pad_prop_testpoint))
  )
  (segment (start 10 10) (end 19 15) (width 0.25) (layer "F.Cu") (net 1))
  (segment (start 21 15) (end 30 15) (width 0.25) (layer "F.Cu") (net 2))
  (via (at 30 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2))
  (zone (net 1) (net_name "SIG_A") (layer "B.Cu")
    (polygon (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
    (filled_polygon (layer "B.Cu") (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
  )
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn run_gerber(
    board: &Board,
    name: &str,
    x2: Option<bool>,
    net_attrs: Option<bool>,
) -> BTreeMap<String, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), name.to_string());
    let mut settings = Settings::new();
    if let Some(v) = x2 {
        settings.set("x2", toml::Value::Boolean(v));
    }
    if let Some(v) = net_attrs {
        settings.set("net_attributes", toml::Value::Boolean(v));
    }
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None)
        .expect("run gerber")
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 gerber")))
        .collect()
}

// req: REQ_OUT_002
#[test]
fn req_out_002_gerber_written_with_and_without_x2_file_and_aperture_attributes() {
    let board = test_board();

    let default_files = run_gerber(&board, "board", None, None);
    let x2_on_files = run_gerber(&board, "board", Some(true), Some(false));
    assert_eq!(
        default_files, x2_on_files,
        "default must equal x2=true, net_attributes=false"
    );

    let x2_off_files = run_gerber(&board, "board", Some(false), Some(false));
    assert_eq!(
        default_files.keys().collect::<Vec<_>>(),
        x2_off_files.keys().collect::<Vec<_>>()
    );

    for (name, content) in &x2_on_files {
        assert!(
            content.contains("%TF.GenerationSoftware,ticad,ticad,"),
            "{name}: missing %TF.GenerationSoftware"
        );
        assert!(
            content.contains("%TF.FileFunction,"),
            "{name}: missing %TF.FileFunction"
        );
        assert!(
            content.contains("%TF.FilePolarity,"),
            "{name}: missing %TF.FilePolarity"
        );
        assert!(
            content.contains("%TF.ProjectId,board,"),
            "{name}: missing %TF.ProjectId"
        );
    }
    assert!(
        x2_on_files["board-F_Cu.gbr"].contains("%TA.AperFunction,TestPad*%"),
        "F_Cu with x2=true should contain %TA.AperFunction,TestPad*%"
    );
    assert!(
        x2_on_files["board-F_Cu.gbr"].contains("%TD.AperFunction*%"),
        "F_Cu with x2=true should contain %TD.AperFunction*%"
    );

    for (name, content) in &x2_off_files {
        assert!(
            !content.contains("%TF"),
            "{name}: x2=false must not contain %TF"
        );
        assert!(
            !content.contains("%TA"),
            "{name}: x2=false must not contain %TA"
        );
        assert!(
            !content.contains("%TD"),
            "{name}: x2=false must not contain %TD"
        );
        assert!(
            !content.contains("%TO"),
            "{name}: x2=false, net_attributes=false must not contain %TO"
        );
        assert!(content.contains("%FSLAX46Y46*%"), "{name}: missing format");
        assert!(content.contains("%MOMM*%"), "{name}: missing units");
        assert!(
            content.contains("G04 TF.GenerationSoftware,ticad,ticad,"),
            "{name}: missing G04 TF.GenerationSoftware comment"
        );
        assert!(
            content.contains("G04 TF.FileFunction,"),
            "{name}: missing G04 TF.FileFunction comment"
        );
        assert!(
            content.contains("G04 TF.FilePolarity,"),
            "{name}: missing G04 TF.FilePolarity comment"
        );
        assert!(
            content.contains("G04 TF.ProjectId,board,"),
            "{name}: missing G04 TF.ProjectId comment"
        );
    }
    assert!(
        x2_off_files["board-F_Cu.gbr"].contains("G04 TA.AperFunction,TestPad*"),
        "F_Cu with x2=false should carry aperture function in G04 comment"
    );

    // Project name with special Gerber characters must be escaped per Gerber spec.
    let escaped_files = run_gerber(&board, "proj,1*2%3\\4", Some(true), Some(false));
    assert!(
        escaped_files["proj,1*2%3\\4-F_Cu.gbr"]
            .contains("%TF.ProjectId,proj\\u002C1\\u002A2\\u00253\\u005C4,"),
        "ProjectId attribute value must be escaped per Gerber specification"
    );
}

// req: REQ_OUT_003
#[test]
fn req_out_003_copper_layers_with_and_without_net_pin_and_component_attributes() {
    let board = test_board();

    let without = run_gerber(&board, "board", Some(true), Some(false));
    for (name, content) in &without {
        assert!(
            !content.contains("%TO.N,"),
            "{name}: net_attributes=false must not emit %TO.N"
        );
        assert!(
            !content.contains("%TO.C,"),
            "{name}: net_attributes=false must not emit %TO.C"
        );
        assert!(
            !content.contains("%TO.P,"),
            "{name}: net_attributes=false must not emit %TO.P"
        );
    }

    let with = run_gerber(&board, "board", Some(true), Some(true));
    let f_cu = &with["board-F_Cu.gbr"];
    let b_cu = &with["board-B_Cu.gbr"];

    // Net, component, and pin attributes on F_Cu.
    assert!(
        f_cu.contains("%TO.N,SIG_A*%"),
        "F_Cu missing net SIG_A: {f_cu}"
    );
    assert!(
        f_cu.contains("%TO.N,VCC\\u002C3V3\\u002A1\\u0025\\u005C2*%"),
        "F_Cu missing escaped net name: {f_cu}"
    );
    assert!(f_cu.contains("%TO.C,R1*%"), "F_Cu missing component R1");
    assert!(f_cu.contains("%TO.P,R1,1,IN*%"), "F_Cu missing pin R1,1,IN");
    assert!(f_cu.contains("%TO.P,R1,2*%"), "F_Cu missing pin R1,2");
    assert!(f_cu.contains("%TD.N*%"), "F_Cu missing %TD.N*%");
    assert!(f_cu.contains("%TD.C*%"), "F_Cu missing %TD.C*%");
    assert!(f_cu.contains("%TD.P*%"), "F_Cu missing %TD.P*%");

    // Zone on B_Cu carries net attribute.
    assert!(
        b_cu.contains("%TO.N,SIG_A*%"),
        "B_Cu zone missing net SIG_A"
    );

    // Non-copper layers must not emit net/pin/component attributes.
    for stem in ["F_Mask", "F_Silkscreen", "Edge_Cuts"] {
        let content = &with[&format!("board-{stem}.gbr")];
        assert!(
            !content.contains("%TO.N,"),
            "{stem}: non-copper must not emit %TO.N"
        );
        assert!(
            !content.contains("%TO.C,"),
            "{stem}: non-copper must not emit %TO.C"
        );
        assert!(
            !content.contains("%TO.P,"),
            "{stem}: non-copper must not emit %TO.P"
        );
    }

    // With x2=false and net_attributes=true, copper layers emit G04 comments instead of %TO/%TD.
    let comments_only = run_gerber(&board, "board", Some(false), Some(true));
    for (name, content) in &comments_only {
        assert!(
            !content.contains("%TO"),
            "{name}: x2=false must not emit %TO"
        );
        assert!(
            !content.contains("%TD"),
            "{name}: x2=false must not emit %TD"
        );
    }
    let f_cu_c = &comments_only["board-F_Cu.gbr"];
    let b_cu_c = &comments_only["board-B_Cu.gbr"];
    assert!(
        f_cu_c.contains("G04 TO.N,SIG_A*"),
        "F_Cu missing G04 net SIG_A"
    );
    assert!(
        f_cu_c.contains("G04 TO.N,VCC\\u002C3V3\\u002A1\\u0025\\u005C2*"),
        "F_Cu missing escaped G04 net name"
    );
    assert!(
        f_cu_c.contains("G04 TO.C,R1*"),
        "F_Cu missing G04 component R1"
    );
    assert!(
        f_cu_c.contains("G04 TO.P,R1,1,IN*"),
        "F_Cu missing G04 pin R1,1,IN"
    );
    assert!(
        f_cu_c.contains("G04 TO.P,R1,2*"),
        "F_Cu missing G04 pin R1,2"
    );
    assert!(
        b_cu_c.contains("G04 TO.N,SIG_A*"),
        "B_Cu zone missing G04 net SIG_A"
    );
    for stem in ["F_Mask", "F_Silkscreen", "Edge_Cuts"] {
        let content = &comments_only[&format!("board-{stem}.gbr")];
        assert!(
            !content.contains("G04 TO.N,"),
            "{stem}: non-copper must not emit G04 TO.N"
        );
        assert!(
            !content.contains("G04 TO.C,"),
            "{stem}: non-copper must not emit G04 TO.C"
        );
        assert!(
            !content.contains("G04 TO.P,"),
            "{stem}: non-copper must not emit G04 TO.P"
        );
    }
}

#[test]
fn image_identical_in_all_four_combinations() {
    let board = test_board();
    let combos = [(true, false), (true, true), (false, false), (false, true)];
    let outputs: Vec<BTreeMap<String, String>> = combos
        .iter()
        .map(|&(x2, net)| run_gerber(&board, "board", Some(x2), Some(net)))
        .collect();

    let baseline = &outputs[0];
    for (idx, other) in outputs.iter().enumerate().skip(1) {
        assert_eq!(
            baseline.keys().collect::<Vec<_>>(),
            other.keys().collect::<Vec<_>>(),
            "combo {idx} file list differs"
        );
        for (name, base_src) in baseline {
            let other_src = &other[name];
            let base_img = rasterise(base_src, -5.0, -35.0, 50.0, 400, 320);
            let other_img = rasterise(other_src, -5.0, -35.0, 50.0, 400, 320);
            assert_eq!(
                base_img, other_img,
                "rasterised image differs for {name} in combo {:?}",
                combos[idx]
            );
            if matches!(
                name.as_str(),
                "board-F_Cu.gbr"
                    | "board-B_Cu.gbr"
                    | "board-F_Mask.gbr"
                    | "board-F_Silkscreen.gbr"
                    | "board-Edge_Cuts.gbr"
            ) {
                assert!(
                    base_img.iter().any(|&p| p > 127),
                    "{name} should have non-empty rasterised coverage"
                );
            }
        }
    }
}
