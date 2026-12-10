//! Ratsnest display settings and `view.ratsnest*` registry commands (REQ_UI_095, REQ_UI_096,
//! REQ_RTE_162, REQ_RTE_164).
//!
//! Controls global ratsnest visibility, straight or curved line mode, line thickness in pixels,
//! and per-net / per-net-class visibility overrides without mutating the board.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};

/// Default ratsnest line thickness in logical pixels.
pub const DEFAULT_RATSNEST_THICKNESS_PX: f32 = 1.0;

/// Minimum supported ratsnest line thickness in logical pixels.
pub const MIN_RATSNEST_THICKNESS_PX: f32 = 0.25;

/// Maximum supported ratsnest line thickness in logical pixels.
pub const MAX_RATSNEST_THICKNESS_PX: f32 = 10.0;

/// Display geometry for ratsnest lines (REQ_UI_096, REQ_RTE_164).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RatsnestLineMode {
    #[default]
    Straight,
    Curved,
}

impl RatsnestLineMode {
    /// Parse `"straight"` or `"curved"`.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "straight" => Ok(Self::Straight),
            "curved" | "curve" => Ok(Self::Curved),
            other => Err(format!(
                "unknown ratsnest line mode '{other}' (expected straight or curved)"
            )),
        }
    }

    /// Canonical lowercase name for this line mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Curved => "curved",
        }
    }
}

/// Per-view ratsnest display configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct RatsnestViewSettings {
    pub visible: bool,
    pub line_mode: RatsnestLineMode,
    pub thickness_px: f32,
    /// Colour each ratsnest line by the layers on which it starts and ends (`REQ_UI_099`).
    pub colour_by_layers: bool,
    /// Show ratsnest lines only for the selected footprint or pad (`REQ_RTE_165`).
    pub local_only: bool,
    /// Explicit per-net visibility overrides; `Some(true)` overrides a hidden net class.
    pub net_overrides: BTreeMap<String, bool>,
    /// Net classes whose ratsnest lines are hidden by default.
    pub hidden_classes: BTreeSet<String>,
}

impl Default for RatsnestViewSettings {
    fn default() -> Self {
        Self {
            visible: true,
            line_mode: RatsnestLineMode::Straight,
            thickness_px: DEFAULT_RATSNEST_THICKNESS_PX,
            colour_by_layers: false,
            local_only: false,
            net_overrides: BTreeMap::new(),
            hidden_classes: BTreeSet::new(),
        }
    }
}

impl RatsnestViewSettings {
    /// Returns `true` when ratsnest edges for `net_name` (member of `class_names`) should be drawn.
    pub fn is_net_visible<'a>(
        &self,
        net_name: &str,
        class_names: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        if !self.visible {
            return false;
        }
        if let Some(&vis) = self.net_overrides.get(net_name) {
            return vis;
        }
        !class_names
            .into_iter()
            .any(|c| self.hidden_classes.contains(c))
    }

    /// Set explicit per-net ratsnest visibility.
    pub fn set_net_visible(&mut self, net: &str, visible: bool) {
        let key = net.trim().to_owned();
        if key.is_empty() {
            return;
        }
        self.net_overrides.insert(key, visible);
    }

    /// Set per-net-class ratsnest visibility.
    pub fn set_class_visible(&mut self, class: &str, visible: bool) {
        let key = class.trim().to_owned();
        if key.is_empty() {
            return;
        }
        if visible {
            self.hidden_classes.remove(&key);
        } else {
            self.hidden_classes.insert(key);
        }
    }

    /// Validate and set line thickness in logical pixels.
    pub fn set_thickness_px(&mut self, thickness: f32) -> Result<f32, String> {
        if !thickness.is_finite() || thickness <= 0.0 {
            return Err(format!(
                "ratsnest thickness must be a positive number, got {thickness}"
            ));
        }
        let clamped = thickness.clamp(MIN_RATSNEST_THICKNESS_PX, MAX_RATSNEST_THICKNESS_PX);
        self.thickness_px = clamped;
        Ok(clamped)
    }
}

/// Shared thread-safe handle to [`RatsnestViewSettings`].
#[derive(Clone, Debug, Default)]
pub struct RatsnestViewHandle(Arc<Mutex<RatsnestViewSettings>>);

impl RatsnestViewHandle {
    /// Return a snapshot of the current settings.
    pub fn get(&self) -> RatsnestViewSettings {
        self.0.lock().unwrap().clone()
    }

    /// Set global ratsnest visibility.
    pub fn set_visible(&self, visible: bool) {
        self.0.lock().unwrap().visible = visible;
    }

    /// Toggle global ratsnest visibility and return the new state.
    pub fn toggle_visible(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        g.visible = !g.visible;
        g.visible
    }

    /// Set straight or curved line mode.
    pub fn set_line_mode(&self, mode: RatsnestLineMode) {
        self.0.lock().unwrap().line_mode = mode;
    }

    /// Validate and set line thickness in logical pixels.
    pub fn set_thickness_px(&self, thickness: f32) -> Result<f32, String> {
        self.0.lock().unwrap().set_thickness_px(thickness)
    }

    /// Set per-net visibility override.
    pub fn set_net_visible(&self, net: &str, visible: bool) {
        self.0.lock().unwrap().set_net_visible(net, visible);
    }

    /// Set per-net-class visibility.
    pub fn set_class_visible(&self, class: &str, visible: bool) {
        self.0.lock().unwrap().set_class_visible(class, visible);
    }

    /// Enable or disable colouring ratsnest lines by start and end layers (`REQ_UI_099`).
    pub fn set_colour_by_layers(&self, enabled: bool) {
        self.0.lock().unwrap().colour_by_layers = enabled;
    }

    /// Toggle colouring ratsnest lines by start and end layers and return the new state.
    pub fn toggle_colour_by_layers(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        g.colour_by_layers = !g.colour_by_layers;
        g.colour_by_layers
    }

    /// Enable or disable local ratsnest (selected footprint or pad only, `REQ_RTE_165`).
    pub fn set_local_only(&self, enabled: bool) {
        self.0.lock().unwrap().local_only = enabled;
    }

    /// Toggle local ratsnest and return the new state.
    pub fn toggle_local_only(&self) -> bool {
        let mut g = self.0.lock().unwrap();
        g.local_only = !g.local_only;
        g.local_only
    }
}

/// Register `view.ratsnest`, `view.ratsnest_toggle`, `view.ratsnest_style`, `view.ratsnest_net`,
/// `view.ratsnest_class`, `view.ratsnest_layer_colours`, and `view.ratsnest_local`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let handle = r.ratsnest();

    let mut set_vis = CommandSpec::new("view.ratsnest", "Show or hide ratsnest");
    set_vis.description = "Show or hide ratsnest connection lines globally.".into();
    set_vis.keywords = vec![
        "ratsnest".into(),
        "airwire".into(),
        "show".into(),
        "hide".into(),
        "visibility".into(),
    ];
    set_vis.menu = Some("View/Ratsnest".into());
    set_vis.example = Some("view.ratsnest off".into());
    set_vis.read_only = true;
    set_vis.params = vec![ParamSpec::required("visible", ParamType::Bool)
        .doc("Whether the ratsnest is visible (on/off, true/false).")];
    let h_vis = handle.clone();
    r.register(
        set_vis,
        Box::new(move |_: &mut Engine, p| {
            let visible = p.bool("visible").unwrap_or(true);
            h_vis.set_visible(visible);
            let state = if visible { "on" } else { "off" };
            let ind = if visible { "Ratsnest: On" } else { "Ratsnest: Off" };
            Reply::text(format!("ratsnest {state}")).with_indicator(ind)
        }),
    )?;

    let mut toggle = CommandSpec::new("view.ratsnest_toggle", "Toggle ratsnest display");
    toggle.description = "Toggle global visibility of ratsnest connection lines.".into();
    toggle.keywords = vec![
        "ratsnest".into(),
        "airwire".into(),
        "toggle".into(),
        "visibility".into(),
    ];
    toggle.menu = Some("View/Toggle ratsnest".into());
    toggle.example = Some("view.ratsnest_toggle".into());
    toggle.read_only = true;
    let h_toggle = handle.clone();
    r.register(
        toggle,
        Box::new(move |_: &mut Engine, _| {
            let visible = h_toggle.toggle_visible();
            let state = if visible { "on" } else { "off" };
            let ind = if visible { "Ratsnest: On" } else { "Ratsnest: Off" };
            Reply::text(format!("ratsnest {state}")).with_indicator(ind)
        }),
    )?;

    let mut style = CommandSpec::new("view.ratsnest_style", "Set ratsnest line style");
    style.description =
        "Set ratsnest line geometry (straight or curved) and thickness in pixels.".into();
    style.keywords = vec![
        "ratsnest".into(),
        "curved".into(),
        "straight".into(),
        "thickness".into(),
        "style".into(),
    ];
    style.menu = Some("View/Ratsnest".into());
    style.example = Some("view.ratsnest_style mode=curved thickness=2.0".into());
    style.read_only = true;
    style.params = vec![
        ParamSpec::optional_keep("mode", ParamType::Text).doc("Line mode: straight or curved."),
        ParamSpec::optional_keep("thickness", ParamType::Num)
            .doc("Line thickness in logical pixels (0.25 to 10.0)."),
    ];
    let h_style = handle.clone();
    r.register(
        style,
        Box::new(move |_: &mut Engine, p| {
            let mode_opt = p.str("mode").filter(|s| !s.trim().is_empty());
            let thick_opt = p.num("thickness");
            if mode_opt.is_none() && thick_opt.is_none() {
                return Reply::error(
                    "view.ratsnest_style: provide mode (straight|curved) or thickness",
                );
            }
            if let Some(raw_mode) = mode_opt {
                let mode = match RatsnestLineMode::parse(raw_mode) {
                    Ok(m) => m,
                    Err(e) => return Reply::error(format!("view.ratsnest_style: {e}")),
                };
                h_style.set_line_mode(mode);
            }
            if let Some(thick) = thick_opt
                && let Err(e) = h_style.set_thickness_px(thick as f32)
            {
                return Reply::error(format!("view.ratsnest_style: {e}"));
            }
            let cur = h_style.get();
            Reply::text(format!(
                "ratsnest {} {:.2}px",
                cur.line_mode.as_str(),
                cur.thickness_px
            ))
        }),
    )?;

    let mut net_cmd = CommandSpec::new("view.ratsnest_net", "Show or hide net ratsnest");
    net_cmd.description = "Show or hide ratsnest lines for a named net.".into();
    net_cmd.keywords = vec![
        "ratsnest".into(),
        "net".into(),
        "show".into(),
        "hide".into(),
    ];
    net_cmd.menu = Some("View/Ratsnest".into());
    net_cmd.example = Some("view.ratsnest_net GND off".into());
    net_cmd.read_only = true;
    net_cmd.params = vec![
        ParamSpec::required("net", ParamType::Text).doc("Net name."),
        ParamSpec::required("visible", ParamType::Bool)
            .doc("Whether the net's ratsnest is visible (on/off, true/false)."),
    ];
    let h_net = handle.clone();
    r.register(
        net_cmd,
        Box::new(move |_: &mut Engine, p| {
            let net = p.str("net").unwrap_or_default().trim();
            if net.is_empty() {
                return Reply::error("view.ratsnest_net: net name must not be empty");
            }
            let visible = p.bool("visible").unwrap_or(true);
            h_net.set_net_visible(net, visible);
            Reply::text(format!(
                "ratsnest net {net} {}",
                if visible { "on" } else { "off" }
            ))
        }),
    )?;

    let mut class_cmd =
        CommandSpec::new("view.ratsnest_class", "Show or hide net-class ratsnest");
    class_cmd.description = "Show or hide ratsnest lines for a named net class.".into();
    class_cmd.keywords = vec![
        "ratsnest".into(),
        "netclass".into(),
        "class".into(),
        "show".into(),
        "hide".into(),
    ];
    class_cmd.menu = Some("View/Ratsnest".into());
    class_cmd.example = Some("view.ratsnest_class Default off".into());
    class_cmd.read_only = true;
    class_cmd.params = vec![
        ParamSpec::required("class", ParamType::Text).doc("Net class name."),
        ParamSpec::required("visible", ParamType::Bool)
            .doc("Whether the net class's ratsnest is visible (on/off, true/false)."),
    ];
    let h_class = handle.clone();
    r.register(
        class_cmd,
        Box::new(move |_: &mut Engine, p| {
            let class = p.str("class").unwrap_or_default().trim();
            if class.is_empty() {
                return Reply::error("view.ratsnest_class: class name must not be empty");
            }
            let visible = p.bool("visible").unwrap_or(true);
            h_class.set_class_visible(class, visible);
            Reply::text(format!(
                "ratsnest class {class} {}",
                if visible { "on" } else { "off" }
            ))
        }),
    )?;

    let mut layer_colours = CommandSpec::new(
        "view.ratsnest_layer_colours",
        "Colour ratsnest lines by layers",
    );
    layer_colours.description =
        "Enable or disable colouring each ratsnest line by its start and end layers.".into();
    layer_colours.keywords = vec![
        "ratsnest".into(),
        "airwire".into(),
        "layer".into(),
        "colour".into(),
        "color".into(),
    ];
    layer_colours.menu = Some("View/Ratsnest".into());
    layer_colours.example = Some("view.ratsnest_layer_colours on".into());
    layer_colours.read_only = true;
    layer_colours.params = vec![ParamSpec::required("enabled", ParamType::Bool)
        .doc("Whether ratsnest lines are coloured by layers (on/off, true/false).")];
    let h_layers = handle.clone();
    r.register(
        layer_colours,
        Box::new(move |_: &mut Engine, p| {
            let enabled = p.bool("enabled").unwrap_or(true);
            h_layers.set_colour_by_layers(enabled);
            let state = if enabled { "on" } else { "off" };
            Reply::text(format!("ratsnest layer colours {state}"))
        }),
    )?;

    let mut local_cmd =
        CommandSpec::new("view.ratsnest_local", "Show local ratsnest for selection");
    local_cmd.description =
        "Show ratsnest lines only for the selected footprint or pad.".into();
    local_cmd.keywords = vec![
        "ratsnest".into(),
        "airwire".into(),
        "local".into(),
        "selection".into(),
    ];
    local_cmd.menu = Some("View/Ratsnest".into());
    local_cmd.example = Some("view.ratsnest_local on".into());
    local_cmd.read_only = true;
    local_cmd.params = vec![ParamSpec::required("enabled", ParamType::Bool)
        .doc("Whether to show ratsnest only for the selected footprint or pad (on/off, true/false).")];
    r.register(
        local_cmd,
        Box::new(move |_: &mut Engine, p| {
            let enabled = p.bool("enabled").unwrap_or(true);
            handle.set_local_only(enabled);
            let state = if enabled { "on" } else { "off" };
            Reply::text(format!("ratsnest local {state}"))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::registry;
    use ticad_engine::command::{Params, Value};

    fn call(reg: &Registry, eng: &mut Engine, id: &str, kvs: &[(&str, &str)]) -> Reply {
        let mut p = Params::new();
        for (k, v) in kvs {
            p.0.insert((*k).to_owned(), Value::Text((*v).to_owned()));
        }
        reg.invoke(eng, id, p)
    }

    #[test]
    fn settings_visibility_precedence_and_validation() {
        let mut s = RatsnestViewSettings::default();
        assert!(s.is_net_visible("PWR1", ["Power"]));

        s.set_class_visible("Power", false);
        assert!(!s.is_net_visible("PWR1", ["Power"]));
        assert!(s.is_net_visible("SIG1", ["Default"]));

        // Explicit net override wins over hidden class.
        s.set_net_visible("PWR1", true);
        assert!(s.is_net_visible("PWR1", ["Power"]));

        // Global off overrides everything.
        s.visible = false;
        assert!(!s.is_net_visible("PWR1", ["Power"]));
        assert!(!s.is_net_visible("SIG1", ["Default"]));

        assert!(s.set_thickness_px(0.0).is_err());
        assert!(s.set_thickness_px(-2.0).is_err());
        assert!(s.set_thickness_px(f32::NAN).is_err());
        assert_eq!(s.set_thickness_px(20.0).unwrap(), MAX_RATSNEST_THICKNESS_PX);
    }

    #[test]
    fn ratsnest_commands_update_handle() {
        let reg = registry();
        let mut eng = Engine::new();
        let h = reg.ratsnest();

        assert!(h.get().visible);
        let r = call(&reg, &mut eng, "view.ratsnest", &[("visible", "off")]);
        assert!(!r.is_error, "{}", r.text);
        assert!(!h.get().visible);

        let r = call(&reg, &mut eng, "view.ratsnest_toggle", &[]);
        assert!(!r.is_error, "{}", r.text);
        assert!(h.get().visible);

        let r = call(
            &reg,
            &mut eng,
            "view.ratsnest_style",
            &[("mode", "curved"), ("thickness", "2.5")],
        );
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(h.get().line_mode, RatsnestLineMode::Curved);
        assert!((h.get().thickness_px - 2.5).abs() < 1e-5);

        assert!(call(&reg, &mut eng, "view.ratsnest_style", &[]).is_error);
        assert!(call(&reg, &mut eng, "view.ratsnest_style", &[("mode", "zigzag")]).is_error);
        assert!(call(&reg, &mut eng, "view.ratsnest_style", &[("thickness", "0")]).is_error);
        assert!(call(&reg, &mut eng, "view.ratsnest_net", &[("net", ""), ("visible", "off")]).is_error);
        assert!(call(&reg, &mut eng, "view.ratsnest_class", &[("class", ""), ("visible", "off")]).is_error);

        assert!(!h.get().colour_by_layers);
        let r = call(
            &reg,
            &mut eng,
            "view.ratsnest_layer_colours",
            &[("enabled", "on")],
        );
        assert!(!r.is_error, "{}", r.text);
        assert!(h.get().colour_by_layers);
        let r = call(
            &reg,
            &mut eng,
            "view.ratsnest_layer_colours",
            &[("enabled", "off")],
        );
        assert!(!r.is_error, "{}", r.text);
        assert!(!h.get().colour_by_layers);

        assert!(!h.get().local_only);
        let r = call(&reg, &mut eng, "view.ratsnest_local", &[("enabled", "on")]);
        assert!(!r.is_error, "{}", r.text);
        assert!(h.get().local_only);
        let r = call(&reg, &mut eng, "view.ratsnest_local", &[("enabled", "off")]);
        assert!(!r.is_error, "{}", r.text);
        assert!(!h.get().local_only);
    }
}
