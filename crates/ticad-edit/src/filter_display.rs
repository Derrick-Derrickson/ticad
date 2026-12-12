//! Filter result display modes (`mask`, `dim`, `highlight`), intensity setting, and `filter.clear`
//! (T2.152, REQ_UI_130, REQ_UI_131, REQ_UI_132, ARCH_UI_009).
//!
//! Changes editor appearance and active query filter state only and makes no commit.

pub use crate::appearance::FilterDisplayMode;
use crate::appearance_opacity::parse_opacity_value;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};

/// Parse a filter display mode string (`mask`, `dim`, or `highlight`).
pub fn parse_filter_display_mode(raw: &str) -> Result<FilterDisplayMode, String> {
    let norm = raw.trim().to_ascii_lowercase().replace('-', "_");
    match norm.as_str() {
        "mask" | "masked" => Ok(FilterDisplayMode::Mask),
        "dim" | "dimmed" => Ok(FilterDisplayMode::Dim),
        "highlight" | "highlighted" => Ok(FilterDisplayMode::Highlight),
        "" => Err("filter display mode must not be empty".into()),
        _ => Err(format!(
            "unknown filter display mode '{raw}'; expected mask, dim, or highlight"
        )),
    }
}

/// Canonical CLI name of a [`FilterDisplayMode`].
pub fn filter_display_mode_name(mode: FilterDisplayMode) -> &'static str {
    match mode {
        FilterDisplayMode::Mask => "mask",
        FilterDisplayMode::Dim => "dim",
        FilterDisplayMode::Highlight => "highlight",
    }
}

/// Register `filter.display_mode`, `filter.intensity`, and `filter.clear`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let appearance = r.appearance();
    let app_mode = appearance.clone();
    let app_intensity = appearance.clone();
    let app_clear = appearance;
    let query_filter = r.query_filter();

    let mut mode_cmd = CommandSpec::new("filter.display_mode", "Set filter display mode");
    mode_cmd.description =
        "Set how non-matching objects are displayed when a filter is active: mask, dim, or highlight."
            .into();
    mode_cmd.keywords = vec![
        "filter".into(),
        "mask".into(),
        "dim".into(),
        "highlight".into(),
        "query".into(),
    ];
    mode_cmd.menu = Some("View/Filter".into());
    mode_cmd.mcp_name = Some("filter_display_mode".into());
    mode_cmd.example = Some("filter.display_mode mask".into());
    mode_cmd.read_only = true;
    mode_cmd.params = vec![ParamSpec::required("mode", ParamType::Text)
        .doc("Display mode for filter results: mask, dim, or highlight.")];

    r.register(
        mode_cmd,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("mode").unwrap_or_default();
            let mode = match parse_filter_display_mode(raw) {
                Ok(m) => m,
                Err(e) => return Reply::error(format!("filter.display_mode: {e}")),
            };
            app_mode.set_filter_display_mode(mode);
            Reply::text(format!("filter display {}", filter_display_mode_name(mode)))
        }),
    )?;

    let mut intensity_cmd = CommandSpec::new("filter.intensity", "Set filter mask/dim intensity");
    intensity_cmd.description =
        "Set the mask or dim intensity applied to objects that do not match the active filter."
            .into();
    intensity_cmd.keywords = vec![
        "filter".into(),
        "intensity".into(),
        "mask".into(),
        "dim".into(),
        "opacity".into(),
    ];
    intensity_cmd.menu = Some("View/Filter".into());
    intensity_cmd.mcp_name = Some("filter_intensity".into());
    intensity_cmd.example = Some("filter.intensity 75%".into());
    intensity_cmd.read_only = true;
    intensity_cmd.params = vec![ParamSpec::required("value", ParamType::Text)
        .doc("Mask or dim intensity (0.0 to 1.0 or 0% to 100%).")];

    r.register(
        intensity_cmd,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("value").unwrap_or_default();
            let val = match parse_opacity_value(raw) {
                Ok(v) => v,
                Err(e) => return Reply::error(format!("filter.intensity: {e}")),
            };
            app_intensity.set_filter_display_intensity(val);
            Reply::text(format!("filter intensity {:.0}%", val * 100.0))
        }),
    )?;

    let mut clear_cmd = CommandSpec::new("filter.clear", "Clear filter display");
    clear_cmd.description =
        "Clear the active filter or query result and remove its mask, dim, or highlight.".into();
    clear_cmd.keywords = vec![
        "filter".into(),
        "clear".into(),
        "reset".into(),
        "unmask".into(),
        "query".into(),
    ];
    clear_cmd.menu = Some("View/Filter".into());
    clear_cmd.mcp_name = Some("filter_clear".into());
    clear_cmd.example = Some("filter.clear".into());
    clear_cmd.read_only = true;

    r.register(
        clear_cmd,
        Box::new(move |_: &mut Engine, _| {
            query_filter.clear();
            app_clear.clear_filter_display();
            Reply::text("filter cleared")
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_filter_display_modes() {
        assert_eq!(
            parse_filter_display_mode("mask").unwrap(),
            FilterDisplayMode::Mask
        );
        assert_eq!(
            parse_filter_display_mode("DIMMED").unwrap(),
            FilterDisplayMode::Dim
        );
        assert_eq!(
            parse_filter_display_mode("highlight").unwrap(),
            FilterDisplayMode::Highlight
        );
        assert!(parse_filter_display_mode("").is_err());
        assert!(parse_filter_display_mode("bogus").is_err());
    }
}
