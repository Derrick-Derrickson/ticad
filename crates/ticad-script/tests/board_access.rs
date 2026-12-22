#![cfg(feature = "python")]
//! `ticad.board` (ARCH_API_005, REQ_UI_224): a script reads, creates, changes and deletes objects
//! of every kind through the registry's object commands, on a copy of a corpus board. The engine
//! lives on its own thread (a stand-in for the commit thread), reached through a channel.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use ticad_core::Session;
use ticad_model::item::ItemKind;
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
        // The guard exists before the copy, so a failed copy still removes the directory.
        let scratch = Scratch(d.clone());
        for f in std::fs::read_dir(&src).unwrap().flatten() {
            let n = f.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("pic_programmer.kicad_p") || n.ends_with(".kicad_dru") {
                std::fs::copy(f.path(), d.join(&*n)).unwrap();
            }
        }
        scratch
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

/// The lines of `out` that equal `line` exactly (a substring match could hit a different line).
fn has_line(out: &str, line: &str) -> bool {
    out.lines().any(|l| l == line)
}

/// Kinds that have no field yet, so a script can create and delete them but not change them. Each
/// is a uuid-only stub whose owning task adds its fields (stack.rs, fab.rs, area.rs, padshape.rs);
/// when a field is added, remove the kind from this list and it must then be modified here.
const NO_FIELDS_YET: [&str; 4] = ["stackup", "pad_shape", "area", "fab_note"];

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

def check(what, got, want):
    if got != want:
        raise AssertionError(f"{what}: got {got!r}, expected {want!r}")

# The kinds with fields: the property changed, its value on a new object, the new value. The
# kinds without fields (NO_FIELDS_YET in Rust) are only created and deleted.
changes = {
    "track": ("Width", "0.25", "0.3mm", "0.3"),
    "via": ("Diameter", "0.6", "0.7mm", "0.7"),
    "footprint": ("Reference", "", "R_NEW", "R_NEW"),
    "zone": ("Name", "", "renamed", "renamed"),
    "graphic": ("Width", "0.381", "0.2mm", "0.2"),
    "padstack": ("Padstack_Mode", "normal", "front_inner_back", "front_inner_back"),
    "variant": ("Name", "", "V_NEW", "V_NEW"),
    "group": ("Name", "", "G_NEW", "G_NEW"),
    "generated": ("Name", "", "GEN_NEW", "GEN_NEW"),
    "region": ("Name", "", "R_NEW", "R_NEW"),
    "text": ("Text", "", "hello", "hello"),
    "dimension": ("Prefix", "", "pre", "pre"),
    "table": ("Line_Width", "0.15", "0.2mm", "0.2"),
    "barcode": ("Content", "", "HELLO", "HELLO"),
    "leader": ("Text", "", "callout", "callout"),
    "wire_bond": ("Diameter", "0.025", "0.03mm", "0.03"),
}
for kind in ticad.invoke("object.kinds").split():
    if kind == "pad":
        continue
    obj = board.add(kind)
    print(f"created {kind}")
    # Every kind is read, including the uuid-only kinds: their UUID is the one property.
    check(f"{kind} UUID", getattr(obj, "UUID"), obj.uuid)
    print(f"read {kind} UUID")
    # The property names the kind has, each once (object.props may list UUID twice: once for the
    # kind and once in its table); a kind in NO_FIELDS_YET must have only UUID.
    names = list(dict.fromkeys(line.split()[0] for line in ticad.invoke("object.props", kind=kind).splitlines() if line))
    print(f"props {kind} {' '.join(names)}")
    if kind in changes:
        prop, want_before, new, want_after = changes[kind]
        before = getattr(obj, prop)
        check(f"{kind} {prop} before", before, want_before)
        setattr(obj, prop, new)
        after = getattr(obj, prop)
        check(f"{kind} {prop} after", after, want_after)
        print(f"changed {kind} {prop}: {before} -> {after}")
    obj.delete()
    print(f"deleted {kind}")

# A pad belongs to a footprint, so it is never added alone: the change is made on a pad of the board.
try:
    board.add("pad")
except RuntimeError as e:
    print(f"pad add refused: {e}")
pad = board.pads[0]
old = getattr(pad, "Size")
setattr(pad, "Size", "0.9mm 0.9mm")  # read back as "0.9 0.9"
print(f"changed pad Size: {old} -> {getattr(pad, 'Size')}")
setattr(pad, "Size", old)
check("pad Size restored", getattr(pad, "Size"), old)
print("restored pad Size")

# The design settings: a change and its restoration.
old = getattr(board.design, "rules.track_width")
setattr(board.design, "rules.track_width", "0.15mm")  # read back as "0.15"
print(f"changed design rules.track_width: {old} -> {getattr(board.design, 'rules.track_width')}")
setattr(board.design, "rules.track_width", old)
print("restored design rules.track_width")
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    let out = &r.output;
    for kind in ItemKind::ALL.iter().map(|k| k.name()).filter(|k| *k != "pad") {
        assert!(has_line(out, &format!("created {kind}")), "{kind} was not created: {out}");
        assert!(has_line(out, &format!("read {kind} UUID")), "{kind} was not read: {out}");
        assert!(has_line(out, &format!("deleted {kind}")), "{kind} was not deleted: {out}");
    }
    // A kind listed in NO_FIELDS_YET must still have only UUID; once it gains a field the test
    // fails here until the kind is removed from the list and its change is covered.
    for kind in NO_FIELDS_YET {
        assert!(has_line(out, &format!("props {kind} UUID")), "{kind} has a field now, update NO_FIELDS_YET: {out}");
    }
    // Every kind with fields is modified; a kind without fields has no change line.
    for kind in ItemKind::ALL.iter().map(|k| k.name()).filter(|k| *k != "pad") {
        let changed = out.lines().any(|l| l.starts_with(&format!("changed {kind} ")));
        assert_eq!(changed, !NO_FIELDS_YET.contains(&kind), "{kind} modification: {out}");
    }
    assert!(has_line(out, "changed track Width: 0.25 -> 0.3"), "{out}");
    assert!(has_line(out, "changed via Diameter: 0.6 -> 0.7"), "{out}");
    assert!(has_line(out, "changed footprint Reference:  -> R_NEW"), "{out}");
    assert!(has_line(out, "changed zone Name:  -> renamed"), "{out}");
    assert!(has_line(out, "changed graphic Width: 0.381 -> 0.2"), "{out}");
    assert!(has_line(out, "changed text Text:  -> hello"), "{out}");
    assert!(has_line(out, "changed pad Size: 2.4 2.4 -> 0.9 0.9"), "{out}");
    assert!(has_line(out, "restored pad Size"), "{out}");
    assert!(has_line(out, "changed design rules.track_width: 0.5 -> 0.15"), "{out}");
    assert!(has_line(out, "restored design rules.track_width"), "{out}");
    assert!(out.lines().any(|l| l.starts_with("pad add refused: ")), "{out}");

    // Each create, change and delete is one commit: 3 per kind with fields (create, change,
    // delete), 2 per kind without (create, delete), 2 for the pad change and its restoration and 2
    // for the design change and its restoration. A refused add commits nothing.
    let non_pad = ItemKind::ALL.iter().map(|k| k.name()).filter(|k| *k != "pad").count();
    let with_fields = non_pad - NO_FIELDS_YET.len();
    let (after_file, after_steps) = host.state();
    assert_eq!(after_steps - before_steps, 3 * with_fields + 2 * NO_FIELDS_YET.len() + 2 + 2, "every step must be one commit");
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
head = ticad.board.tracks[0:2]
print("slice", len(head), [t.uuid for t in head] == [t.uuid for t in list(ticad.board.tracks)[0:2]])
try:
    ticad.board.tracks["0"]
except TypeError as e:
    print("type error:", e)
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains(&format!("tracks {expected}\n")), "{}", r.output);
    assert!(r.output.contains("first "), "{}", r.output);
    assert!(r.output.contains("footprints "), "{}", r.output);
    assert!(has_line(&r.output, &format!("slice {} True", expected.min(2))), "{}", r.output);
    assert!(has_line(&r.output, "type error: track collection indices must be integers or slices, not str"), "{}", r.output);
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
