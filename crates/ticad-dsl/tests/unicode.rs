//! T1.131: Unicode names as tl and MCP arguments. A group named with non-ASCII text goes through
//! the registry, tl and MCP with identical boards and replies; the tl reply shows the name as
//! typed, and the stored group keeps it unchanged.

use std::path::{Path, PathBuf};
use ticad_dsl::exec_line;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_testkit::parity;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user) (36 "B.Fab" user))
  (net 0 "")
  (net 1 "Señal_αβ")
  (net 2 "信号１")
  (footprint "Lib:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
    (property "Reference" "Ρ1" (at 0 -1.5 90) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112")
      (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113")
      (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "Señal_αβ") (uuid "11111111-1111-1111-1111-111111111114")))
)
"#;

const FP: &str = "11111111-1111-1111-1111-111111111111";

/// A temporary directory holding a copy of the board, removed on drop.
struct Board {
    dir: PathBuf,
    file: PathBuf,
}

impl Board {
    fn new(tag: &str) -> Board {
        let dir = std::env::temp_dir().join(format!("ticad-dsl-unicode-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("u.kicad_pcb");
        std::fs::write(&file, BOARD).unwrap();
        Board { dir, file }
    }

    fn path(&self) -> &Path {
        &self.file
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// req: REQ_UI_261
#[test]
fn req_ui_261_names_work_as_tl_and_mcp_arguments() {
    let b = Board::new("parity");
    // A footprint named with Greek and a field value with CJK and a symbol: the three front-ends
    // must save the same board and give the same reply. Unicode reference as the target.
    let saved = parity(b.path(), "object.set", Params::new().text("target", "Ρ1").text("props", "Value=抵抗 2kΩ"));
    let text = String::from_utf8(saved).expect("saved board is UTF-8");
    assert!(text.contains("抵抗 2kΩ"), "the field value is saved as typed");
    // A net class whose name and net pattern are non-ASCII.
    let saved = parity(b.path(), "netclass.set", Params::new().text("name", "電源").text("settings", "nets=Señal_αβ,信号１ clearance=0.2"));
    assert!(!saved.is_empty());
}

// req: REQ_UI_261
#[test]
fn req_ui_261_tl_line_with_unicode_names_reads_back() {
    let b = Board::new("tl");
    let mut e = Engine::new();
    e.open(b.path()).unwrap();
    let r = exec_line(&mut e, &format!("group.create 群組 {FP}")).expect("a command");
    assert!(!r.reply.is_error, "refused: {}", r.reply.text);
    assert!(r.reply.text.contains("群組"), "reply: {}", r.reply.text);
    let board = &e.s().expect("open session").board;
    assert!(board.groups.iter().any(|g| g.name == "群組"));
}
