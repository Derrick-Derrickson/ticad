//! `with ticad.commit("name"):` (ARCH_API_005, REQ_UI_225): every change made inside the block,
//! by attribute assignment or by `ticad.invoke`, is one history entry titled `name`. The block
//! opens a commit scope on the board (the same scope `Registry::invoke` opens for each command, see
//! `Session::begin_scope`); leaving it by an exception, or by a cancel, aborts the scope so no
//! partial commit is recorded. Blocks nest and join the outer one. Outside a block, each change is
//! its own commit as before.

use crate::module::current_host;
use crate::Host;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use std::cell::RefCell;

thread_local! {
    /// Scopes this script thread has opened and not yet closed, innermost last: the block's title
    /// and the mark its scope returned from `begin_commit`.
    static OPEN: RefCell<Vec<(String, usize)>> = const { RefCell::new(Vec::new()) };
}

/// Opens a commit scope titled `title` (called by the `ticad.commit` context manager).
#[pyfunction]
pub(crate) fn commit_begin(py: Python<'_>, title: &str) -> PyResult<()> {
    let host = current_host()?;
    let mark = py.detach(|| host.begin_commit()).map_err(PyRuntimeError::new_err)?;
    OPEN.with(|o| o.borrow_mut().push((title.to_owned(), mark)));
    Ok(())
}

/// Closes the innermost scope: keeps its changes when `ok`, undoes them otherwise.
#[pyfunction]
pub(crate) fn commit_end(py: Python<'_>, ok: bool) -> PyResult<()> {
    let host = current_host()?;
    let Some((title, mark)) = OPEN.with(|o| o.borrow_mut().pop()) else { return Ok(()) };
    py.detach(|| if ok { host.end_commit(&title) } else { host.abort_commit(mark) }).map_err(PyRuntimeError::new_err)
}

/// Aborts every scope this script thread still has open. Called when the script has ended, so a
/// scope whose exit never ran (an interrupt in the exit itself) cannot outlive the script.
pub(crate) fn close_open(host: &dyn Host) {
    while let Some((_, mark)) = OPEN.with(|o| o.borrow_mut().pop()) {
        let _ = host.abort_commit(mark);
    }
}

/// Installed in the `ticad` module namespace after `commit_begin` and `commit_end`.
pub(crate) const PY_SOURCE: &str = r##"
class _Commit:
    """The context manager of `ticad.commit(name)`."""

    def __init__(self, name):
        self._name = name

    def __enter__(self):
        commit_begin(self._name)
        return self

    def __exit__(self, exc_type, exc, tb):
        # Any exception (a cancel included) aborts the block's changes; the exception goes on.
        commit_end(exc_type is None)
        return False

def commit(name):
    """`with ticad.commit("name"):` makes the changes of the block one undo step titled `name`."""
    return _Commit(str(name))
"##;
