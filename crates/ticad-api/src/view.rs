//! The view state requests of the JSON encoding (REQ_UI_237): see "View state" in the crate
//! documentation.
//!
//! The state is the headless one of the served board's command registry, which an editor of this
//! session shows. A change is made by the command the user's menus run wherever one can say it, on
//! the commit thread, which wakes the editor. Nothing here touches the board or its undo history.

use crate::json::error;
use crate::selection;
use serde_json::{json, Map, Value as Json};
use ticad_edit::appearance::{Color, ObjectClass};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::view::ViewState;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::invocation::{with_origin, Origin};
use ticad_engine::Engine;
use ticad_model::numeric::parse_length;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, LayerId};

/// The requests the API answers here.
pub(crate) const REQUESTS: [&str; 8] = [
    "layers.get",
    "layers.set",
    "appearance.get",
    "appearance.set",
    "extents.get",
    "extents.set",
    "highlight.get",
    "highlight.set",
];

/// Largest length accepted, in millimetres, as for a command's parameter.
const MAX_LENGTH_MM: f64 = 1_000_000.0;

/// Answer the request `<subject>.get` or `<subject>.set`: the reply carries the resulting state
/// under the subject's name.
pub(crate) fn answer(handle: &EngineHandle, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
    let known: &[&str] = match command {
        "layers.set" => &["visible", "active"],
        "appearance.set" => &["preset", "theme", "layers", "classes", "zones", "emphasis", "filter", "flipped"],
        "extents.set" => &["center", "mm_per_px", "rect"],
        "highlight.set" => &["nets", "objects"],
        _ => &[],
    };
    if let Some(name) = params.keys().find(|k| !known.contains(&k.as_str())) {
        return error(id, format!("{command}: unknown parameter '{name}'"));
    }
    let Some((subject, verb)) = command.split_once('.') else {
        return error(id, format!("unknown command '{command}'"));
    };
    let dispatcher = handle.dispatcher();
    let done = if verb == "get" {
        let subject = subject.to_owned();
        handle.query(move |e| {
            let registry = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>());
            read(e, registry.ok_or("there is no command registry")?, &subject)
        })
    } else {
        let (subject, params) = (subject.to_owned(), params.clone());
        handle.update(move |e| {
            let registry = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>());
            let registry = registry.ok_or("there is no command registry")?;
            with_origin(Origin::Tl, || change(e, registry, &subject, &params))?;
            read(e, registry, &subject)
        })
    };
    match done.unwrap_or_else(|| Err("commit thread stopped".to_owned())) {
        Ok(state) => {
            let mut reply = json!({ "id": id, "ok": true });
            reply[subject] = state;
            reply
        }
        Err(m) => error(id, format!("{command}: {m}")),
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|err| err.0)
}

fn read(e: &Engine, r: &Registry, subject: &str) -> Result<Json, String> {
    match subject {
        "layers" => Ok(layers(board(e)?, r)),
        "appearance" => Ok(appearance(board(e)?, r)),
        "extents" => Ok(extents(r)),
        _ => Ok(highlight(board(e)?, r)),
    }
}

/// Carry out a `set`. A request that is refused part way leaves the view state as it was.
fn change(e: &mut Engine, r: &Registry, subject: &str, params: &Map<String, Json>) -> Result<(), String> {
    let appearance = r.appearance().get();
    let view = r.view().state();
    let highlight = r.highlight().get();
    let presets = r.vis_presets().lock().clone();
    let done = match subject {
        "layers" => set_layers(e, r, params),
        "appearance" => set_appearance(e, r, params),
        "extents" => set_extents(e, r, params),
        _ => set_highlight(e, r, params),
    };
    if done.is_err() {
        r.appearance().set(appearance);
        r.view().set_state(view);
        r.highlight().with(|h| *h = highlight);
        *r.vis_presets().lock() = presets;
    }
    done
}

/// Run a registry command, as the menus do.
fn run(e: &mut Engine, command: &str, params: Params) -> Result<(), String> {
    let reply = e.invoke(command, params);
    if reply.is_error {
        Err(reply.text)
    } else {
        Ok(())
    }
}

fn string<'a>(v: &'a Json, what: &str) -> Result<&'a str, String> {
    v.as_str().ok_or_else(|| format!("{what} is a string"))
}

fn boolean(v: &Json, what: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{what} is true or false"))
}

/// A number, or a string written as in tl, as the text a command takes.
fn scalar(v: &Json, what: &str) -> Result<String, String> {
    match v {
        Json::Number(n) => Ok(n.to_string()),
        Json::String(s) => Ok(s.clone()),
        _ => Err(format!("{what} is a number or a string")),
    }
}

fn strings<'a>(v: &'a Json, what: &str) -> Result<Vec<&'a str>, String> {
    v.as_array().and_then(|a| a.iter().map(Json::as_str).collect()).ok_or_else(|| format!("{what} is a list of strings"))
}

/// The members of the object `v`, all of them among `known`.
fn members<'a>(v: &'a Json, what: &str, known: &[&str]) -> Result<&'a Map<String, Json>, String> {
    let object = v.as_object().ok_or_else(|| format!("{what} is an object"))?;
    match object.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown setting '{k}'")),
        None => Ok(object),
    }
}

/// A length: a number of millimetres, or a string that may name its unit, as for a command.
fn length(v: &Json, r: &Registry) -> Result<Nm, String> {
    let nm = match v {
        Json::Number(n) => n.as_f64().map(|mm| (mm * 1e6).round()),
        Json::String(s) => Some(parse_length(s, r.units().get().unit).map_err(|_| format!("'{s}' is not a length"))? as f64),
        _ => None,
    };
    nm.filter(|nm| nm.abs() <= MAX_LENGTH_MM * 1e6).map(|nm| nm as Nm).ok_or_else(|| format!("'{v}' is not a length in range"))
}

fn mm(nm: Nm) -> f64 {
    nm as f64 / 1e6
}

/// A stored `f32` without the digits its conversion to `f64` makes up.
fn ratio(x: f32) -> f64 {
    (f64::from(x) * 1e6).round() / 1e6
}

/// The board layer called `name`.
fn layer(b: &Board, name: &str) -> Result<LayerId, String> {
    let id = b.layer_by_name(name).filter(|id| b.layers.iter().any(|d| d.id == *id));
    id.ok_or_else(|| format!("unknown layer '{name}'"))
}

fn layers(b: &Board, r: &Registry) -> Json {
    let appearance = r.appearance().get();
    let all: Vec<String> = b.layers.iter().map(|d| d.id.name()).collect();
    let visible: Vec<String> = b.layers.iter().filter(|d| appearance.is_layer_visible(d.id)).map(|d| d.id.name()).collect();
    json!({ "active": appearance.active_layer().name(), "visible": visible, "all": all })
}

fn set_layers(e: &mut Engine, r: &Registry, params: &Map<String, Json>) -> Result<(), String> {
    let b = board(e)?;
    let visible = match params.get("visible") {
        Some(v) => Some(strings(v, "visible")?.into_iter().map(|n| layer(b, n)).collect::<Result<Vec<_>, _>>()?),
        None => None,
    };
    let active = params.get("active").map(|v| layer(b, string(v, "active")?)).transpose()?;
    let all: Vec<LayerId> = b.layers.iter().map(|d| d.id).collect();
    if let Some(visible) = visible {
        for id in all {
            let want = visible.contains(&id);
            if r.appearance().get().is_layer_visible(id) != want {
                run(e, "layer.show", Params::new().text("name", &id.name()).with("visible", Value::Bool(want)))?;
            }
        }
    }
    if let Some(id) = active {
        run(e, "layer.set", Params::new().text("name", &id.name()))?;
    }
    Ok(())
}

fn appearance(b: &Board, r: &Registry) -> Json {
    let a = r.appearance().get();
    let theme = r.theme_store().resolve(a.theme_name()).unwrap_or_else(CanvasTheme::standard_dark);
    let layers: Map<String, Json> = b
        .layers
        .iter()
        .map(|d| {
            let chosen = a.layer_color_override(d.id);
            let colour = chosen.unwrap_or_else(|| theme.layer_color(d.id)).to_hex();
            let settings = json!({ "colour": colour, "colour_overridden": chosen.is_some(), "opacity": ratio(a.layer_opacity(d.id)) });
            (d.id.name(), settings)
        })
        .collect();
    let classes: Map<String, Json> = ObjectClass::ALL
        .iter()
        .map(|&c| {
            let settings = json!({ "visible": a.is_class_visible(c), "opacity": ratio(a.class_opacity(c)), "fill": a.class_fill_mode(c) });
            (class_name(c), settings)
        })
        .collect();
    json!({
        "preset": r.vis_presets().lock().active(),
        "theme": a.theme_name(),
        "layers": layers,
        "classes": classes,
        "zones": { "mode": a.zone_display(), "hatch": a.zone_hatch() },
        "emphasis": { "mode": a.emphasis_mode(), "dim": ratio(a.emphasis_dim_factor()) },
        "filter": { "mode": a.filter_display_mode(), "intensity": ratio(a.filter_display_intensity()) },
        "flipped": r.view().state().mirrored,
    })
}

/// The name `view.show` and `view.fill` know a class by.
fn class_name(c: ObjectClass) -> String {
    json!(c).as_str().unwrap_or_default().to_owned()
}

fn set_appearance(e: &mut Engine, r: &Registry, params: &Map<String, Json>) -> Result<(), String> {
    // The preset first: what else the request says about layers and classes overrides it.
    if let Some(v) = params.get("preset") {
        run(e, "view.preset", Params::new().text("name", string(v, "preset")?))?;
    }
    if let Some(v) = params.get("theme") {
        run(e, "view.theme", Params::new().text("name", string(v, "theme")?))?;
    }
    if let Some(v) = params.get("layers") {
        for (name, settings) in v.as_object().ok_or("layers is an object of settings by layer name")? {
            let id = layer(board(e)?, name)?;
            let settings = members(settings, name, &["colour", "opacity"])?;
            if let Some(v) = settings.get("colour") {
                let mut a = r.appearance().get();
                match v {
                    Json::Null => a.remove_layer_color(id),
                    v => a.set_layer_color(id, Color::from_hex(string(v, "colour")?)?),
                };
                r.appearance().set(a);
            }
            if let Some(v) = settings.get("opacity") {
                run(e, "view.opacity", Params::new().text("target", &id.name()).text("value", &scalar(v, "opacity")?))?;
            }
        }
    }
    if let Some(v) = params.get("classes") {
        for (name, settings) in v.as_object().ok_or("classes is an object of settings by class name")? {
            // `view.opacity` takes a layer's name too, so the class is checked here.
            if !ObjectClass::ALL.iter().any(|&c| class_name(c) == *name) {
                return Err(format!("unknown object class '{name}'"));
            }
            let settings = members(settings, name, &["visible", "opacity", "fill"])?;
            if let Some(v) = settings.get("visible") {
                run(e, "view.show", Params::new().text("class", name).with("visible", Value::Bool(boolean(v, "visible")?)))?;
            }
            if let Some(v) = settings.get("opacity") {
                run(e, "view.opacity", Params::new().text("target", name).text("value", &scalar(v, "opacity")?))?;
            }
            if let Some(v) = settings.get("fill") {
                run(e, "view.fill", Params::new().text("class", name).text("mode", string(v, "fill")?))?;
            }
        }
    }
    if let Some(v) = params.get("zones") {
        let settings = members(v, "zones", &["mode", "hatch"])?;
        let mode = match settings.get("mode") {
            Some(v) => string(v, "mode")?.to_owned(),
            None => json!(r.appearance().get().zone_display()).as_str().unwrap_or_default().to_owned(),
        };
        let mut p = Params::new().text("mode", &mode);
        if let Some(v) = settings.get("hatch") {
            p = p.text("hatch", string(v, "hatch")?);
        }
        run(e, "view.zones", p)?;
    }
    if let Some(v) = params.get("emphasis") {
        let settings = members(v, "emphasis", &["mode", "dim"])?;
        if let Some(v) = settings.get("mode") {
            run(e, "view.emphasis", Params::new().text("mode", string(v, "mode")?))?;
        }
        if let Some(v) = settings.get("dim") {
            let dim = v.as_f64().filter(|d| (0.0..=1.0).contains(d)).ok_or("dim is a number from 0 to 1")?;
            let mut a = r.appearance().get();
            a.set_emphasis_dim_factor(dim as f32);
            r.appearance().set(a);
        }
    }
    if let Some(v) = params.get("filter") {
        let settings = members(v, "filter", &["mode", "intensity"])?;
        if let Some(v) = settings.get("mode") {
            run(e, "filter.display_mode", Params::new().text("mode", string(v, "mode")?))?;
        }
        if let Some(v) = settings.get("intensity") {
            run(e, "filter.intensity", Params::new().text("value", &scalar(v, "intensity")?))?;
        }
    }
    if let Some(v) = params.get("flipped")
        && boolean(v, "flipped")? != r.view().state().mirrored
    {
        run(e, "view.flip", Params::new())?;
    }
    Ok(())
}

fn extents(r: &Registry) -> Json {
    let view = r.view();
    let state = view.state();
    let (viewport, _) = view.context();
    let rect = state.visible_board_bounds(viewport);
    json!({
        "center": [mm(state.center.x), mm(state.center.y)],
        "mm_per_px": state.nm_per_px / 1e6,
        "rect": [mm(rect.min.x), mm(rect.min.y), mm(rect.max.x), mm(rect.max.y)],
        "viewport": [viewport.width, viewport.height],
        "rotation": state.rotation_deg,
    })
}

fn set_extents(e: &mut Engine, r: &Registry, params: &Map<String, Json>) -> Result<(), String> {
    let (center, scale) = (params.get("center"), params.get("mm_per_px"));
    if let Some(rect) = params.get("rect") {
        if center.is_some() || scale.is_some() {
            return Err("give either 'rect', or 'center' and 'mm_per_px'".to_owned());
        }
        let corners = rect.as_array().filter(|a| a.len() == 4).ok_or("rect is [x0,y0,x1,y1]")?;
        let c = corners.iter().map(|v| length(v, r)).collect::<Result<Vec<_>, _>>()?;
        if c[0] == c[2] && c[1] == c[3] {
            return Err("the rectangle is empty".to_owned());
        }
        let p = ["x1", "y1", "x2", "y2"].iter().zip(&c).fold(Params::new(), |p, (name, &nm)| p.with(name, Value::Length(nm)));
        return run(e, "view.zoom_rect", p);
    }
    if center.is_none() && scale.is_none() {
        return Err("give 'rect', or 'center' and 'mm_per_px'".to_owned());
    }
    let center = match center {
        Some(v) => match v.as_array().map(Vec::as_slice) {
            Some([x, y]) => Some(Point::new(length(x, r)?, length(y, r)?)),
            _ => return Err("center is [x,y]".to_owned()),
        },
        None => None,
    };
    let scale = scale
        .map(|v| v.as_f64().map(|mm| mm * 1e6).filter(|nm| *nm > 0.0).ok_or("mm_per_px is a number above 0"))
        .transpose()?;
    // No command sets a centre and a scale. `update` records the view for `view.back`.
    r.view().update(|state, _, _| ViewState {
        center: center.unwrap_or(state.center),
        nm_per_px: scale.map_or(state.nm_per_px, |nm| nm.clamp(ticad_edit::view::MIN_NM_PER_PX, ticad_edit::view::MAX_NM_PER_PX)),
        ..state.clone()
    });
    Ok(())
}

fn highlight(b: &Board, r: &Registry) -> Json {
    let highlight = r.highlight().get();
    let objects = selection::objects(b);
    let items: Vec<Json> = highlight.items().iter().filter_map(|u| selection::describe(b, &objects, u)).collect();
    json!({ "nets": highlight.nets(), "objects": items })
}

/// The highlight becomes exactly the nets and objects given.
fn set_highlight(e: &mut Engine, r: &Registry, params: &Map<String, Json>) -> Result<(), String> {
    if params.is_empty() {
        return Err("give 'nets', 'objects' or both; empty lists clear the highlight".to_owned());
    }
    let b = board(e)?;
    let nets = params.get("nets").map(|v| strings(v, "nets")).transpose()?.unwrap_or_default();
    if let Some(name) = nets.iter().find(|n| b.net(n).is_none_or(|id| id.is_none())) {
        return Err(format!("unknown net '{name}'"));
    }
    let given = params.get("objects").map(|v| strings(v, "objects")).transpose()?.unwrap_or_default();
    let items: Vec<String> = selection::named(b, &selection::objects(b), given)?.into_iter().map(str::to_owned).collect();
    // `highlight.net` takes net names only, separated by spaces or commas.
    let splits = |n: &&str| n.contains(|c: char| c.is_whitespace() || c == ',');
    if items.is_empty() && !nets.iter().any(splits) {
        return match nets.is_empty() {
            true => run(e, "highlight.clear", Params::new()),
            false => run(e, "highlight.net", Params::new().text("names", &nets.join(" "))),
        };
    }
    r.highlight().with(|h| {
        h.set_items(items);
        nets.iter().for_each(|n| h.add_net(*n));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_requests_hide_no_registry_command() {
        let registry = ticad_edit::commands::registry();
        for name in REQUESTS {
            assert!(registry.get(name).is_none(), "'{name}' is also a registry command or alias");
        }
    }
}
