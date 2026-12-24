//! Altium `.PcbLib` and `.IntLib` library reader (T3.102, REQ_LIB_082).
//!
//! Fixture provenance: no Altium file is checked in. The fixtures are built by this test: a
//! small compound-file writer (version 3, 512-byte sectors, no mini stream) and encoders for the
//! footprint records, laid out as the `.PcbDoc` record decoders of `ticad-interop` read them
//! (and as KiCad's Altium reader documents them). The `.IntLib` form is assumed from the
//! structure published by library extraction tools: a compound file with PcbLib files in streams
//! under `PCBLib/`, stored as they are or deflated after one leading byte.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use ticad_interop::lib_altium::AltiumLibrary;
use ticad_interop::loss::LossKind;
use ticad_lib::{LibError, Library};
use ticad_model::{GraphicGeom, LayerId, PadKind, PadShape, Point, Shape};

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-altium-lib-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

// ---------------------------------------------------------------------------------------------
// Compound file writer
// ---------------------------------------------------------------------------------------------

const END: u32 = 0xFFFF_FFFE;
const FREE: u32 = 0xFFFF_FFFF;
const FATSECT: u32 = 0xFFFF_FFFD;

struct DirEnt {
    name: String,
    kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u32,
}

impl DirEnt {
    fn bytes(&self) -> [u8; 128] {
        let mut b = [0u8; 128];
        let units: Vec<u16> = self.name.encode_utf16().collect();
        for (i, u) in units.iter().enumerate() {
            b[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        let name_len = if self.kind == 0 { 0 } else { (units.len() + 1) * 2 };
        b[64..66].copy_from_slice(&(name_len as u16).to_le_bytes());
        b[66] = self.kind;
        b[67] = 1;
        b[68..72].copy_from_slice(&self.left.to_le_bytes());
        b[72..76].copy_from_slice(&self.right.to_le_bytes());
        b[76..80].copy_from_slice(&self.child.to_le_bytes());
        b[116..120].copy_from_slice(&self.start.to_le_bytes());
        b[120..124].copy_from_slice(&self.size.to_le_bytes());
        b
    }
}

/// A compound file of `streams` (`"Storage/Stream"` or `"Stream"`; one level of storages).
fn cfb(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    // Directory: root, then the storages, then the streams.
    let mut storages: Vec<String> = Vec::new();
    for (path, _) in streams {
        if let Some((s, _)) = path.split_once('/')
            && !storages.iter().any(|x| x == s)
        {
            storages.push(s.to_owned());
        }
    }
    let mut ents = vec![DirEnt { name: "Root Entry".into(), kind: 5, left: FREE, right: FREE, child: FREE, start: END, size: 0 }];
    for s in &storages {
        ents.push(DirEnt { name: s.clone(), kind: 1, left: FREE, right: FREE, child: FREE, start: 0, size: 0 });
    }
    let mut data_sectors: Vec<Vec<u8>> = Vec::new();
    let mut fat: Vec<u32> = Vec::new();
    let mut stream_ids: Vec<(Option<usize>, usize)> = Vec::new();
    for (path, bytes) in streams {
        let (parent, name) = match path.split_once('/') {
            Some((s, n)) => (Some(storages.iter().position(|x| x == s).unwrap() + 1), n),
            None => (None, *path),
        };
        let start = if bytes.is_empty() {
            END
        } else {
            let first = data_sectors.len() as u32;
            let count = bytes.len().div_ceil(512);
            for k in 0..count {
                let mut sec = vec![0u8; 512];
                let chunk = &bytes[k * 512..bytes.len().min((k + 1) * 512)];
                sec[..chunk.len()].copy_from_slice(chunk);
                data_sectors.push(sec);
                fat.push(if k + 1 == count { END } else { first + k as u32 + 1 });
            }
            first
        };
        ents.push(DirEnt { name: name.to_owned(), kind: 2, left: FREE, right: FREE, child: FREE, start, size: bytes.len() as u32 });
        stream_ids.push((parent, ents.len() - 1));
    }
    // Siblings are a right-linked chain under each parent.
    let link = |ents: &mut Vec<DirEnt>, parent: usize, kids: Vec<usize>| {
        if let Some(&first) = kids.first() {
            ents[parent].child = first as u32;
            for w in kids.windows(2) {
                ents[w[0]].right = w[1] as u32;
            }
        }
    };
    let top_storages: Vec<usize> = (1..=storages.len()).collect();
    let mut top: Vec<usize> = top_storages.clone();
    top.extend(stream_ids.iter().filter(|(p, _)| p.is_none()).map(|(_, e)| *e));
    link(&mut ents, 0, top);
    for (i, _) in storages.iter().enumerate() {
        let kids = stream_ids.iter().filter(|(p, _)| *p == Some(i + 1)).map(|(_, e)| *e).collect();
        link(&mut ents, i + 1, kids);
    }
    // Directory sectors, four entries each.
    let dir_start = data_sectors.len() as u32;
    let dir_count = ents.len().div_ceil(4);
    for k in 0..dir_count {
        let mut sec = Vec::new();
        for i in 0..4 {
            match ents.get(k * 4 + i) {
                Some(e) => sec.extend_from_slice(&e.bytes()),
                None => sec.extend_from_slice(
                    &DirEnt { name: String::new(), kind: 0, left: FREE, right: FREE, child: FREE, start: 0, size: 0 }.bytes(),
                ),
            }
        }
        data_sectors.push(sec);
        fat.push(if k + 1 == dir_count { END } else { dir_start + k as u32 + 1 });
    }
    // FAT sectors.
    let mut fat_count = 1;
    while (data_sectors.len() + fat_count) > fat_count * 128 {
        fat_count += 1;
    }
    let fat_start = data_sectors.len() as u32;
    fat.extend(std::iter::repeat_n(FATSECT, fat_count));
    fat.resize(fat_count * 128, FREE);

    let mut out = vec![0u8; 512];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    out[0x18..0x1A].copy_from_slice(&0x3Eu16.to_le_bytes());
    out[0x1A..0x1C].copy_from_slice(&3u16.to_le_bytes());
    out[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes());
    out[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes());
    out[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    out[0x2C..0x30].copy_from_slice(&(fat_count as u32).to_le_bytes());
    out[0x30..0x34].copy_from_slice(&dir_start.to_le_bytes());
    out[0x38..0x3C].copy_from_slice(&0u32.to_le_bytes());
    out[0x3C..0x40].copy_from_slice(&END.to_le_bytes());
    out[0x44..0x48].copy_from_slice(&END.to_le_bytes());
    for i in 0..109 {
        let v = if i < fat_count { fat_start + i as u32 } else { FREE };
        out[0x4C + i * 4..0x50 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    for s in &data_sectors {
        out.extend_from_slice(s);
    }
    for v in &fat {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Footprint record encoders (units: mil in, Altium internal units out)
// ---------------------------------------------------------------------------------------------

const TOP: u8 = 1;
const BOTTOM: u8 = 32;
const TOP_OVERLAY: u8 = 33;
const KEEPOUT: u8 = 56;
const MECH1: u8 = 57;
const MECH15: u8 = 71;
const MULTILAYER: u8 = 74;

fn u(mil: f64) -> i32 {
    (mil * 10_000.0).round() as i32
}

fn common(layer: u8) -> Vec<u8> {
    let mut b = vec![layer, 0, 0];
    for v in [-1i16, -1, -1, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

fn i32s(b: &mut Vec<u8>, vals: &[f64]) {
    for v in vals {
        b.extend_from_slice(&u(*v).to_le_bytes());
    }
}

fn record(rtype: u8, body: &[u8]) -> Vec<u8> {
    let mut r = vec![rtype];
    r.extend_from_slice(&(body.len() as u32).to_le_bytes());
    r.extend_from_slice(body);
    r
}

fn track(layer: u8, x1: f64, y1: f64, x2: f64, y2: f64, width: f64) -> Vec<u8> {
    let mut b = common(layer);
    i32s(&mut b, &[x1, y1, x2, y2, width]);
    record(0x04, &b)
}

fn arc(layer: u8, cx: f64, cy: f64, r: f64, a0: f64, a1: f64, width: f64) -> Vec<u8> {
    let mut b = common(layer);
    i32s(&mut b, &[cx, cy, r]);
    b.extend_from_slice(&a0.to_le_bytes());
    b.extend_from_slice(&a1.to_le_bytes());
    i32s(&mut b, &[width]);
    record(0x01, &b)
}

fn fill(layer: u8, x1: f64, y1: f64, x2: f64, y2: f64, rot: f64) -> Vec<u8> {
    let mut b = common(layer);
    i32s(&mut b, &[x1, y1, x2, y2]);
    b.extend_from_slice(&rot.to_le_bytes());
    record(0x06, &b)
}

fn region(layer: u8, pts: &[(f64, f64)]) -> Vec<u8> {
    let mut b = common(layer);
    // The 18-byte header: the 13 common bytes, one byte, the hole count, two bytes.
    b.push(0);
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 2]);
    let props = b"|KIND=0|\0";
    b.extend_from_slice(&(props.len() as u32).to_le_bytes());
    b.extend_from_slice(props);
    b.extend_from_slice(&(pts.len() as u32).to_le_bytes());
    for (x, y) in pts {
        b.extend_from_slice(&f64::from(u(*x)).to_le_bytes());
        b.extend_from_slice(&f64::from(u(*y)).to_le_bytes());
    }
    record(0x0B, &b)
}

fn sub(bytes: &[u8]) -> Vec<u8> {
    let mut v = (bytes.len() as u32).to_le_bytes().to_vec();
    v.extend_from_slice(bytes);
    v
}

struct PadSpec {
    name: &'static str,
    layer: u8,
    x: f64,
    y: f64,
    size: (f64, f64),
    hole: f64,
    shape: u8,
    rot: f64,
    plated: bool,
    /// Slot length in mil.
    slot: Option<f64>,
}

fn pad(s: &PadSpec) -> Vec<u8> {
    let mut name = vec![s.name.len() as u8];
    name.extend_from_slice(s.name.as_bytes());
    let mut body = common(s.layer);
    i32s(&mut body, &[s.x, s.y, s.size.0, s.size.1, s.size.0, s.size.1, s.size.0, s.size.1, s.hole]);
    body.extend_from_slice(&[s.shape, s.shape, s.shape]);
    body.extend_from_slice(&s.rot.to_le_bytes());
    body.push(u8::from(s.plated));
    let mut s5 = Vec::new();
    if let Some(len) = s.slot {
        s5 = vec![0u8; 596];
        s5[262] = 2;
        s5[263..267].copy_from_slice(&u(len).to_le_bytes());
    }
    let mut r = vec![0x02];
    for block in [name.as_slice(), &[], &[], &[], &body, &s5] {
        r.extend_from_slice(&sub(block));
    }
    r
}

/// A text record whose body reaches the wide-string index (at 115) and uses `wide` for it.
fn text(layer: u8, x: f64, y: f64, height: f64, rot: f64, s: &str, wide: Option<i32>) -> Vec<u8> {
    let mut b = common(layer);
    i32s(&mut b, &[x, y, height]);
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&rot.to_le_bytes());
    b.push(0); // mirrored
    i32s(&mut b, &[height / 10.0]);
    b.extend_from_slice(&[0, 0]);
    b.resize(119, 0);
    b[115..119].copy_from_slice(&wide.unwrap_or(-1).to_le_bytes());
    let mut r = vec![0x05];
    r.extend_from_slice(&(b.len() as u32).to_le_bytes());
    r.extend_from_slice(&b);
    let mut pascal = vec![s.len() as u8];
    pascal.extend_from_slice(s.as_bytes());
    r.extend_from_slice(&sub(&pascal));
    r
}

fn props_stream(text: &str) -> Vec<u8> {
    let mut t = text.as_bytes().to_vec();
    t.push(0);
    sub(&t)
}

fn data_stream(name: &str, records: &[Vec<u8>]) -> Vec<u8> {
    let mut block = vec![name.len() as u8];
    block.extend_from_slice(name.as_bytes());
    let mut d = sub(&block);
    for r in records {
        d.extend_from_slice(r);
    }
    d
}

struct Fp {
    storage: String,
    pattern: String,
    descr: String,
    records: Vec<Vec<u8>>,
    wide: Option<String>,
}

fn fp(storage: &str, pattern: &str, descr: &str, records: Vec<Vec<u8>>) -> Fp {
    Fp { storage: storage.into(), pattern: pattern.into(), descr: descr.into(), records, wide: None }
}

fn pcblib(fps: &[Fp]) -> Vec<u8> {
    let mut streams: Vec<(String, Vec<u8>)> = vec![
        ("FileHeader".into(), b"PCB 6.0 Binary Library File".to_vec()),
        ("Library/Header".into(), 1u32.to_le_bytes().to_vec()),
        ("Library/Data".into(), props_stream("|KIND=Protel_Advanced_PCB_Library|VERSION=1.0|")),
    ];
    for f in fps {
        streams.push((format!("{}/Parameters", f.storage), props_stream(&format!("|PATTERN={}|HEIGHT=0mil|DESCRIPTION={}|", f.pattern, f.descr))));
        streams.push((format!("{}/Data", f.storage), data_stream(&f.pattern, &f.records)));
        if let Some(w) = &f.wide {
            streams.push((format!("{}/WideStrings", f.storage), props_stream(w)));
        }
    }
    let borrowed: Vec<(&str, Vec<u8>)> = streams.iter().map(|(p, d)| (p.as_str(), d.clone())).collect();
    cfb(&borrowed)
}

fn rect_pad(name: &'static str, x: f64) -> PadSpec {
    PadSpec { name, layer: TOP, x, y: 0.0, size: (30.0, 40.0), hole: 0.0, shape: 2, rot: 0.0, plated: true, slot: None }
}

const LONG_PATTERN: &str = "CAPC1608X90N_WITH_A_NAME_LONGER_THAN_31_CHARS";

fn standard_fps() -> Vec<Fp> {
    let r0603 = vec![
        pad(&rect_pad("1", -30.0)),
        pad(&PadSpec { shape: 9, rot: 90.0, ..rect_pad("2", 30.0) }),
        track(TOP_OVERLAY, -60.0, 40.0, 60.0, 40.0, 5.0),
        arc(TOP_OVERLAY, 0.0, 0.0, 20.0, 0.0, 90.0, 4.0),
        arc(TOP_OVERLAY, 0.0, 0.0, 10.0, 0.0, 360.0, 2.0),
        fill(MECH15, -70.0, -50.0, 70.0, 50.0, 0.0),
        region(MECH15, &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]),
        text(TOP_OVERLAY, -50.0, 60.0, 40.0, 0.0, ".Designator", None),
        text(TOP_OVERLAY, 0.0, -60.0, 30.0, 90.0, ".Comment", None),
        text(TOP_OVERLAY, 20.0, 60.0, 30.0, 0.0, "placeholder", Some(0)),
    ];
    let dip4 = vec![
        pad(&PadSpec { layer: MULTILAYER, size: (60.0, 60.0), hole: 32.0, shape: 2, ..rect_pad("1", 0.0) }),
        pad(&PadSpec { layer: MULTILAYER, size: (60.0, 60.0), hole: 32.0, shape: 1, ..rect_pad("2", 100.0) }),
        pad(&PadSpec { layer: MULTILAYER, size: (80.0, 60.0), hole: 32.0, shape: 1, slot: Some(60.0), ..rect_pad("3", 200.0) }),
        pad(&PadSpec { layer: MULTILAYER, size: (60.0, 60.0), hole: 32.0, shape: 3, ..rect_pad("4", 300.0) }),
        pad(&PadSpec { layer: MULTILAYER, size: (80.0, 80.0), hole: 48.0, shape: 1, plated: false, ..rect_pad("", 400.0) }),
        pad(&PadSpec { layer: BOTTOM, y: 100.0, ..rect_pad("B1", 0.0) }),
    ];
    let odd = vec![
        pad(&rect_pad("A", 0.0)),
        record(0x7F, &[1, 2, 3]),
        record(0x0C, &[0; 8]),
        record(0x03, &[0; 8]),
        track(KEEPOUT, 0.0, 0.0, 10.0, 0.0, 2.0),
        track(MECH1, 0.0, 0.0, 10.0, 0.0, 2.0),
        track(TOP_OVERLAY, 0.0, 0.0, 10.0, 0.0, 2.0),
    ];
    let mut long = fp("CAPC1608X90N_WITH_A_NAME_LO", LONG_PATTERN, "Capacitor", vec![pad(&rect_pad("1", 0.0))]);
    long.wide = Some("|ENCODEDTEXT0=72,105,33|".into());
    vec![fp("R0603", "R0603", "Resistor 0603 & friends", r0603), fp("DIP4", "DIP4", "Dual in-line", dip4), fp("ODD", "ODD", "", odd), long]
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn mil_nm(mil: f64) -> i64 {
    (mil * 25_400.0).round() as i64
}

fn close(a: Point, x_mil: f64, y_mil: f64) -> bool {
    (a.x - mil_nm(x_mil)).abs() <= 3 && (a.y - mil_nm(y_mil)).abs() <= 3
}

fn expected_names() -> Vec<&'static str> {
    let mut v = vec!["DIP4", "ODD", "R0603", LONG_PATTERN];
    v.sort();
    v
}

// req: REQ_LIB_082
#[test]
fn req_lib_082_altium_pcblib_listed_and_loaded_in_place() {
    let tmp = tmp_dir("listed");
    let path = write(&tmp.0, "test.PcbLib", &pcblib(&standard_fps()));
    let before = std::fs::read(&path).unwrap();

    // A library table entry of type Altium, as KiCad's fp-lib-table writes it.
    let table = ticad_sexpr::parse(&format!(
        "(fp_lib_table (lib (name \"altium_test\") (type \"Altium\") (uri \"{}\") (options \"\") (descr \"\")))",
        path.display()
    ))
    .unwrap();
    let entry = table.children("lib").next().unwrap();
    let lib = AltiumLibrary::from_table_entry(entry.child_str("type").unwrap(), entry.child_str("uri").unwrap()).unwrap();
    assert!(AltiumLibrary::from_table_entry("kicad", "x").is_err());

    assert!(lib.is_read_only());
    // The name is the footprint's pattern, not the shortened name of its storage.
    assert_eq!(lib.list().unwrap(), expected_names());
    let fp = lib.load("R0603").unwrap();
    assert_eq!(fp.lib_id, "R0603");
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.description, "Resistor 0603 & friends");
    assert_eq!(lib.load(LONG_PATTERN).unwrap().pads.len(), 1);
    assert!(matches!(lib.load("nope"), Err(LibError::NotFound(_))));

    // Read-only: save and delete refuse and the file is untouched.
    assert!(matches!(lib.save("R0603", &fp), Err(LibError::ReadOnly(_))));
    assert!(matches!(lib.delete("R0603"), Err(LibError::ReadOnly(_))));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // In place: an edit of the file shows on the next call, with no conversion step.
    let mut fps = standard_fps();
    fps.push(fp_extra());
    std::fs::write(&path, pcblib(&fps)).unwrap();
    assert!(lib.list().unwrap().contains(&"EXTRA".to_owned()));
    assert_eq!(std::fs::read_dir(&tmp.0).unwrap().count(), 1);
}

fn fp_extra() -> Fp {
    fp("EXTRA", "EXTRA", "", vec![pad(&rect_pad("1", 0.0))])
}

#[test]
fn altium_intlib_footprints_listed() {
    let tmp = tmp_dir("intlib");
    let first = pcblib(&standard_fps()[..2]);
    let second = pcblib(&[fp("R0603", "R0603", "second copy", vec![pad(&rect_pad("1", 0.0))]), fp_extra()]);
    let mut z = flate2::write::ZlibEncoder::new(vec![0x02], flate2::Compression::default());
    z.write_all(&first).unwrap();
    let deflated = z.finish().unwrap();
    let int = cfb(&[
        ("Version.Txt", b"1.0".to_vec()),
        ("PCBLib/Parts.PcbLib", deflated),
        ("PCBLib/Other.PcbLib", second),
        ("SchLib/Symbols", vec![9; 40]),
    ]);
    let path = write(&tmp.0, "parts.IntLib", &int);
    let lib = AltiumLibrary::from_table_entry("ALTIUM", &path).unwrap();
    assert_eq!(lib.list().unwrap(), vec!["DIP4", "EXTRA", "R0603"]);
    // The first library of the archive that has a name wins (the streams are read in name order).
    let fp = lib.load("R0603").unwrap();
    assert_eq!(fp.pads.len(), 1, "the copy of Other.PcbLib comes first");
    assert_eq!(fp.description, "second copy");
    assert_eq!(lib.load("DIP4").unwrap().pads.len(), 6);
    assert_eq!(lib.load("EXTRA").unwrap().pads.len(), 1);
    assert!(matches!(lib.load("ODD"), Err(LibError::NotFound(_))));

    // An archive entry that is neither a compound file nor deflated is an error.
    let bad = cfb(&[("PCBLib/Broken.PcbLib", vec![7; 100])]);
    let bad_path = write(&tmp.0, "bad.IntLib", &bad);
    assert!(matches!(AltiumLibrary::open(&bad_path).list(), Err(LibError::Parse(_))));
}

#[test]
fn altium_pad_shapes_and_holes_match_fixture() {
    let tmp = tmp_dir("pads");
    let lib = AltiumLibrary::open(write(&tmp.0, "pads.PcbLib", &pcblib(&standard_fps())));

    let r = lib.load("R0603").unwrap();
    let p1 = &r.pads[0];
    assert_eq!(p1.number, "1");
    assert_eq!(p1.kind, PadKind::Smd);
    assert_eq!(p1.shape, PadShape::Rect);
    // Altium Y is up, the model Y down.
    assert!(close(p1.pos, -30.0, 0.0), "{:?}", p1.pos);
    assert_eq!(p1.size, (mil_nm(30.0), mil_nm(40.0)));
    assert!(p1.layers.contains(LayerId::F_CU) && p1.layers.contains(LayerId::F_MASK) && p1.layers.contains(LayerId::F_PASTE));
    assert!(p1.drill.is_none());
    let p2 = &r.pads[1];
    assert!(matches!(p2.shape, PadShape::RoundRect { rratio } if (rratio - 0.25).abs() < 1e-9));
    assert!((p2.angle - 90.0).abs() < 1e-9);

    let d = lib.load("DIP4").unwrap();
    assert_eq!(d.pads.len(), 6);
    let sq = &d.pads[0];
    assert_eq!(sq.kind, PadKind::ThruHole);
    assert_eq!(sq.shape, PadShape::Rect);
    assert_eq!(sq.size, (mil_nm(60.0), mil_nm(60.0)));
    assert_eq!(sq.drill.as_ref().unwrap().size, (mil_nm(32.0), mil_nm(32.0)));
    assert!(sq.layers.contains(LayerId::F_CU) && sq.layers.contains(LayerId::B_CU) && sq.layers.contains(LayerId::B_MASK));
    assert_eq!(d.pads[1].shape, PadShape::Circle);
    let slot = &d.pads[2];
    assert_eq!(slot.shape, PadShape::Oval);
    assert_eq!(slot.size, (mil_nm(80.0), mil_nm(60.0)));
    assert_eq!(slot.drill.as_ref().unwrap().size, (mil_nm(60.0), mil_nm(32.0)), "slot length by width");
    assert!(matches!(d.pads[3].shape, PadShape::ChamferedRect { corners: 15, .. }));
    let hole = &d.pads[4];
    assert_eq!(hole.kind, PadKind::NpThruHole);
    assert_eq!(hole.drill.as_ref().unwrap().size, (mil_nm(48.0), mil_nm(48.0)));
    assert!(close(hole.pos, 400.0, 0.0));
    let bottom = &d.pads[5];
    assert_eq!(bottom.kind, PadKind::Smd);
    assert!(bottom.layers.contains(LayerId::B_CU) && !bottom.layers.contains(LayerId::F_CU));
    assert!(close(bottom.pos, 0.0, -100.0), "{:?}", bottom.pos);
}

#[test]
fn altium_graphics_and_text_match_fixture() {
    let tmp = tmp_dir("graphics");
    let lib = AltiumLibrary::open(write(&tmp.0, "g.PcbLib", &pcblib(&standard_fps())));
    let r = lib.load("R0603").unwrap();

    let seg = r
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) if g.layer == LayerId::F_SILKS => Some((g.width, *a, *b)),
            _ => None,
        })
        .expect("track");
    assert_eq!(seg.0, mil_nm(5.0));
    assert!(close(seg.1, -60.0, -40.0) && close(seg.2, 60.0, -40.0));
    // The quarter arc from 0 to 90 degrees about the origin, radius 20 mil.
    let (s, m, e) = r
        .graphics
        .iter()
        .find_map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => Some((*start, *mid, *end)),
            _ => None,
        })
        .expect("arc");
    let h = std::f64::consts::FRAC_1_SQRT_2 * 20.0;
    assert!(close(s, 20.0, 0.0) && close(e, 0.0, -20.0) && close(m, h, -h), "{s:?} {m:?} {e:?}");
    // A sweep of 360 degrees is a circle.
    let circle = r.graphics.iter().find_map(|g| match g.geom {
        GraphicGeom::Simple(Shape::Circle { radius, .. }) => Some(radius),
        _ => None,
    });
    assert_eq!(circle, Some(mil_nm(10.0)));
    assert!(r.graphics.iter().any(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Rect { .. })) && g.layer == LayerId::F_CRTYD && g.filled));
    assert!(r.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Poly(p) if p.len() == 3) && g.layer == LayerId::F_CRTYD));
    assert_eq!(r.reference, "REF**");
    assert_eq!(r.value, "R0603");
    let texts = r.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Text { .. })).count();
    assert!(texts >= 1, "the user text is read");

    // The wide-string index of a text replaces its inline string.
    let texts = |fp: &ticad_model::Footprint| -> Vec<String> {
        fp.graphics
            .iter()
            .filter_map(|g| match &g.geom {
                GraphicGeom::Text { item, .. } => Some(item.text.clone()),
                _ => None,
            })
            .collect()
    };
    assert!(texts(&r).contains(&"placeholder".to_owned()), "{:?}", texts(&r));
    let mut fps = standard_fps();
    fps[0].wide = Some("|ENCODEDTEXT0=72,105,33|".into());
    let lib2 = AltiumLibrary::open(write(&tmp.0, "w.PcbLib", &pcblib(&fps)));
    let wide = texts(&lib2.load("R0603").unwrap());
    assert!(wide.contains(&"Hi!".to_owned()) && !wide.contains(&"placeholder".to_owned()), "{wide:?}");
}

#[test]
fn altium_unsupported_records_recorded_in_loss_log() {
    let tmp = tmp_dir("loss");
    let lib = AltiumLibrary::open(write(&tmp.0, "l.PcbLib", &pcblib(&standard_fps())));
    let (fp, log) = lib.load_with_loss("ODD").unwrap();
    // The pad and the silkscreen track survive.
    assert_eq!(fp.pads.len(), 1);
    assert_eq!(fp.graphics.iter().filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))).count(), 2);
    let dropped: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::DroppedObject).map(|e| e.item.as_str()).collect();
    assert_eq!(dropped, vec!["record type 0x7f", "3D body", "via", "track"]);
    let unknown = log.entries().iter().find(|e| e.item == "record type 0x7f").unwrap();
    assert_eq!(unknown.location.file.as_deref(), Some("l.PcbLib"));
    assert_eq!(unknown.location.path.as_deref(), Some("ODD/record type 0x7f"));
    assert!(log.entries().iter().any(|e| e.item == "track" && e.reason.contains("KEEPOUT")));
    let approx: Vec<&str> = log.entries().iter().filter(|e| e.kind == LossKind::ApproximatedObject).map(|e| e.reason.as_str()).collect();
    assert_eq!(approx.len(), 1, "{approx:?}");
    assert!(approx[0].contains("MECHANICAL5") || approx[0].contains("MECHANICAL1"), "{approx:?}");
    // The log is per footprint, and the rounded-rectangle radius is the one approximation of R0603.
    assert_eq!(lib.loss_log("R0603").unwrap().len(), 1);
    assert!(lib.loss_log("DIP4").unwrap().is_empty());
}

#[test]
fn altium_truncated_file_is_an_error_not_a_panic() {
    let tmp = tmp_dir("bad");
    let good = pcblib(&standard_fps());
    let check = |name: &str, bytes: &[u8]| {
        let lib = AltiumLibrary::open(write(&tmp.0, name, bytes));
        // Neither call may panic; a file that does not list does not load either.
        let listed = lib.list();
        for n in ["R0603", "DIP4", "ODD"] {
            let _ = lib.load(n);
        }
        listed
    };

    assert!(matches!(check("empty.PcbLib", &[]), Err(LibError::Parse(_))));
    assert!(matches!(check("junk.PcbLib", &[0x55; 2000]), Err(LibError::Parse(_))));
    assert!(matches!(check("header.PcbLib", &good[..300]), Err(LibError::Parse(_))));
    // Every cut of the file either lists or is an error.
    let mut errors = 0;
    for cut in (0..good.len()).step_by(97) {
        if check("cut.PcbLib", &good[..cut]).is_err() {
            errors += 1;
        }
    }
    assert!(errors > 10, "{errors}");
    // Corrupted bytes anywhere (a fixed pseudo-random sequence) never panic.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..400 {
        let mut bytes = good.clone();
        for _ in 0..4 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let at = (state % bytes.len() as u64) as usize;
            bytes[at] = (state >> 32) as u8;
        }
        let _ = check("flip.PcbLib", &bytes);
    }
    assert!(check("full.PcbLib", &good).is_ok());
    assert!(matches!(AltiumLibrary::open(tmp.0.join("missing.PcbLib")).list(), Err(LibError::Io(_))));

    // A footprint whose records end in the middle of one is an error naming the footprint.
    let mut broken = standard_fps();
    let last = broken[0].records.len() - 1;
    let cut = broken[0].records[last].len() / 2;
    broken[0].records[last].truncate(cut);
    let lib = AltiumLibrary::open(write(&tmp.0, "rec.PcbLib", &pcblib(&broken)));
    assert_eq!(lib.list().unwrap(), expected_names());
    match lib.load("R0603") {
        Err(LibError::Parse(m)) => assert!(m.contains("R0603"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A record that claims more bytes than the stream holds.
    let mut huge = standard_fps();
    huge[1].records = vec![vec![0x04, 0xFF, 0xFF, 0xFF, 0x7F, 1, 2, 3]];
    let lib = AltiumLibrary::open(write(&tmp.0, "huge.PcbLib", &pcblib(&huge)));
    assert!(matches!(lib.load("DIP4"), Err(LibError::Parse(_))));
    // The other footprints still load.
    assert_eq!(lib.load("R0603").unwrap().pads.len(), 2);
}
