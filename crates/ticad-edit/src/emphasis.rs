//! Active-layer emphasis and routing display modes: `view.emphasis` and `view.emphasis_cycle`
//! (REQ_UI_008, REQ_UI_009, REQ_RTE_166, ARCH_REND_003).
//! Changes editor appearance state only and makes no commit.

use crate::appearance::{Appearance, EmphasisMode};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};
use ticad_model::LayerId;

/// Parse an emphasis mode string (`normal`, `dim`, or `hide`).
pub fn parse_emphasis_mode(raw: &str) -> Result<EmphasisMode, String> {
    let norm = raw.trim().to_ascii_lowercase().replace('-', "_");
    match norm.as_str() {
        "normal" | "off" => Ok(EmphasisMode::Normal),
        "dim" | "high_contrast" => Ok(EmphasisMode::Dim),
        "hide" | "single" | "single_layer" => Ok(EmphasisMode::Hide),
        "" => Err("emphasis mode must not be empty".into()),
        _ => Err(format!(
            "unknown emphasis mode '{raw}'; expected normal, dim, or hide"
        )),
    }
}

/// Canonical CLI name of an [`EmphasisMode`].
pub fn emphasis_mode_name(mode: EmphasisMode) -> &'static str {
    match mode {
        EmphasisMode::Normal => "normal",
        EmphasisMode::Dim => "dim",
        EmphasisMode::Hide => "hide",
    }
}

/// Cycle to the next emphasis mode (`Normal -> Dim -> Hide -> Normal`).
pub fn next_emphasis_mode(mode: EmphasisMode) -> EmphasisMode {
    match mode {
        EmphasisMode::Normal => EmphasisMode::Dim,
        EmphasisMode::Dim => EmphasisMode::Hide,
        EmphasisMode::Hide => EmphasisMode::Normal,
    }
}

/// Effective layer opacity after applying [`EmphasisMode::Dim`] to non-active layers.
pub fn effective_layer_opacity(appearance: &Appearance, layer: LayerId) -> f32 {
    let mut opacity = appearance.layer_opacity(layer).clamp(0.0, 1.0);
    if appearance.emphasis_mode() == EmphasisMode::Dim && layer != appearance.active_layer() {
        opacity *= appearance.emphasis_dim_factor().clamp(0.0, 1.0);
    }
    opacity
}

/// Whether `layer` is effectively visible after applying [`EmphasisMode::Hide`].
pub fn is_layer_effectively_visible(appearance: &Appearance, layer: LayerId) -> bool {
    appearance.effective_layer_visible(layer)
}

/// Register `view.emphasis` and `view.emphasis_cycle`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let appearance = r.appearance();

    let mut set_cmd = CommandSpec::new("view.emphasis", "Set layer emphasis mode");
    set_cmd.description =
        "Set active-layer emphasis mode to normal, dim, or hide (single layer).".into();
    set_cmd.keywords = vec![
        "emphasis".into(),
        "highlight".into(),
        "dim".into(),
        "hide".into(),
        "single".into(),
        "layer".into(),
        "contrast".into(),
    ];
    set_cmd.menu = Some("View/Layers".into());
    set_cmd.example = Some("view.emphasis dim".into());
    set_cmd.read_only = true;
    set_cmd.params = vec![ParamSpec::required("mode", ParamType::Text)
        .doc("Emphasis mode: normal, dim, or hide (single layer).")];

    let app_set = appearance.clone();
    r.register(
        set_cmd,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("mode").unwrap_or_default();
            let mode = match parse_emphasis_mode(raw) {
                Ok(m) => m,
                Err(e) => return Reply::error(format!("view.emphasis: {e}")),
            };
            app_set.set_emphasis_mode(mode);
            Reply::text(format!("emphasis {}", emphasis_mode_name(mode)))
        }),
    )?;

    let mut cycle_cmd = CommandSpec::new("view.emphasis_cycle", "Cycle layer emphasis mode");
    cycle_cmd.description =
        "Cycle active-layer emphasis mode between normal, dim, and hide.".into();
    cycle_cmd.keywords = vec![
        "emphasis".into(),
        "cycle".into(),
        "dim".into(),
        "hide".into(),
        "single".into(),
        "hotkey".into(),
    ];
    cycle_cmd.menu = Some("View/Layers".into());
    cycle_cmd.example = Some("view.emphasis_cycle".into());
    cycle_cmd.bindings = vec!["Shift+S".into()];
    cycle_cmd.read_only = true;

    r.register(
        cycle_cmd,
        Box::new(move |_: &mut Engine, _| {
            let next = next_emphasis_mode(appearance.emphasis_mode());
            appearance.set_emphasis_mode(next);
            Reply::text(format!("emphasis {}", emphasis_mode_name(next)))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_cycle_emphasis_modes() {
        assert_eq!(parse_emphasis_mode("normal").unwrap(), EmphasisMode::Normal);
        assert_eq!(parse_emphasis_mode("DIM").unwrap(), EmphasisMode::Dim);
        assert_eq!(parse_emphasis_mode("hide").unwrap(), EmphasisMode::Hide);
        assert_eq!(parse_emphasis_mode("single-layer").unwrap(), EmphasisMode::Hide);
        assert!(parse_emphasis_mode("").is_err());
        assert!(parse_emphasis_mode("unknown").is_err());

        assert_eq!(next_emphasis_mode(EmphasisMode::Normal), EmphasisMode::Dim);
        assert_eq!(next_emphasis_mode(EmphasisMode::Dim), EmphasisMode::Hide);
        assert_eq!(next_emphasis_mode(EmphasisMode::Hide), EmphasisMode::Normal);
    }
}
