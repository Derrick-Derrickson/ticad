//! Opacity command `view.opacity LAYER|CLASS VALUE` (REQ_UI_007, ARCH_REND_003).
//! Changes editor appearance state only and makes no commit.

use crate::appearance::ObjectClass;
use crate::appearance_cmds::{class_name, parse_object_class};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};
use ticad_model::LayerId;

/// Parsed target for [`view.opacity`]: either a board layer or an object class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpacityTarget {
    Layer(LayerId),
    Class(ObjectClass),
}

/// Parse a target string as either a layer name (`F.Cu`, `B.Cu`, ...) or an object class
/// (`track`, `via`, `pad_front`, ...).
pub fn parse_opacity_target(raw: &str) -> Result<OpacityTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("opacity target must not be empty".into());
    }
    if let Some(layer) = LayerId::from_name(trimmed) {
        return Ok(OpacityTarget::Layer(layer));
    }
    if let Ok(cls) = parse_object_class(trimmed) {
        return Ok(OpacityTarget::Class(cls));
    }
    Err(format!("unknown layer or object class '{trimmed}'"))
}

/// Parse an opacity value in `0.0..=1.0` or `0%..=100%`.
pub fn parse_opacity_value(raw: &str) -> Result<f32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("opacity value must not be empty".into());
    }
    if let Some(pct_str) = trimmed.strip_suffix('%') {
        let pct: f32 = pct_str
            .trim()
            .parse()
            .map_err(|_| format!("invalid opacity percentage '{trimmed}'"))?;
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            return Err(format!(
                "opacity percentage must be between 0% and 100%, got '{trimmed}'"
            ));
        }
        return Ok(pct / 100.0);
    }
    let val: f32 = trimmed
        .parse()
        .map_err(|_| format!("invalid opacity value '{trimmed}'"))?;
    if !val.is_finite() || !(0.0..=1.0).contains(&val) {
        return Err(format!(
            "opacity value must be between 0.0 and 1.0 (or 0%..100%), got '{trimmed}'"
        ));
    }
    Ok(val)
}

/// Register `view.opacity`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let appearance = r.appearance();

    let mut cmd = CommandSpec::new("view.opacity", "Set layer or class opacity");
    cmd.description =
        "Set the opacity of a board layer or object class (0.0 to 1.0 or 0% to 100%).".into();
    cmd.keywords = vec![
        "opacity".into(),
        "alpha".into(),
        "transparency".into(),
        "layer".into(),
        "class".into(),
    ];
    cmd.menu = Some("View/Objects".into());
    cmd.example = Some("view.opacity F.Cu 50%".into());
    cmd.read_only = true;
    cmd.params = vec![
        ParamSpec::required("target", ParamType::Text).doc(
            "Layer name (e.g. F.Cu, B.Cu, Edge.Cuts) or object class (e.g. track, via, pad_front, zone).",
        ),
        ParamSpec::required("value", ParamType::Text)
            .doc("Opacity value: 0.0 to 1.0 or percentage 0% to 100%."),
    ];

    r.register(
        cmd,
        Box::new(move |_: &mut Engine, p| {
            let target_raw = p.str("target").unwrap_or_default();
            let target = match parse_opacity_target(target_raw) {
                Ok(t) => t,
                Err(e) => return Reply::error(format!("view.opacity: {e}")),
            };
            let value_raw = p.str("value").unwrap_or_default();
            let opacity = match parse_opacity_value(value_raw) {
                Ok(v) => v,
                Err(e) => return Reply::error(format!("view.opacity: {e}")),
            };
            let label = match target {
                OpacityTarget::Layer(layer) => {
                    appearance.set_layer_opacity(layer, opacity);
                    layer.name().to_string()
                }
                OpacityTarget::Class(cls) => {
                    appearance.set_class_opacity(cls, opacity);
                    class_name(cls).to_string()
                }
            };
            Reply::text(format!("{label} {:.0}%", opacity * 100.0))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::registry;
    use ticad_engine::command::{Params, Value};
    use ticad_engine::Engine;

    fn call(reg: &Registry, eng: &mut Engine, kvs: &[(&str, &str)]) -> Reply {
        let mut p = Params::new();
        for (k, v) in kvs {
            p.0.insert((*k).to_owned(), Value::Text((*v).to_owned()));
        }
        reg.invoke(eng, "view.opacity", p)
    }

    #[test]
    fn parse_opacity_target_accepts_layers_and_classes() {
        assert_eq!(
            parse_opacity_target("F.Cu").unwrap(),
            OpacityTarget::Layer(LayerId::F_CU)
        );
        assert_eq!(
            parse_opacity_target("track").unwrap(),
            OpacityTarget::Class(ObjectClass::Track)
        );
        assert!(parse_opacity_target("not_a_layer_or_class").is_err());
        assert!(parse_opacity_target("  ").is_err());
    }

    #[test]
    fn parse_opacity_value_accepts_unit_and_percent() {
        assert!((parse_opacity_value("50%").unwrap() - 0.5).abs() < 1e-6);
        assert!((parse_opacity_value("0.25").unwrap() - 0.25).abs() < 1e-6);
        assert!((parse_opacity_value("100%").unwrap() - 1.0).abs() < 1e-6);
        assert!((parse_opacity_value("0").unwrap() - 0.0).abs() < 1e-6);
        assert!(parse_opacity_value("150%").is_err());
        assert!(parse_opacity_value("1.5").is_err());
        assert!(parse_opacity_value("-0.1").is_err());
        assert!(parse_opacity_value("NaN").is_err());
    }

    #[test]
    fn view_opacity_updates_appearance_without_commit() {
        let reg = registry();
        let mut eng = Engine::new();
        let rev0 = reg.appearance().revision();

        let r = call(&reg, &mut eng, &[("target", "F.Cu"), ("value", "50%")]);
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(r.text, "F.Cu 50%");
        assert!((reg.appearance().get().layer_opacity(LayerId::F_CU) - 0.5).abs() < 1e-6);
        assert!(reg.appearance().revision() > rev0);

        let r = call(&reg, &mut eng, &[("target", "track"), ("value", "0.25")]);
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(r.text, "track 25%");
        assert!((reg.appearance().get().class_opacity(ObjectClass::Track) - 0.25).abs() < 1e-6);

        let bad = call(&reg, &mut eng, &[("target", "bogus"), ("value", "50%")]);
        assert!(bad.is_error);
    }
}
