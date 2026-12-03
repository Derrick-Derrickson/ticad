//! DRC check enable and severity configuration commands: `check.enable` and `check.severity`
//! (T2.494, REQ_RUL_013, REQ_RUL_014).

use std::collections::BTreeMap;

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::Op;
use ticad_drc::config::{parse_mode, parse_severity, severity_str, DrcConfig, DrcMode};
use ticad_engine::{Engine, EngineError};
use ticad_model::Value;
use ticad_rules::{write_rules, RuleSet};

fn set_enable(e: &mut Engine, name: &str, scope: &str, state: &str) -> Result<String, EngineError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError("check.enable: name cannot be empty".into()));
    }
    let mode = parse_mode(scope)
        .ok_or_else(|| EngineError("check.enable: scope must be online or batch".into()))?;
    let on = match state.trim().to_ascii_lowercase().as_str() {
        "on" | "true" => true,
        "off" | "false" => false,
        _ => return Err(EngineError("check.enable: state must be on or off".into())),
    };
    let mut cfg = DrcConfig::from_board(e.board()?);
    cfg.set_enabled(name, mode, on);
    e.apply(vec![Op::SetSetting {
        path: "drc.config".into(),
        value: Value::Str(cfg.to_json()),
    }])?;
    let mode_str = match mode {
        DrcMode::Online => "online",
        DrcMode::Batch => "batch",
    };
    Ok(format!("{name} {mode_str} {}", if on { "on" } else { "off" }))
}

fn set_severity(e: &mut Engine, name: &str, sev_raw: &str) -> Result<String, EngineError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError("check.severity: name cannot be empty".into()));
    }
    let sev = parse_severity(sev_raw)
        .ok_or_else(|| EngineError("check.severity: severity must be error, warning, or ignore".into()))?;
    let sev_label = severity_str(sev);
    let b = e.board()?;
    let mut rs = RuleSet::parse(&b.custom_rules);
    if rs.iter().any(|r| r.name == name) {
        for r in &mut rs.0 {
            if r.name == name {
                r.severity = sev;
            }
        }
        let text = write_rules(&rs);
        e.apply(vec![Op::SetSetting {
            path: "rules.custom_text".into(),
            value: Value::Str(text),
        }])?;
    } else {
        let mut map: BTreeMap<String, String> = b
            .rules
            .rule_severities
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        map.insert(name.to_owned(), sev_label.to_owned());
        let json = serde_json::to_string(&map).map_err(|err| EngineError(err.to_string()))?;
        e.apply(vec![Op::SetSetting {
            path: "rules.severities".into(),
            value: Value::Str(json),
        }])?;
    }
    Ok(format!("{name} severity {sev_label}"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.enable", "Enable or disable DRC check");
    s.description = "Enable or disable a DRC check type or design rule separately for online or batch runs.".into();
    s.keywords = vec!["drc".into(), "check".into(), "enable".into(), "disable".into(), "online".into(), "batch".into()];
    s.menu = Some("Tools/DRC Check Enable".into());
    s.mcp_name = Some("check_enable".into());
    s.example = Some("check.enable copper_clearance online off".into());
    s.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Check type ID, violation type, or design rule name."),
        ParamSpec::required("scope", ParamType::Text).doc("Run mode: online or batch."),
        ParamSpec::required("state", ParamType::Text).doc("Enable state: on or off."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            reply(set_enable(
                e,
                p.str("name").unwrap_or(""),
                p.str("scope").unwrap_or(""),
                p.str("state").unwrap_or(""),
            ))
        }),
    )?;

    let mut s = CommandSpec::new("check.severity", "Set DRC severity");
    s.description = "Assign error, warning, or ignore severity to a DRC violation type or custom design rule.".into();
    s.keywords = vec!["drc".into(), "severity".into(), "warning".into(), "ignore".into(), "error".into()];
    s.menu = Some("Tools/DRC Severity".into());
    s.mcp_name = Some("check_severity".into());
    s.example = Some("check.severity track_width warning".into());
    s.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Violation type or custom rule name."),
        ParamSpec::required("severity", ParamType::Text).doc("Severity level: error, warning, or ignore."),
    ];
    r.register(
        s,
        Box::new(|e, p| reply(set_severity(e, p.str("name").unwrap_or(""), p.str("severity").unwrap_or("")))),
    )?;

    Ok(())
}
