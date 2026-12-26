//! Allegro board files (`ARCH_IO_003`): the binary `.brd` of Allegro 16.0 to 19.0, and the ASCII
//! extract form for anything else. This reads typed records only; nothing is mapped to a board.
//!
//! Padstacks and package symbols of a library export are read by [`crate::lib_allegro`], which has
//! its own `A!`/`S!` reader, and the two readers disagree. In the real extract among the test
//! boards, an arc has its line width in `GRAPHIC_DATA_8` and its direction in `GRAPHIC_DATA_9`
//! (`lib_allegro` takes the direction from `GRAPHIC_DATA_8`), a circle gives its width and height
//! (`lib_allegro` takes a radius and a line width), and `J!` lines describe the job (`lib_allegro`
//! takes them as rows). `lib_allegro` should move to the line and column handling of `extract.rs`
//! (`records()`, `Row`, `unit()`); see issue #822.

mod extract;
pub mod reader;
pub mod records;

pub use reader::{detect_format, read_board, AllegroError};
pub use records::*;
