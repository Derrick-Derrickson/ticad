//! Import of foreign footprint libraries into native libraries (T3.158, REQ_LIB_084,
//! REQ_LIB_085).
//!
//! Fixture provenance: the Eagle and Allegro libraries and the Altium compound files are written
//! by these tests, in the forms the readers of T3.101 to T3.103 accept; the PADS decals are the
//! checked-in `fixtures/pads` files of T3.103.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ticad_core::jobs::Jobs;
use ticad_interop::lib_allegro::AllegroLibrary;
use ticad_interop::lib_altium::AltiumLibrary;
use ticad_interop::lib_eagle::EagleLibrary;
use ticad_interop::lib_migrate::{MigrateOptions, SourceFormat, migrate, migrate_with};
use ticad_interop::lib_pads::PadsLibrary;
use ticad_interop::loss::LossKind;
use ticad_lib::{Library, PrettyLibrary};
use ticad_model::{Footprint, GraphicGeom};
use ticad_model::par::NoCtx;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-migrate-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

fn lbr(packages: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE eagle SYSTEM "eagle.dtd">
<eagle version="9.6.2">
<drawing>
<layers>
<layer number="1" name="Top" color="4" fill="1" visible="yes" active="yes"/>
<layer number="21" name="tPlace" color="7" fill="1" visible="yes" active="yes"/>
<layer number="100" name="Mystery" color="7" fill="1" visible="yes" active="yes"/>
</layers>
<library>
<packages>
{packages}
</packages>
</library>
</drawing>
</eagle>
"#
    )
}

const R0603: &str = r#"<package name="R0603">
<description>Resistor 0603</description>
<smd name="1" x="-0.8" y="0" dx="0.8" dy="0.9" layer="1"/>
<smd name="2" x="0.8" y="0" dx="0.8" dy="0.9" layer="1" roundness="50" rot="R90"/>
<wire x1="-1.5" y1="1" x2="1.5" y2="1" width="0.127" layer="21"/>
<circle x="0" y="0" radius="0.3" width="0.1" layer="21"/>
<text x="-1.5" y="1.5" size="1" layer="21" ratio="10">&gt;NAME</text>
<text x="-1.5" y="-1.5" size="0.8" layer="21">&gt;VALUE</text>
</package>"#;

const DIP2: &str = r#"<package name="DIP/2">
<pad name="1" x="0" y="0" drill="0.8" diameter="1.6" shape="square"/>
<pad name="2" x="2.54" y="0" drill="0.8" diameter="1.6" shape="long" rot="R90"/>
</package>"#;

const LOSSY: &str = r#"<package name="LOSSY">
<smd name="A" x="0" y="0" dx="1" dy="1" layer="1"/>
<wire x1="0" y1="0" x2="1" y2="0" width="0.1" layer="100"/>
<wire x1="0" y1="2" x2="1" y2="2" width="0.1" layer="21" style="longdash"/>
<dimension x1="0" y1="0" x2="1" y2="0" x3="0.5" y3="1" textsize="1"/>
</package>"#;

const PIN_HEAD: &str = "A!SYM_NAME!DRAWING_UNITS!PIN_NUMBER!PIN_X!PIN_Y!PAD_SHAPE_NAME!PAD_WIDTH!PAD_HEIGHT!PIN_ROTATION!DRILL_HOLE_SIZE!DRILL_HOLE_PLATING!SUBCLASS!";
const GFX_HEAD: &str = "A!SYM_NAME!DRAWING_UNITS!CLASS!SUBCLASS!GRAPHIC_DATA_NAME!GRAPHIC_DATA_1!GRAPHIC_DATA_2!GRAPHIC_DATA_3!GRAPHIC_DATA_4!GRAPHIC_DATA_5!GRAPHIC_DATA_6!GRAPHIC_DATA_7!GRAPHIC_DATA_8!GRAPHIC_DATA_9!GRAPHIC_DATA_10!";

fn allegro() -> String {
    [
        PIN_HEAD,
        "S!SOIC2!MILS!1!-50!0!RECTANGLE!60!24!0!!!TOP!",
        "S!SOIC2!MILS!2!50!0!RECTANGLE!60!24!0!!!TOP!",
        "S!HDR1!MM!1!0!0!CIRCLE!1.7!1.7!0!1.0!PLATED!TOP!",
        GFX_HEAD,
        "S!SOIC2!MILS!PACKAGE GEOMETRY!SILKSCREEN_TOP!LINE!-100!80!100!80!8!!!!!!!",
        "S!HDR1!MM!PACKAGE GEOMETRY!MYSTERY_LAYER!LINE!0!0!1!1!0.1!!!!!",
        "",
    ]
    .join("\n")
}

/// A compound file (version 3, 512-byte sectors, no mini stream) of `streams`, each named
/// `"Stream"` or `"Storage/Stream"`.
fn cfb(streams: &[(String, Vec<u8>)]) -> Vec<u8> {
    const END: u32 = 0xFFFF_FFFE;
    const FREE: u32 = 0xFFFF_FFFF;
    const FATSECT: u32 = 0xFFFF_FFFD;
    struct Ent {
        name: String,
        kind: u8,
        right: u32,
        child: u32,
        start: u32,
        size: u32,
    }
    let ent = |name: &str, kind: u8, start: u32, size: u32| Ent { name: name.to_owned(), kind, right: FREE, child: FREE, start, size };
    let mut storages: Vec<&str> = Vec::new();
    for (path, _) in streams {
        if let Some((s, _)) = path.split_once('/')
            && !storages.contains(&s)
        {
            storages.push(s);
        }
    }
    let mut ents = vec![ent("Root Entry", 5, END, 0)];
    ents.extend(storages.iter().map(|s| ent(s, 1, 0, 0)));
    let mut sectors: Vec<[u8; 512]> = Vec::new();
    let mut fat: Vec<u32> = Vec::new();
    let chain = |fat: &mut Vec<u32>, count: usize| {
        for k in 0..count {
            let next = u32::try_from(fat.len() + 1).unwrap();
            fat.push(if k + 1 == count { END } else { next });
        }
    };
    let mut parents: Vec<usize> = Vec::new();
    for (path, bytes) in streams {
        let (parent, name) = match path.split_once('/') {
            Some((s, n)) => (storages.iter().position(|x| *x == s).unwrap() + 1, n),
            None => (0, path.as_str()),
        };
        let start = if bytes.is_empty() { END } else { u32::try_from(sectors.len()).unwrap() };
        for chunk in bytes.chunks(512) {
            let mut sec = [0u8; 512];
            sec[..chunk.len()].copy_from_slice(chunk);
            sectors.push(sec);
        }
        chain(&mut fat, bytes.len().div_ceil(512));
        ents.push(ent(name, 2, start, u32::try_from(bytes.len()).unwrap()));
        parents.push(parent);
    }
    // Siblings are a right-linked chain under their parent.
    for parent in 0..=storages.len() {
        let mut kids: Vec<usize> = if parent == 0 { (1..=storages.len()).collect() } else { Vec::new() };
        kids.extend(parents.iter().enumerate().filter(|(_, p)| **p == parent).map(|(i, _)| 1 + storages.len() + i));
        if let Some(&first) = kids.first() {
            ents[parent].child = u32::try_from(first).unwrap();
            for w in kids.windows(2) {
                ents[w[0]].right = u32::try_from(w[1]).unwrap();
            }
        }
    }
    let dir_start = u32::try_from(sectors.len()).unwrap();
    for four in ents.chunks(4) {
        let mut sec = [0u8; 512];
        for (i, b) in sec.chunks_mut(128).enumerate() {
            b[68..80].copy_from_slice(&[0xFF; 12]);
            let Some(e) = four.get(i) else { continue };
            let units: Vec<u16> = e.name.encode_utf16().collect();
            for (k, u) in units.iter().enumerate() {
                b[k * 2..k * 2 + 2].copy_from_slice(&u.to_le_bytes());
            }
            b[64..66].copy_from_slice(&u16::try_from((units.len() + 1) * 2).unwrap().to_le_bytes());
            b[66] = e.kind;
            b[67] = 1;
            b[72..76].copy_from_slice(&e.right.to_le_bytes());
            b[76..80].copy_from_slice(&e.child.to_le_bytes());
            b[116..120].copy_from_slice(&e.start.to_le_bytes());
            b[120..124].copy_from_slice(&e.size.to_le_bytes());
        }
        sectors.push(sec);
    }
    chain(&mut fat, ents.len().div_ceil(4));
    let mut fat_count = 1;
    while sectors.len() + fat_count > fat_count * 128 {
        fat_count += 1;
    }
    let fat_start = sectors.len();
    fat.extend(std::iter::repeat_n(FATSECT, fat_count));
    fat.resize(fat_count * 128, FREE);

    let mut out = vec![0u8; 512];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    for (at, v) in [(0x18, 0x3Eu16), (0x1A, 3), (0x1C, 0xFFFE), (0x1E, 9), (0x20, 6)] {
        out[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    for (at, v) in [(0x2C, u32::try_from(fat_count).unwrap()), (0x30, dir_start), (0x38, 0), (0x3C, END), (0x44, END)] {
        out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    for i in 0..109 {
        let v = if i < fat_count { u32::try_from(fat_start + i).unwrap() } else { FREE };
        out[0x4C + i * 4..0x50 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    sectors.iter().for_each(|s| out.extend_from_slice(s));
    fat.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    out
}

/// A block with a `u32` length in front.
fn block(bytes: &[u8]) -> Vec<u8> {
    let mut v = u32::try_from(bytes.len()).unwrap().to_le_bytes().to_vec();
    v.extend_from_slice(bytes);
    v
}

fn pascal(s: &str) -> Vec<u8> {
    let mut v = vec![u8::try_from(s.len()).unwrap()];
    v.extend_from_slice(s.as_bytes());
    v
}

/// A pad record on the top layer; lengths in mil.
fn altium_pad(name: &str, x: f64) -> Vec<u8> {
    let units = |mil: f64| ((mil * 10_000.0).round() as i32).to_le_bytes();
    let mut body = vec![1u8, 0, 0];
    for v in [-1i16, -1, -1, 0, 0] {
        body.extend_from_slice(&v.to_le_bytes());
    }
    for v in [x, 0.0, 30.0, 40.0, 30.0, 40.0, 30.0, 40.0, 0.0] {
        body.extend_from_slice(&units(v));
    }
    body.extend_from_slice(&[2, 2, 2]);
    body.extend_from_slice(&0.0f64.to_le_bytes());
    body.push(1);
    let mut r = vec![0x02];
    for b in [pascal(name), Vec::new(), Vec::new(), Vec::new(), body, Vec::new()] {
        r.extend_from_slice(&block(&b));
    }
    r
}

/// A record of type `rtype`.
fn altium_record(rtype: u8, body: &[u8]) -> Vec<u8> {
    let mut r = vec![rtype];
    r.extend_from_slice(&block(body));
    r
}

fn pcblib(footprints: &[(&str, Vec<Vec<u8>>)]) -> Vec<u8> {
    let props = |text: String| block(format!("{text}\0").as_bytes());
    let mut streams = vec![("FileHeader".to_owned(), b"PCB 6.0 Binary Library File".to_vec())];
    for (name, records) in footprints {
        streams.push((format!("{name}/Parameters"), props(format!("|PATTERN={name}|DESCRIPTION=Altium {name}|"))));
        let mut data = block(&pascal(name));
        records.iter().for_each(|r| data.extend_from_slice(r));
        streams.push((format!("{name}/Data"), data));
    }
    cfb(&streams)
}

fn chip_pcblib() -> Vec<u8> {
    pcblib(&[("CHIP", vec![altium_pad("1", -30.0), altium_pad("2", 30.0)])])
}

fn odd_pcblib() -> Vec<u8> {
    // A via and a record of an unknown type beside a pad.
    pcblib(&[("ODD", vec![altium_pad("A", 0.0), altium_record(0x03, &[0; 8]), altium_record(0x7F, &[1, 2, 3])])])
}

fn pads_fixture(dir: &Path) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pads/lcore2_decals_v9.d");
    write(dir, "decals.d", &std::fs::read(src).unwrap())
}

/// One source of every format: the file, and its reader.
fn sources(dir: &Path) -> Vec<(&'static str, PathBuf, Box<dyn Library<Footprint>>)> {
    let eagle = write(dir, "parts.lbr", lbr(&format!("{R0603}\n{DIP2}")).as_bytes());
    let pcb = write(dir, "chips.PcbLib", &chip_pcblib());
    // An IntLib is a compound file with a PcbLib in a stream of its own.
    let int = write(dir, "all.IntLib", &cfb(&[("PCBLib/0.pcblib".to_owned(), chip_pcblib())]));
    let pads = pads_fixture(dir);
    let alg = write(dir, "symbols.txt", allegro().as_bytes());
    vec![
        ("eagle", eagle.clone(), Box::new(EagleLibrary::open(eagle))),
        ("pcblib", pcb.clone(), Box::new(AltiumLibrary::open(pcb))),
        ("intlib", int.clone(), Box::new(AltiumLibrary::open(int))),
        ("pads", pads.clone(), Box::new(PadsLibrary::open(pads))),
        ("allegro", alg.clone(), Box::new(AllegroLibrary::open(alg))),
    ]
}

/// The name a footprint of the source has in the native library.
fn native(name: &str) -> String {
    name.replace('/', "_")
}

/// A footprint without the ids the native format gives the texts of its fields.
fn without_ids(mut footprint: Footprint) -> Footprint {
    for g in &mut footprint.graphics {
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.uuid.clear();
        }
        g.uuid.clear();
    }
    footprint
}

/// Every file under `dir` with its bytes, by path relative to it.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(p.strip_prefix(dir).unwrap().display().to_string(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

// req: REQ_LIB_084
#[test]
fn req_lib_084_eagle_altium_pads_allegro_libraries_imported_to_native() {
    let tmp = tmp_dir("imported");
    for (tag, path, source) in sources(&tmp.0) {
        let before = std::fs::read(&path).unwrap();
        let target = tmp.0.join(format!("{tag}.pretty"));
        let done = migrate_with(&path, &target, &MigrateOptions::default(), &NoCtx).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let want: Vec<String> = source.list().unwrap().iter().map(|n| native(n)).collect();
        assert!(!want.is_empty(), "{tag}");
        assert_eq!(done.imported, want, "{tag}: {}", done.log.to_text());
        let lib = PrettyLibrary::open(&target);
        let mut listed = lib.list().unwrap();
        listed.sort();
        let mut sorted = want.clone();
        sorted.sort();
        assert_eq!(listed, sorted, "{tag}");
        for n in &want {
            assert!(!lib.load(n).unwrap().pads.is_empty(), "{tag}: {n}");
        }
        // Nothing but footprint files is left in the library, and the source is as it was.
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), want.len(), "{tag}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{tag}");
    }
    // A format given by the caller is used as it is.
    let path = write(&tmp.0, "noext", lbr(R0603).as_bytes());
    let options = MigrateOptions { format: Some(SourceFormat::Eagle), ..MigrateOptions::default() };
    assert_eq!(migrate_with(&path, &tmp.0.join("given.pretty"), &options, &NoCtx).unwrap().imported, ["R0603"]);
    let junk = write(&tmp.0, "junk.bin", b"not a library");
    assert!(migrate(&junk, &tmp.0.join("junk.pretty")).is_err());
    assert!(!tmp.0.join("junk.pretty").exists(), "a source that cannot be read leaves nothing behind");
}

// req: REQ_LIB_084
#[test]
fn req_lib_084_imported_footprints_reload_equal() {
    let tmp = tmp_dir("reload");
    for (tag, path, source) in sources(&tmp.0) {
        let target = tmp.0.join(format!("{tag}.pretty"));
        migrate(&path, &target).unwrap();
        let lib = PrettyLibrary::open(&target);
        for name in source.list().unwrap() {
            let mut want = source.load(&name).unwrap();
            want.lib_id = native(&name);
            let got = lib.load(&native(&name)).unwrap();
            // The reference and the value are properties of the native footprint.
            assert!(got.fields.iter().any(|f| f.name == "Reference" && f.text == want.reference), "{tag}: {name}");
            assert_eq!(without_ids(got), without_ids(want), "{tag}: {name}");
        }
    }
}

// req: REQ_LIB_085
#[test]
fn req_lib_085_loss_log_lists_each_dropped_item_with_reason() {
    let tmp = tmp_dir("loss");
    let dir = &tmp.0;
    // Eagle: two dropped items, one approximated, and a name that is not a file name.
    let path = write(dir, "parts.lbr", lbr(&format!("{R0603}\n{LOSSY}\n{DIP2}")).as_bytes());
    let target = dir.join("Mine.pretty");
    let done = migrate_with(&path, &target, &MigrateOptions::default(), &NoCtx).unwrap();
    let log = done.log;
    let found = |kind: LossKind, footprint: &str, item: &str, why: &str| {
        log.entries().iter().any(|e| {
            e.kind == kind
                && e.item == item
                && e.location.path.as_deref().is_some_and(|p| p.starts_with(&format!("{footprint}/")))
                && e.reason.contains(why)
        })
    };
    assert!(found(LossKind::DroppedObject, "LOSSY", "wire", "Mystery"), "{}", log.to_text());
    assert!(found(LossKind::DroppedObject, "LOSSY", "dimension", ""), "{}", log.to_text());
    assert!(found(LossKind::ApproximatedObject, "LOSSY", "wire", "longdash"), "{}", log.to_text());
    assert!(found(LossKind::ApproximatedObject, "DIP/2", "name", "DIP_2"), "{}", log.to_text());
    assert!(log.entries().iter().all(|e| !e.reason.is_empty()));
    // Sorted by footprint, then item.
    let order: Vec<(String, String)> = log
        .entries()
        .iter()
        .map(|e| (e.location.path.as_deref().unwrap().rsplit_once('/').unwrap().0.to_owned(), e.item.clone()))
        .collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
    // The log is written beside the target as text.
    assert_eq!(done.log_file.parent(), target.parent());
    assert_eq!(std::fs::read_to_string(&done.log_file).unwrap(), log.to_text());

    // Altium: a via and an unknown record.
    let path = write(dir, "odd.PcbLib", &odd_pcblib());
    let log = migrate(&path, &dir.join("Odd.pretty")).unwrap();
    assert_eq!(log.len(), 2, "{}", log.to_text());
    assert!(log.to_text().contains("ODD/via"), "{}", log.to_text());
    assert!(log.to_text().contains("0x7f"), "{}", log.to_text());

    // Allegro: a binary symbol file is a footprint that is not carried over.
    let sym = dir.join("symbols");
    std::fs::create_dir(&sym).unwrap();
    write(&sym, "export.txt", allegro().as_bytes());
    write(&sym, "QFP44.psm", b"\x00\x0e binary \x00");
    let done = migrate_with(&sym, &dir.join("Alg.pretty"), &MigrateOptions::default(), &NoCtx).unwrap();
    assert_eq!(done.imported, ["HDR1", "SOIC2"]);
    let text = done.log.to_text();
    assert!(text.contains("QFP44/footprint") && text.contains("extracta"), "{text}");
    assert!(text.contains("MYSTERY_LAYER"), "{text}");

    // A footprint the library has already is kept unless overwriting, and the log says so.
    let path = write(dir, "one.lbr", lbr(R0603).as_bytes());
    let kept = std::fs::read(target.join("R0603.kicad_mod")).unwrap();
    std::fs::write(target.join("R0603.kicad_mod"), [&kept[..], b"\n"].concat()).unwrap();
    let done = migrate_with(&path, &target, &MigrateOptions::default(), &NoCtx).unwrap();
    assert!(done.imported.is_empty());
    assert!(done.log.to_text().contains("already has"), "{}", done.log.to_text());
    assert_eq!(std::fs::read(target.join("R0603.kicad_mod")).unwrap().len(), kept.len() + 1);
    let options = MigrateOptions { overwrite: true, ..MigrateOptions::default() };
    let done = migrate_with(&path, &target, &options, &NoCtx).unwrap();
    assert_eq!(done.imported, ["R0603"]);
    assert!(done.log.is_empty(), "{}", done.log.to_text());
    assert_eq!(std::fs::read(target.join("R0603.kicad_mod")).unwrap(), kept);

    // Names that differ in case only, or that become the same, get a file each.
    let twins = R0603.replace("R0603", "r0603");
    let path = write(dir, "twins.lbr", lbr(&format!("{R0603}\n{twins}")).as_bytes());
    let done = migrate_with(&path, &dir.join("Twins.pretty"), &MigrateOptions::default(), &NoCtx).unwrap();
    assert_eq!(done.imported, ["R0603", "r0603_2"]);
    assert!(done.log.to_text().contains("r0603_2"), "{}", done.log.to_text());
}

// req: REQ_LIB_085
#[test]
fn req_lib_085_clean_import_has_empty_log() {
    let tmp = tmp_dir("clean");
    let eagle = write(&tmp.0, "clean.lbr", lbr(R0603).as_bytes());
    let pcb = write(&tmp.0, "chips.PcbLib", &chip_pcblib());
    // The decals without the last one, a hole whose stack has no copper size.
    let all = std::fs::read_to_string(pads_fixture(&tmp.0)).unwrap();
    let pads = write(&tmp.0, "clean.d", format!("{}*END*\n", &all[..all.find("HOLE2            M").unwrap()]).as_bytes());
    for (path, lib) in [(eagle, "Eagle"), (pcb, "Altium"), (pads, "Pads")] {
        let done = migrate_with(&path, &tmp.0.join(format!("{lib}.pretty")), &MigrateOptions::default(), &NoCtx).unwrap();
        assert!(done.log.is_empty(), "{lib}: {}", done.log.to_text());
        assert!(!done.imported.is_empty(), "{lib}");
        assert_eq!(std::fs::read_to_string(&done.log_file).unwrap(), "", "{lib}");
    }
}

#[test]
fn migrate_errors_name_the_target_and_not_the_staging_directory() {
    let tmp = tmp_dir("errors");
    // Too long for a file name, so the footprint cannot be written.
    let long = "L".repeat(300);
    let path = write(&tmp.0, "long.lbr", lbr(&R0603.replace("R0603", &long)).as_bytes());
    let target = tmp.0.join("Long.pretty");
    let run = || migrate(&path, &target).unwrap().to_text();
    let text = run();
    assert!(text.contains("not written") && text.contains(&target.display().to_string()), "{text}");
    assert!(!text.contains(".import-"), "{text}");
    assert_eq!(run(), text);

    let missing = tmp.0.join("missing.lbr");
    let error = migrate(&missing, &target).unwrap_err().to_string();
    assert_eq!(error.matches(&missing.display().to_string()).count(), 1, "{error}");
}

#[test]
fn migrate_identical_at_1_and_8_threads() {
    let run = |threads: usize| {
        let tmp = tmp_dir(&format!("threads-{threads}"));
        let many: Vec<String> = (0..40).map(|i| LOSSY.replace("\"LOSSY\"", &format!("\"P{i:02}\""))).collect();
        let lossy = write(&tmp.0, "many.lbr", lbr(&format!("{}\n{R0603}\n{DIP2}", many.join("\n"))).as_bytes());
        let mut inputs: Vec<(String, PathBuf)> = sources(&tmp.0).into_iter().map(|(tag, p, _)| (tag.to_owned(), p)).collect();
        inputs.push(("many".to_owned(), lossy));
        let out = tmp.0.join("out");
        let jobs = Jobs::new(threads);
        let logs: Vec<String> = inputs
            .iter()
            .map(|(tag, path)| {
                let target = out.join(format!("{tag}.pretty"));
                jobs.install(|| migrate(path, &target)).unwrap().to_text()
            })
            .collect();
        (logs, tree(&out))
    };
    let (one, eight) = (run(1), run(8));
    assert_eq!(one.0, eight.0);
    assert_eq!(one.1, eight.1);
    assert!(!one.1.is_empty());
}
