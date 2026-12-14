//! T3.011: `rule.conflicts` and the DRC warning for conflicting rules (REQ_RUL_019).

use std::path::{Path, PathBuf};

use ticad_core::ops::Op;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::reflect::Value;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_RUL_019
#[test]
fn req_rul_019_conflicts_listed_and_reported_before_drc() {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let Some(src) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()) else {
        eprintln!("corpus board not available, skipping");
        return;
    };
    let dir = Dir(std::env::temp_dir().join(format!("ticad-rule-conflicts-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let dst = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let reg = registry();

    let r = reg.invoke(&mut e, "rule.conflicts", Params::new());
    assert_eq!(r.text, "no conflicting rules");

    let b = e.board().unwrap();
    let net = b.tracks.iter().map(|t| b.net_name(t.net).to_owned()).find(|n| !n.is_empty()).unwrap();
    let rules = format!(
        "(version 1)\n(rule \"wide\" (constraint track_width (min 0.5mm)) (condition \"A.Type == 'Track'\"))\n(rule \"narrow\" (constraint track_width (max 0.3mm)) (condition \"A.NetName == '{net}'\"))\n"
    );
    e.apply(vec![Op::SetSetting { path: "rules.custom_text".into(), value: Value::Str(rules) }]).unwrap();
    let r = reg.invoke(&mut e, "rule.conflicts", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with(&format!("1 conflict:\nrules 'wide' and 'narrow' both set track_width for track on {net} on ")), "{}", r.text);

    let r = reg.invoke(&mut e, "check.drc", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let w = r.warning.unwrap_or_default();
    assert!(w.contains("warning: rules 'wide' and 'narrow' both set track_width"), "{w}");
}
