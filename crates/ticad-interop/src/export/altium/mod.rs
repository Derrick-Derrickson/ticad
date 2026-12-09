//! Altium Designer ASCII `.PcbDoc` writer (`REQ_LIB_190`, `ARCH_IO_008`).

pub mod records;
pub mod writer;

pub use writer::{write_pcbdoc_ascii, AltiumExporter};
