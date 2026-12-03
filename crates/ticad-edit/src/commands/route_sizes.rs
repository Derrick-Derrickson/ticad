//! Interactive routing size commands: `route.width` and `route.via_size`
//! (T2.474, REQ_RTE_017, REQ_RTE_018).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::sizes::{
    fmt_via_size, is_via_permitted, parse_via_size_arg, permitted_track_widths,
    permitted_via_sizes, resolve_sizes, step_track_width, step_via_size, validate_track_width,
    ResolvedSizes,
};
use ticad_engine::{Engine, Reply, ViaChoice, WidthChoice};
use ticad_model::defaults::ViaSize;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{Board, LayerId, NetId};

fn opt<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).map(str::trim).filter(|s| !s.is_empty())
}

fn active_resolved(e: &Engine, b: &Board) -> (ResolvedSizes, Nm, ViaSize) {
    if let Some(r) = e.route.as_ref() {
        let resolved = r.resolved_sizes(b);
        (resolved, r.width, ViaSize { diameter: r.via_size, drill: r.via_drill })
    } else {
        let resolved = resolve_sizes(b, NetId::NONE, LayerId::F_CU, Point::new(0, 0));
        let width = match e.route_settings.width_choice {
            WidthChoice::Rule => resolved.track_width,
            WidthChoice::Fixed(w) => w,
        };
        let via = match e.route_settings.via_choice {
            ViaChoice::Rule => ViaSize { diameter: resolved.via_size, drill: resolved.via_drill },
            ViaChoice::Fixed { size, drill } => ViaSize { diameter: size, drill },
        };
        (resolved, width, via)
    }
}

fn width_cmd(e: &mut Engine, p: &Params) -> Reply {
    let b = match e.board() {
        Ok(b) => b.clone(),
        Err(err) => return Reply::error(format!("route.width: {}", err.0)),
    };
    let (resolved, current_width, _) = active_resolved(e, &b);
    let Some(raw) = opt(p, "value") else {
        let mode = match e.route_settings.width_choice {
            WidthChoice::Rule => "rule",
            WidthChoice::Fixed(_) => "override",
        };
        let permitted = permitted_track_widths(&b, resolved.track_width_limits);
        let list = if permitted.is_empty() {
            "none".into()
        } else {
            permitted.iter().map(|&w| format!("{}mm", fmt_mm(w))).collect::<Vec<_>>().join(", ")
        };
        return Reply::text(format!("width={}mm ({mode}); predefined: {list}", fmt_mm(current_width)));
    };

    if raw.eq_ignore_ascii_case("rule") || raw.eq_ignore_ascii_case("auto") {
        e.route_settings.width_choice = WidthChoice::Rule;
        let w = if let Some(r) = e.route.as_mut() {
            r.use_rule_width(&b)
        } else {
            resolved.track_width
        };
        return Reply::text(format!("width={}mm (rule)", fmt_mm(w)));
    }

    let next_width = if raw.eq_ignore_ascii_case("next") {
        let permitted = permitted_track_widths(&b, resolved.track_width_limits);
        match step_track_width(&permitted, current_width, true) {
            Ok(w) => w,
            Err(err) => return Reply::error(format!("route.width: {err}")),
        }
    } else if raw.eq_ignore_ascii_case("previous") || raw.eq_ignore_ascii_case("prev") {
        let permitted = permitted_track_widths(&b, resolved.track_width_limits);
        match step_track_width(&permitted, current_width, false) {
            Ok(w) => w,
            Err(err) => return Reply::error(format!("route.width: {err}")),
        }
    } else {
        match parse_length(raw, LengthUnit::Mm) {
            Ok(w) => w,
            Err(err) => return Reply::error(format!("route.width: invalid width '{raw}': {err}")),
        }
    };

    if let Some(r) = e.route.as_mut() {
        if let Err(err) = r.set_width(&b, next_width) {
            return Reply::error(format!("route.width: {err}"));
        }
    } else if let Err(err) = validate_track_width(&b, resolved.track_width_limits, next_width) {
        return Reply::error(format!("route.width: {err}"));
    }
    e.route_settings.width_choice = WidthChoice::Fixed(next_width);
    Reply::text(format!("width={}mm (override)", fmt_mm(next_width)))
}

fn via_size_cmd(e: &mut Engine, p: &Params) -> Reply {
    let b = match e.board() {
        Ok(b) => b.clone(),
        Err(err) => return Reply::error(format!("route.via_size: {}", err.0)),
    };
    let (resolved, _, current_via) = active_resolved(e, &b);
    let permitted = permitted_via_sizes(&b, &resolved);
    let Some(raw) = opt(p, "value") else {
        let mode = match e.route_settings.via_choice {
            ViaChoice::Rule => "rule",
            ViaChoice::Fixed { .. } => "override",
        };
        let offered = if permitted.is_empty() {
            "none".into()
        } else {
            permitted.iter().copied().map(fmt_via_size).collect::<Vec<_>>().join(", ")
        };
        return Reply::text(format!("via_size={} ({mode}); offered: {offered}", fmt_via_size(current_via)));
    };

    if raw.eq_ignore_ascii_case("rule") || raw.eq_ignore_ascii_case("auto") {
        e.route_settings.via_choice = ViaChoice::Rule;
        let (size, drill) = if let Some(r) = e.route.as_mut() {
            r.use_rule_via_size(&b)
        } else {
            (resolved.via_size, resolved.via_drill)
        };
        return Reply::text(format!("via_size={} (rule)", fmt_via_size(ViaSize { diameter: size, drill })));
    }

    let chosen = if raw.eq_ignore_ascii_case("next") {
        match step_via_size(&permitted, current_via, true) {
            Ok(v) => v,
            Err(err) => return Reply::error(format!("route.via_size: {err}")),
        }
    } else if raw.eq_ignore_ascii_case("previous") || raw.eq_ignore_ascii_case("prev") {
        match step_via_size(&permitted, current_via, false) {
            Ok(v) => v,
            Err(err) => return Reply::error(format!("route.via_size: {err}")),
        }
    } else {
        match parse_via_size_arg(raw, &permitted) {
            Ok(v) => v,
            Err(err) => return Reply::error(format!("route.via_size: {err}")),
        }
    };

    if let Some(r) = e.route.as_mut() {
        if let Err(err) = r.set_via_size(&b, chosen.diameter, chosen.drill) {
            return Reply::error(format!("route.via_size: {err}"));
        }
    } else if let Err(err) = is_via_permitted(&b, &resolved, chosen) {
        return Reply::error(format!("route.via_size: {err}"));
    }
    e.route_settings.via_choice = ViaChoice::Fixed {
        size: chosen.diameter,
        drill: chosen.drill,
    };
    Reply::text(format!("via_size={} (override)", fmt_via_size(chosen)))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut width = CommandSpec::new("route.width", "Route track width");
    width.description = "Set, step through predefined sizes (next or previous), revert to rule, or report the active track width.".into();
    width.keywords = vec!["route".into(), "width".into(), "track".into(), "netclass".into()];
    width.menu = Some("Route/Track width".into());
    width.mcp_name = Some("route_width".into());
    width.aliases = vec!["route_width".into()];
    width.read_only = true;
    width.example = Some("route.width rule".into());
    width.params = vec![ParamSpec::optional_keep("value", ParamType::Text)
        .doc("Track width in mm (e.g. \"0.25\"), \"next\", \"previous\", \"rule\", or omit to report.")];
    r.register(width, Box::new(width_cmd))?;

    let mut via_size = CommandSpec::new("route.via_size", "Route via size");
    via_size.description = "Choose, step through (next or previous), revert to rule, or report the active via size from the rule-permitted sizes.".into();
    via_size.keywords = vec!["route".into(), "via".into(), "size".into(), "drill".into()];
    via_size.menu = Some("Route/Via size".into());
    via_size.mcp_name = Some("route_via_size".into());
    via_size.aliases = vec!["route_via_size".into()];
    via_size.read_only = true;
    via_size.example = Some("route.via_size rule".into());
    via_size.params = vec![ParamSpec::optional_keep("value", ParamType::Text)
        .doc("Via size \"diameter/drill\" in mm (e.g. \"0.6/0.3\"), \"next\", \"previous\", \"rule\", or omit to report.")];
    r.register(via_size, Box::new(via_size_cmd))?;

    Ok(())
}
