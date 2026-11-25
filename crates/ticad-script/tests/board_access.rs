#![cfg(feature = "python")]
//! `ticad.board` (ARCH_API_005, REQ_UI_224): a script reads, creates, changes and deletes objects
//! of every kind through the registry's object commands, on a copy of a corpus board. The engine
//! lives on its own thread (a stand-in for the commit thread), reached through a channel.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use ticad_core::Session;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_script::{Host, Scripts};

enum Req {
    Invoke(String, Params, mpsc::Sender<Reply>),
    Board(mpsc::Sender<Arc<Board>>),
    State(mpsc::Sender<(String, usize)>),
}

/// The engine of one scratch board, with the full command registry installed.
struct EngineHost {
    tx: Mutex<mpsc::Sender<Req>>,
}

impl EngineHost {
    fn open(path: PathBuf) -> Arc<EngineHost> {
        let (tx, rx) = mpsc::channel::<Req>();
        std::thread::spawn(move || {
            let mut e = Engine::new();
            e.session = Some(Session::open(&path).expect("open scratch board"));
            e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
            for req in rx {
                match req {
                    Req::Invoke(id, params, reply) => {
                        let _ = reply.send(e.invoke(&id, params));
                    }
                    Req::Board(reply) => {
                        let _ = reply.send(e.session.as_ref().unwrap().snapshot().board.clone());
                    }
                    Req::State(reply) => {
                        let s = e.session.as_ref().unwrap();
                        let _ = reply.send((s.to_kicad_string(), s.history().len()));
                    }
                }
            }
        });
        Arc::new(EngineHost { tx: Mutex::new(tx) })
    }

    fn ask<T>(&self, make: impl FnOnce(mpsc::Sender<T>) -> Req) -> T {
        let (rtx, rrx) = mpsc::channel();
        self.tx.lock().unwrap().send(make(rtx)).unwrap();
        rrx.recv().unwrap()
    }

    /// The board file text and the number of history entries, as the engine sees them now.
    fn state(&self) -> (String, usize) {
        self.ask(Req::State)
    }
}

impl Host for EngineHost {
    fn invoke(&self, id: &str, params: Params) -> Reply {
        self.ask(|reply| Req::Invoke(id.to_string(), params, reply))
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
    fn board(&self) -> Result<Arc<Board>, String> {
        Ok(self.ask(Req::Board))
    }
}

/// A copy of the pic_programmer corpus board in a scratch directory, removed on drop so no
/// temporary file outlives the test. The corpus itself is never opened for writing.
struct Scratch(PathBuf);

impl Scratch {
    fn copy_of_pic_programmer(tag: &str) -> Scratch {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        let d = std::env::temp_dir().join(format!("ticad_script_board_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in std::fs::read_dir(&src).unwrap().flatten() {
            let n = f.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("pic_programmer.kicad_p") || n.ends_with(".kicad_dru") {
                std::fs::copy(f.path(), d.join(&*n)).unwrap();
            }
        }
        Scratch(d)
    }
    fn board_file(&self) -> PathBuf {
        self.0.join("pic_programmer.kicad_pcb")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(scripts: &Scripts, source: &str) -> ticad_script::ScriptResult {
    scripts.run(source).wait()
}

// req: REQ_UI_224
#[test]
fn req_ui_224_script_reads_creates_modifies_deletes_any_object() {
    let scratch = Scratch::copy_of_pic_programmer("every_kind");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let (before_file, before_steps) = host.state();

    let r = run(
        &scripts,
        r#"import ticad
board = ticad.board
cases = [
    ("track", "Width", "0.25mm"),
    ("via", "Diameter", "0.7mm"),
    ("footprint", "Reference", "R_NEW"),
    ("zone", "Name", "renamed"),
    ("graphic", "Width", "0.2mm"),
    ("text", "Text", "hello"),
]
for kind, prop, new in cases:
    obj = board.add(kind)
    before = getattr(obj, prop)
    setattr(obj, prop, new)
    after = getattr(obj, prop)
    print(f"changed {kind} {prop}: {before} -> {after}")
    obj.delete()
    print(f"deleted {kind}")
for kind in ticad.invoke("object.kinds").split():
    if kind == "pad":
        try:
            board.add("pad")
        except RuntimeError as e:
            print("pad needs a footprint")
        continue
    obj = board.add(kind)
    print(f"created {kind} {obj.uuid}")
    obj.delete()
    print(f"deleted {kind} again")
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    let out = &r.output;
    assert!(out.contains("changed track Width: "), "{out}");
    assert!(out.contains(" -> 0.25"), "{out}");
    assert!(out.contains("changed via Diameter: "), "{out}");
    assert!(out.contains("changed footprint Reference: "), "{out}");
    assert!(out.contains(" -> R_NEW"), "{out}");
    assert!(out.contains(" -> renamed"), "{out}");
    assert!(out.contains(" -> hello"), "{out}");
    for kind in ["track", "via", "footprint", "zone", "graphic", "text", "table", "stackup", "barcode"] {
        assert!(out.contains(&format!("deleted {kind}")), "{kind} was not deleted: {out}");
    }
    assert!(out.contains("pad needs a footprint"), "{out}");

    // Every step was a commit, and the board ends as it began.
    let (after_file, after_steps) = host.state();
    assert!(after_steps > before_steps, "the steps must be committed");
    assert_eq!(after_file, before_file, "the board must end unchanged");
}

// req: REQ_UI_224
#[test]
fn req_ui_224_held_object_after_removal_is_clear_error() {
    let scratch = Scratch::copy_of_pic_programmer("held");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let r = run(
        &scripts,
        r#"import ticad
t = ticad.board.add("track")
t.delete()
try:
    t.Width
except RuntimeError as e:
    print("gone:", e)
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains("gone: no object '"), "{}", r.output);
}

// req: REQ_UI_224
#[test]
fn req_ui_224_collections_list_the_board() {
    let scratch = Scratch::copy_of_pic_programmer("collections");
    let host = EngineHost::open(scratch.board_file());
    let expected = host.board().unwrap().tracks.len();
    let scripts = Scripts::new(host.clone());
    let r = run(
        &scripts,
        r#"import ticad
print("tracks", len(ticad.board.tracks))
print("first", ticad.board.tracks[0].uuid)
print("footprints", len(ticad.board.footprints))
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains(&format!("tracks {expected}\n")), "{}", r.output);
    assert!(r.output.contains("first "), "{}", r.output);
    assert!(r.output.contains("footprints "), "{}", r.output);
}

// req: REQ_UI_224
#[test]
fn req_ui_224_mm_keeps_exact_digits() {
    let scratch = Scratch::copy_of_pic_programmer("exact");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let r = run(
        &scripts,
        r#"import ticad
t = ticad.board.add("track")
t.Width = ticad.mm("0.123456")
print("width", t.Width)
t.delete()
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains("width 0.123456"), "{}", r.output);
}
