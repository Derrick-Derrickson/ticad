//! Impedance profile commands (T3.109, REQ_BRD_038, REQ_BRD_039): `stack.impedance_add`,
//! `_edit`, `_remove`, `_list` and `_solve`. The edits and the solver are those of
//! `ticad_signal::profile`; each edit is one `Op::SetBoardPart` commit.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::sync::{Arc, Mutex, PoisonError};
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_model::impedance_profile::{ImpedanceProfile, ProfileKind, ProfileStructure};
use ticad_model::stack::NO_REFERENCE;
use ticad_model::units::fmt_mm;
use ticad_signal::profile::{self, LayerSettings, ProfileCache, ProfileChange, ProfileRow};

/// The solved geometry `stack.impedance_solve` keeps between calls.
pub type SharedCache = Arc<Mutex<ProfileCache>>;

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|x| x.0)
}

fn apply(e: &mut Engine, ops: Vec<Op>) -> Result<(), String> {
    e.apply(ops).map_err(|x| x.0)
}

/// The copper layer name `text` stands for (`L1`.. included). A name that is no layer is kept as
/// given, for the profile checks to refuse or, for a layer the board has lost, to remove.
fn layer_name(e: &Engine, text: &str) -> String {
    e.layer(text).map(|id| id.name()).unwrap_or_else(|_| text.to_owned())
}

fn layers(e: &Engine, p: &Params) -> Vec<String> {
    p.str("layers").unwrap_or("").split(',').map(str::trim).filter(|l| !l.is_empty()).map(|l| layer_name(e, l)).collect()
}

fn kind(text: &str) -> Result<ProfileKind, String> {
    ProfileKind::parse(text).ok_or_else(|| format!("unknown profile kind '{text}' (single_ended, differential)"))
}

/// `above` or `below`: `None` leaves it, `auto` returns to the layer's own plane.
fn reference(e: &Engine, p: &Params, side: &str) -> Option<Option<String>> {
    p.str(side).map(str::trim).map(|text| match text {
        "auto" => None,
        NO_REFERENCE => Some(NO_REFERENCE.to_owned()),
        layer => Some(layer_name(e, layer)),
    })
}

/// The per-layer settings given, if any.
fn settings(e: &Engine, p: &Params) -> Result<Option<LayerSettings>, String> {
    let structure = p
        .str("structure")
        .map(|s| ProfileStructure::parse(s).ok_or_else(|| format!("unknown structure '{s}' (microstrip, stripline, coplanar)")))
        .transpose()?;
    let settings = LayerSettings {
        structure,
        above: reference(e, p, "above"),
        below: reference(e, p, "below"),
        width: p.length("width"),
        gap: p.length("gap"),
        ground_gap: p.length("ground_gap"),
    };
    Ok((settings != LayerSettings::default()).then_some(settings))
}

fn add(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or("").to_owned();
    let mut profile = ImpedanceProfile {
        name: name.clone(),
        kind: kind(p.str("kind").unwrap_or("single_ended"))?,
        target: p.num("target").unwrap_or(0.0),
        tolerance: p.num("tolerance").unwrap_or(10.0),
        layers: Vec::new(),
    };
    let layers = layers(e, p);
    let settings = settings(e, p)?;
    if layers.is_empty() && settings.is_some() {
        return Err("name the layers the layer settings apply to".into());
    }
    profile::set_layers(&mut profile, &layers, &settings.unwrap_or_default())?;
    let ops = profile::add(board(e)?, profile)?;
    apply(e, ops)?;
    Ok(format!("added impedance profile {name}"))
}

fn edit(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or("").to_owned();
    let change = ProfileChange {
        rename: p.str("rename").map(str::to_owned),
        kind: p.str("kind").map(kind).transpose()?,
        target: p.num("target"),
        tolerance: p.num("tolerance"),
        layers: layers(e, p),
        settings: settings(e, p)?,
        remove_layers: p.bool("remove_layers").unwrap_or(false),
    };
    let per_layer = change.settings.is_some() || change.remove_layers;
    if change.layers.is_empty() && per_layer {
        return Err("name the layers to change or remove".into());
    }
    if !change.layers.is_empty() && !per_layer {
        return Err("give a setting for the named layers, or remove_layers=true".into());
    }
    if change.remove_layers && change.settings.is_some() {
        return Err("remove_layers takes no layer settings".into());
    }
    let ops = profile::edit(board(e)?, &name, &change)?;
    apply(e, ops)?;
    Ok(format!("changed impedance profile {}", change.rename.as_deref().unwrap_or(&name)))
}

fn remove(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or("").to_owned();
    let ops = profile::remove(board(e)?, &name)?;
    apply(e, ops)?;
    Ok(format!("removed impedance profile {name}"))
}

fn heading(p: &ImpedanceProfile) -> String {
    format!("{}: {}, {} ohm +/- {}%", p.name, p.kind.as_str(), p.target, p.tolerance)
}

fn list(e: &Engine) -> Result<String, String> {
    let profiles = &board(e)?.stack.impedance_profiles;
    if profiles.is_empty() {
        return Ok("no impedance profiles".into());
    }
    let mut out = Vec::new();
    for p in profiles {
        out.push(heading(p));
        for l in &p.layers {
            let mut line = format!("  {}: {}", l.layer, l.structure.as_str());
            for (label, v) in [("above", &l.above), ("below", &l.below)] {
                line += &format!(", {label} {}", v.as_deref().unwrap_or("auto"));
            }
            for (label, v) in [("width", l.width), ("gap", l.gap), ("ground gap", l.ground_gap)] {
                if let Some(v) = v {
                    line += &format!(", {label} {} mm", fmt_mm(v));
                }
            }
            out.push(line);
        }
    }
    Ok(out.join("\n"))
}

fn row(p: &ImpedanceProfile, r: &ProfileRow) -> String {
    let s = match &r.result {
        Ok(s) => s,
        Err(why) => return format!("  {}: no solution: {why}", r.layer),
    };
    let structure = p.layer(&r.layer).map_or("", |l| l.structure.as_str());
    let mut line = format!("  {}: {structure}, width {} mm", r.layer, fmt_mm(s.width));
    for (label, v) in [("gap", s.gap), ("ground gap", s.ground_gap)] {
        if let Some(v) = v {
            line += &format!(", {label} {} mm", fmt_mm(v));
        }
    }
    line += &format!(", {:.2} ohm", s.impedance.z0);
    for (label, plane) in [("above", s.planes.above), ("below", s.planes.below)] {
        line += &format!(", {label} {}", plane.map_or_else(|| NO_REFERENCE.to_owned(), |p| p.layer.name()));
    }
    if !s.impedance.in_range() {
        line += ", outside the validity range of the model";
    }
    line
}

fn solve(e: &Engine, cache: &SharedCache, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or("");
    let b = board(e)?;
    let profile = profile::find(&b.stack, name).ok_or_else(|| format!("no impedance profile named {name}"))?;
    let rows = cache.lock().unwrap_or_else(PoisonError::into_inner).table(b, name).map_err(|x| x.to_string())?;
    let mut out = vec![heading(profile)];
    out.extend(rows.iter().map(|r| row(profile, r)));
    Ok(out.join("\n"))
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Setup/Layer stack".into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn name_param() -> ParamSpec {
    ParamSpec::required("name", ParamType::Text).doc("Name of the impedance profile.")
}

/// The parameters `_add` and `_edit` share after `name` and `target`.
fn layer_params() -> Vec<ParamSpec> {
    let length = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Length).unit("mm").doc(doc);
    let reference = |name: &str, doc: &str| ParamSpec::optional_keep(name, ParamType::Text).doc(doc);
    vec![
        ParamSpec::optional_keep("layers", ParamType::TextList).doc("Copper layers the layer settings apply to, e.g. F.Cu,B.Cu."),
        ParamSpec::optional_keep("structure", ParamType::Text)
            .choices(["microstrip", "stripline", "coplanar"])
            .doc("microstrip, stripline or coplanar; needed for a layer the profile does not have yet."),
        reference("above", "Reference layer above: a copper layer, none, or auto for the layer's own reference plane (the default)."),
        reference("below", "Reference layer below: a copper layer, none, or auto for the layer's own reference plane (the default)."),
        length("width", "Differential only: chosen trace width, for which the pair gap is solved; replaces a chosen gap."),
        length("gap", "Differential only: chosen pair gap, for which the trace width is solved; replaces a chosen width."),
        length("ground_gap", "Coplanar only: gap from each trace to the side ground."),
    ]
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    register_with_cache(reg, SharedCache::default())
}

/// [`register`] with the cache `stack.impedance_solve` reads and fills, for a caller that wants to
/// see it.
pub fn register_with_cache(reg: &mut Registry, cache: SharedCache) -> Result<(), String> {
    let mut params = vec![name_param(), ParamSpec::required("target", ParamType::Num).unit("ohm").doc("Target impedance in ohms; differential impedance for a pair.")];
    params.extend(layer_params());
    params.push(ParamSpec::optional("kind", ParamType::Text, ticad_engine::command::Value::Text("single_ended".into())).choices(["single_ended", "differential"]).doc("single_ended (default) or differential."));
    params.push(ParamSpec::optional("tolerance", ParamType::Num, ticad_engine::command::Value::Num(10.0)).unit("%").doc("Permitted deviation from the target in per cent (default 10)."));
    reg.register(
        spec(
            "stack.impedance_add",
            "Add Impedance Profile",
            "Add a named single-ended or differential impedance profile with the structure and reference layers of each layer it applies to.",
            params,
            "stack.impedance_add SE50 50 F.Cu microstrip",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(add(e, p))),
    )?;

    let mut params = vec![name_param(), ParamSpec::optional_keep("target", ParamType::Num).unit("ohm").doc("New target impedance in ohms.")];
    params.extend(layer_params());
    params.push(ParamSpec::optional_keep("kind", ParamType::Text).choices(["single_ended", "differential"]).doc("single_ended or differential."));
    params.push(ParamSpec::optional_keep("tolerance", ParamType::Num).unit("%").doc("New tolerance in per cent."));
    params.push(ParamSpec::optional_keep("rename", ParamType::Text).doc("New name of the profile."));
    params.push(ParamSpec::optional("remove_layers", ParamType::Bool, ticad_engine::command::Value::Bool(false)).doc("Take the named layers out of the profile."));
    reg.register(
        spec(
            "stack.impedance_edit",
            "Edit Impedance Profile",
            "Change the target, kind, name or per-layer settings of an impedance profile, or take layers out of it.",
            params,
            "stack.impedance_edit SE50 target=55",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(edit(e, p))),
    )?;

    reg.register(
        spec("stack.impedance_remove", "Remove Impedance Profile", "Remove an impedance profile from the layer stack.", vec![name_param()], "stack.impedance_remove SE50"),
        Box::new(|e: &mut Engine, p: &Params| done(remove(e, p))),
    )?;

    let mut s = spec("stack.impedance_list", "List Impedance Profiles", "List the impedance profiles of the layer stack and their per-layer settings.", vec![], "stack.impedance_list");
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, _p: &Params| done(list(e))))?;

    let mut s = spec(
        "stack.impedance_solve",
        "Solve Impedance Profile",
        "Report for every copper layer the track width and gap that meet an impedance profile, or why there is none.",
        vec![name_param()],
        "stack.impedance_solve SE50",
    );
    s.read_only = true;
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| done(solve(e, &cache, p))))?;

    Ok(())
}
