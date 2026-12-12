//! Acceptance tests for pluggable neutral-format exporters (T2.572, REQ_OUT_041).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_fab::framework::{
    load_outputs, write_outputs_partial_ctx, OutputDef, Registry, Settings, Snapshot,
};
use ticad_fab::plugin_export::{
    build_neutral_data, load_exporters, register_toml_exporters, ExporterKind, NeutralExportData,
    PythonExporterGenerator,
};
use ticad_model::par::NoCtx;
use ticad_model::Board;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_plugin_export_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sample_board() -> Board {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "VCC")
	(net 2 "GND")
	(footprint "Resistor_SMD:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20 90)
		(property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(property "MPN" "RC0603FR-0710KL" (at 0 0) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111114"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC"))
		(pad "2" smd rect (at 0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND"))
	)
	(footprint "Capacitor_SMD:C_0603" (layer "B.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 30 25)
		(property "Reference" "C1" (at 0 -1.5) (layer "B.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "100n" (at 0 1.5) (layer "B.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask") (net 1 "VCC"))
		(pad "2" smd rect (at 0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask") (net 2 "GND"))
	)
)
"#;
    let tree = ticad_model::read::parse_parallel(pcb).unwrap();
    ticad_model::read::from_sexpr(&tree).unwrap()
}

// req: REQ_OUT_041
#[test]
fn req_out_041_installed_exporter_selected_by_user_writes_component_pin_and_net_data() {
    let tmp = TempDir::new("both");
    let board = sample_board();
    let snap = Snapshot::new(Arc::new(board), "test_board");

    // 1. External program exporter declared in ticad.toml (uses python3 as a portable external CLI).
    let ext_script = tmp.path().join("ext_exporter.py");
    std::fs::write(
        &ext_script,
        r#"import json, sys
data = json.load(sys.stdin)
out = {
    "refs": [c["reference"] for c in data["components"]],
    "mpn": data["components"][0]["fields"].get("MPN") if data["components"][0]["reference"] == "R1" else None,
    "pins": [(c["reference"], p["pad"], p["net"]) for c in data["components"] for p in c["pins"]],
    "nets": {n["name"]: [(m["reference"], m["pad"]) for m in n["members"]] for n in data["nets"]},
}
sys.stdout.write(json.dumps(out, sort_keys=True))
"#,
    )
    .unwrap();

    let toml_path = tmp.path().join("ticad.toml");
    let toml_src = format!(
        r#"[[exporter]]
id = "ext_neutral"
program = "python3"
args = ["{}"]
extension = "json"
title = "External Neutral JSON"

[[output]]
generator = "ext_neutral"
"#,
        ext_script.display()
    );
    std::fs::write(&toml_path, &toml_src).unwrap();

    let mut reg = Registry::with_defaults();
    let ext_infos = register_toml_exporters(&toml_path, &mut reg).unwrap();
    assert_eq!(ext_infos.len(), 1);
    assert_eq!(ext_infos[0].id, "ext_neutral");
    assert_eq!(ext_infos[0].kind, ExporterKind::External);

    // 2. Python plugin exporter through ticad-script embedding.
    let plugin_dir = tmp.path().join("plugins").join("neutral_py");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.py"),
        r#"import json, ticad

@ticad.exporter("py_neutral", title="Python Neutral", extension="txt")
def export_neutral(data):
    # Verify read-only data only: attempting to invoke a board command must fail.
    try:
        ticad.invoke("board.save")
    except RuntimeError:
        pass
    else:
        raise AssertionError("exporter should not have write access to board")
    lines = []
    for c in data["components"]:
        lines.append(f"COMP {c['reference']} {c['value']} {c['side']} {c['x_mm']},{c['y_mm']}")
        for p in c["pins"]:
            lines.append(f"PIN {c['reference']}.{p['pad']} -> {p['net']}")
    for n in data["nets"]:
        members = ",".join(f"{m['reference']}.{m['pad']}" for m in n["members"])
        lines.append(f"NET {n['name']}: {members}")
    return "\n".join(lines) + "\n"
"#,
    )
    .unwrap();

    let infos = ticad_script::plugin::scan(&[tmp.path().join("plugins")], 9001);
    assert_eq!(infos.len(), 1);
    assert!(infos[0].errors.is_empty(), "plugin load errors: {:?}", infos[0].errors);
    assert_eq!(infos[0].exporters.len(), 1);
    let py_exp = &infos[0].exporters[0];
    assert_eq!(py_exp.id, "py_neutral");

    let plugin_name = infos[0].name.clone();
    let exp_id = py_exp.id.clone();
    let py_gen = PythonExporterGenerator::new(
        exp_id.clone(),
        py_exp.title.clone(),
        py_exp.description.clone(),
        py_exp.extension.clone(),
        Arc::new(move |id, json_data, default_filename| {
            ticad_script::plugin::run_exporter(9001, &plugin_name, id, json_data, default_filename)
        }),
    );
    reg.register_arc(Arc::new(py_gen)).unwrap();

    // User selects both installed exporters via [[output]] definitions.
    let toml_both = format!(
        r#"{toml_src}
[[output]]
generator = "py_neutral"
"#
    );
    std::fs::write(&toml_path, &toml_both).unwrap();
    let defs = load_outputs(&toml_path, &reg).unwrap();
    assert_eq!(defs.len(), 2);

    let out_dir = tmp.path().join("out");
    let report = write_outputs_partial_ctx(&snap, &out_dir, &reg, &defs, &NoCtx, None).unwrap();
    assert!(report.errors.is_empty(), "unexpected errors: {:?}", report.errors);
    assert_eq!(report.files.len(), 2);

    let ext_text = std::fs::read_to_string(out_dir.join("test_board.json")).unwrap();
    let ext_val: serde_json::Value = serde_json::from_str(&ext_text).unwrap();
    assert_eq!(ext_val["refs"], serde_json::json!(["C1", "R1"]));
    assert_eq!(ext_val["nets"]["VCC"], serde_json::json!([["C1", "1"], ["R1", "1"]]));
    assert_eq!(ext_val["nets"]["GND"], serde_json::json!([["C1", "2"], ["R1", "2"]]));

    let py_text = std::fs::read_to_string(out_dir.join("test_board.txt")).unwrap();
    assert!(py_text.contains("COMP R1 10k top"));
    assert!(py_text.contains("COMP C1 100n bottom"));
    assert!(py_text.contains("PIN R1.1 -> VCC"));
    assert!(py_text.contains("NET VCC: C1.1,R1.1"));

    // Also verify neutral data struct directly.
    let neutral: NeutralExportData = build_neutral_data(&snap, &Settings::new()).unwrap();
    assert_eq!(neutral.components.len(), 2);
    assert_eq!(neutral.nets.len(), 2);
    let _ = load_exporters(&toml_path).unwrap();
}

#[test]
fn exporter_failure_reported_and_other_outputs_still_written() {
    let tmp = TempDir::new("failure");
    let board = sample_board();
    let snap = Snapshot::new(Arc::new(board), "fail_test");

    let fail_script = tmp.path().join("fail_exporter.py");
    std::fs::write(
        &fail_script,
        "import sys\nsys.stderr.write('simulated exporter crash\\n')\nsys.exit(2)\n",
    )
    .unwrap();

    let ok_script = tmp.path().join("ok_exporter.py");
    std::fs::write(
        &ok_script,
        "import sys\nsys.stdin.read()\nsys.stdout.write('OK_OUTPUT')\n",
    )
    .unwrap();

    let toml_path = tmp.path().join("ticad.toml");
    std::fs::write(
        &toml_path,
        format!(
            r#"[[exporter]]
id = "broken_exp"
program = "python3"
args = ["{}"]
extension = "bad"

[[exporter]]
id = "working_exp"
program = "python3"
args = ["{}"]
extension = "ok"
"#,
            fail_script.display(),
            ok_script.display()
        ),
    )
    .unwrap();

    let mut reg = Registry::with_defaults();
    register_toml_exporters(&toml_path, &mut reg).unwrap();

    let defs = vec![
        OutputDef {
            generator: "position".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "broken_exp".to_string(),
            settings: Settings::new(),
            name: None,
        },
        OutputDef {
            generator: "working_exp".to_string(),
            settings: Settings::new(),
            name: None,
        },
    ];

    let out_dir = tmp.path().join("out");
    let report = write_outputs_partial_ctx(&snap, &out_dir, &reg, &defs, &NoCtx, None).unwrap();

    // Failure is reported with the exporter ID and stderr message.
    assert_eq!(report.errors.len(), 1, "expected 1 error, got {:?}", report.errors);
    assert!(report.errors[0].contains("broken_exp"));
    assert!(report.errors[0].contains("simulated exporter crash"));

    // Other outputs (position CSV and working_exp) were still written!
    assert!(out_dir.join("fail_test-pos.csv").is_file());
    assert_eq!(
        std::fs::read_to_string(out_dir.join("fail_test.ok")).unwrap(),
        "OK_OUTPUT"
    );
}

#[test]
fn exporter_id_clashes_with_builtin_or_duplicate_are_rejected() {
    let tmp = TempDir::new("clash");

    for builtin in ["gerber", "gerber_job", "bom", "position", "excellon"] {
        let toml_path = tmp.path().join(format!("clash_{builtin}.toml"));
        std::fs::write(
            &toml_path,
            format!(
                r#"[[exporter]]
id = "{builtin}"
program = "python3"
"#
            ),
        )
        .unwrap();
        let mut reg = Registry::with_defaults();
        let err = register_toml_exporters(&toml_path, &mut reg).unwrap_err();
        assert!(
            err.contains(builtin) && err.contains("duplicate"),
            "expected duplicate error for `{builtin}`, got: {err}"
        );
    }

    let dup_toml = tmp.path().join("dup.toml");
    std::fs::write(
        &dup_toml,
        r#"[[exporter]]
id = "custom_a"
program = "python3"

[[exporter]]
id = "custom_a"
program = "python3"
"#,
    )
    .unwrap();
    let mut reg = Registry::with_defaults();
    let err = register_toml_exporters(&dup_toml, &mut reg).unwrap_err();
    assert!(err.contains("custom_a") && err.contains("duplicate"), "got: {err}");

    // Registering a Python exporter with a built-in or already-registered ID also fails.
    let mut reg = Registry::with_defaults();
    let toml_one = tmp.path().join("one.toml");
    std::fs::write(
        &toml_one,
        r#"[[exporter]]
id = "custom_ext"
program = "python3"
"#,
    )
    .unwrap();
    register_toml_exporters(&toml_one, &mut reg).unwrap();

    for clash_id in ["gerber", "custom_ext"] {
        let py_gen = PythonExporterGenerator::new(
            clash_id,
            "Clash",
            "",
            "txt",
            Arc::new(|_, _, _| Ok(Vec::new())),
        );
        let err = reg.register_arc(Arc::new(py_gen)).unwrap_err();
        assert!(err.contains(clash_id) && err.contains("duplicate"), "got: {err}");
    }
}

#[test]
fn external_exporter_respects_timeout_and_cancellation() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use ticad_fab::framework::{Generator, OutputSink, Settings};
    use ticad_fab::plugin_export::{ExternalExporterGenerator, ExternalExporterSpec};
    use ticad_model::par::TaskCtx;

    struct CancelCtx(AtomicBool);
    impl TaskCtx for CancelCtx {
        fn cancelled(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    let spec = ExternalExporterSpec {
        id: "hung_ext".into(),
        program: PathBuf::from("python3"),
        args: vec!["-c".into(), "import time; time.sleep(10)".into()],
        extension: "txt".into(),
        title: "Hung".into(),
        description: String::new(),
    };

    let board = ticad_model::Board::new();
    let snap = Snapshot::new(Arc::new(board), "hung_test");
    let settings = Settings::new();

    // 1. Timeout kills the child promptly instead of hanging for 10 seconds.
    let gen_timeout = ExternalExporterGenerator::new(spec.clone())
        .with_timeout(Duration::from_millis(120));
    let mut sink = OutputSink::new();
    let t0 = Instant::now();
    let err = gen_timeout.generate(&snap, &settings, &mut sink).unwrap_err();
    assert!(err.contains("timed out"), "expected timeout error, got: {err}");
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "timeout took too long: {:?}",
        t0.elapsed()
    );

    // 2. Cancellation stops and kills the child promptly.
    let gen_cancel = ExternalExporterGenerator::new(spec)
        .with_timeout(Duration::from_secs(10));
    let ctx = Arc::new(CancelCtx(AtomicBool::new(false)));
    let ctx_setter = Arc::clone(&ctx);
    let trigger = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        ctx_setter.0.store(true, Ordering::Relaxed);
    });
    let mut sink = OutputSink::new();
    let t1 = Instant::now();
    let err = gen_cancel
        .generate_ctx(&snap, &settings, &mut sink, ctx.as_ref())
        .unwrap_err();
    let _ = trigger.join();
    assert!(err.contains("cancelled"), "expected cancelled error, got: {err}");
    assert!(
        t1.elapsed() < Duration::from_secs(3),
        "cancellation took too long: {:?}",
        t1.elapsed()
    );
}
