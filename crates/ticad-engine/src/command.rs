//! Command parameters and the dispatch hook. The registry itself lives in `ticad-edit`, which
//! depends on this crate; the engine only knows the [`Dispatch`] trait, so
//! `Engine::invoke(id, params)` works without the engine depending on the registry.

use crate::{Engine, Reply};
use std::collections::BTreeMap;
use std::sync::Arc;

/// One parameter value, already typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Int(i64),
    Num(f64),
    Bool(bool),
    /// A length in nanometres.
    Length(i64),
    /// An angle in degrees.
    Angle(f64),
}

/// Named parameter values of one command call. Text values that arrive from tl, MCP or a menu
/// are stored as `Value::Text` and typed by the registry against the command's `ParamSpec`s.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params(pub BTreeMap<String, Value>);

impl Params {
    pub fn new() -> Params {
        Params::default()
    }
    pub fn with(mut self, name: &str, v: Value) -> Params {
        self.0.insert(name.to_string(), v);
        self
    }
    /// Shorthand for a parameter that arrives as text.
    pub fn text(self, name: &str, v: &str) -> Params {
        self.with(name, Value::Text(v.to_string()))
    }
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }
    pub fn str(&self, name: &str) -> Option<&str> {
        match self.0.get(name)? {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.0.get(name)? {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn num(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            Value::Num(v) | Value::Angle(v) => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.0.get(name)? {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn length(&self, name: &str) -> Option<i64> {
        match self.0.get(name)? {
            Value::Length(v) => Some(*v),
            _ => None,
        }
    }
}

/// Something that can run a command by ID against an engine (the `ticad-edit` registry).
pub trait Dispatch: Send + Sync {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply;
    /// Begin a transactional batch of commands. The returned closure is called with `true` when
    /// the batch commits or `false` when it aborts, so the dispatcher can roll back side-effects
    /// such as macro and repeat-last recording.
    fn batch_guard(&self) -> Box<dyn FnOnce(bool) + Send> {
        Box::new(|_| {})
    }
    /// A project was opened or saved: `path` is its board file (REQ_UI_239).
    fn project_used(&self, _path: &std::path::Path) {}
    /// For front ends that need the concrete registry (tl reads its specs).
    fn as_any(&self) -> &dyn std::any::Any;
}

impl Engine {
    /// Install the command dispatcher (done once at start-up by the front end).
    pub fn set_dispatch(&mut self, d: Arc<dyn Dispatch>) {
        self.dispatch = Some(d);
    }
    /// The installed dispatcher, if any.
    pub fn dispatcher(&self) -> Option<Arc<dyn Dispatch>> {
        self.dispatch.clone()
    }
    /// Run the command `id` (or one of its aliases) with `params`.
    pub fn invoke(&mut self, id: &str, params: Params) -> Reply {
        // Only the outermost command may answer later: a command run by another command (a
        // script, a plugin) needs its reply in hand, and the outer reply must stay its own.
        let saved = self.defer_ok;
        if self.invoke_depth > 0 {
            self.defer_ok = false;
        }
        self.invoke_depth += 1;
        let mut out = match self.dispatch.clone() {
            Some(d) => d.dispatch(self, id, params),
            None => Reply::error(format!("no command registry installed; cannot run '{id}'")),
        };
        self.invoke_depth -= 1;
        self.defer_ok = saved;
        if self.invoke_depth == 0
            && self.deferred.is_none()
            && let Some(w) = self.take_journal_warning()
        {
            out.warning = Some(match out.warning {
                Some(existing) => format!("{existing}\n{w}"),
                None => w,
            });
        }
        out
    }
}
