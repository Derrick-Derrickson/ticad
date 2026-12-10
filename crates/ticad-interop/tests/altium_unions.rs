//! Altium unions (groups of primitives such as tuned meanders) survive Altium -> ticad ->
//! Altium ASCII -> ticad.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ticad_interop::export::altium::write_pcbdoc_ascii;
use ticad_interop::export::ExportOptions;
use ticad_interop::import::altium::unions::ALTIUM_UNION_PREFIX;
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumBoardDoc, AltiumImporter};
use ticad_interop::import::{ImportOptions, Importer};
use ticad_model::Board;

fn corpus(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium").join(rel)
}

/// A temporary directory removed on drop; the corpus is read-only, so tests work on copies.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_altium_unions_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp dir");
        Self(p)
    }

    /// A copy of a corpus file in this directory.
    fn copy(&self, rel: &str) -> PathBuf {
        let src = corpus(rel);
        let dst = self.0.join(src.file_name().expect("file name"));
        std::fs::copy(&src, &dst).expect("copy corpus file");
        dst
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import(path: &Path) -> Board {
    AltiumImporter.import(path, &ImportOptions::default()).expect("import").0
}

fn export(board: &Board) -> Vec<u8> {
    write_pcbdoc_ascii(board, &ExportOptions::default()).expect("export").0
}

/// Round to 1 µm, so primitives match across Altium's and ticad's rounding.
fn um(nm: i64) -> i64 {
    (nm as f64 / 1000.0).round() as i64
}

/// A track's layer and its sorted end points in nm.
type TrackKey = (String, (i64, i64), (i64, i64));

/// The unions of a decoded PcbDoc as a partition of its member primitives: for each union, the
/// sorted keys of its members (kind, layer and geometry), without the union numbers. Tracks are
/// placed relative to their union's tracks: Altium moved the drill table when it saved fastino
/// as ASCII.
fn partition(doc: &AltiumBoardDoc) -> BTreeSet<Vec<String>> {
    let mut unions: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut tracks: BTreeMap<u32, Vec<TrackKey>> = BTreeMap::new();
    for t in doc.tracks.iter().filter(|t| t.common.union_index != 0) {
        let (a, b) = ((t.x1_nm, t.y1_nm), (t.x2_nm, t.y2_nm));
        tracks.entry(t.common.union_index).or_default().push((t.common.layer.clone(), a.min(b), a.max(b)));
    }
    for (u, list) in tracks {
        let x0 = list.iter().map(|(_, a, b)| a.0.min(b.0)).min().unwrap_or(0);
        let y0 = list.iter().map(|(_, a, b)| a.1.min(b.1)).min().unwrap_or(0);
        for (layer, a, b) in list {
            let (a, b) = ((um(a.0 - x0), um(a.1 - y0)), (um(b.0 - x0), um(b.1 - y0)));
            unions.entry(u).or_default().push(format!("track {layer} {a:?} {b:?}"));
        }
    }
    let mut put = |u: u32, key: String| {
        if u != 0 {
            unions.entry(u).or_default().push(key);
        }
    };
    for a in &doc.arcs {
        put(a.common.union_index, format!("arc {} {} {} {}", a.common.layer, um(a.center_x_nm), um(a.center_y_nm), um(a.radius_nm)));
    }
    for t in &doc.texts {
        put(t.common.union_index, format!("text {} {:?}", t.common.layer, t.text));
    }
    for v in &doc.vias {
        put(v.common.union_index, format!("via {} {}", um(v.x_nm), um(v.y_nm)));
    }
    let regions = if doc.shape_based_regions.is_empty() { &doc.regions } else { &doc.shape_based_regions };
    for r in regions {
        let xs = r.outline.iter().map(|v| um(v.x_nm));
        let ys = r.outline.iter().map(|v| um(v.y_nm));
        let bbox = (xs.clone().min(), ys.clone().min(), xs.max(), ys.max());
        put(r.common.union_index, format!("region {} {bbox:?}", r.common.layer));
    }
    unions
        .into_values()
        .map(|mut v| {
            v.sort();
            v
        })
        .collect()
}

fn union_groups(board: &Board) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = board
        .groups
        .iter()
        .filter(|g| board.vars.user.contains_key(&format!("{ALTIUM_UNION_PREFIX}{}", g.uuid)))
        .map(|g| (g.name.clone(), g.members.len()))
        .collect();
    out.sort();
    out
}

#[test]
fn fastino_unions_round_trip_through_ascii() {
    let tmp = TempDir::new("fastino");
    let binary = tmp.copy("fastino/fastino.PcbDoc");
    let reference = tmp.copy("fastino/fastino.altium-ascii.PcbDoc");

    let board = import(&binary);
    let groups = union_groups(&board);
    // 15 length tunings, the drill table, three imported graphics and two plain unions.
    assert_eq!(groups.len(), 21, "{groups:?}");
    assert!(groups.iter().any(|(n, _)| n == "Interactive Length Tunings 3"), "{groups:?}");
    assert_eq!(groups.iter().map(|(_, n)| n).sum::<usize>(), 278, "{groups:?}");

    // The export has the same unions as Altium's own ASCII save of the board.
    let ref_doc = read_pcbdoc_bytes(&std::fs::read(&reference).unwrap()).unwrap();
    let want = partition(&ref_doc);
    assert_eq!(want.len(), 21);
    let out = export(&board);
    let got = partition(&read_pcbdoc_bytes(&out).unwrap());
    let only = |a: &BTreeSet<Vec<String>>, b: &BTreeSet<Vec<String>>| a.difference(b).cloned().collect::<Vec<_>>();
    assert!(got == want, "only exported: {:?}\nonly Altium's: {:?}", only(&got, &want), only(&want, &got));

    // ... and keeps them through ticad again.
    let ascii = tmp.0.join("fastino.ticad.PcbDoc");
    std::fs::write(&ascii, &out).unwrap();
    let again = import(&ascii);
    let sizes = |g: &[(String, usize)]| {
        let mut v: Vec<usize> = g.iter().map(|(_, n)| *n).collect();
        v.sort();
        v
    };
    assert_eq!(sizes(&union_groups(&again)), sizes(&groups));
    assert_eq!(partition(&read_pcbdoc_bytes(&export(&again)).unwrap()), want);

    // Altium's ASCII save imports to the same unions.
    let from_ref = import(&reference);
    assert_eq!(sizes(&union_groups(&from_ref)), sizes(&groups));
}

#[test]
fn edited_unions_stay_valid() {
    let tmp = TempDir::new("edits");
    let mut board = import(&tmp.copy("fastino/fastino.PcbDoc"));
    let union_numbers = |b: &Board| -> BTreeMap<u32, usize> {
        let mut m = BTreeMap::new();
        for t in &read_pcbdoc_bytes(&export(b)).unwrap().tracks {
            if t.common.union_index != 0 {
                *m.entry(t.common.union_index).or_insert(0) += 1;
            }
        }
        m
    };
    let before = union_numbers(&board);
    let gi = board.groups.iter().position(|g| g.name == "Interactive Length Tunings 3").unwrap();
    let members = board.groups[gi].members.clone();
    let n = board.vars.user[&format!("{ALTIUM_UNION_PREFIX}{}", board.groups[gi].uuid)].parse::<u32>().unwrap();
    assert_eq!(before.get(&n), Some(&members.len()));

    // A copy of a member is in no group, so in no union.
    let id = board.tracks.by_uuid(&members[0]).unwrap();
    let mut copy = board.tracks[id].clone();
    copy.uuid = "copy-1".into();
    board.tracks.push(copy);
    assert_eq!(union_numbers(&board), before);

    // Deleting every member removes the union; the others keep their numbers.
    for m in &members {
        let id = board.tracks.by_uuid(m).unwrap();
        board.tracks.remove(id);
    }
    let after = union_numbers(&board);
    assert_eq!(after.get(&n), None);
    let mut expect = before.clone();
    expect.remove(&n);
    assert_eq!(after, expect);
}

#[test]
fn hifive1_drill_table_union_round_trips() {
    let tmp = TempDir::new("hifive1");
    let board = import(&tmp.copy("hifive1/hifive1.PcbDoc"));
    assert_eq!(union_groups(&board), [("Drill Tables".to_owned(), 163)]);
    let reference = tmp.copy("hifive1/hifive1.altium-ascii.PcbDoc");
    let want = partition(&read_pcbdoc_bytes(&std::fs::read(&reference).unwrap()).unwrap());
    assert_eq!(partition(&read_pcbdoc_bytes(&export(&board)).unwrap()), want);
    assert_eq!(union_groups(&import(&reference)), [("Union 2".to_owned(), 163)]);
}
