//! Altium Designer ASCII `.PcbDoc` writer (`REQ_LIB_190`, `ARCH_IO_008`).

pub mod identity;
pub mod plane;
pub mod pour;
pub mod records;
pub mod rules;
pub mod writer;

pub use writer::{write_pcbdoc_ascii, AltiumExporter};
