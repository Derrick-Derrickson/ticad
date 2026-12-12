//! Headless DRC CLI acceptance tests (T2.574, REQ_RUL_167, REQ_RUL_168).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ticad-drc-cli-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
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

fn ticad() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ticad"));
    c.env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("TICAD_THREADS");
    c
}

fn run_ticad(args: &[&str]) -> Output {
    ticad().args(args).output().expect("run ticad")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Minimal clean 2-layer board with a valid outline and one 0603 resistor.
const CLEAN_BOARD_PCB: &str = r#"(kicad_pcb
  (version 20240108)
  (generator "ticad")
  (generator_version "0.1")
  (general
    (thickness 1.6)
  )
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (36 "B.SilkS" user "B.Silkscreen")
    (35 "F.Paste" user)
    (37 "F.SilkS" user "F.Silkscreen")
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
    (46 "B.Fab" user)
    (47 "F.Fab" user)
  )
  (setup
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 100 80) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000105"))
  )
)
"#;

/// Board with a `copper_edge_clearance` violation (pad at x=0.2 mm, within default 0.5 mm of Edge.Cuts).
fn board_with_edge_violation() -> String {
    format!(
        "{}\n  (footprint \"TestLib:TP_1\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-000000000201\") (at 0.2 15)\n    (property \"Reference\" \"TP1\" (at 3 0 0) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0000-000000000202\"))\n    (property \"Value\" \"TP\" (at 3 1.5 0) (layer \"F.Fab\") (uuid \"00000000-0000-0000-0000-000000000203\"))\n    (pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (net 0 \"\") (uuid \"00000000-0000-0000-0000-000000000204\"))\n  )\n)\n",
        CLEAN_BOARD_PCB.trim_end().trim_end_matches(')')
    )
}

/// Board with two GND pads and an unfilled GND zone covering both pads (no tracks).
/// Without `--refill`, `unconnected_items` fires; with `--refill`, the zone connects them.
const UNFILLED_ZONE_BOARD_PCB: &str = r#"(kicad_pcb
  (version 20240108)
  (generator "ticad")
  (generator_version "0.1")
  (general
    (thickness 1.6)
  )
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (35 "F.Paste" user)
    (37 "F.SilkS" user "F.Silkscreen")
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
    (47 "F.Fab" user)
  )
  (setup
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 100 80) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "0R" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "GND") (uuid "00000000-0000-0000-0000-000000000104"))
  )
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "R2" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "Value" "0R" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "GND") (uuid "00000000-0000-0000-0000-000000000204"))
  )
  (zone
    (net 1)
    (net_name "GND")
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000301")
    (hatch edge 0.5)
    (connect_pads yes (clearance 0.2))
    (min_thickness 0.2)
    (fill (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 10 10) (xy 50 10) (xy 50 30) (xy 10 30)))
  )
)
"#;

/// Strip the variable elapsed-time substring `in <dt>` from the DRC header line so two runs can
/// be compared deterministically.
fn normalize_drc_text(s: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("DRC ")
            && let Some(in_idx) = rest.find(" in ")
            && let Some(colon_idx) = rest[in_idx..].find(':')
        {
            let before = &rest[..in_idx];
            let after = &rest[in_idx + colon_idx..];
            lines.push(format!("DRC {before}{after}"));
            continue;
        }
        lines.push(line.to_owned());
    }
    lines.join("\n").trim_end().to_owned()
}

// req: REQ_RUL_167
#[test]
fn req_rul_167_headless_drc_with_severities_refill_and_parity_writes_report() {
    let dir = TempDir::new("req-rul-167");

    // 1. `--help` documents options and exit codes 0, 1, 2.
    let help = run_ticad(&["drc", "--help"]);
    assert!(help.status.success(), "--help failed: {}", stderr(&help));
    let help_txt = stdout(&help);
    for needle in [
        "--severity",
        "--refill",
        "--parity",
        "--format",
        "--output",
        "--threads",
        "0",
        "1",
        "2",
    ] {
        assert!(
            help_txt.contains(needle),
            "expected `{needle}` in `ticad drc --help`:\n{help_txt}"
        );
    }

    // 2. Severity filtering: configure `copper_edge_clearance` as warning, keep a clearance error as error.
    let sev_board = dir.path().join("sev.kicad_pcb");
    let pcb_two_viols = format!(
        "{}\n  (segment (start 0.1 10) (end 0.1 20) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"00000000-0000-0000-0000-000000000201\"))\n  (segment (start 30 20) (end 40 20) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"00000000-0000-0000-0000-000000000202\"))\n  (segment (start 30 20.1) (end 40 20.1) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"00000000-0000-0000-0000-000000000203\"))\n)\n",
        CLEAN_BOARD_PCB.trim_end().trim_end_matches(')')
    );
    std::fs::write(&sev_board, pcb_two_viols).unwrap();
    let set_warn = run_ticad(&[
        "run",
        sev_board.to_str().unwrap(),
        "check.severity",
        "name=copper_edge_clearance",
        "severity=warning",
        "--save",
    ]);
    assert!(
        set_warn.status.success(),
        "check.severity failed: {}",
        stderr(&set_warn)
    );

    let err_out = run_ticad(&[
        "drc",
        sev_board.to_str().unwrap(),
        "--severity",
        "error",
        "--format",
        "json",
    ]);
    assert_eq!(err_out.status.code(), Some(1), "expected exit 1 for error");
    let err_json: serde_json::Value =
        serde_json::from_str(&stdout(&err_out)).expect("valid json for --severity error");
    let err_viols = err_json["violations"].as_array().expect("violations array");
    assert!(
        !err_viols.is_empty(),
        "expected at least one error violation in: {err_json}"
    );
    assert!(
        err_viols.iter().all(|v| v["severity"] == "error"),
        "expected only error violations in --severity error: {err_json}"
    );

    let warn_out = run_ticad(&[
        "drc",
        sev_board.to_str().unwrap(),
        "--severity",
        "warning",
        "--format",
        "json",
    ]);
    assert_eq!(
        warn_out.status.code(),
        Some(1),
        "expected exit 1 for warning"
    );
    let warn_json: serde_json::Value =
        serde_json::from_str(&stdout(&warn_out)).expect("valid json for --severity warning");
    let warn_viols = warn_json["violations"].as_array().expect("violations array");
    assert!(
        warn_viols.iter().any(|v| v["kind"] == "copper_edge_clearance"),
        "expected copper_edge_clearance warning in: {warn_json}"
    );
    assert!(
        warn_viols.iter().all(|v| v["severity"] == "warning"),
        "expected only warning violations in --severity warning: {warn_json}"
    );

    let all_out = run_ticad(&[
        "drc",
        sev_board.to_str().unwrap(),
        "--severity",
        "all",
        "--format",
        "json",
        "--threads",
        "2",
    ]);
    assert_eq!(all_out.status.code(), Some(1), "expected exit 1 for all");
    let all_json: serde_json::Value =
        serde_json::from_str(&stdout(&all_out)).expect("valid json for --severity all");
    let all_viols = all_json["violations"].as_array().expect("violations array");
    assert!(
        all_viols.iter().any(|v| v["severity"] == "error")
            && all_viols.iter().any(|v| v["severity"] == "warning"),
        "expected both error and warning in --severity all: {all_json}"
    );

    // 3. `--format html` and `--output FILE` write self-contained HTML and text reports.
    let html_file = dir.path().join("drc-report.html");
    let html_out = run_ticad(&[
        "drc",
        sev_board.to_str().unwrap(),
        "--format",
        "html",
        "--output",
        html_file.to_str().unwrap(),
    ]);
    assert_eq!(html_out.status.code(), Some(1));
    let html = std::fs::read_to_string(&html_file).expect("html report written");
    assert!(
        html.contains("<!DOCTYPE html>") && html.contains("<html"),
        "expected HTML document"
    );
    assert!(
        !html.contains("http://") && !html.contains("https://"),
        "HTML report must be self-contained with no network references"
    );
    assert!(
        html.contains("copper_edge_clearance"),
        "expected violation kind in HTML report"
    );

    let txt_file = dir.path().join("drc-report.txt");
    let txt_out = run_ticad(&[
        "drc",
        sev_board.to_str().unwrap(),
        "--format",
        "text",
        "--output",
        txt_file.to_str().unwrap(),
    ]);
    assert_eq!(txt_out.status.code(), Some(1));
    let txt = std::fs::read_to_string(&txt_file).expect("text report written");
    assert!(txt.contains("DRC "), "expected text report in output file");

    // 4. `--refill` refills stale zones before running DRC.
    let zone_board = dir.path().join("zone.kicad_pcb");
    std::fs::write(&zone_board, UNFILLED_ZONE_BOARD_PCB).unwrap();
    let fill_init = run_ticad(&["run", zone_board.to_str().unwrap(), "zone.fill_all", "--save"]);
    assert!(fill_init.status.success(), "zone.fill_all failed: {}", stderr(&fill_init));
    // Add a net-0 pad inside the filled zone so the fill becomes stale and overlaps it.
    let with_pad = format!(
        "{}\n  (footprint \"TestLib:TP_1\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-000000000401\") (at 30 20)\n    (property \"Reference\" \"TP1\" (at 0 -1.5 0) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0000-000000000402\"))\n    (property \"Value\" \"TP\" (at 0 1.5 0) (layer \"F.Fab\") (uuid \"00000000-0000-0000-0000-000000000403\"))\n    (pad \"1\" smd rect (at 0 0) (size 0.9 0.95) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (net 0 \"\") (uuid \"00000000-0000-0000-0000-000000000404\"))\n  )\n)\n",
        std::fs::read_to_string(&zone_board).unwrap().trim_end().trim_end_matches(')')
    );
    std::fs::write(&zone_board, with_pad).unwrap();
    let without_refill = run_ticad(&["drc", zone_board.to_str().unwrap()]);
    assert_eq!(
        without_refill.status.code(),
        Some(1),
        "stale zone fill overlapping new track must fail DRC"
    );
    let with_refill = run_ticad(&["drc", zone_board.to_str().unwrap(), "--refill"]);
    assert_eq!(
        with_refill.status.code(),
        Some(0),
        "expected --refill to clear stale zone overlap; stdout:\n{}\nstderr:\n{}",
        stdout(&with_refill),
        stderr(&with_refill)
    );

    // 5. `--parity` runs netlist parity checks even if `schematic_parity` was disabled in config.
    let parity_board = dir.path().join("parity.kicad_pcb");
    std::fs::write(&parity_board, CLEAN_BOARD_PCB).unwrap();
    let disable_par = run_ticad(&[
        "run",
        parity_board.to_str().unwrap(),
        "check.enable",
        "name=schematic_parity",
        "scope=batch",
        "state=off",
        "--save",
    ]);
    assert!(
        disable_par.status.success(),
        "check.enable failed: {}",
        stderr(&disable_par)
    );
    let nl_path = dir.path().join("parity.net");
    std::fs::write(
        &nl_path,
        r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "TestLib:R_0603"))
    (comp (ref "U1") (value "LM358") (footprint "Package_SO:SOIC-8"))
  )
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "GND") (node (ref "R1") (pin "2")))
  )
)
"#,
    )
    .unwrap();
    // Save stored netlist in the project directory next to parity.kicad_pcb.
    let proj = ticad_project::Project::open_lenient(&parity_board).unwrap();
    proj.save_last_netlist(&std::fs::read_to_string(&nl_path).unwrap())
        .unwrap();

    let no_parity = run_ticad(&["drc", parity_board.to_str().unwrap()]);
    assert_eq!(
        no_parity.status.code(),
        Some(0),
        "with schematic_parity disabled and no --parity, board should pass"
    );
    let with_parity = run_ticad(&[
        "drc",
        parity_board.to_str().unwrap(),
        "--parity",
        "--format",
        "json",
    ]);
    assert_eq!(
        with_parity.status.code(),
        Some(1),
        "with --parity, missing footprint U1 must be detected and exit 1"
    );
    let par_json: serde_json::Value =
        serde_json::from_str(&stdout(&with_parity)).expect("valid json for --parity");
    let par_viols = par_json["violations"].as_array().unwrap();
    assert!(
        par_viols
            .iter()
            .any(|v| v["kind"] == "schematic_parity" || v["kind"] == "missing_footprint"),
        "expected parity violation in: {par_json}"
    );
}

// req: REQ_RUL_168
#[test]
fn req_rul_168_non_zero_exit_code_when_violations_remain_and_zero_when_clean_or_waived() {
    let dir = TempDir::new("req-rul-168");

    // 1. Clean board -> exit 0.
    let clean = dir.path().join("clean.kicad_pcb");
    std::fs::write(&clean, CLEAN_BOARD_PCB).unwrap();
    let out = run_ticad(&["drc", clean.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "clean board must exit 0");

    // 2. Board with violation -> exit 1.
    let dirty = dir.path().join("dirty.kicad_pcb");
    std::fs::write(&dirty, board_with_edge_violation()).unwrap();
    let out = run_ticad(&["drc", dirty.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "open violation must exit 1");

    // 3. Waive the violation -> exit 0 (waived ones do not count).
    let waive = run_ticad(&[
        "run",
        dirty.to_str().unwrap(),
        "check.waive",
        "violation=#0",
        "comment=accepted",
        "--save",
    ]);
    assert!(
        waive.status.success(),
        "check.waive failed: {}",
        stderr(&waive)
    );
    let out = run_ticad(&["drc", dirty.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "waived violation must not count toward exit code 1; stdout:\n{}",
        stdout(&out)
    );

    // 4. Warning-only board -> `--severity error` exits 0, `--severity warning` exits 1.
    let warn_board = dir.path().join("warn.kicad_pcb");
    std::fs::write(&warn_board, board_with_edge_violation()).unwrap();
    let set_warn = run_ticad(&[
        "run",
        warn_board.to_str().unwrap(),
        "check.severity",
        "name=copper_edge_clearance",
        "severity=warning",
        "--save",
    ]);
    assert!(set_warn.status.success());
    assert_eq!(
        run_ticad(&["drc", warn_board.to_str().unwrap(), "--severity", "error"])
            .status
            .code(),
        Some(0),
        "warning-only board with --severity error must exit 0"
    );
    assert_eq!(
        run_ticad(&["drc", warn_board.to_str().unwrap(), "--severity", "warning"])
            .status
            .code(),
        Some(1),
        "warning-only board with --severity warning must exit 1"
    );

    // 5. Usage and file errors -> exit 2.
    for bad_args in [
        vec!["drc"],
        vec!["drc", clean.to_str().unwrap(), "--bogus"],
        vec!["drc", clean.to_str().unwrap(), "--severity", "critical"],
        vec!["drc", clean.to_str().unwrap(), "--format", "xml"],
        vec!["drc", clean.to_str().unwrap(), "--threads", "0"],
        vec!["drc", clean.to_str().unwrap(), "--output"],
        vec!["drc", dir.path().join("missing.kicad_pcb").to_str().unwrap()],
        vec![
            "drc",
            clean.to_str().unwrap(),
            "--output",
            dir.path().join("no_such_dir/report.txt").to_str().unwrap(),
        ],
    ] {
        let out = run_ticad(&bad_args);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {bad_args:?}, got {:?}, stderr: {}",
            out.status.code(),
            stderr(&out)
        );
    }
}

#[test]
fn existing_invocation_prints_the_same_report() {
    let dir = TempDir::new("existing-report");
    let board = dir.path().join("board.kicad_pcb");
    std::fs::write(&board, board_with_edge_violation()).unwrap();

    let cli_out = run_ticad(&["drc", board.to_str().unwrap()]);
    assert_eq!(cli_out.status.code(), Some(1));
    let cli_text = stdout(&cli_out);

    let mut engine = ticad_dsl::front_end_engine();
    engine.set_online_drc(false);
    engine.open(&board).expect("open board in engine");
    let engine_text = engine.drc(None, 1000).expect("Engine::drc");

    let header = cli_text.lines().next().unwrap_or("");
    assert!(
        header.contains("| info: schematic_parity: no netlist imported"),
        "default `ticad drc` header must keep parity notice:\n{header}"
    );
    assert!(
        cli_text.lines().any(|l| l.starts_with("#0 ")),
        "expected #0 violation line in:\n{cli_text}"
    );

    assert_eq!(
        normalize_drc_text(&cli_text),
        normalize_drc_text(&engine_text),
        "default `ticad drc` output must match `Engine::drc` report:\nCLI:\n{cli_text}\nENGINE:\n{engine_text}"
    );
}
