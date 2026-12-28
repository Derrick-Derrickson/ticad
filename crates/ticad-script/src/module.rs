//! The `ticad` Python module. Its functions find the host and the output of the script through a
//! thread-local context, which the script thread sets for the length of its run; each script has
//! its own thread, so concurrent scripts never see each other's context.

use crate::{Host, Shared};
use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyModule};
use std::cell::RefCell;
use std::sync::Arc;
use ticad_engine::command::{Params, Value};
use ticad_engine::Reply;

pub(crate) struct Ctx {
    pub(crate) host: Arc<dyn Host>,
    pub(crate) shared: Arc<Shared>,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

pub(crate) fn set_context(c: Ctx) {
    CTX.with(|x| *x.borrow_mut() = Some(c));
}

pub(crate) fn clear_context() {
    CTX.with(|x| *x.borrow_mut() = None);
}

pub(crate) fn current_host() -> PyResult<Arc<dyn Host>> {
    CTX.with(|x| x.borrow().as_ref().map(|c| c.host.clone()))
        .ok_or_else(|| PyRuntimeError::new_err("the ticad module is only usable inside a ticad script"))
}

/// Installs `ticad` in `sys.modules` once per interpreter.
pub(crate) fn ensure_module(py: Python<'_>) -> PyResult<()> {
    let modules = py.import("sys")?.getattr("modules")?;
    if modules.contains("ticad")? {
        return Ok(());
    }
    let m = PyModule::new(py, "ticad")?;
    m.add_function(wrap_pyfunction!(invoke, &m)?)?;
    m.add_function(wrap_pyfunction!(tl, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::board::board_uuids, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::board::board_kinds, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::commit::commit_begin, &m)?)?;
    m.add_function(wrap_pyfunction!(crate::commit::commit_end, &m)?)?;
    let source = std::ffi::CString::new(crate::board::PY_SOURCE).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.run(&source, Some(&m.dict()), None)?;
    let source = std::ffi::CString::new(crate::commit::PY_SOURCE).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.run(&source, Some(&m.dict()), None)?;
    let plugins = std::ffi::CString::new(crate::plugin::PY_SOURCE).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.run(&plugins, Some(&m.dict()), None)?;
    let generators = std::ffi::CString::new(crate::generators::PY_SOURCE).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.run(&generators, Some(&m.dict()), None)?;
    modules.set_item("ticad", m)
}

/// Appends text to the running script's output (used by the replaced `print`).
#[pyfunction]
pub(crate) fn write_output(text: &str) {
    CTX.with(|x| {
        if let Some(c) = x.borrow().as_ref() {
            c.shared.append_output(text);
        }
    });
}

/// `ticad.invoke(id, **params)`: runs a registry command; returns its reply text, raises
/// RuntimeError when the command replies with an error. The interpreter lock is released while
/// the command runs.
#[pyfunction]
#[pyo3(signature = (id, **params))]
fn invoke(py: Python<'_>, id: &str, params: Option<&Bound<'_, PyDict>>) -> PyResult<String> {
    let host = current_host()?;
    let mut p = Params::new();
    if let Some(d) = params {
        for (k, v) in d.iter() {
            p = p.with(&k.extract::<String>()?, to_value(&v)?);
        }
    }
    let reply = py.detach(|| host.invoke(id, p));
    reply_text(reply)
}

/// `ticad.tl("line")`: runs one tl line; same reply rules as `invoke`.
#[pyfunction]
fn tl(py: Python<'_>, line: &str) -> PyResult<String> {
    let host = current_host()?;
    let reply = py.detach(|| host.tl(line));
    reply_text(reply)
}

fn reply_text(r: Reply) -> PyResult<String> {
    if r.is_error { Err(PyRuntimeError::new_err(r.text)) } else { Ok(r.text) }
}

fn to_value(v: &Bound<'_, PyAny>) -> PyResult<Value> {
    if v.is_instance_of::<PyBool>() {
        return Ok(Value::Bool(v.extract()?));
    }
    if let Ok(i) = v.extract::<i64>() {
        return Ok(Value::Int(i));
    }
    if let Ok(f) = v.extract::<f64>() {
        return Ok(Value::Num(f));
    }
    if let Ok(s) = v.extract::<String>() {
        return Ok(Value::Text(s));
    }
    Err(PyTypeError::new_err(format!("unsupported command parameter of type {}", v.get_type().name()?)))
}
