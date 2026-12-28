//! Footprint generator commands (T3.096, ARCH_LIB_004): `lib.generators` lists the generators of
//! `ticad_lib::gen` with their parameters, and `lib.generate` runs one, writing the footprint into
//! a library or returning its text. Neither changes the board.

use std::sync::{Arc, Mutex, MutexGuard};

use super::lib_ops;
use crate::params::{bind, ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::r#gen::{self, Generator, GeneratorRegistry, ParamKind, ParamValue, Schema};
use ticad_model::units::fmt_mm;

/// The footprint generators, shared with the commands and, for plug-ins and forms, the front end.
#[derive(Clone)]
pub struct GeneratorsHandle(Arc<Mutex<GeneratorRegistry>>);

impl Default for GeneratorsHandle {
    fn default() -> Self {
        GeneratorsHandle(Arc::new(Mutex::new(GeneratorRegistry::builtin())))
    }
}

impl GeneratorsHandle {
    fn registry(&self) -> MutexGuard<'_, GeneratorRegistry> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn register(&self, generator: Arc<dyn Generator>) -> Result<(), String> {
        self.registry().register(generator)
    }

    /// The generators in ID order.
    pub fn all(&self) -> Vec<Arc<dyn Generator>> {
        self.registry().iter().cloned().collect()
    }

    pub fn find(&self, id: &str) -> Result<Arc<dyn Generator>, String> {
        self.registry().find(id)
    }
}

/// A generator's schema as the parameter specs the palette and forms render.
pub fn param_specs(schema: &Schema) -> Vec<ParamSpec> {
    schema
        .params
        .iter()
        .map(|p| {
            let ty = match p.kind {
                ParamKind::Text => ParamType::Text,
                ParamKind::Int => ParamType::Int,
                ParamKind::Num => ParamType::Num,
                ParamKind::Bool => ParamType::Bool,
                ParamKind::Length => ParamType::Length,
                ParamKind::Angle => ParamType::Angle,
                ParamKind::TextList => ParamType::TextList,
                ParamKind::NumList => ParamType::NumList,
                ParamKind::PointList => ParamType::PointList,
            };
            let default = p.default.as_ref().map(|d| match d {
                ParamValue::Text(v) => Value::Text(v.clone()),
                ParamValue::Int(v) => Value::Int(*v),
                ParamValue::Num(v) => Value::Num(*v),
                ParamValue::Bool(v) => Value::Bool(*v),
                ParamValue::Length(v) => Value::Length(*v),
                ParamValue::Angle(v) => Value::Angle(*v),
            });
            let mut spec = match default {
                Some(d) => ParamSpec::optional(&p.name, ty, d),
                None if p.optional => ParamSpec::optional_keep(&p.name, ty),
                None => ParamSpec::required(&p.name, ty),
            };
            spec = match p.kind {
                ParamKind::Length => spec.unit("mm"),
                ParamKind::Angle => spec.unit("deg"),
                _ => spec,
            };
            spec.doc(&p.doc).choices(p.choices.iter().cloned())
        })
        .collect()
}

/// Type the `name=value` words of `text` against `schema`. A word with no `=` continues a text or
/// list value before it, as the points of a list do.
fn bind_args(cmd: &str, schema: &Schema, text: &str, units: &DisplayUnits) -> Result<r#gen::Params, String> {
    let takes_words = |name: &str| {
        use ParamKind as K;
        schema.params.iter().any(|p| p.name == name && matches!(p.kind, K::Text | K::TextList | K::NumList | K::PointList))
    };
    let mut words: Vec<(&str, String)> = Vec::new();
    for word in text.split_whitespace() {
        match word.split_once('=') {
            Some((name, value)) => {
                if words.iter().any(|(n, _)| *n == name) {
                    return Err(format!("{cmd}: parameter '{name}' given twice"));
                }
                words.push((name, value.to_owned()));
            }
            None => match words.last_mut() {
                Some((name, value)) if takes_words(name) => {
                    value.push(' ');
                    value.push_str(word);
                }
                _ => return Err(format!("{cmd}: '{word}' is not name=value")),
            },
        }
    }
    let given = words.iter().fold(Params::new(), |p, (name, value)| p.text(name, value));
    bind_values(cmd, schema, &given, units)
}

/// Type the text values of `given` against `schema`, as typed words on the command line are: the
/// values of a form, with its expressions and unit suffixes. Parameters not given stay out.
pub fn bind_values(cmd: &str, schema: &Schema, given: &Params, units: &DisplayUnits) -> Result<r#gen::Params, String> {
    let bound = bind(cmd, &param_specs(schema), given, units)?;
    let typed = bound.0.into_iter().map(|(name, v)| {
        let v = match v {
            Value::Text(v) => ParamValue::Text(v),
            Value::Int(v) => ParamValue::Int(v),
            Value::Num(v) => ParamValue::Num(v),
            Value::Bool(v) => ParamValue::Bool(v),
            Value::Length(v) => ParamValue::Length(v),
            Value::Angle(v) => ParamValue::Angle(v),
        };
        (name, v)
    });
    Ok(r#gen::Params(typed.collect()))
}

/// The `params` text of `lib.generate` that stands for `values`, for a front end that runs the
/// command with what it previewed. Err names a parameter whose value the text cannot carry: a text
/// with `=` after a space, or with spaces other than single ones between words.
pub fn params_text(schema: &Schema, values: &r#gen::Params, units: &DisplayUnits) -> Result<String, String> {
    let mut words = Vec::new();
    for p in &schema.params {
        let Some(value) = values.0.get(&p.name) else { continue };
        let word = format!("{}={}", p.name, default_text(value));
        let alone = Schema::new().with(p.clone());
        let read = bind_args("lib.generate", &alone, &word, units).ok();
        if read.and_then(|r| r.0.get(&p.name).cloned()).as_ref() != Some(value) {
            return Err(p.name.clone());
        }
        words.push(word);
    }
    Ok(words.join(" "))
}

fn generate(handle: &GeneratorsHandle, units: &DisplayUnits, e: &Engine, p: &Params) -> Result<String, String> {
    let id = p.str("id").unwrap_or_default().trim();
    let generator = handle.find(id)?;
    let cmd = format!("lib.generate {id}");
    let schema = generator.params();
    let args = bind_args(&cmd, &schema, p.str("params").unwrap_or_default(), units)?;
    let args = schema.resolve(&args).map_err(|m| format!("{cmd}: {m}"))?;
    let mut footprint = generator.generate(&args).map_err(|m| format!("{cmd}: {m}"))?;
    if p.str("to").is_none_or(|t| t.trim().is_empty()) {
        return r#gen::footprint_text(&footprint).map_err(|e| e.to_string());
    }
    let (to, library) = lib_ops::to(e, p, &footprint.lib_id)?;
    // A footprint saved under another name carries that name as its value too.
    if footprint.value == footprint.lib_id {
        footprint.value.clone_from(&to.name);
    }
    footprint.lib_id.clone_from(&to.name);
    let overwrite = p.bool("overwrite").unwrap_or(false);
    r#gen::save_footprint(&library, &to.name, &footprint, overwrite).map_err(|e| match e {
        ticad_lib::LibError::Io(io) if io.kind() == std::io::ErrorKind::AlreadyExists => {
            format!("{io}; pass overwrite=true to replace it")
        }
        e => e.to_string(),
    })?;
    Ok(format!("generated footprint {to} ({} pads)", footprint.pads.len()))
}

fn default_text(v: &ParamValue) -> String {
    match v {
        ParamValue::Text(v) => v.clone(),
        ParamValue::Int(v) => v.to_string(),
        ParamValue::Num(v) => v.to_string(),
        ParamValue::Bool(v) => v.to_string(),
        ParamValue::Length(v) => format!("{}mm", fmt_mm(*v)),
        ParamValue::Angle(v) => format!("{v}deg"),
    }
}

/// Each generator on a line, its parameters indented below it.
fn list(handle: &GeneratorsHandle) -> String {
    let mut lines = Vec::new();
    for g in handle.all() {
        lines.push(format!("{}: {}", g.id(), g.description()));
        for p in g.params().params {
            let mut kind = p.kind.name().to_owned();
            match &p.default {
                Some(d) => kind.push_str(&format!(", default {}", default_text(d))),
                None if p.optional => kind.push_str(", optional"),
                None => kind.push_str(", required"),
            }
            if !p.choices.is_empty() {
                kind.push_str(&format!("; {}", p.choices.join("|")));
            }
            let doc = if p.doc.is_empty() { String::new() } else { format!(": {}", p.doc) };
            lines.push(format!("  {} ({kind}){doc}", p.name));
        }
    }
    if lines.is_empty() { "no footprint generators".to_owned() } else { lines.join("\n") }
}

fn spec(id: &str, title: &str, description: &str, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Library footprints".into());
    s.keywords = ["lib", "library", "footprint", "generator", "generate", "wizard", "parametric"].map(str::to_owned).to_vec();
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = spec(
        "lib.generators",
        "List Footprint Generators",
        "List the footprint generators with their parameters and defaults.",
        "lib.generators",
    );
    s.read_only = true;
    let handle = reg.generators();
    reg.register(s, Box::new(move |_: &mut Engine, _: &Params| Reply::text(list(&handle))))?;

    let mut s = spec(
        "lib.generate",
        "Generate Footprint",
        "Generate a footprint from a generator's parameters into a library, or return its text when no library is given.",
        "lib.generate chip to=Mine",
    );
    s.params = vec![
        ParamSpec::required("id", ParamType::Text).doc("The generator's ID (see lib.generators)."),
        ParamSpec::optional_keep("params", ParamType::Text)
            .rest()
            .doc("The generator's parameters as space-separated name=value words (default: the generator's defaults)."),
        ParamSpec::optional_keep("to", ParamType::Text)
            .doc("Where to write: a library nickname (the footprint keeps its generated name) or library:name; left out, the footprint text is returned."),
        ParamSpec::optional("overwrite", ParamType::Bool, Value::Bool(false))
            .doc("Replace an existing footprint of that name, which cannot be undone (default false)."),
    ];
    let (handle, units) = (reg.generators(), reg.units());
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| match generate(&handle, &units.get(), e, p) {
            Ok(t) => Reply::text(t),
            Err(m) => Reply::error(m),
        }),
    )
}
