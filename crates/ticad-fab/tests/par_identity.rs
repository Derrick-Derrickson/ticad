//! Fabrication output is one task per file and must not depend on the thread count (REQ_UI_293).
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use ticad_fab::{fab_files, write_fab};

/// Every corpus board as (path, output name), sorted by path.
fn corpus_boards() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut v = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "kicad_pcb") {
                let name = p.file_stem().unwrap().to_string_lossy().into_owned();
                v.push((p, name));
            }
        }
    }
    v.sort();
    v
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-fab-par-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// FNV-1a over (file name, file bytes) of every file of the set, in output order, as written by
/// the generator before one task per file was introduced.
const PREVIOUS_OUTPUT: &[(&str, &str)] = &[
    ("CM5_MINIMA_3", "5b30683f3bdd5518"),
    ("RoyalBlue54L-NFC-Antenna", "254d4694631589f7"),
    ("RoyalBlue54L-Feather", "46961e578736b9c2"),
    ("StickHub", "1954f4cab7657e6d"),
    ("complex_hierarchy", "4a36fcfffbc304f4"),
    ("ecc83-pp", "2137fdc3a905de69"),
    ("ecc83-pp_v2", "d2f21174e264f3fe"),
    ("interf_u", "32c69aa5c0e052a8"),
    ("jetson-agx-thor-baseboard", "0ac3c6760166ee26"),
    ("kit-dev-coldfire-xilinx_5213", "d2be34c544d6f149"),
    ("microwave", "bb8100b9bc6f97fd"),
    ("multichannel_mixer-unrouted", "6c06c1fee602153b"),
    ("multichannel_mixer", "520bf96f90bcc771"),
    ("One-Air-Max", "b4ab687ef22a8f2b"),
    ("pic_programmer", "2300ba56c0a00447"),
    ("sonde xilinx", "0350e7346252a644"),
    ("tinytapeout-demo", "0f01812bcb0f2552"),
    ("video", "4d08653db55cb395"),
    ("vme-wren", "e837f22c6fd0e92f"),
];

// req: REQ_UI_293
#[test]
fn fab_identical_at_1_2_8_threads() {
    for (path, name) in corpus_boards() {
        let (b, _) = ticad_model::load(&path).unwrap();
        let mut reference: Option<Vec<(String, String)>> = None;
        for threads in [1usize, 2, 8] {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            let got: Vec<(String, String)> = pool.install(|| fab_files(&b, &name)).into_iter().map(|f| (f.name, f.text)).collect();
            match &reference {
                None => reference = Some(got),
                Some(want) => assert!(want == &got, "{name}: output differs at {threads} threads"),
            }
        }
    }
}

// req: REQ_UI_293
#[test]
fn fab_matches_previous_output_on_corpus() {
    let boards = corpus_boards();
    assert_eq!(boards.len(), PREVIOUS_OUTPUT.len(), "every corpus board has a recorded output");
    for (path, name) in boards {
        let (b, _) = ticad_model::load(&path).unwrap();
        let dir = scratch(&name);
        let files = write_fab(&b, &dir, &name).unwrap();
        let mut h = 0xcbf29ce484222325u64;
        for f in &files {
            h = fnv(f.file_name().unwrap().to_string_lossy().as_bytes(), h);
            h = fnv(&std::fs::read(f).unwrap(), h);
        }
        let want = PREVIOUS_OUTPUT.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no record for {name}")).1;
        assert_eq!(format!("{h:016x}"), want, "{name}: output differs from the previous output");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// req: REQ_UI_293
#[test]
fn fab_unchanged_file_not_rewritten() {
    let (path, name) = corpus_boards().into_iter().find(|(_, n)| n.as_str() == "pic_programmer").unwrap();
    let (b, _) = ticad_model::load(&path).unwrap();
    let dir = scratch("rewrite");
    let files = write_fab(&b, &dir, &name).unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for f in &files {
        std::fs::File::options().write(true).open(f).unwrap().set_modified(old).unwrap();
    }
    write_fab(&b, &dir, &name).unwrap();
    for f in &files {
        assert_eq!(std::fs::metadata(f).unwrap().modified().unwrap(), old, "{} was rewritten", f.display());
    }
    // A file changed on disk is written again.
    let changed = &files[0];
    std::fs::write(changed, "stale").unwrap();
    write_fab(&b, &dir, &name).unwrap();
    assert_ne!(std::fs::read_to_string(changed).unwrap(), "stale");
    std::fs::remove_dir_all(&dir).unwrap();
}
