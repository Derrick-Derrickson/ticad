//! Runs one script on the calling thread (the script thread spawned by [`crate::Scripts::run`]).
//! Only this module knows the interpreter; `lib.rs` sees the outcome and the interrupt.

#[cfg(feature = "python")]
mod imp {
    use crate::module::{self, Ctx};
    use crate::{Host, Outcome, Shared};
    use pyo3::exceptions::PyKeyboardInterrupt;
    use pyo3::ffi;
    use pyo3::prelude::*;
    use pyo3::types::PyDict;
    use std::ffi::{c_long, CString};
    use std::sync::Arc;

    pub(crate) fn run(host: Arc<dyn Host>, source: &str, shared: Arc<Shared>) -> Outcome {
        let Ok(code) = CString::new(source) else {
            return Outcome::Failed("the script contains a NUL byte".into());
        };
        module::set_context(Ctx { host, shared: shared.clone() });
        let outcome = Python::attach(|py| {
            // The thread id is recorded under the GIL, so an interrupt sent by `interrupt` either
            // finds it or the flag checked here is already set.
            let ident: Option<i64> = py.import("threading").and_then(|t| t.call_method0("get_ident")).and_then(|i| i.extract::<i64>()).ok();
            shared.state.lock().unwrap().thread = ident;
            if shared.cancel_requested() {
                shared.state.lock().unwrap().thread = None;
                return Outcome::Cancelled;
            }
            let result = exec(py, &code);
            shared.state.lock().unwrap().thread = None;
            match result {
                Ok(()) => Outcome::Done,
                Err(e) if shared.cancel_requested() && e.is_instance_of::<PyKeyboardInterrupt>(py) => Outcome::Cancelled,
                Err(e) => Outcome::Failed(traceback(py, &e)),
            }
        });
        module::clear_context();
        outcome
    }

    /// Raises `KeyboardInterrupt` in the script thread, if a script is running.
    pub(crate) fn interrupt(shared: &Shared) {
        Python::attach(|_py| {
            let st = shared.state.lock().unwrap();
            if let Some(t) = st.thread {
                unsafe {
                    ffi::PyThreadState_SetAsyncExc(t as c_long, ffi::PyExc_KeyboardInterrupt);
                }
            }
        });
    }

    fn exec(py: Python<'_>, code: &CString) -> PyResult<()> {
        module::ensure_module(py)?;
        // `print` writes to the script's own output, not to the process stdout; it lives in a
        // per-script builtins copy, so no interpreter-wide state changes.
        let helpers = PyDict::new(py);
        helpers.set_item("_ticad_write", wrap_pyfunction!(module::write_output, py)?)?;
        py.run(
            c"def _print(*args, sep=' ', end='\\n', file=None, flush=False):\n    _ticad_write(sep.join(str(a) for a in args) + end)\n",
            Some(&helpers),
            Some(&helpers),
        )?;
        let builtins = py.import("builtins")?.getattr("__dict__")?.cast_into::<PyDict>()?.copy()?;
        builtins.set_item("print", helpers.get_item("_print")?.expect("defined above"))?;
        let globals = PyDict::new(py);
        globals.set_item("__builtins__", builtins)?;
        globals.set_item("__name__", "__main__")?;
        py.run(code.as_c_str(), Some(&globals), Some(&globals))
    }

    fn traceback(py: Python<'_>, e: &PyErr) -> String {
        let text: PyResult<String> = (|| {
            let lines = py.import("traceback")?.getattr("format_exception")?.call1((e.value(py),))?;
            let mut s = String::new();
            for line in lines.try_iter()? {
                s.push_str(&line?.extract::<String>()?);
            }
            Ok(s)
        })();
        text.unwrap_or_else(|_| e.to_string())
    }
}

#[cfg(not(feature = "python"))]
mod imp {
    use crate::{Host, Outcome, Shared};
    use std::sync::Arc;

    pub(crate) fn run(_host: Arc<dyn Host>, _source: &str, _shared: Arc<Shared>) -> Outcome {
        Outcome::Failed("scripting is disabled: ticad was built without the `python` feature".into())
    }

    pub(crate) fn interrupt(_shared: &Shared) {}
}

pub(crate) use imp::{interrupt, run};
