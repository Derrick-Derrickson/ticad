//! One command, one commit (UIG-065, REQ_UI_176): a command's operations form one history entry,
//! and a failed command leaves none.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Op;
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::command::{Params, Value as EValue};
use ticad_engine::{Engine, Reply};
use ticad_model::Point;

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_one_commit_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copy of the corpus board (and the files beside it) in a temp dir: commands may save, so the
/// corpus itself is never opened for editing.
fn board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("corpus/boards/pic_programmer")).find(|p| p.is_dir()).expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn engine_with(reg: Registry, tag: &str) -> (TempDir, Engine) {
    let (dir, board) = board_copy(tag);
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    e.open(&board).unwrap();
    (dir, e)
}

/// The board as the KiCad text a save writes: equal strings mean equal boards. The board is read
/// in memory: a save can refuse a board the engine cannot yet write, and a project file is
/// re-written in its own format.
fn state(e: &Engine) -> String {
    e.s().unwrap().to_kicad_string()
}

/// A generator for `lib.generate`: none ships yet.
struct StubGenerator;

impl ticad_lib::r#gen::Generator for StubGenerator {
    fn id(&self) -> &str {
        "stub"
    }
    fn params(&self) -> ticad_lib::r#gen::Schema {
        ticad_lib::r#gen::Schema::new()
    }
    fn generate(&self, _: &ticad_lib::r#gen::Params) -> Result<ticad_model::Footprint, String> {
        ticad_lib::r#gen::new_footprint("STUB")
    }
}

/// The command registry with the stub generator.
fn stub_registry() -> Registry {
    let r = ticad_edit::commands::registry();
    r.generators().register(Arc::new(StubGenerator)).unwrap();
    r
}

/// History and meta commands act on the history or re-invoke another command, so they are not operations of their own.
fn is_history_command(id: &str) -> bool {
    id.starts_with("edit.undo") || id.starts_with("edit.redo") || id == "edit.repeat" || id.starts_with("checkpoint.") || id.starts_with("history.")
}

/// Nanometres as the mm text a command reads.
fn mm(nm: i64) -> String {
    format!("{}mm", nm as f64 / 1e6)
}

/// A point as the `x,y` mm text a route command reads.
fn at_text(p: Point) -> String {
    format!("{},{}", p.x as f64 / 1e6, p.y as f64 / 1e6)
}

/// The first track of the corpus board: its end points, its layer, its net and the IDs of the
/// first three tracks.
struct FirstTrack {
    at: Point,
    end: Point,
    layer: String,
    net: String,
    uuids: Vec<String>,
}

fn first_track(e: &Engine) -> FirstTrack {
    let b = e.board().unwrap();
    let t = b.tracks.iter().next().unwrap();
    let uuids = b.tracks.iter().take(3).map(|t| t.uuid.clone()).collect();
    let (at, end) = t.endpoints();
    FirstTrack { at, end, layer: t.layer.to_string(), net: b.net_name(t.net).to_string(), uuids }
}

const CUSTOM_FP: &str = "(footprint \"FP\"\n\t(layer \"F.Cu\")\n\t(pad \"1\" smd rect (at -0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n\t(pad \"2\" smd rect (at 0.8 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n)\n";

const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP"))
    (comp (ref "R2") (value "1k") (footprint "Custom:FP")))
  (nets
    (net (code "1") (name "MID") (node (ref "R1") (pin "2")) (node (ref "R2") (pin "1")))))
"#;

/// An Eagle library of one package, for `lib.import` to read.
const EAGLE_LBR: &str = "<?xml version=\"1.0\"?>\n<eagle version=\"9.6.2\"><drawing><library><packages><package name=\"CHIP\"><smd name=\"1\" x=\"-0.8\" y=\"0\" dx=\"0.8\" dy=\"0.9\" layer=\"1\"/></package></packages></library></drawing></eagle>\n";

/// Writes the files the commands read (a netlist with its footprint library, a placement table, a
/// rules profile) into `dir`, the temp dir of the board copy.
fn write_inputs(dir: &Path) {
    let lib = dir.join("libB").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    std::fs::write(dir.join("wf.net"), NETLIST).unwrap();
    std::fs::write(dir.join("wf.csv"), "ref,x,y,rot\nU3,50,30,270\n").unwrap();
    std::fs::write(dir.join("wf.toml"), "name = \"wf\"\n[limits]\nmin_track = \"0.15mm\"\n").unwrap();
}

/// Runs whatever state a command needs before it is measured (its group, its zone, its inputs),
/// and returns its arguments. A command with no arguments here runs with none.
/// The names of the first nets of the board (net 0 is the unconnected net).
fn nets_of(e: &Engine) -> Vec<String> {
    let b = e.board().unwrap();
    (1..b.nets.len()).map(|i| b.net_name(ticad_model::NetId(i as u32)).to_string()).collect()
}

/// Two or more pads (reference, number) with a UUID on net `net`.
fn pads_on(e: &Engine, net: &str) -> Vec<(String, String)> {
    let b = e.board().unwrap();
    let id = b.net(net).unwrap();
    b.footprints.iter().flat_map(|f| f.pads.iter().filter(move |p| p.net == id && !p.uuid.is_empty()).map(move |p| (f.reference.clone(), p.number.clone()))).collect()
}

fn impedance_profile_params() -> Params {
    Params::new().text("name", "SE50").with("target", EValue::Num(50.0)).text("layers", "F.Cu").text("structure", "microstrip")
}

/// Writes, beside the board, the library item of footprint `reference` as `footprint.update`
/// finds it: that footprint's pad numbers in another arrangement.
fn write_library_footprint(e: &Engine, reference: &str) {
    let board = e.board_path().expect("the board has a file");
    let dir = board.parent().expect("board directory");
    let f = e.board().expect("a board is open").footprints.iter().find(|f| f.reference == reference).expect("footprint");
    let (lib, name) = f.lib_id.split_once(':').unwrap_or(("", &f.lib_id));
    let folder = if lib.is_empty() { dir.to_path_buf() } else { dir.join(format!("{lib}.pretty")) };
    std::fs::create_dir_all(&folder).unwrap();
    let pads: String = f
        .pads
        .iter()
        .enumerate()
        .map(|(i, p)| format!("  (pad \"{}\" smd rect (at {} 0) (size 1.3 1.1) (layers \"F.Cu\" \"F.Mask\"))\n", p.number, 2 * i))
        .collect();
    let source = format!("(footprint \"{name}\" (version 20241229) (generator \"pcbnew\")\n  (layer \"F.Cu\")\n  (attr smd)\n{pads})\n");
    std::fs::write(folder.join(format!("{name}.kicad_mod")), &source).unwrap();
    // The other item `footprint.change` gives that footprint.
    let other = dir.join("sweep_change.pretty");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("Changed.kicad_mod"), source).unwrap();
}

fn prepare(id: &str, e: &mut Engine, dir: &Path) -> Params {
    let t = first_track(e);
    write_inputs(dir);
    let group = |e: &mut Engine| {
        let r = e.invoke("group.create", Params::new().text("name", "pair").text("items", &t.uuids[..2].join(" ")));
        assert!(!r.is_error, "setup group.create: {}", r.text);
    };
    match id {
        "place.move" => Params::new().text("reference", "U3").text("x", "140").text("y", "60"),
        "footprint.update" => {
            write_library_footprint(e, "U3");
            Params::new().text("scope", "reference").text("match", "U3")
        }
        "footprint.change" => {
            write_library_footprint(e, "U3");
            Params::new().text("reference", "U3").text("footprint", "sweep_change:Changed")
        }
        "padstack.new" | "padstack.save" => Params::new().text("name", "V04").with("size", EValue::Length(450_000)).with("drill", EValue::Length(200_000)).text("kind", "via"),
        // Deleted for good, so that nothing reaches the user's trash.
        "padstack.delete" | "padstack.apply" => {
            let r = e.invoke("padstack.new", Params::new().text("name", "P1").with("size", EValue::Length(1_300_000)));
            assert!(!r.is_error, "setup padstack.new: {}", r.text);
            let p = Params::new().text("name", "P1");
            if id == "padstack.delete" { p.with("permanent", EValue::Bool(true)) } else { p.text("items", "U3.1") }
        }
        // Something to update: a pad given a definition that has changed since.
        "padstack.update" => {
            let size = |mm| Params::new().text("name", "P1").with("size", EValue::Length(mm));
            for (step, p) in [("padstack.new", size(1_300_000)), ("padstack.apply", Params::new().text("name", "P1").text("items", "U3.1")), ("padstack.save", size(1_500_000))] {
                let r = e.invoke(step, p);
                assert!(!r.is_error, "setup {step}: {}", r.text);
            }
            Params::new()
        }
        "git.stage" | "git.unstage" | "git.commit" => {
            let r = e.invoke("git.init", Params::new());
            assert!(!r.is_error, "setup git.init: {}", r.text);
            if id != "git.stage" {
                let r = e.invoke("git.stage", Params::new().text("path", "."));
                assert!(!r.is_error, "setup git.stage: {}", r.text);
            }
            let config = dir.join(".git/config");
            let mut text = std::fs::read_to_string(&config).unwrap();
            text.push_str("[user]\n\tname = Test Author\n\temail = author@example.invalid\n");
            std::fs::write(config, text).unwrap();
            if id == "git.commit" { Params::new().text("message", "first") } else { Params::new().text("path", ".") }
        }
        "job.new" => Params::new().text("job", "release"),
        "project.archive" => Params::new().text("file", "project.zip"),
        "job.import" => {
            std::fs::create_dir_all(dir.join("other")).unwrap();
            std::fs::write(dir.join("other/release.ticad_job"), "version = 1\n\n[[step]]\ngenerator = \"excellon\"\n").unwrap();
            Params::new().text("file", "other/release.ticad_job")
        }
        "job.add_step" | "job.remove_step" | "job.move_step" | "job.set" | "job.run" => {
            let r = e.invoke("job.new", Params::new().text("job", "release"));
            assert!(!r.is_error, "setup job.new: {}", r.text);
            let gerber = Params::new().text("job", "release").text("generator", "gerber");
            if id == "job.add_step" {
                return gerber;
            }
            let r = e.invoke("job.add_step", gerber);
            assert!(!r.is_error, "setup job.add_step: {}", r.text);
            let step = Params::new().text("job", "release").with("step", EValue::Int(1));
            match id {
                "job.move_step" => step.with("to", EValue::Int(1)),
                "job.set" => step.text("key", "name").text("value", "copper"),
                "job.run" => Params::new().text("job", "release"),
                _ => step,
            }
        }
        "lib.table_add" => Params::new().text("nickname", "Mine").text("path", "${KIPRJMOD}/mine.pretty"),
        "lib.table_edit" | "lib.table_remove" => {
            let r = e.invoke("lib.table_add", Params::new().text("nickname", "Mine").text("path", "${KIPRJMOD}/mine.pretty"));
            assert!(!r.is_error, "setup lib.table_add: {}", r.text);
            let p = Params::new().text("nickname", "Mine");
            if id == "lib.table_edit" { p.text("description", "my parts") } else { p }
        }
        "panel.new" => Params::new().text("file", "one.ticad_panel"),
        "panel.array" | "panel.add_instance" => {
            let r = e.invoke("panel.new", Params::new().text("file", "one.ticad_panel"));
            assert!(!r.is_error, "setup panel.new: {}", r.text);
            let board = e.board_path().unwrap().file_name().unwrap().to_str().unwrap().to_owned();
            let p = Params::new().text("file", "one.ticad_panel").text("board", &board);
            if id == "panel.array" { p.with("rows", EValue::Int(1)).with("columns", EValue::Int(2)) } else { p }
        }
        "lib.pin" => {
            let r = e.invoke("lib.table_add", Params::new().text("nickname", "Mine").text("path", "${KIPRJMOD}/mine.pretty"));
            assert!(!r.is_error, "setup lib.table_add: {}", r.text);
            Params::new().text("library", "Mine")
        }
        "lib.unpin" => Params::new().text("library", "Mine"),
        "block.save" => Params::new().text("target", "Mine:Blk").text("items", "U3"),
        "lib.create" => Params::new().text("path", "${KIPRJMOD}/Mine.pretty"),
        "lib.import" => {
            std::fs::write(dir.join("vendor.lbr"), EAGLE_LBR).unwrap();
            Params::new().text("source", "vendor.lbr").text("to", "${KIPRJMOD}/Vendor.pretty")
        }
        id if id.starts_with("lib.") && id != "lib.search" => {
            // A library with one footprint and a second, empty one; deletes are permanent so that
            // nothing reaches the user's trash.
            for (cmd, p) in [
                ("lib.create", Params::new().text("path", "${KIPRJMOD}/Mine.pretty")),
                ("lib.create", Params::new().text("path", "${KIPRJMOD}/Other.pretty")),
                ("lib.footprint_create", Params::new().text("footprint", "Mine:NewPart")),
            ] {
                let r = e.invoke(cmd, p);
                assert!(!r.is_error, "setup {cmd}: {}", r.text);
            }
            let lib = Params::new().text("library", "Mine");
            let fp = Params::new().text("footprint", "Mine:NewPart");
            let permanent = |p: Params| p.with("permanent", EValue::Bool(true));
            match id {
                "lib.rename" => lib.text("name", "Ours"),
                "lib.copy" | "lib.move" | "lib.save_as" => lib.text("path", "${KIPRJMOD}/Moved.pretty"),
                "lib.delete" => permanent(lib),
                "lib.footprint_create" => Params::new().text("footprint", "Mine:Second"),
                "lib.footprint_rename" => fp.text("name", "Renamed"),
                "lib.footprint_save_as" | "lib.footprint_move" => fp.text("to", "Other"),
                "lib.footprint_delete" | "lib.footprint_cut" => permanent(fp),
                "lib.footprint_paste" => lib.text("text", "(footprint Pasted (layer F.Cu))"),
                "lib.from_board" => Params::new().text("target", "Mine"),
                "lib.generate" => Params::new().text("id", "stub").text("to", "Mine"),
                // A named library: `all` would take in the user's global table.
                "lib.upgrade" => lib,
                "lib.import_package" => Params::new().text("file", concat!(env!("CARGO_MANIFEST_DIR"), "/../ticad-lib/tests/data/package.zip")).text("to", "Mine"),
                other => panic!("no arguments for {other}"),
            }
        }
        "place.find" => Params::new().text("reference", "U3").text("x", "140").text("y", "60"),
        "place.pick" => {
            let r = e.invoke(
                "object.add",
                Params::new()
                    .text("kind", "footprint")
                    .text("props", "Reference=UP1 Position=500mm 500mm"),
            );
            assert!(!r.is_error, "setup place.pick: {}", r.text);
            Params::new().text("reference", "UP1").text("x", "140").text("y", "60")
        }
        "check.enable" => Params::new().text("name", "copper_clearance").text("scope", "online").text("state", "off"),
        "sim.set_port" | "sim.set_source" | "sim.set_sink" => {
            let pads = pads_on(e, &t.net);
            let p = Params::new().text("name", "wf_sim").text("pad", &format!("{}.{}", pads[0].0, pads[0].1));
            match id {
                "sim.set_source" => p.with("voltage", ticad_engine::command::Value::Num(5.0)),
                "sim.set_sink" => p.with("current", ticad_engine::command::Value::Num(0.1)),
                _ => p,
            }
        }
        "sim.set_model" => Params::new().text("ref", &pads_on(e, &t.net)[0].0).text("file", "models/fake.ibs"),
        "sim.set_power" => Params::new().text("ref", &pads_on(e, &t.net)[0].0).with("watts", ticad_engine::command::Value::Num(0.5)),
        "sim.set_current" => Params::new().text("net", &nets_of(e)[0]).with("amps", ticad_engine::command::Value::Num(1.5)),
        "check.severity" => Params::new().text("name", "track_width").text("severity", "warning"),
        "check.waive" => {
            let nets = nets_of(e);
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={}", nets[0])));
            assert!(!r1.is_error, "setup check.waive track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={}", nets[1])));
            assert!(!r2.is_error, "setup check.waive track 2: {}", r2.text);
            Params::new().text("violation", "0").text("comment", "accepted")
        }
        "check.waive_rule" => {
            let nets = nets_of(e);
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={}", nets[0])));
            assert!(!r1.is_error, "setup check.waive_rule track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={}", nets[1])));
            assert!(!r2.is_error, "setup check.waive_rule track 2: {}", r2.text);
            Params::new().text("rule", "clearance").text("comment", "accepted")
        }
        "check.clear_markers" => {
            let nets = nets_of(e);
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={}", nets[0])));
            assert!(!r1.is_error, "setup check.clear_markers track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={}", nets[1])));
            assert!(!r2.is_error, "setup check.clear_markers track 2: {}", r2.text);
            let r3 = e.invoke("check.waive", Params::new().text("violation", "0").text("comment", "accepted"));
            assert!(!r3.is_error, "setup check.clear_markers waive: {}", r3.text);
            Params::new().text("waivers", "remove_waivers")
        }
        "check.unwaive" => {
            let nets = nets_of(e);
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={}", nets[0])));
            assert!(!r1.is_error, "setup check.unwaive track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10.30mm End=15mm 10.30mm Width=0.25mm Layer=F.Cu Net={}", nets[1])));
            assert!(!r2.is_error, "setup check.unwaive track 2: {}", r2.text);
            let r3 = e.invoke("check.waive", Params::new().text("violation", "0").text("comment", "accepted"));
            assert!(!r3.is_error, "setup check.unwaive waive: {}", r3.text);
            Params::new().text("violation", "0")
        }
        "file.revert" => {
            let r = e.invoke("place.move", Params::new().text("reference", "U3").text("x", "140").text("y", "60"));
            assert!(!r.is_error, "setup file.revert: {}", r.text);
            Params::new()
        }
        "file.history_restore" => {
            let r = e.invoke("board.save", Params::new());
            assert!(!r.is_error, "setup file.history_restore save: {}", r.text);
            let r = e.invoke("place.move", Params::new().text("reference", "U3").text("x", "140").text("y", "60"));
            assert!(!r.is_error, "setup file.history_restore move: {}", r.text);
            Params::new().text("id", "latest")
        }
        "place.flip" => Params::new().text("ref", "U3"),
        "place.alternate" => Params::new().text("ref", "R1").text("of", "U3"),
        "place.table" => Params::new().text("path", dir.join("wf.csv").to_str().unwrap()),
        "script.run" => {
            // Two operations of one script: still one history entry.
            let file = dir.join("edits.py");
            std::fs::write(&file, "import ticad\nticad.invoke(\"silk.refs_auto\", hide=True)\nticad.invoke(\"silk.refs_auto\", hide=False)\n").unwrap();
            Params::new().text("FILE", file.to_str().unwrap())
        }
        "import.idf" => {
            // Export, then move a part, so that the import moves the part back.
            let file = dir.join("wf.emn");
            e.export_idf(&file, "mm").unwrap();
            let reference = e.board().unwrap().footprints.iter().next().unwrap().reference.clone();
            let r = e.invoke("place.move", Params::new().text("reference", &reference).text("x", "12.5").text("y", "30"));
            assert!(!r.is_error, "setup place.move: {}", r.text);
            Params::new().text("file", file.to_str().unwrap())
        }
        "silk.ref" => Params::new().text("ref", "U3").text("x", "5").text("y", "5"),
        "object.add" => Params::new().text("kind", "track").text("props", "Width=0.3mm Layer=B.Cu"),
        "object.set" => Params::new().text("target", &t.uuids[0]).text("props", "Width=0.4mm"),
        "object.remove" => Params::new().text("target", &t.uuids[0]),
        "edit.delete_at" => Params::new().text("x", &mm(t.at.x)).text("y", &mm(t.at.y)).text("layer", &t.layer),
        "edit.rip_net" => Params::new().text("net", &t.net),
        "group.create" => Params::new().text("name", "pair").text("items", &t.uuids[..2].join(" ")),
        "group.add" => {
            group(e);
            Params::new().text("group", "pair").text("items", &t.uuids[2])
        }
        "group.remove" => {
            group(e);
            Params::new().text("group", "pair").text("items", &t.uuids[1])
        }
        "group.dissolve" | "group.enter" => {
            group(e);
            Params::new().text("group", "pair")
        }
        "group.leave" => {
            group(e);
            let r = e.invoke("group.enter", Params::new().text("group", "pair"));
            assert!(!r.is_error, "setup group.enter: {}", r.text);
            Params::new()
        }
        "group.move" => {
            group(e);
            Params::new().text("target", "pair").text("dx", "1").text("dy", "2")
        }
        "netclass.set" => Params::new().text("name", "Wide").text("settings", "clearance=0.2 width=0.3"),
        "netlist.import" | "netlist.plan" => Params::new().text("path", dir.join("wf.net").to_str().unwrap()).text("libs", dir.join("libB").to_str().unwrap()),
        "netlist.apply" => {
            let r = e.invoke("netlist.plan", Params::new().text("path", dir.join("wf.net").to_str().unwrap()).text("libs", dir.join("libB").to_str().unwrap()));
            assert!(!r.is_error, "setup netlist.plan: {}", r.text);
            Params::new()
        }
        "swap.pins" | "swap.gates" | "swap.optimise" => {
            let fp = e.board().unwrap().footprints.iter().find(|f| {
                let mut seen = std::collections::BTreeSet::new();
                f.pads.iter().filter(|p| !p.number.is_empty() && seen.insert(p.number.clone())).count() >= 2
            }).expect("footprint with >=2 pads").clone();
            let mut nums = Vec::new();
            for p in &fp.pads {
                if !p.number.is_empty() && !nums.contains(&p.number) {
                    nums.push(p.number.clone());
                    if nums.len() == 2 {
                        break;
                    }
                }
            }
            let swap_net = dir.join("swap.net");
            let mut net_extra = String::new();
            if id == "swap.optimise" {
                let p1 = fp.pads.iter().find(|p| p.number == nums[0]).unwrap().pos;
                let p2 = fp.pads.iter().find(|p| p.number == nums[1]).unwrap().pos;
                if let Some(other) = e.board().unwrap().footprints.iter().find(|f| f.reference != fp.reference && !f.pads.is_empty()) {
                    let opad = &other.pads[0];
                    let far_p = if p1.dist(opad.pos) >= p2.dist(opad.pos) { &nums[0] } else { &nums[1] };
                    net_extra = format!(
                        " (net (code \"1\") (name \"ONE_COMMIT_OPT\") (node (ref \"{}\") (pin \"{}\")) (node (ref \"{}\") (pin \"{}\")))",
                        fp.reference, far_p, other.reference, opad.number
                    );
                }
            }
            std::fs::write(&swap_net, format!(
                "(export (version \"E\")\n  (components\n    (comp (ref \"{}\")\n      (swap_groups (pins \"{}\" \"{}\") (gate \"A\" \"{}\") (gate \"B\" \"{}\"))))\n  (nets{}))\n",
                fp.reference, nums[0], nums[1], nums[0], nums[1], net_extra
            )).unwrap();
            let r = e.invoke("netlist.import", Params::new().text("path", swap_net.to_str().unwrap()));
            assert!(!r.is_error, "setup netlist.import: {}", r.text);
            if id == "swap.pins" {
                Params::new()
                    .text("pad_a", &format!("{}.{}", fp.reference, nums[0]))
                    .text("pad_b", &format!("{}.{}", fp.reference, nums[1]))
            } else if id == "swap.gates" {
                Params::new()
                    .text("reference", &fp.reference)
                    .text("gate_a", "A")
                    .text("gate_b", "B")
            } else {
                Params::new().text("scope", "all")
            }
        }
        "rules.load_profile" => Params::new().text("file", dir.join("wf.toml").to_str().unwrap()),
        "rules.export" => Params::new().text("file", dir.join("all.kicad_dru").to_str().unwrap()),
        "rules.import" => {
            std::fs::write(dir.join("in.kicad_dru"), "(version 1)\n\n(rule \"wf_imported\"\n\t(constraint clearance (min 0.2mm) )\n\t(condition \"A.NetClass == 'Default'\" )\n)\n").unwrap();
            Params::new().text("file", dir.join("in.kicad_dru").to_str().unwrap())
        }
        "rule.add" => Params::new().text("name", "wf_clear").text("kind", "clearance").text("values", "min=0.2"),
        "rule.remove" | "rule.enable" => {
            let r = e.invoke("rule.add", Params::new().text("name", "wf_clear").text("kind", "clearance").text("values", "min=0.2"));
            assert!(!r.is_error, "setup rule.add: {}", r.text);
            if id == "rule.remove" {
                Params::new().text("name", "wf_clear")
            } else {
                Params::new().text("name", "wf_clear").text("state", "off")
            }
        }
        "netclass.assign" => Params::new().text("pattern", &t.net).text("class", "Wide"),
        "ruleset.define" => Params::new().text("name", "wf_set").text("values", "clearance=0.2"),
        "ruleset.assign" => {
            let r = e.invoke("ruleset.define", Params::new().text("name", "wf_set").text("values", "clearance=0.2"));
            assert!(!r.is_error, "setup ruleset.define: {}", r.text);
            Params::new().text("set", "wf_set").text("target", &format!("net:{}", t.net))
        }
        "diffpair.define" => {
            let nets = nets_of(e);
            Params::new().text("name", "wf_pair").text("positive", &nets[0]).text("negative", &nets[1])
        }
        "netgroup.define" => {
            let nets = nets_of(e);
            Params::new().text("name", "wf_group").text("members", &format!("{},{}", nets[0], nets[1]))
        }
        "clearance.set_pair" => Params::new().text("a", "via").text("b", "track").text("mm", "0.3"),
        "clearance.clear_pair" => {
            let r = e.invoke("clearance.set_pair", Params::new().text("a", "via").text("b", "track").text("mm", "0.3"));
            assert!(!r.is_error, "setup clearance.set_pair: {}", r.text);
            Params::new().text("a", "via").text("b", "track")
        }
        "matched.set" | "matched.delete" => {
            let nets = nets_of(e);
            let r = e.invoke("netgroup.define", Params::new().text("name", "wf_mgroup").text("members", &format!("{},{}", nets[0], nets[1])));
            assert!(!r.is_error, "setup netgroup.define: {}", r.text);
            if id == "matched.delete" {
                let r = e.invoke("matched.set", Params::new().text("group", "wf_mgroup").text("measure", "length").text("reference", "longest").text("tolerance", "0.5"));
                assert!(!r.is_error, "setup matched.set: {}", r.text);
                Params::new().text("group", "wf_mgroup")
            } else {
                Params::new().text("group", "wf_mgroup").text("measure", "length").text("reference", "longest").text("tolerance", "0.5")
            }
        }
        "pinpair.define" => {
            let pads = pads_on(e, &t.net);
            assert!(pads.len() >= 2, "the first track's net has two pads");
            let from = format!("{}.{}", pads[0].0, pads[0].1);
            let to = format!("{}.{}", pads[1].0, pads[1].1);
            Params::new().text("name", "wf_pin").text("net", &t.net).text("from", &from).text("to", &to)
        }
        "zone.add" => Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110"),
        "zone.keepout" => Params::new().text("layers", "F.Cu").text("settings", "tracks=no"),
        "area.add" => Params::new().text("kind", "keepout").text("layers", "F.Cu").text("settings", "tracks=no"),
        "reuse.append" => {
            let module = dir.join("module.kicad_pcb");
            std::fs::write(&module, "(kicad_pcb (version 20260206) (layers (0 \"F.Cu\" signal)) (segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net \"MODULE\") (uuid \"00000000-0000-4000-8000-000000000001\")))").expect("write module board");
            Params::new().text("file", &module.display().to_string()).text("at", "200,200")
        }
        "reuse.copy_pattern" => {
            for (reference, at) in [("RP_A1", "10,10"), ("RP_A2", "15,10"), ("RP_B1", "30,30"), ("RP_B2", "50,40")] {
                let r = e.invoke("object.add", Params::new().text("kind", "footprint").text("props", &format!("Reference={reference}")));
                assert!(!r.is_error, "setup object.add: {}", r.text);
                let r = e.invoke("edit.move", Params::new().text("target", at).text("items", reference));
                assert!(!r.is_error, "setup edit.move: {}", r.text);
            }
            Params::new().text("source", "RP_A1,RP_A2").text("target", "RP_B1,RP_B2").text("anchor", "RP_A1").text("map", "RP_A1:RP_B1,RP_A2:RP_B2")
        }
        "reuse.replicate_placement" => {
            for (reference, at) in [("RP_A1", "10,10"), ("RP_A2", "15,10"), ("RP_B1", "30,30"), ("RP_B2", "50,40")] {
                let r = e.invoke("object.add", Params::new().text("kind", "footprint").text("props", &format!("Reference={reference}")));
                assert!(!r.is_error, "setup object.add: {}", r.text);
                let r = e.invoke("edit.move", Params::new().text("target", at).text("items", reference));
                assert!(!r.is_error, "setup edit.move: {}", r.text);
            }
            let r = e.invoke("select.set", Params::new().text("items", "RP_A1 RP_A2"));
            assert!(!r.is_error, "setup select.set: {}", r.text);
            Params::new().text("source", "selection").text("anchor", "RP_A1").text("targets", "RP_B1,RP_B2").text("map", "RP_A1:RP_B1,RP_A2:RP_B2")
        }
        "reuse.replicate_routing" => {
            let twins = ticad_testkit::channel_twins(e.board().unwrap()).expect("two alike footprints");
            let r = e.invoke("object.add", Params::new().text("kind", "track").text("props", &twins.track));
            assert!(!r.is_error, "setup object.add: {}", r.text);
            let r = e.invoke("select.set", Params::new().text("items", &twins.source));
            assert!(!r.is_error, "setup select.set: {}", r.text);
            Params::new().text("source", "selection").text("anchor", &twins.source).text("targets", &twins.target)
        }
        "room.move" => {
            let r = e.invoke("area.add", Params::new().text("kind", "room").text("layers", "F.Cu").text("settings", "2,2 8,8 name=RF class=Analog"));
            assert!(!r.is_error, "setup area.add room: {}", r.text);
            Params::new().text("room", "RF").text("offset", "5,10")
        }
        "variant.add" => Params::new().text("name", "Production"),
        "variant.remove" | "variant.select" => {
            let r = e.invoke("variant.add", Params::new().text("name", "Production"));
            assert!(!r.is_error, "setup variant.add: {}", r.text);
            Params::new().text("name", "Production")
        }
        "variant.set" => {
            let r = e.invoke("variant.add", Params::new().text("name", "Production"));
            assert!(!r.is_error, "setup variant.add: {}", r.text);
            let r = e.invoke("variant.select", Params::new().text("name", "Production"));
            assert!(!r.is_error, "setup variant.select: {}", r.text);
            Params::new().text("component", "U3").text("setting", "fitted=no")
        }
        "zone.set" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110"));
            assert!(!r.is_error, "setup zone.add: {}", r.text);
            Params::new().text("select", &t.net).text("settings", "clearance=0.4")
        }
        "zone.cutout" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 135,100 135,115 120,115").text("settings", "name=zc1"));
            assert!(!r.is_error, "setup zone.add: {}", r.text);
            Params::new().text("zone", "zc1").text("layer", "F.Cu").text("polygon", "124,104 130,104 130,110 124,110")
        }
        "zone.duplicate" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110").text("settings", "name=zd1"));
            assert!(!r.is_error, "setup zone.add: {}", r.text);
            Params::new().text("layers", "B.Cu").text("zone", "zd1")
        }
        "zone.merge" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110 120,110").text("settings", "name=zm1"));
            assert!(!r.is_error, "setup zone.add zm1: {}", r.text);
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "125,105 135,105 135,115 125,115").text("settings", "name=zm2"));
            assert!(!r.is_error, "setup zone.add zm2: {}", r.text);
            Params::new().text("items", "zm1 zm2")
        }
        "zone.set_priority" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110").text("settings", "name=zp1"));
            assert!(!r.is_error, "setup zone.add zp1: {}", r.text);
            Params::new().text("zone", "zp1").with("priority", EValue::Int(3))
        }
        "zone.reorder" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110").text("settings", "name=zr1 priority=1"));
            assert!(!r.is_error, "setup zone.add zr1: {}", r.text);
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "125,105 135,105 135,115").text("settings", "name=zr2 priority=0"));
            assert!(!r.is_error, "setup zone.add zr2: {}", r.text);
            Params::new().text("zone", "zr2").text("direction", "up")
        }
        "zone.fill" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110").text("settings", "name=zf1"));
            assert!(!r.is_error, "setup zone.add zf1: {}", r.text);
            let r = e.invoke("zone.unfill", Params::new().text("items", "zf1"));
            assert!(!r.is_error, "setup zone.unfill zf1: {}", r.text);
            Params::new().text("items", "zf1")
        }
        "zone.unfill" => {
            let r = e.invoke("zone.add", Params::new().text("net", &t.net).text("layers", "F.Cu").text("points", "120,100 130,100 130,110").text("settings", "name=zu1"));
            assert!(!r.is_error, "setup zone.add zu1: {}", r.text);
            Params::new().text("items", "zu1")
        }
        "route.begin" => Params::new().text("from", &at_text(t.at)).text("layer", &t.layer).text("net", &t.net),
        "route.pair" => {
            let r = e.invoke("diffpair.define", Params::new().text("name", "P").text("positive", "Net-(R15-Pad1)").text("negative", "Net-(R16-Pad1)"));
            assert!(!r.is_error, "setup diffpair.define: {}", r.text);
            Params::new().text("from", "R15.1")
        }
        "stack.insert_layer" => core_layer_params(),
        "stack.move_layer" | "stack.remove_layer" | "stack.set_material" => {
            let r = e.invoke("stack.insert_layer", core_layer_params());
            assert!(!r.is_error, "setup stack.insert_layer: {}", r.text);
            match id {
                "stack.move_layer" => Params::new().text("name", "Core 1").with("to", EValue::Int(0)),
                "stack.remove_layer" => Params::new().text("name", "Core 1"),
                _ => Params::new().text("name", "Core 1").text("material", "Generic FR-4").text("library", &generic_library()),
            }
        }
        "stack.impedance_add" => impedance_profile_params(),
        "stack.impedance_edit" | "stack.impedance_remove" | "stack.impedance_solve" => {
            let r = e.invoke("stack.impedance_add", impedance_profile_params());
            assert!(!r.is_error, "setup stack.impedance_add: {}", r.text);
            let p = Params::new().text("name", "SE50");
            if id == "stack.impedance_edit" { p.with("target", EValue::Num(55.0)) } else { p }
        }
        "stack.add_span" => Params::new().text("name", "thru").text("kind", "through").text("from", "F.Cu").text("to", "B.Cu"),
        "stack.set_copper_count" => Params::new().with("count", EValue::Int(4)),
        "stack.set_layer_type" => Params::new().text("layer", "F.Cu").text("kind", "plane"),
        "stack.fit_thickness" => Params::new().with("target", EValue::Length(2_000_000)),
        "stack.load_template" => {
            let tpl = dir.join("stack_template.toml");
            let r = e.invoke("stack.save_template", Params::new().text("file", tpl.to_str().unwrap()));
            assert!(!r.is_error, "setup stack.save_template: {}", r.text);
            let r = e.invoke("stack.fit_thickness", Params::new().with("target", EValue::Length(2_000_000)));
            assert!(!r.is_error, "setup stack.fit_thickness: {}", r.text);
            Params::new().text("file", tpl.to_str().unwrap())
        }
        "layer.pair" => {
            for (name, function) in [("PairTop", "front note"), ("PairBottom", "back note")] {
                let r = e.invoke("layer.add_user", Params::new().text("name", name).text("function", function));
                assert!(!r.is_error, "setup layer.add_user: {}", r.text);
            }
            Params::new().text("a", "PairTop").text("b", "PairBottom")
        }
        // A run whose routes wait on a branch, for keep or discard to settle.
        "route.auto_keep" | "route.auto_discard" => {
            let r = e.invoke("route.unroute", Params::new().text("scope", "board"));
            assert!(!r.is_error, "setup route.unroute: {}", r.text);
            let r = e.invoke("route.auto", Params::new().text("scope", "all").text("seconds", "5").text("hold", "true"));
            assert!(!r.is_error && r.text.contains("route.auto_keep"), "setup route.auto: {}", r.text);
            Params::new()
        }
        "route.layer_pair" => Params::new().text("name", "sig").text("a", "F.Cu").text("b", "B.Cu"),
        "route.use_pair" => {
            let r = e.invoke("route.layer_pair", Params::new().text("name", "sig").text("a", "F.Cu").text("b", "B.Cu"));
            assert!(!r.is_error, "setup route.layer_pair: {}", r.text);
            Params::new().text("name", "sig")
        }
        "origin.set" => Params::new().text("origin", "grid").with("x", EValue::Length(1_000_000)).with("y", EValue::Length(2_000_000)),
        "layer.rename" => Params::new().text("layer", "F.Cu").text("name", "Top"),
        "layer.move_content" => Params::new().text("from", "F.Cu").text("to", "B.Cu"),
        "layer.swap_content" => Params::new().text("a", "F.Cu").text("b", "B.Cu"),
        "layer.add_user" => Params::new().text("name", "Courtyard").text("function", "courtyard"),
        "region.add" => Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"),
        "region.bend_line" => {
            let r = e.invoke("region.add", Params::new().text("name", "tail").text("kind", "flex").text("rect", "10,10,40,30"));
            assert!(!r.is_error, "setup region.add: {}", r.text);
            Params::new().text("region", "tail").text("line", "20,10,20,30").with("angle", EValue::Angle(90.0)).with("radius", EValue::Length(1_000_000)).with("sequence", EValue::Int(1))
        }
        "edit.lock" => Params::new().text("items", "U3"),
        "edit.unlock" => {
            let r = e.invoke("edit.lock", Params::new().text("items", "U3"));
            assert!(!r.is_error, "setup edit.lock: {}", r.text);
            Params::new().text("items", "U3")
        }
        "mech.release" => {
            let r = e.invoke("object.set", Params::new().text("target", "U3").text("props", "Mechanical_Owner=true"));
            assert!(!r.is_error, "setup object.set: {}", r.text);
            Params::new().text("items", "U3")
        }
        "edit.copy" | "edit.copy_data" | "edit.duplicate" => Params::new().text("items", "U3"),
        "array.polar" => Params::new()
            .text("centre", "0,0")
            .with("step", EValue::Angle(90.0))
            .with("count", EValue::Int(4))
            .text("items", "U3"),
        "array.rect" => Params::new()
            .with("rows", EValue::Int(2))
            .with("cols", EValue::Int(2))
            .with("dx", EValue::Length(5_000_000))
            .with("dy", EValue::Length(5_000_000))
            .text("items", "U3"),
        "via.place" => Params::new().text("at", "120,100"),
        "body.add_extrusion" => Params::new().text("ref", "U3").text("points", "0,0 1,0 0,1").with("height", EValue::Length(1_000_000)),
        "body.add_cylinder" => Params::new().text("ref", "U3").with("radius", EValue::Length(1_000_000)).with("height", EValue::Length(2_000_000)),
        "body.add_sphere" => Params::new().text("ref", "U3").with("radius", EValue::Length(1_000_000)),
        "place.wire_bond" => {
            let b = e.board().unwrap();
            let mut same_net_pads: Option<(String, String)> = None;
            'outer: for (fi, fp) in b.footprints.iter().enumerate() {
                for p1 in &fp.pads {
                    if p1.uuid.is_empty() || p1.net.is_none() {
                        continue;
                    }
                    for fp2 in b.footprints.iter().skip(fi + 1) {
                        if let Some(p2) = fp2.pads.iter().find(|p| !p.uuid.is_empty() && p.net == p1.net) {
                            same_net_pads = Some((p1.uuid.clone(), p2.uuid.clone()));
                            break 'outer;
                        }
                    }
                }
            }
            let (dp, fp) = same_net_pads.unwrap_or_default();
            Params::new().text("die_pad", &dp).text("finger_pad", &fp)
        }
        "edit.wire_bond" => {
            let b = e.board().unwrap();
            let mut same_net_pads: Option<(String, String)> = None;
            'outer2: for (fi, fp) in b.footprints.iter().enumerate() {
                for p1 in &fp.pads {
                    if p1.uuid.is_empty() || p1.net.is_none() {
                        continue;
                    }
                    for fp2 in b.footprints.iter().skip(fi + 1) {
                        if let Some(p2) = fp2.pads.iter().find(|p| !p.uuid.is_empty() && p.net == p1.net) {
                            same_net_pads = Some((p1.uuid.clone(), p2.uuid.clone()));
                            break 'outer2;
                        }
                    }
                }
            }
            let (dp, fp) = same_net_pads.unwrap_or_default();
            let _ = e.invoke("place.wire_bond", Params::new().text("die_pad", &dp).text("finger_pad", &fp));
            let wb_uuid = e.board().unwrap().wire_bonds.iter().last().map(|w| w.uuid.clone()).unwrap_or_default();
            Params::new().text("uuid", &wb_uuid).text("diameter", "0.03mm")
        }
        "place.wire_bonds_auto" => {
            let die_ref = e.board().unwrap().footprints.iter().find(|f| f.pads.iter().any(|p| !p.net.is_none())).map(|f| f.reference.clone()).unwrap_or_default();
            Params::new().text("die_ref", &die_ref)
        }
        "via.array" => Params::new()
            .text("kind", "rect")
            .with("rows", EValue::Int(2))
            .with("cols", EValue::Int(2))
            .with("dx", EValue::Length(2_000_000))
            .with("dy", EValue::Length(2_000_000))
            .text("at", "120,100")
            .text("net", &t.net),
        "edit.paste" => Params::new().text(
            "text",
            "(kicad_pcb (version 20260206) (layers (0 \"F.Cu\" signal)) (segment (start 0 0) (end 10 0) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"00000000-0000-4000-8000-000000000001\")))",
        ),
        "edit.move" => Params::new().text("target", "+5,+0").text("items", "U3"),
        "edit.move_each" => Params::new()
            .text("targets", "+5,+0 +0,+5")
            .with("relative", EValue::Bool(true))
            .text("items", "U1 U3"),
        "edit.rotate" => Params::new().text("direction", "cw").text("items", "U3"),
        "edit.rotate_by" => Params::new().with("angle", EValue::Angle(90.0)).text("items", "U3"),
        "edit.flip" => Params::new().text("axis", "x").text("items", "U3"),
        "edit.set" => Params::new().text("name", "Value").text("value", "NEW_VAL").text("items", "U3"),
        "edit.global" => Params::new().text("kind", "tracks").text("scope", "layer=F.Cu").text("name", "Width").text("value", "0.3mm"),
        "align.left" | "align.right" | "align.top" | "align.bottom" | "align.centre_x"
        | "align.centre_y" => Params::new().text("items", "U1 U3"),
        "align.to_grid" => {
            let r = e.invoke("edit.move", Params::new().text("target", "+0.3,+0.3").text("items", "U3"));
            assert!(!r.is_error, "setup edit.move: {}", r.text);
            Params::new().text("items", "U3")
        }
        "distribute.horizontal" | "distribute.vertical" => {
            Params::new().text("mode", "centres").text("items", "U1 R3 C9")
        }
        "component.swap" => Params::new().text("items", "U1 U3"),
        "place.arrange" => Params::new().text("target", "outside").text("items", "U1 U3"),
        "place.test_point" => Params::new().text("at", "120,100").text("kind", "pad"),
        "edit.test_point" => Params::new().text("target", "U3.1"),
        "place.rooms_generate" => Params::new().text("by", "sheet"),
        "place.fiducial" => Params::new()
            .text("kind", "global")
            .with("x", EValue::Length(10_000_000))
            .with("y", EValue::Length(10_000_000)),
        "grid.add" => grid_add_params("fine", 100_000, 200_000),
        "grid.edit" => {
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add: {}", r.text);
            Params::new().text("name", "fine").with("x", EValue::Length(250_000))
        }
        "grid.remove" => {
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add: {}", r.text);
            Params::new().text("name", "fine")
        }
        "grid.move" => {
            let r = e.invoke("grid.add", grid_add_params("coarse", 1_000_000, 1_000_000));
            assert!(!r.is_error, "setup grid.add coarse: {}", r.text);
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add fine: {}", r.text);
            Params::new().text("name", "fine").with("to", EValue::Int(0))
        }
        "grid.set" => {
            let r = e.invoke("grid.add", grid_add_params("coarse", 1_000_000, 1_000_000));
            assert!(!r.is_error, "setup grid.add coarse: {}", r.text);
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add fine: {}", r.text);
            Params::new().text("name", "fine")
        }
        "grid.override" => {
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add fine: {}", r.text);
            Params::new().text("object_type", "routing").text("grid", "fine")
        }
        "grid.overrides" => Params::new().text("state", "off"),
        "grid.next" | "grid.prev" => {
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add fine: {}", r.text);
            Params::new()
        }
        "grid.origin_set" => Params::new().with("x", EValue::Length(10_000_000)).with("y", EValue::Length(20_000_000)),
        "grid.origin_reset" => {
            let r = e.invoke(
                "grid.origin_set",
                Params::new().with("x", EValue::Length(10_000_000)).with("y", EValue::Length(20_000_000)),
            );
            assert!(!r.is_error, "setup grid.origin_set: {}", r.text);
            Params::new()
        }
        "grid.fast1" | "grid.fast2" => {
            let r = e.invoke("grid.add", grid_add_params("fine", 100_000, 200_000));
            assert!(!r.is_error, "setup grid.add fine: {}", r.text);
            Params::new().text("name", "fine")
        }
        "guide.add" => Params::new()
            .text("name", "g1")
            .text("orientation", "horizontal")
            .with("x", EValue::Length(0))
            .with("y", EValue::Length(10_000_000)),
        "guide.rename" => {
            let r = e.invoke(
                "guide.add",
                Params::new()
                    .text("name", "g1")
                    .text("orientation", "horizontal")
                    .with("x", EValue::Length(0))
                    .with("y", EValue::Length(10_000_000)),
            );
            assert!(!r.is_error, "setup guide.add: {}", r.text);
            Params::new().text("name", "g1").text("new_name", "g2")
        }
        "guide.move" => {
            let r = e.invoke(
                "guide.add",
                Params::new()
                    .text("name", "g1")
                    .text("orientation", "horizontal")
                    .with("x", EValue::Length(0))
                    .with("y", EValue::Length(10_000_000)),
            );
            assert!(!r.is_error, "setup guide.add: {}", r.text);
            Params::new()
                .text("name", "g1")
                .with("x", EValue::Length(0))
                .with("y", EValue::Length(20_000_000))
        }
        "guide.delete" => {
            let r = e.invoke(
                "guide.add",
                Params::new()
                    .text("name", "g1")
                    .text("orientation", "horizontal")
                    .with("x", EValue::Length(0))
                    .with("y", EValue::Length(10_000_000)),
            );
            assert!(!r.is_error, "setup guide.add: {}", r.text);
            Params::new().text("name", "g1")
        }
        "snap_point.add" => Params::new()
            .text("name", "P1")
            .with("x", EValue::Length(10_000_000))
            .with("y", EValue::Length(20_000_000)),
        "snap_point.rename" => {
            let r = e.invoke(
                "snap_point.add",
                Params::new()
                    .text("name", "P1")
                    .with("x", EValue::Length(10_000_000))
                    .with("y", EValue::Length(20_000_000)),
            );
            assert!(!r.is_error, "setup snap_point.add: {}", r.text);
            Params::new().text("name", "P1").text("new_name", "P2")
        }
        "snap_point.move" => {
            let r = e.invoke(
                "snap_point.add",
                Params::new()
                    .text("name", "P1")
                    .with("x", EValue::Length(10_000_000))
                    .with("y", EValue::Length(20_000_000)),
            );
            assert!(!r.is_error, "setup snap_point.add: {}", r.text);
            Params::new()
                .text("name", "P1")
                .with("x", EValue::Length(15_000_000))
                .with("y", EValue::Length(25_000_000))
        }
        "snap_point.delete" => {
            let r = e.invoke(
                "snap_point.add",
                Params::new()
                    .text("name", "P1")
                    .with("x", EValue::Length(10_000_000))
                    .with("y", EValue::Length(20_000_000)),
            );
            assert!(!r.is_error, "setup snap_point.add: {}", r.text);
            Params::new().text("name", "P1")
        }
        "setup.set" => Params::new().text("name", "sheet.size").text("value", "A3 portrait"),
        "setup.origin" => Params::new().text("kind", "drill").text("at", "10,20"),
        "project.set_revision" => Params::new().text("revision", "B2"),
        "project.add_revision_entry" => Params::new().text("revision", "B2").text("date", "2026-03-09").text("author", "designer"),
        "setup.sizes" => Params::new().text("action", "add").text("kind", "track").text("value", "0.25mm"),
        "import.stack" => {
            let src = dir.join("stack.xml");
            std::fs::write(&src, r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup><StackupLayer layerOrGroupRef="F.Cu" thickness="0.07"/><StackupLayer layerOrGroupRef="DIELECTRIC_1" thickness="1.2"/><StackupLayer layerOrGroupRef="B.Cu" thickness="0.07"/></Stackup></CadData></Ecad></IPC-2581>"#).unwrap();
            Params::new().text("file", src.to_str().unwrap())
        }
        "setup.import" => {
            let src = dir.join("import_src.kicad_pcb");
            std::fs::write(&src, "(kicad_pcb (version 20240108) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)) (setup (pad_to_mask_clearance 0.12)) (net 0 \"\"))").unwrap();
            Params::new().text("file", src.to_str().unwrap()).text("categories", "rules")
        }
        "text.add" => Params::new().text("text", "REV A"),
        "text.move" => Params::new().text("ref", "U3").text("field", "reference").text("target", "+2,-3"),
        "text.rotate" => Params::new().text("ref", "U3").text("field", "reference").with("angle", EValue::Angle(90.0)),
        "text.resize" => Params::new().text("ref", "U3").text("field", "reference").with("size", EValue::Length(1_500_000)),
        "text.show" => {
            let r = e.invoke("text.hide", Params::new().text("ref", "U3").text("field", "reference"));
            assert!(!r.is_error, "setup text.hide: {}", r.text);
            Params::new().text("ref", "U3").text("field", "reference")
        }
        "text.hide" => Params::new().text("ref", "U3").text("field", "value"),
        "text.reset" => {
            let r = e.invoke("text.move", Params::new().text("ref", "U3").text("field", "reference").text("target", "+2,-3"));
            assert!(!r.is_error, "setup text.move: {}", r.text);
            Params::new().text("ref", "U3").text("field", "reference")
        }
        "text.assembly" => Params::new().text("ref", "U3"),
        "table.add" => Params::new().text("rows", "2").text("cols", "2"),
        "table.add_generated" => Params::new().text("source", "stack"),
        "barcode.add" => Params::new().text("kind", "qrcode").text("content", "REV-1"),
        "dimension.add" => Params::new().text("kind", "aligned").text("from", &format!("{}.start", t.uuids[0])).text("to", &format!("{}.end", t.uuids[0])),
        "leader.add" => Params::new().text("target", &format!("{}.start", t.uuids[0])).text("text", "NOTE").text("x", "5").text("y", "5"),
        "dimension.centre_mark" => Params::new().text("centre", "U3.1"),
        "outline.cutout" => Params::new().text("rect", "120,110,125,115"),
        "outline.slot" => Params::new().text("start", "120,118").text("end", "126,118").with("width", EValue::Length(1_500_000)).text("plating", "unplated"),
        "outline.fillet" => Params::new().with("radius", EValue::Length(1_000_000)),
        "outline.chamfer" => Params::new().with("distance", EValue::Length(1_000_000)),
        "outline.dogbone" => Params::new().with("tool_diameter", EValue::Length(1_000_000)),
        "outline.from_selection" => {
            let r = e.invoke("draw.rect", Params::new().text("layer", "Dwgs.User").text("start", "0,0").text("end", "20,10"));
            assert!(!r.is_error, "setup draw.rect: {}", r.text);
            let r = e.invoke("select.all_on_layer", Params::new().text("layer", "Dwgs.User"));
            assert!(!r.is_error, "setup select.all_on_layer: {}", r.text);
            Params::new()
        }
        "markup.arrow" | "markup.line" | "markup.rect" => Params::new().text("start", "0,0").text("end", "20,10"),
        "markup.circle" => Params::new().text("center", "10,10").with("radius", EValue::Length(5_000_000)),
        "markup.polygon" => Params::new().text("points", "0,0 10,0 10,10"),
        "markup.text" => Params::new().text("text", "check this"),
        "draw.line" => Params::new().text("layer", "Dwgs.User").text("start", "0,0").text("end", "10,0"),
        "draw.arc" => Params::new().text("layer", "Dwgs.User").text("start", "0,0").text("mid", "5,5").text("end", "10,0"),
        "draw.circle" => Params::new().text("layer", "Dwgs.User").text("center", "10,10").with("radius", EValue::Length(5_000_000)),
        "draw.rect" => Params::new().text("layer", "Dwgs.User").text("start", "0,0").text("end", "20,10"),
        "draw.polygon" => Params::new().text("layer", "Dwgs.User").text("points", "0,0 10,0 10,10"),
        "draw.bezier" => Params::new().text("layer", "Dwgs.User").text("start", "0,0").text("ctrl1", "0,10").text("ctrl2", "10,10").text("end", "10,0"),
        "shape.merge" | "shape.subtract" | "shape.intersect" => {
            let r = e.invoke("outline.cutout", Params::new().text("rect", "120,110,125,115"));
            assert!(!r.is_error, "setup outline.cutout: {}", r.text);
            let r = e.invoke("select.all_on_layer", Params::new().text("layer", "Edge.Cuts"));
            assert!(!r.is_error, "setup select.all_on_layer: {}", r.text);
            Params::new()
        }
        "convert.to_zone" => {
            let r = e.invoke("outline.cutout", Params::new().text("rect", "120,110,125,115"));
            assert!(!r.is_error, "setup outline.cutout: {}", r.text);
            let r = e.invoke("select.all_on_layer", Params::new().text("layer", "Edge.Cuts"));
            assert!(!r.is_error, "setup select.all_on_layer: {}", r.text);
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            Params::new().text("net", &net).text("layers", "F.Cu")
        }
        "convert.to_rule_area" => {
            let r = e.invoke("outline.cutout", Params::new().text("rect", "120,110,125,115"));
            assert!(!r.is_error, "setup outline.cutout: {}", r.text);
            let r = e.invoke("select.all_on_layer", Params::new().text("layer", "Edge.Cuts"));
            assert!(!r.is_error, "setup select.all_on_layer: {}", r.text);
            Params::new().text("layers", "F.Cu").text("flags", "tracks=no")
        }
        "convert.to_graphics" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("layer", "Dwgs.User").text("items", &z_uuid)
        }
        "vertex.move" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("item", &z_uuid).with("index", EValue::Int(0)).text("at", "1,1")
        }
        "vertex.add" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("item", &z_uuid).with("edge", EValue::Int(0)).text("at", "2,2")
        }
        "vertex.delete" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("item", &z_uuid).with("index", EValue::Int(0))
        }
        "edge.move" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("item", &z_uuid).with("edge", EValue::Int(0)).text("delta", "1,0")
        }
        "edge.to_arc" => {
            let z_uuid = e.board().unwrap().zones.iter().next().expect("zone").uuid.clone();
            Params::new().text("item", &z_uuid).with("edge", EValue::Int(0)).with("height", EValue::Length(1_000_000))
        }
        "component.explode" => Params::new().text("reference", "U1"),
        "component.embed" => {
            let _ = e.invoke("stack.set_copper_count", Params::new().with("count", EValue::Int(4)));
            let _ = e.invoke(
                "object.set",
                Params::new().text("target", "stack:In1.Cu").text("props", "cavity_height=1.5mm"),
            );
            Params::new()
                .text("reference", "U1")
                .text("layer", "In1.Cu")
                .text("orientation", "up")
        }
        "component.absorb" => {
            let g_uuid = e.board().unwrap().graphics.iter().next().expect("board graphic").uuid.clone();
            Params::new().text("reference", "U1").text("items", &g_uuid)
        }
        "route.bus" => Params::new().text("from", "R15.1,R16.1").text("to", "RV1.1,RV1.3"),
        "route.drag" => {
            let t0 = first_track(e).uuids[0].clone();
            Params::new().text("item", &t0).text("delta", "0.05,0.05").text("mode", "ignore")
        }
        "route.bundle_add" => {
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            Params::new().text("name", "bus").text("points", "0,0 10,0").with("width", EValue::Length(3_000_000)).text("nets", &net)
        }
        "route.bundle_edit" | "route.bundle_remove" | "route.bundle_route" => {
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            let r = e.invoke("route.bundle_add", Params::new().text("name", "bus").text("points", "0,0 10,0").with("width", EValue::Length(3_000_000)).text("nets", &net));
            assert!(!r.is_error, "setup route.bundle_add: {}", r.text);
            Params::new().text("name", "bus")
        }
        "route.fillet" => {
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={net}")));
            assert!(!r1.is_error, "setup track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={net}")));
            assert!(!r2.is_error, "setup track 2: {}", r2.text);
            let r3 = e.invoke("select.all_on_layer", Params::new().text("layer", "F.Cu"));
            assert!(!r3.is_error, "setup select: {}", r3.text);
            Params::new().with("radius", EValue::Length(1_000_000))
        }
        "route.unfillet" => {
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={net}")));
            assert!(!r1.is_error, "setup track 1: {}", r1.text);
            let r2 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=15mm 10mm End=15mm 15mm Width=0.25mm Layer=F.Cu Net={net}")));
            assert!(!r2.is_error, "setup track 2: {}", r2.text);
            let r3 = e.invoke("select.all_on_layer", Params::new().text("layer", "F.Cu"));
            assert!(!r3.is_error, "setup select: {}", r3.text);
            let r4 = e.invoke("route.fillet", Params::new().with("radius", EValue::Length(1_000_000)));
            assert!(!r4.is_error, "setup route.fillet: {}", r4.text);
            let r5 = e.invoke("select.all_on_layer", Params::new().text("layer", "F.Cu"));
            assert!(!r5.is_error, "setup select 2: {}", r5.text);
            Params::new()
        }
        "route.unroute" => {
            let net = e.board().unwrap().nets.iter().find(|n| !n.is_empty()).expect("named net").clone();
            let r1 = e.invoke("object.add", Params::new().text("kind", "track").text("props", &format!("Start=10mm 10mm End=15mm 10mm Width=0.25mm Layer=F.Cu Net={net}")));
            assert!(!r1.is_error, "setup track: {}", r1.text);
            Params::new().text("scope", "board")
        }
        "route.sketch" => {
            let r = e.invoke("route.unroute", Params::new().text("scope", "board"));
            assert!(!r.is_error, "setup route.unroute: {}", r.text);
            Params::new().text("path", "186.69,114.3 186.69,125.73").text("connections", "U1.6-U6.6").with("tolerance", EValue::Length(3_000_000))
        }
        "route.selected" => {
            let r = e.invoke("route.unroute", Params::new().text("scope", "board"));
            assert!(!r.is_error, "setup route.selected: {}", r.text);
            let b = e.board().unwrap();
            let pads = b
                .nets
                .iter()
                .filter(|n| !n.is_empty())
                .find_map(|n| {
                    let id = b.net(n)?;
                    let pads: Vec<String> = b.footprints.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == id).map(|p| format!("{}.{}", f.reference, p.number))).collect();
                    (pads.len() == 2).then(|| pads.join("-"))
                })
                .expect("a net with two pads");
            Params::new().text("items", &pads)
        }
        "route.teardrops_add" => Params::new().text("scope", "board"),
        "route.teardrops_remove" => {
            let r = e.invoke("route.teardrops_add", Params::new().text("scope", "board"));
            assert!(!r.is_error, "setup route.teardrops_add: {}", r.text);
            Params::new().text("scope", "board")
        }
        "pads.unused_layers" => Params::new().text("mode", "remove_all").text("scope", "all"),
        "via.fence" => {
            let ft = first_track(e);
            let t0 = ft.uuids[0].clone();
            let b = e.board().unwrap();
            let ground = b
                .nets
                .iter()
                .find(|n| !n.is_empty() && *n != &ft.net)
                .cloned()
                .unwrap_or(ft.net);
            Params::new()
                .text("target", &t0)
                .text("net", &ground)
                .with("offset", EValue::Length(1_500_000))
                .with("pitch", EValue::Length(2_500_000))
        }
        "via.stitch" => {
            let ground = e
                .board()
                .unwrap()
                .nets
                .iter()
                .find(|n| !n.is_empty())
                .cloned()
                .unwrap_or_default();
            Params::new()
                .text("area", "board")
                .text("net", &ground)
                .with("pitch", EValue::Length(2_500_000))
        }
        "via.stitch_edit" => {
            let ground = e
                .board()
                .unwrap()
                .nets
                .iter()
                .find(|n| !n.is_empty())
                .cloned()
                .unwrap_or_default();
            let _ = e.invoke(
                "via.stitch",
                Params::new()
                    .text("area", "board")
                    .text("net", &ground)
                    .with("pitch", EValue::Length(2_500_000)),
            );
            let gname = e
                .board()
                .unwrap()
                .generated
                .iter()
                .find(|g| g.kind == "via_stitch")
                .map(|g| g.name.clone())
                .unwrap_or_default();
            Params::new()
                .text("group", &gname)
                .with("pitch", EValue::Length(3_000_000))
        }
        "via.stitch_remove" => {
            let ground = e
                .board()
                .unwrap()
                .nets
                .iter()
                .find(|n| !n.is_empty())
                .cloned()
                .unwrap_or_default();
            let _ = e.invoke(
                "via.stitch",
                Params::new()
                    .text("area", "board")
                    .text("net", &ground)
                    .with("pitch", EValue::Length(2_500_000)),
            );
            let gname = e
                .board()
                .unwrap()
                .generated
                .iter()
                .find(|g| g.kind == "via_stitch")
                .map(|g| g.name.clone())
                .unwrap_or_default();
            Params::new().text("group", &gname)
        }
        "via.structure_define" => {
            let _ = e.invoke("via.place", Params::new().text("at", "120,100"));
            let via_uuid = e
                .board()
                .unwrap()
                .vias
                .iter()
                .last()
                .map(|v| v.uuid.clone())
                .unwrap_or_default();
            let _ = e.invoke("select.set", Params::new().text("items", &via_uuid));
            Params::new().text("name", "HS_VIA")
        }
        "plane.split" => {
            let (mid_x, min_y, max_y) = {
                let b = e.board().unwrap();
                let mut x0 = i64::MAX;
                let mut x1 = i64::MIN;
                let mut y0 = i64::MAX;
                let mut y1 = i64::MIN;
                for g in b.graphics.iter().filter(|g| g.layer == ticad_model::LayerId::EDGE_CUTS) {
                    if let ticad_model::board::GraphicGeom::Simple(ticad_model::board::Shape::Segment { a, b }) = &g.geom {
                        x0 = x0.min(a.x).min(b.x);
                        x1 = x1.max(a.x).max(b.x);
                        y0 = y0.min(a.y).min(b.y);
                        y1 = y1.max(a.y).max(b.y);
                    }
                }
                (
                    ((x0 + x1) as f64 / 2.0) / 1e6,
                    (y0 as f64 / 1e6) - 5.0,
                    (y1 as f64 / 1e6) + 5.0,
                )
            };
            let r = e.invoke(
                "draw.line",
                Params::new()
                    .text("layer", "Dwgs.User")
                    .text("start", &format!("{mid_x},{min_y}"))
                    .text("end", &format!("{mid_x},{max_y}")),
            );
            assert!(!r.is_error, "setup draw.line: {}", r.text);
            let b = e.board().unwrap();
            let line_uuid = b.graphics.iter().last().expect("split line").uuid.clone();
            let nets: Vec<String> = b.nets.iter().filter(|n| !n.is_empty()).take(2).cloned().collect();
            Params::new()
                .text("layer", "B.Cu")
                .with("gap", EValue::Length(500_000))
                .text("lines", &line_uuid)
                .text("nets", &nets.join(","))
        }
        "thieving.add" => Params::new()
            .text("area", "board")
            .text("layer", "F.Cu")
            .text("pattern", "dots")
            .with("size", EValue::Length(600_000))
            .with("pitch", EValue::Length(2_000_000))
            .with("clearance", EValue::Length(400_000)),
        "macro.play" => {
            let path = dir.join("one_commit_macro.tl");
            std::fs::write(&path, "place.move U3 12mm 30mm\n").unwrap();
            Params::new().text("file", &path.display().to_string())
        }
        "find.replace" | "find.replace_all" => {
            let val = e.board().unwrap().footprints.iter().next().expect("footprint").value.clone();
            let r = e.invoke("find.text", Params::new().text("pattern", &val).text("in", "values"));
            assert!(!r.is_error, "setup find.text: {}", r.text);
            Params::new().text("text", "ONE_COMMIT_REPLACED")
        }
        _ => Params::new(),
    }
}

/// A dielectric layer insertion, the setup of the stack commands that act on an existing layer.
fn core_layer_params() -> Params {
    Params::new().text("name", "Core 1").text("kind", "dielectric").with("thickness", EValue::Length(200_000)).with("at", EValue::Int(1))
}

/// Parameters for adding a named Cartesian grid.
fn grid_add_params(name: &str, x_nm: i64, y_nm: i64) -> Params {
    Params::new().text("name", name).with("x", EValue::Length(x_nm)).with("y", EValue::Length(y_nm))
}

fn generic_library() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materials/generic.toml").display().to_string()
}

/// Route commands that cannot run alone: the first five need an open route, and `route.variants`
/// needs the pads of an unrouted connection. The interactive route test runs the open-route
/// commands in sequence, and `commands_route.rs` runs them and `route.variants` against the
/// engine's own methods.
const NEEDS_ROUTE: &[&str] = &["route.abort", "route.auto", "route.commit", "route.follow", "route.pair_set", "route.pick", "route.shove", "route.to", "route.undo", "route.variants", "route.via", "tool.back"];

// req: REQ_UI_176
#[test]
fn req_ui_176_each_operation_is_one_undo_step() {
    // Commands that write output files or open a board (samples.open) are not board edits checked here.
    let mut edited = Vec::new();
    let mut failures = Vec::new();
    for spec in ticad_edit::commands::registry().iter() {
        let id = spec.id.as_str();
        if spec.read_only || is_history_command(id) || id.starts_with("board.") || id.starts_with("fab.") || id == "import.board" || id == "samples.open" || id == "project.open_file" || id == "project.open_recent" || id == "project.new" || id == "project.unarchive" {
            continue;
        }
        let (dir, mut e) = engine_with(stub_registry(), &id.replace('.', "_"));
        let args = prepare(id, &mut e, &dir.0);
        let before = state(&e);
        let before_len = e.s().unwrap().history().len();
        let r = e.invoke(id, args);
        if r.is_error {
            // A build without the python feature cannot run scripts; the script case is then not checked.
            if id == "script.run" && r.text.contains("scripting is disabled") {
                continue;
            }
            if !NEEDS_ROUTE.contains(&id) {
                failures.push(format!("{id}: {}", r.text));
            }
            continue;
        }
        let len = e.s().unwrap().history().len();
        if len == before_len {
            assert!(state(&e) == before, "{id} changed the board without a history entry");
            continue;
        }
        assert_eq!(len, before_len + 1, "{id} made {} history entries", len - before_len);
        let last = e.s().unwrap().history().last().cloned().unwrap_or_default();
        assert!(last.starts_with(&spec.title) && last.contains(id), "{id}: history entry is {last:?}");
        e.undo().unwrap();
        assert!(state(&e) == before, "one undo did not restore the board after {id}");
        edited.push(id.to_string());
    }
    assert!(failures.is_empty(), "editing commands failed with their arguments:\n{}", failures.join("\n"));
    for id in ["reuse.append", "reuse.copy_pattern", "reuse.replicate_placement", "reuse.replicate_routing", "object.add", "object.set", "object.remove", "edit.delete_at", "edit.rip_net", "group.create", "zone.add", "zone.keepout", "zone.set", "netclass.set", "netlist.import", "rules.load_profile", "place.move", "place.flip", "silk.ref", "grid.add", "setup.set"] {
        assert!(edited.iter().any(|e| e == id), "{id} did not edit the board: {edited:?}");
    }
}

/// An interactive route is one history entry, made at `route.commit`; its steps are not entries.
/// The route retraces the first track of the board after its net is ripped up, which is known to
/// be clear, so the steps are legal.
// req: REQ_UI_176
#[test]
fn req_ui_176_interactive_route_is_one_step_at_commit() {
    let (_dir, mut e) = engine_with(ticad_edit::commands::registry(), "route_commit");
    let t = first_track(&e);
    let r = e.invoke("edit.rip_net", Params::new().text("net", &t.net));
    assert!(!r.is_error, "{}", r.text);
    let before = state(&e);
    let before_len = e.s().unwrap().history().len();
    let mid = Point { x: (t.at.x + t.end.x) / 2, y: (t.at.y + t.end.y) / 2 };
    let begin = e.invoke("route.begin", Params::new().text("from", &at_text(t.at)).text("layer", &t.layer).text("net", &t.net));
    assert!(!begin.is_error, "{}", begin.text);
    for p in [mid, t.end] {
        let r = e.invoke("route.to", Params::new().text("x", &mm(p.x)).text("y", &mm(p.y)));
        assert!(!r.is_error, "{}", r.text);
    }
    assert_eq!(e.s().unwrap().history().len(), before_len, "a route step made a history entry before route.commit");
    let commit = e.invoke("route.commit", Params::new());
    assert!(!commit.is_error, "{}", commit.text);
    assert_eq!(e.s().unwrap().history().len(), before_len + 1, "the route is not one history entry");
    assert!(state(&e) != before, "the route did not change the board");
    assert!(e.s().unwrap().history().last().unwrap().contains("route.commit"));
    e.undo().unwrap();
    assert!(state(&e) == before, "one undo did not restore the board after the route");
}

/// Auto-routing everything is one step.
// req: REQ_UI_176
#[test]
fn req_ui_176_route_finish_is_one_step() {
    let (_dir, mut e) = engine_with(ticad_edit::commands::registry(), "route_finish");
    // Rip up a net first, so that there are connections for route.finish to make.
    let net = first_track(&e).net;
    let r = e.invoke("edit.rip_net", Params::new().text("net", &net));
    assert!(!r.is_error, "{}", r.text);
    let before = state(&e);
    let before_len = e.s().unwrap().history().len();
    let r = e.invoke("route.finish", Params::new().text("seconds", "5"));
    assert!(!r.is_error, "{}", r.text);
    assert!(state(&e) != before, "route.finish made no connection");
    assert_eq!(e.s().unwrap().history().len(), before_len + 1, "route.finish is not one history entry");
    e.undo().unwrap();
    assert!(state(&e) == before, "one undo did not restore the board after route.finish");
}

/// The title of an entry is the command's title and its tl line, so moves of different
/// footprints are told apart.
// req: REQ_UI_176
#[test]
fn req_ui_176_entry_title_carries_the_tl_line() {
    let (_dir, mut e) = engine_with(ticad_edit::commands::registry(), "title");
    let r = e.invoke("place.move", Params::new().text("reference", "U3").text("x", "140").text("y", "60"));
    assert!(!r.is_error, "{}", r.text);
    let r = e.invoke("place.move", Params::new().text("reference", "U1").text("x", "141").text("y", "61"));
    assert!(!r.is_error, "{}", r.text);
    let h = e.s().unwrap().history();
    let (a, b) = (&h[h.len() - 2], &h[h.len() - 1]);
    let title = ticad_edit::commands::registry().get("place.move").unwrap().title.clone();
    assert!(a.starts_with(&title) && a.contains("place.move") && a.contains("U3"), "{a}");
    assert!(b.starts_with(&title) && b.contains("U1"), "{b}");
    assert_ne!(a, b, "two moves of different footprints have one title");
}

/// Two operations in one command, then a failing one; the failed command must leave nothing.
fn failing_registry() -> Registry {
    let mut r = Registry::new();
    r.register(
        CommandSpec::new("test.partial", "Partial edit"),
        Box::new(|e: &mut Engine, _| {
            let s = match e.s_mut() {
                Ok(s) => s,
                Err(x) => return Reply::error(x.0),
            };
            let moved = Op::PlaceFootprint { reference: "U3".into(), pos: Point::mm(140.0, 60.0), angle: 0.0 };
            if let Err(x) = s.apply(vec![moved]) {
                return Reply::error(x.0);
            }
            let missing = Op::PlaceFootprint { reference: "U999".into(), pos: Point::mm(10.0, 10.0), angle: 0.0 };
            match s.apply(vec![missing]) {
                Ok(()) => Reply::text("unexpected"),
                Err(x) => Reply::error(x.0),
            }
        }),
    )
    .unwrap();
    r
}

// req: REQ_UI_176
#[test]
fn failed_command_leaves_no_history_entry() {
    let (_dir, mut e) = engine_with(failing_registry(), "failed_command");
    let before = state(&e);
    let before_len = e.s().unwrap().history().len();
    let r = e.invoke("test.partial", Params::new());
    assert!(r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().history().len(), before_len, "a failed command added a history entry");
    assert!(state(&e) == before, "a failed command left its operations applied");
    assert!(!e.s_mut().unwrap().undo(), "a failed command left an undo step");
}

/// A handler that applies an operation and then panics.
fn panicking_registry() -> Registry {
    let mut r = Registry::new();
    r.register(
        CommandSpec::new("test.panic", "Panicking edit"),
        Box::new(|e: &mut Engine, _| {
            let s = match e.s_mut() {
                Ok(s) => s,
                Err(x) => return Reply::error(x.0),
            };
            let moved = Op::PlaceFootprint { reference: "U3".into(), pos: Point::mm(140.0, 60.0), angle: 0.0 };
            let _ = s.apply(vec![moved]);
            panic!("handler failed");
        }),
    )
    .unwrap();
    r.register(
        CommandSpec::new("test.move", "Move U3"),
        Box::new(|e: &mut Engine, _| {
            let s = match e.s_mut() {
                Ok(s) => s,
                Err(x) => return Reply::error(x.0),
            };
            match s.apply(vec![Op::PlaceFootprint { reference: "U3".into(), pos: Point::mm(140.0, 60.0), angle: 0.0 }]) {
                Ok(()) => Reply::text("moved"),
                Err(x) => Reply::error(x.0),
            }
        }),
    )
    .unwrap();
    r
}

// req: REQ_UI_176
#[test]
fn panicking_command_leaves_the_session_usable() {
    let (_dir, mut e) = engine_with(panicking_registry(), "panic");
    let before = state(&e);
    let before_len = e.s().unwrap().history().len();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.invoke("test.panic", Params::new())));
    assert!(panicked.is_err(), "the handler did not panic");
    assert!(state(&e) == before, "a panicked command left its operation applied");
    assert_eq!(e.s().unwrap().history().len(), before_len, "a panicked command added a history entry");
    // Later commands reach the history and undo works again.
    let r = e.invoke("test.move", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().history().len(), before_len + 1, "a command after a panic did not reach the history");
    e.undo().unwrap();
    assert!(state(&e) == before, "undo did not restore the board after a panic");
}
