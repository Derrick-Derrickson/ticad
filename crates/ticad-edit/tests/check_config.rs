//! Integration tests for `check.enable`, `check.severity`, `check.drc`, online DRC,
//! and `.kicad_pro` / `.kicad_dru` / `.kicad_pcb` round-trip (T2.494).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ticad_core::Session;
use ticad_drc::{DrcConfig, DrcMode};
use ticad_edit::commands;
use ticad_edit::online_drc::{check_step, EditStep, StepOutcome};
use ticad_edit::state::RuleMode;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::{LayerId, NetId, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2494-{tag}-{}", std::process::id()));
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

fn write_fixture(dir: &Path) -> PathBuf {
    let pcb_path = dir.join("board.kicad_pcb");
    let pro_path = dir.join("board.kicad_pro");
    let dru_path = dir.join("board.kicad_dru");

    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 20) (end 20 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000011"))
  (segment (start 10 20.50) (end 20 20.50) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000012"))
)
"#;
    let pro = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "min_track_width": 0.1
      }
    }
  }
}
"#;
    let dru = r#"(version 1)

# User header comment
(rule "wide_clear"
  # Keep this comment and mil unit
  (constraint clearance (min 40mil)))
"#;

    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();
    std::fs::write(&dru_path, dru).unwrap();
    pcb_path
}

fn wait_online_drc_keys(e: &Engine) -> std::collections::BTreeSet<String> {
    let t0 = Instant::now();
    loop {
        if let Some(keys) = e.online_drc_keys() {
            return keys;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "online DRC did not settle");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn invoke(e: &mut Engine, reg: &ticad_edit::Registry, cmd: &str, args: &[(&str, &str)]) -> String {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.text(k, v);
    }
    let r = reg.invoke(e, cmd, p);
    assert!(!r.is_error, "{cmd} failed: {}", r.text);
    r.text
}

#[test]
fn engine_check_enable_controls_batch_drc_online_stage_and_check_step() {
    let tmp = TempDir::new("enable");
    let pcb = write_fixture(tmp.path());

    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    let reg = commands::registry();

    // Baseline: both track_width and wide_clear clearance appear in batch check.drc and online stage.
    let drc0 = invoke(&mut e, &reg, "check.drc", &[]);
    assert!(drc0.contains("track_width"), "{drc0}");
    assert!(drc0.contains("clearance"), "{drc0}");
    let online0 = wait_online_drc_keys(&e);
    assert!(online0.iter().any(|k| k.starts_with("track_width|")), "{online0:?}");
    assert!(online0.iter().any(|k| k.starts_with("clearance|")), "{online0:?}");

    // Disable track_width for batch only -> check.drc omits it, online DRC keeps it.
    invoke(&mut e, &reg, "check.enable", &[("name", "track_width"), ("scope", "batch"), ("state", "off")]);
    let drc1 = invoke(&mut e, &reg, "check.drc", &[]);
    assert!(!drc1.contains("track_width"), "batch should skip track_width:\n{drc1}");
    assert!(drc1.contains("clearance"), "{drc1}");
    let online1 = wait_online_drc_keys(&e);
    assert!(online1.iter().any(|k| k.starts_with("track_width|")), "online should keep track_width: {online1:?}");

    // Flip: enable track_width for batch, disable it for online -> check.drc has it, online DRC omits it.
    invoke(&mut e, &reg, "check.enable", &[("name", "track_width"), ("scope", "batch"), ("state", "on")]);
    invoke(&mut e, &reg, "check.enable", &[("name", "track_width"), ("scope", "online"), ("state", "off")]);
    let drc2 = invoke(&mut e, &reg, "check.drc", &[]);
    assert!(drc2.contains("track_width"), "batch should report track_width:\n{drc2}");
    let online2 = wait_online_drc_keys(&e);
    assert!(!online2.iter().any(|k| k.starts_with("track_width|")), "online should skip track_width: {online2:?}");

    // Interactive check_step: a track violating clearance is rejected by default, then allowed when
    // `copper_clearance` is disabled for online mode.
    let step = EditStep::RouteTrack {
        net: NetId(2),
        layer: LayerId::F_CU,
        start: Point::new(10_000_000, 20_300_000),
        end: Point::new(20_000_000, 20_300_000),
        width: 250_000,
    };
    let snap_before = e.snapshot().unwrap();
    assert!(matches!(check_step(RuleMode::Block, &step, &snap_before), StepOutcome::Reject { .. }));

    invoke(&mut e, &reg, "check.enable", &[("name", "copper_clearance"), ("scope", "online"), ("state", "off")]);
    let snap_after = e.snapshot().unwrap();
    assert_eq!(check_step(RuleMode::Block, &step, &snap_after), StepOutcome::Allow);
}

#[test]
fn engine_check_severity_updates_drc_preserves_dru_comments_and_round_trips() {
    let tmp = TempDir::new("severity");
    let pcb = write_fixture(tmp.path());

    let mut e = Engine::new();
    e.open(&pcb).unwrap();
    let reg = commands::registry();

    // Set track_width to warning and verify check.drc output shows [warning].
    invoke(&mut e, &reg, "check.severity", &[("name", "track_width"), ("severity", "warning")]);
    let drc_warn = invoke(&mut e, &reg, "check.drc", &[]);
    assert!(drc_warn.contains(" [warning] track_width "), "expected [warning] in:\n{drc_warn}");

    // Set custom rule `wide_clear` to warning; comments and `40mil` must remain intact.
    invoke(&mut e, &reg, "check.severity", &[("name", "wide_clear"), ("severity", "warning")]);
    let dru_text = &e.board().unwrap().custom_rules;
    assert!(dru_text.contains("# User header comment"), "{dru_text}");
    assert!(dru_text.contains("# Keep this comment and mil unit"), "{dru_text}");
    assert!(dru_text.contains("(min 40mil)"), "{dru_text}");
    assert!(dru_text.contains("(severity warning)"), "{dru_text}");

    let drc_custom_warn = invoke(&mut e, &reg, "check.drc", &[]);
    assert!(drc_custom_warn.contains(" [warning] clearance "), "expected [warning] clearance in:\n{drc_custom_warn}");

    // Also toggle an enable so drc_config is non-empty for round-trip.
    invoke(&mut e, &reg, "check.enable", &[("name", "hole_to_hole"), ("scope", "online"), ("state", "off")]);

    // Save through Session/Engine and reload from disk.
    e.save(None).unwrap();
    drop(e);

    // Verify .kicad_pro has board.design_settings.rule_severities.
    let pro_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(tmp.path().join("board.kicad_pro")).unwrap()).unwrap();
    assert_eq!(
        pro_json["board"]["design_settings"]["rule_severities"]["track_width"],
        "warning"
    );

    // Verify .kicad_dru has (severity warning) and preserved comments.
    let saved_dru = std::fs::read_to_string(tmp.path().join("board.kicad_dru")).unwrap();
    assert!(saved_dru.contains("# Keep this comment and mil unit"), "{saved_dru}");
    assert!(saved_dru.contains("(severity warning)"), "{saved_dru}");

    // Reload via Session and verify board state.
    let reopened = Session::open(&pcb).unwrap();
    assert_eq!(
        reopened.board.rules.rule_severities.get("track_width").map(String::as_str),
        Some("warning")
    );
    assert!(!DrcConfig::from_board(&reopened.board).is_enabled("hole_to_hole", DrcMode::Online));
    let parsed_dru = ticad_rules::parse_rules(&reopened.board.custom_rules);
    assert_eq!(parsed_dru[0].severity, ticad_rules::Severity::Warning);

    // Set track_width and wide_clear to ignore and verify check.drc omits both.
    let mut e2 = Engine::new();
    e2.open(&pcb).unwrap();
    invoke(&mut e2, &reg, "check.severity", &[("name", "track_width"), ("severity", "ignore")]);
    invoke(&mut e2, &reg, "check.severity", &[("name", "wide_clear"), ("severity", "ignore")]);
    let drc_ignored = invoke(&mut e2, &reg, "check.drc", &[]);
    assert!(!drc_ignored.contains("track_width"), "ignored track_width must not appear:\n{drc_ignored}");
    assert!(!drc_ignored.contains("clearance"), "ignored wide_clear must not appear:\n{drc_ignored}");
}
