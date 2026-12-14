//! T3.010: `rule.preview_scope`, `rule.unreachable` and the DRC warning for rules whose scope
//! matches nothing (REQ_RUL_018, REQ_RUL_020).

use std::path::{Path, PathBuf};

use ticad_core::ops::Op;
use ticad_edit::commands::registry;
use ticad_edit::{HighlightMode, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::reflect::Value;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of the pic_programmer corpus board, opened; None when the corpus is not built.
fn open(name: &str) -> Option<(Dir, Engine, Registry)> {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let Some(src) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()) else {
        eprintln!("corpus board not available, skipping");
        return None;
    };
    let dir = std::env::temp_dir().join(format!("ticad-rule-scope-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join("pic_programmer.kicad_pcb");
    std::fs::copy(src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    Some((Dir(dir), e, registry()))
}

fn set_rules(e: &mut Engine, text: &str) {
    e.apply(vec![Op::SetSetting { path: "rules.custom_text".into(), value: Value::Str(text.into()) }]).unwrap();
}

// req: REQ_RUL_020
#[test]
fn req_rul_020_scope_preview_highlights_and_counts() {
    let Some((_dir, mut e, reg)) = open("preview") else { return };
    let hl = reg.highlight();
    let b = e.board().unwrap().clone();
    let fp = b.footprints.iter().find(|f| f.pads.len() > 2).unwrap().clone();

    // A condition: the pads of one footprint are highlighted and counted.
    let cond = format!("A.Type == 'Pad' && A.Reference == '{}'", fp.reference);
    let r = reg.invoke(&mut e, "rule.preview_scope", Params::new().text("scope", &cond));
    assert!(!r.is_error, "{}", r.text);
    let n = fp.pads.len();
    assert!(r.text.contains(&format!("matches {n} objects ({n} pad)")), "{}", r.text);
    assert_eq!(hl.mode(), HighlightMode::DimOthers);
    let want: std::collections::BTreeSet<String> = fp.pads.iter().map(|p| p.uuid.clone()).collect();
    assert_eq!(hl.items(), want);

    // A rule name: its condition is previewed.
    set_rules(&mut e, "(version 1)\n(rule \"all_tracks\" (constraint track_width (min 0.2mm)) (condition \"A.Type == 'Track'\"))\n");
    let r = reg.invoke(&mut e, "rule.preview_scope", Params::new().text("scope", "all_tracks"));
    assert!(!r.is_error, "{}", r.text);
    let tracks = b.tracks.len();
    assert!(r.text.starts_with(&format!("rule 'all_tracks' matches {tracks} objects ({tracks} track)")), "{}", r.text);
    assert_eq!(hl.items().len(), tracks);

    // A scope matching nothing clears the highlight; a bad condition is an error naming it.
    let r = reg.invoke(&mut e, "rule.preview_scope", Params::new().text("scope", "A.NetName == 'NO_SUCH_NET'"));
    assert!(r.text.contains("matches no object"), "{}", r.text);
    assert_eq!(hl.mode(), HighlightMode::Off);
    let r = reg.invoke(&mut e, "rule.preview_scope", Params::new().text("scope", "A.NetClas == 'x'"));
    assert!(r.is_error && r.text.contains("unknown property"), "{}", r.text);

    // The preview is view state: no commit.
    let before = e.snapshot().unwrap().rev;
    reg.invoke(&mut e, "rule.preview_scope", Params::new().text("scope", &cond));
    assert_eq!(e.snapshot().unwrap().rev, before);
}

// req: REQ_RUL_018
#[test]
fn req_rul_018_rule_matching_nothing_reported_before_drc() {
    let Some((_dir, mut e, reg)) = open("unreachable") else { return };
    let r = reg.invoke(&mut e, "rule.unreachable", Params::new());
    assert_eq!(r.text, "every enabled rule matches at least one object");

    set_rules(
        &mut e,
        r#"(version 1)
(rule "ghost" (constraint clearance (min 0.3mm)) (condition "A.NetName == 'NO_SUCH_NET'"))
(rule "tracks" (constraint track_width (min 0.1mm)) (condition "A.Type == 'Track'"))
(rule "tracks_again" (constraint track_width (min 0.1mm)) (condition "A.Type == 'Track'"))
(rule "off" (enabled no) (constraint clearance (min 0.3mm)) (condition "A.NetName == 'ALSO_MISSING'"))
"#,
    );
    let r = reg.invoke(&mut e, "rule.unreachable", Params::new());
    assert!(!r.is_error, "{}", r.text);
    // Only the enabled rule that matches nothing; `tracks`, shadowed by `tracks_again`, is a
    // conflict and not listed here.
    assert_eq!(r.text, "1 rule matches no object:\nghost: (A.NetName == 'NO_SUCH_NET')");

    // DRC names it as a warning beside its report.
    let r = reg.invoke(&mut e, "check.drc", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let w = r.warning.unwrap_or_default();
    assert!(w.contains("warning: rule 'ghost' matches no object"), "{w}");
    assert!(!w.contains("'tracks'") && !w.contains("'off'"), "{w}");
}
