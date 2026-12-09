//! Third-party netlist readers (generic keyword ASCII and Telesis).

pub mod read_ascii;
pub mod read_telesis;

use std::collections::BTreeMap;
use std::fmt;

/// Error returned by third-party netlist readers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistError(pub String);

impl fmt::Display for NetlistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NetlistError {}

pub type R<T> = Result<T, NetlistError>;

/// One component of a third-party netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetComp {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    /// Extra fields (mpn, manufacturer, ...), in file order.
    pub props: Vec<(String, String)>,
    /// Library and part name.
    pub lib: String,
    pub part: String,
    /// Persistent hierarchical symbol path.
    pub symbol_path: String,
    /// Schematic group name this component belongs to, if any.
    pub group: Option<String>,
}

/// A parsed third-party netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Netlist {
    pub comps: Vec<NetComp>,
    /// `(ref, pin) -> net name`.
    pub pins: BTreeMap<(String, String), String>,
    /// Raw netlist text as read from disk.
    pub source_text: String,
}
