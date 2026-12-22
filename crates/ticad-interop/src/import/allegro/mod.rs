//! Allegro board files (`ARCH_IO_003`): the binary `.brd` of Allegro 16.0 to 19.0, and the ASCII
//! extract form for anything else. This reads typed records only; nothing is mapped to a board.
//! Padstacks and package symbols of a library are read by [`crate::lib_allegro`].

mod extract;
pub mod reader;
pub mod records;

pub use reader::{detect_format, read_board, AllegroError};
pub use records::*;
