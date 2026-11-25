//! `ticad.board` (ARCH_API_005, REQ_UI_224): the board's objects as Python objects.
//!
//! Nothing here knows an item kind. The Rust side only lists the UUIDs of one kind from a
//! snapshot of the board ([`board_uuids`]); every read, change, creation and deletion is a call
//! of the registry's generic object commands (`object.get`, `object.set`, `object.add`,
//! `object.remove`), so each change is one commit with one undo step, and a script sees exactly
//! what the command line and MCP see. The Python side below is installed into the `ticad` module.

use crate::module::current_host;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use ticad_model::item::ItemKind;

/// The UUIDs of every object of one kind (`"track"`, `"pad_shape"`, ...) in the board snapshot the
/// script reads; a snapshot is taken for each call, so a list is consistent with itself.
#[pyfunction]
pub(crate) fn board_uuids(py: Python<'_>, kind: &str) -> PyResult<Vec<String>> {
    let host = current_host()?;
    let kind = ItemKind::ALL.iter().copied().find(|k| k.name() == kind).ok_or_else(|| PyValueError::new_err(format!("unknown object kind '{kind}'")))?;
    let board = py.detach(|| host.board()).map_err(PyRuntimeError::new_err)?;
    Ok(board.item_ids(kind).into_iter().filter_map(|id| board.item(id)).map(|item| item.uuid().to_owned()).collect())
}

/// The names of every object kind, in the order `object.kinds` lists them. Host-free: creating the
/// module must not call the host, because the module is kept for the life of the interpreter.
#[pyfunction]
pub(crate) fn board_kinds() -> Vec<&'static str> {
    ItemKind::ALL.iter().map(|k| k.name()).collect()
}

/// Installed in the `ticad` module namespace once per interpreter; `invoke`, `board_uuids` and
/// `board_kinds` are already defined there. Creating the module runs no command.
pub(crate) const PY_SOURCE: &str = r##"
__doc__ = """The board from a script: `ticad.board`.

Every object is an Item, addressed by its UUID. Reading an attribute gives the reply text of
object.get, not a Python number: a length reads back as its millimetre digits without the unit
(for example "0.25"), so lengths cannot be compared or added in Python without parsing. The text
keeps the exact digits the board stores. Assigning sends object.set with the value's text;
ticad.mm(text) appends the unit and keeps the digits exactly.
"""

def mm(value):
    """A length for a property. The text is kept as given, so ticad.mm("0.1") is exactly 0.1 mm."""
    return f"{value}mm"

def _text(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    return str(value)

class Item:
    """One object of the board, addressed by its UUID. Its attributes are its properties
    (object.props lists them): reading calls object.get, assigning calls object.set."""

    def __init__(self, kind, uuid):
        object.__setattr__(self, "_kind", kind)
        object.__setattr__(self, "_uuid", uuid)

    @property
    def uuid(self):
        return self._uuid

    @property
    def kind(self):
        return self._kind

    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)
        return invoke("object.get", target=self._uuid, prop=name)

    def __setattr__(self, name, value):
        invoke("object.set", target=self._uuid, props=f"{name}={_text(value)}")

    def delete(self):
        invoke("object.remove", target=self._uuid)

    def __repr__(self):
        return f"<{self._kind} {self._uuid}>"

class Collection:
    """Every object of one kind on the board, as of the moment it is read."""

    def __init__(self, kind):
        self._kind = kind

    def _uuids(self):
        return board_uuids(self._kind)

    def __len__(self):
        return len(self._uuids())

    def __iter__(self):
        return iter([Item(self._kind, u) for u in self._uuids()])

    def __getitem__(self, index):
        uuids = self._uuids()
        if isinstance(index, slice):
            return [Item(self._kind, u) for u in uuids[index]]
        if not isinstance(index, int):
            raise TypeError(f"{self._kind} collection indices must be integers or slices, not {type(index).__name__}")
        return Item(self._kind, uuids[index])

    def __repr__(self):
        return f"<{self._kind} collection>"

class Design:
    """The design settings (object.get and object.set with the target `design`)."""

    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)
        return invoke("object.get", target="design", prop=name)

    def __setattr__(self, name, value):
        invoke("object.set", target="design", props=f"{name}={_text(value)}")

class Board:
    """The open board. `board.tracks`, `board.footprints`, `board.pad_shapes`, ... are the
    collections of each kind; `board.add(kind, **props)` creates one; `board.design` holds the
    design settings."""

    def __init__(self):
        self._plurals = {kind + "s": kind for kind in board_kinds()}
        self.design = Design()

    def __getattr__(self, name):
        plurals = self.__dict__.get("_plurals", {})
        if name not in plurals:
            raise AttributeError(f"the board has no collection '{name}'")
        return Collection(plurals[name])

    def add(self, kind, **props):
        text = " ".join(f"{k}={_text(v)}" for k, v in props.items())
        reply = invoke("object.add", kind=kind, props=text)
        return Item(kind, reply.split()[-1])

board = Board()
"##;
