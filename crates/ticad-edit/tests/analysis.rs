//! The `analysis.run` and `analysis.export` commands (T3.048), with a stub analysis.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_core::jobs::JobCtx;
use ticad_core::Snapshot;
use ticad_edit::Registry;
use ticad_engine::{Engine, Reply};
use ticad_signal::analysis::{Analysis, AnalysisResult, Cell, Column, Param, ParamValue, Params, Row, Schema};

struct Stub;

impl Analysis for Stub {
    fn id(&self) -> &'static str {
        "stub"
    }
    fn params(&self) -> Schema {
        vec![Param { name: "clearance", unit: "mm", default: ParamValue::Length(0), doc: "A length." }]
    }
    fn run(&self, _: &Snapshot, p: &Params, _: &JobCtx) -> AnalysisResult {
        let cells = vec![Cell::Int(p.length("clearance").unwrap_or(-1))];
        AnalysisResult {
            columns: vec![Column::with_unit("clearance", "nm")],
            rows: vec![Row { cells, items: Vec::new() }],
            ..AnalysisResult::default()
        }
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn line(reg: &Registry, e: &mut Engine, text: &str) -> Reply {
    let (id, params) = ticad_edit::tl::parse_line(reg, text).expect("parses").expect("a command");
    reg.invoke(e, &id, params)
}

#[test]
fn analysis_commands_run_and_export_the_result_of_the_current_revision() {
    let dir = Scratch(std::env::temp_dir().join(format!("ticad_t3048_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let board = dir.0.join("b.kicad_pcb");
    std::fs::copy(src, &board).unwrap();

    let reg = ticad_edit::commands::registry();
    reg.analysis().register(Arc::new(Stub)).unwrap();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let csv = dir.0.join("out.csv");
    let export = format!("analysis.export stub {}", csv.display());

    let r = line(&reg, &mut e, &export);
    assert!(r.is_error && r.text.contains("run analysis.run stub"), "{}", r.text);
    for bad in ["analysis.run nope", "analysis.run stub width=1", "analysis.run stub clearance", "analysis.run stub clearance=1 clearance=2"] {
        assert!(line(&reg, &mut e, bad).is_error, "{bad}");
    }

    let history = e.s().unwrap().history().len();
    let r = line(&reg, &mut e, "analysis.run stub clearance=0.1+0.1");
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "stub: 1 rows\nclearance (nm)\n200000\n");
    assert_eq!(e.s().unwrap().history().len(), history, "read-only");
    assert_eq!(reg.analysis().result("stub").expect("kept for the panel").revision, e.s().unwrap().rev());

    let r = line(&reg, &mut e, &export);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(std::fs::read_to_string(&csv).unwrap(), "clearance (nm)\n200000\n");
    let json = dir.0.join("out.JSON");
    assert!(!line(&reg, &mut e, &format!("analysis.export stub {}", json.display())).is_error);
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(v["rows"], serde_json::json!([[200000]]));
    let r = line(&reg, &mut e, &format!("analysis.export stub {}", dir.0.join("out.txt").display()));
    assert!(r.is_error && r.text.contains(".csv or .json"), "{}", r.text);

    // A changed board makes the result stale; opening a board forgets it.
    assert!(!line(&reg, &mut e, "place.move U1 x=12.5 y=30").is_error);
    let r = line(&reg, &mut e, &export);
    assert!(r.is_error && r.text.contains("board changed"), "{}", r.text);
    assert!(!line(&reg, &mut e, "analysis.run stub").is_error);
    assert!(!line(&reg, &mut e, &format!("board.open {}", board.display())).is_error);
    assert!(reg.analysis().result("stub").is_none());
}

#[test]
fn view_analysis_overlay_switches_the_shown_analysis() {
    let reg = ticad_edit::commands::registry();
    reg.analysis().register(Arc::new(Stub)).unwrap();
    let mut e = Engine::new();
    let r = line(&reg, &mut e, "view.analysis_overlay stub");
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("analysis.run stub"), "says how to get a result: {}", r.text);
    assert_eq!(reg.analysis().overlay().as_deref(), Some("stub"));
    let r = line(&reg, &mut e, "view.analysis_overlay nope");
    assert!(r.is_error && r.text.contains("unknown analysis"), "{}", r.text);
    assert_eq!(reg.analysis().overlay().as_deref(), Some("stub"), "an error changes nothing");
    let r = line(&reg, &mut e, "view.analysis_overlay off");
    assert_eq!(r.text, "analysis overlay: off");
    assert_eq!(reg.analysis().overlay(), None);
}
