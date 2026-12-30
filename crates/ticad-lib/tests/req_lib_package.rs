//! Vendor library package import (T3.160, REQ_LIB_106).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::package::{self, ForeignFootprint, ImportRequest, LayoutTable};
use ticad_lib::{LibError, Library, PrettyLibrary};
use ticad_sexpr::Sexpr;

const BOARD: &str = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))\n";
const STEP: &[u8] = b"ISO-10303-21;\nHEADER;\nENDSEC;\nEND-ISO-10303-21;\n";
const META: &[u8] = br#"{"part": {"Description": "Dual op-amp, SOIC-8", "Keywords": "opamp dual", "MPN": "OPA-123", "Datasheet_URL": "https://example.invalid/opa123.pdf"}}"#;

/// A temp directory, removed on drop, with a board and a project library `PkgTest`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("ticad_t3160_{tag}_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project/lib.pretty")).unwrap();
        std::fs::write(dir.join("project/board.kicad_pcb"), BOARD).unwrap();
        std::fs::write(
            dir.join("project/fp-lib-table"),
            "(fp_lib_table\n  (version 7)\n  (lib (name \"PkgTest\") (type \"KiCad\") (uri \"${KIPRJMOD}/lib.pretty\") (options \"\") (descr \"\"))\n)\n",
        )
        .unwrap();
        Scratch(dir)
    }

    fn project(&self) -> PathBuf {
        self.0.join("project")
    }

    fn library(&self) -> PathBuf {
        self.project().join("lib.pretty")
    }

    fn archive(&self, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = self.0.join("package.zip");
        std::fs::write(&path, zip(entries, true)).unwrap();
        path
    }

    fn import(&self, file: &Path, extra: &[(&str, &str)]) -> Reply {
        let mut e = Engine::new();
        e.open(&self.project().join("board.kicad_pcb")).unwrap();
        let params = extra.iter().fold(Params::new().text("file", file.to_str().unwrap()).text("to", "PkgTest"), |p, (k, v)| p.text(k, v));
        ticad_edit::commands::registry().invoke(&mut e, "lib.import_package", params)
    }

    /// Every file below the scratch directory, relative to it.
    fn files(&self) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, root, out);
                } else {
                    out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.0, &self.0, &mut out);
        out.sort();
        out
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A ZIP archive of the entries, deflated or stored.
fn zip(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let body = if deflate {
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        } else {
            data.to_vec()
        };
        let mut fields = Vec::new();
        fields.extend(20u16.to_le_bytes()); // version needed
        fields.extend(0u16.to_le_bytes()); // flags
        fields.extend(if deflate { 8u16 } else { 0 }.to_le_bytes());
        fields.extend(0u32.to_le_bytes()); // time, date
        fields.extend(crc.sum().to_le_bytes());
        fields.extend((body.len() as u32).to_le_bytes());
        fields.extend((data.len() as u32).to_le_bytes());
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend(0u16.to_le_bytes()); // extra length
        let offset = out.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend(&fields);
        out.extend(name.as_bytes());
        out.extend(&body);
        central.extend(b"PK\x01\x02");
        central.extend(20u16.to_le_bytes()); // version made by
        central.extend(&fields);
        central.extend([0u8; 10]); // comment length, disk, attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let (at, size, n) = (out.len() as u32, central.len() as u32, entries.len() as u16);
    out.extend(central);
    out.extend(b"PK\x05\x06");
    out.extend([0u8; 4]);
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

/// A library footprint; `extra` goes after the pad.
fn footprint(name: &str, extra: &str) -> Vec<u8> {
    format!(
        "(footprint \"{name}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\")\n  (attr smd)\n  (pad \"1\" smd rect (at 0 0) (size 1 0.6) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))\n  {extra})\n"
    )
    .into_bytes()
}

fn tree(path: &Path) -> Sexpr {
    ticad_sexpr::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The model references of a footprint file.
fn models(path: &Path) -> Vec<String> {
    tree(path).children("model").filter_map(|m| m.arg(0).and_then(|a| a.as_str()).map(str::to_owned)).collect()
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_package_footprint_model_and_metadata_imported_in_one_action() {
    let s = Scratch::new("one_action");
    // The layout of a download: folders per kind, and the Mac resource forks some zips carry.
    let fp = footprint("SOIC-8", "");
    let zip = s.archive(&[
        ("OPA-123/footprints/SOIC-8.kicad_mod", &fp),
        ("OPA-123/3d/SOIC-8.wrl", b"#VRML V2.0 utf8\n"),
        ("OPA-123/3d/SOIC-8.step", STEP),
        ("OPA-123/info.json", META),
        ("__MACOSX/OPA-123/footprints/._SOIC-8.kicad_mod", b"\0\x05\x16\x07"),
    ]);
    let r = s.import(&zip, &[]);
    assert!(!r.is_error, "{}", r.text);
    for part in ["PkgTest:SOIC-8", "SOIC-8.step", "OPA-123", "Dual op-amp, SOIC-8", "opamp dual", "opa123.pdf"] {
        assert!(r.text.contains(part), "{part} not in the summary:\n{}", r.text);
    }
    assert_eq!(std::fs::read(s.library().join("SOIC-8.step")).unwrap(), STEP);
    assert!(!s.library().join("SOIC-8.wrl").exists(), "one model, the preferred one");
    let imported = PrettyLibrary::open(s.library()).load("SOIC-8").unwrap();
    assert_eq!(imported.description, "Dual op-amp, SOIC-8");
    assert_eq!(imported.keywords, "opamp dual");
    assert_eq!(imported.datasheet, "https://example.invalid/opa123.pdf");
    assert_eq!(imported.prop("Manufacturer Part Number"), Some("OPA-123"));
    assert_eq!(imported.pads.len(), 1);

    // A second import replaces nothing unless asked to.
    let before = std::fs::read(s.library().join("SOIC-8.kicad_mod")).unwrap();
    let r = s.import(&zip, &[]);
    assert!(r.is_error && r.text.contains("overwrite"), "{}", r.text);
    assert_eq!(std::fs::read(s.library().join("SOIC-8.kicad_mod")).unwrap(), before);
    let r = s.import(&zip, &[("overwrite", "true")]);
    assert!(!r.is_error, "{}", r.text);
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_foreign_footprint_imported_as_native() {
    let s = Scratch::new("foreign");
    let lbr = br#"<?xml version="1.0"?>
<eagle version="9.6.2"><drawing><layers><layer number="1" name="Top" color="4" fill="1"/></layers><library><packages>
<package name="R0603/A"><smd name="1" x="-0.8" y="0" dx="0.9" dy="0.8" layer="1"/><smd name="2" x="0.8" y="0" dx="0.9" dy="0.8" layer="1"/></package>
</packages></library></drawing></eagle>"#;
    let zip = s.archive(&[("part.lbr", lbr), ("part.stp", STEP), ("readme.txt", b"Part Number: R-1\nKeywords = resistor\n")]);
    let r = s.import(&zip, &[]);
    assert!(!r.is_error, "{}", r.text);
    // The separator of the package's name cannot be in a file name.
    let imported = PrettyLibrary::open(s.library()).load("R0603_A").unwrap();
    assert_eq!(imported.pads.len(), 2);
    assert_eq!(imported.keywords, "resistor");
    assert_eq!(imported.prop("Manufacturer Part Number"), Some("R-1"));
    assert_eq!(models(&s.library().join("R0603_A.kicad_mod")), ["${KIPRJMOD}/lib.pretty/R0603_A.stp"]);
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_model_reference_points_to_copied_file() {
    let s = Scratch::new("model_ref");
    // The footprint names the file as it was on its author's machine, with its placement.
    let fp = footprint(
        "QFN",
        "(model \"C:/Users/someone/3d/QFN.step\" (offset (xyz 0 0 0.5)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 90)))\n  (model \"C:/Users/someone/3d/QFN.wrl\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))",
    );
    let zip = s.archive(&[("QFN.kicad_mod", &fp), ("body.step", STEP)]);
    let r = s.import(&zip, &[]);
    assert!(!r.is_error, "{}", r.text);
    let file = s.library().join("QFN.kicad_mod");
    let refs = models(&file);
    assert_eq!(refs, ["${KIPRJMOD}/lib.pretty/QFN.step"]);
    let copied = s.project().join(refs[0].strip_prefix("${KIPRJMOD}/").unwrap());
    assert_eq!(std::fs::read(copied).unwrap(), STEP);
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("(xyz 0 0 0.5)") && text.contains("(xyz 0 0 90)"), "placement lost:\n{text}");
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_each_footprint_gets_the_model_it_references() {
    let s = Scratch::new("referenced");
    // The models are named neither like the footprints nor in the footprints' order.
    let soic = footprint("SOIC-8", "(model \"${X}/OPA_D.step\" (offset (xyz 0 0 0.25)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))");
    // The reference that matches is the second one, written as on Windows, in another case.
    let dfn = footprint(
        "DFN-8",
        "(model \"${X}/other.step\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))\n  (model \"C:\\\\3d\\\\opa_a.wrl\" (offset (xyz 0 0 0.75)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 180)))",
    );
    let bare = footprint("TO-92", "");
    let zip = s.archive(&[
        ("SOIC-8.kicad_mod", &soic),
        ("DFN-8.kicad_mod", &dfn),
        ("TO-92.kicad_mod", &bare),
        ("OPA_A.step", b"the DFN body"),
        ("OPA_D.step", b"the SOIC body"),
    ]);
    let r = s.import(&zip, &[]);
    assert!(!r.is_error, "{}", r.text);
    let lib = s.library();
    for (name, body) in [("SOIC-8", "the SOIC body"), ("DFN-8", "the DFN body")] {
        assert_eq!(models(&lib.join(format!("{name}.kicad_mod"))), [format!("${{KIPRJMOD}}/lib.pretty/{name}.step")]);
        assert_eq!(std::fs::read(lib.join(format!("{name}.step"))).unwrap(), body.as_bytes(), "{name}");
    }
    let dfn = std::fs::read_to_string(lib.join("DFN-8.kicad_mod")).unwrap();
    assert!(dfn.contains("(xyz 0 0 0.75)") && dfn.contains("(xyz 0 0 180)"), "the matching node's placement lost:\n{dfn}");
    // Nothing says which of the two the third footprint has, so it gets neither, and the summary says so.
    assert!(models(&lib.join("TO-92.kicad_mod")).is_empty());
    assert!(!lib.join("TO-92.step").exists());
    let note = r.text.lines().find(|l| l.starts_with("note: no 3D model attached to TO-92:")).unwrap_or_else(|| panic!("{}", r.text));
    assert!(note.contains("OPA_A.step") && note.contains("OPA_D.step"), "{note}");
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_shared_model_stored_once() {
    let s = Scratch::new("shared");
    let body = vec![0u8; 1 << 20];
    let names: Vec<String> = (0..20).map(|i| format!("R{i:02}")).collect();
    let footprints: Vec<(String, Vec<u8>)> = names.iter().map(|n| (format!("{n}.kicad_mod"), footprint(n, ""))).collect();
    let mut entries: Vec<(&str, &[u8])> = footprints.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    entries.push(("body.step", &body));
    let zip = s.archive(&entries);

    // What is written counts against the limit, before anything is.
    let library = PrettyLibrary::open(s.library());
    let table = LayoutTable::builtin();
    let none = |format: &str, _: &Path| -> Result<Vec<ForeignFootprint>, LibError> { Err(LibError::Parse(format!("no reader for {format}"))) };
    let request = |max_bytes| ImportRequest {
        archive: &zip,
        library: &library,
        model_dir: "${LIB}",
        overwrite: false,
        max_bytes,
        layouts: &table,
        foreign: &none,
    };
    let before = s.files();
    for limit in [body.len() as u64 - 1, body.len() as u64 + 1000] {
        let error = package::import_package(&request(limit)).unwrap_err().to_string();
        assert!(error.contains("too much"), "{error}");
        assert_eq!(s.files(), before, "nothing is written");
    }

    // One copy of the model fits a limit that twenty would not.
    let report = package::import_package(&request(2 * body.len() as u64)).unwrap();
    assert_eq!(report.footprints.len(), 20);
    let stored: Vec<String> = s.files().into_iter().filter(|f| f.ends_with(".step")).collect();
    assert_eq!(stored, ["project/lib.pretty/R00.step"]);
    for name in &names {
        assert_eq!(models(&s.library().join(format!("{name}.kicad_mod"))), ["${LIB}/R00.step"]);
    }
}

// req: REQ_LIB_106
#[test]
fn req_lib_106_unrecognised_archive_reports_contents() {
    let s = Scratch::new("unrecognised");
    let zip = s.archive(&[("notes/readme.md", b"hello"), ("drawing.dxf", b"0\nEOF\n")]);
    let before = s.files();
    let r = s.import(&zip, &[]);
    assert!(r.is_error, "{}", r.text);
    for part in ["notes/readme.md", "drawing.dxf", "kicad_mod"] {
        assert!(r.text.contains(part), "{part} not reported:\n{}", r.text);
    }
    assert_eq!(s.files(), before, "nothing is written");

    let bad = s.0.join("not.zip");
    std::fs::write(&bad, b"this is no archive").unwrap();
    let r = s.import(&bad, &[]);
    assert!(r.is_error && r.text.contains("not a ZIP archive"), "{}", r.text);
}

#[test]
fn archive_paths_cannot_escape_target_directory() {
    let s = Scratch::new("escape");
    let fp = footprint("evil", "");
    let good = footprint("good", "");
    let absolute = s.0.join("absolute.kicad_mod").to_string_lossy().into_owned();
    for name in ["../../evil.kicad_mod", "a/../../evil.kicad_mod", "..\\..\\evil.kicad_mod", "/evil.kicad_mod", "C:/evil.kicad_mod", &absolute] {
        let zip = s.archive(&[("good.kicad_mod", &good), (name, &fp)]);
        let before = s.files();
        let r = s.import(&zip, &[]);
        assert!(r.is_error && r.text.contains("unsafe path"), "{name}: {}", r.text);
        assert_eq!(s.files(), before, "{name}: something was written");
    }
    // A name inside a footprint file never becomes a path: the file's own name is used.
    let lying = footprint("../../escaped", "");
    let zip = s.archive(&[("fine.kicad_mod", &lying)]);
    let r = s.import(&zip, &[]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(s.files(), ["package.zip", "project/board.kicad_pcb", "project/fp-lib-table", "project/lib.pretty/fine.kicad_mod"]);
}

#[test]
fn archive_sizes_are_limited_and_checked() {
    let s = Scratch::new("sizes");
    let fp = footprint("a", "");
    let path = s.0.join("package.zip");
    // Offsets of the fields of the one central directory record.
    let patched = |field: usize, value: u32| {
        let mut bytes = zip(&[("a.kicad_mod", &fp)], false);
        let at = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap() + field;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    for (bytes, why) in [
        (patched(24, 0x4000_0000), "too large"),
        (patched(24, 3), "size"),
        (patched(16, 0), "checksum"),
        (patched(20, 0x00ff_ffff), "truncated"),
        (patched(42, 0x00ff_ffff), "truncated"),
    ] {
        std::fs::write(&path, bytes).unwrap();
        let r = s.import(&path, &[]);
        assert!(r.is_error && r.text.contains(why), "{why}: {}", r.text);
    }
    assert!(!s.library().join("a.kicad_mod").exists());
}

#[test]
fn layout_rows_of_the_user_come_first() {
    let s = Scratch::new("layouts");
    let user = s.0.join("package_layouts.toml");
    std::fs::write(
        &user,
        "[keys]\npart_number = [\"ordering code\"]\n\n[[layout]]\nname = \"mine\"\nfootprint = [\"land/*.fp\"]\nformat = \"kicad\"\nmodel = [\"body/*.bin\"]\nmetadata = [\"*.ini\"]\n",
    )
    .unwrap();
    let table = LayoutTable::with_user(Some(&user)).unwrap();
    let (mine, other) = (footprint("chosen", ""), footprint("other", ""));
    let zip = s.archive(&[("other.kicad_mod", &other), ("land/chosen.fp", &mine), ("body/x.bin", STEP), ("meta.ini", b"[part]\nOrdering Code=\"Z9\"\n")]);
    let library = PrettyLibrary::open(s.library());
    let none = |format: &str, _: &Path| -> Result<Vec<ForeignFootprint>, LibError> { Err(LibError::Parse(format!("no reader for {format}"))) };
    let request = ImportRequest {
        archive: &zip,
        library: &library,
        model_dir: "${LIB}/",
        overwrite: false,
        max_bytes: package::MAX_OUTPUT_BYTES,
        layouts: &table,
        foreign: &none,
    };
    let report = package::import_package(&request).unwrap();
    assert_eq!(report.layout, "mine");
    assert_eq!(library.list().unwrap(), ["chosen"]);
    assert_eq!(library.load("chosen").unwrap().prop("Manufacturer Part Number"), Some("Z9"));
    assert_eq!(models(&s.library().join("chosen.kicad_mod")), ["${LIB}/chosen.bin"]);

    std::fs::write(&user, "[[layout]]\nname = 3\n").unwrap();
    assert!(LayoutTable::with_user(Some(&user)).is_err());
    assert_eq!(LayoutTable::with_user(Some(&s.0.join("absent.toml"))).unwrap(), LayoutTable::builtin());
}
