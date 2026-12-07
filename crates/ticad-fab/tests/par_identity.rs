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
/// the generator before one task per file was introduced (re-recorded when the outline file gained
/// its `G04 ticad fab` parameter comments; re-recorded for T1.085 review fixes, where the copper
/// apertures of pads with a fabrication property (heatsink pads on RoyalBlue54L-Feather) carry
/// their `AperFunction` as `%TA` attributes. Re-recorded for T1.114: the mask and paste openings of
/// pads with their own `solder_mask_margin` or `solder_paste_margin` grow by them (CM5_MINIMA_3,
/// One-Air-Max, tinytapeout-demo and vme-wren have no other change). The T1.114 review fixes read the
/// footprint-level `solder_mask_margin`, `solder_paste_margin` and `solder_paste_margin_ratio`
/// (StickHub and jetson-agx-thor-baseboard set them), and grow rounded-rectangle, chamfered and
/// custom pad openings as KiCad does, keeping the corner radius plus the margin (StickHub,
/// RoyalBlue54L-Feather and jetson-agx-thor-baseboard change for that reason). Re-recorded for
/// T2.413: negative mask/paste margins that shrink an opening to zero or negative size now omit
/// the opening instead of emitting a zero-size flash/region (jetson-agx-thor-baseboard has
/// `solder_paste_margin_ratio -1` and vme-wren has `solder_paste_margin -1518.485687`; the
/// other 17 boards are byte-identical). Re-recorded for T2.516 review fixes: stroke text layout
/// now uses the KiCad `GetEffectiveTextPenWidth` rule (width/8 or bold width/5 when thickness <= 0,
/// explicit thickness otherwise, capped at min(h, w)/4) and `lines()` splitting. Re-recorded
/// for T2.487 review fixes: unused-layer pad/via connectivity now follows KiCad 10's hole-contact
/// and strict-overlap collide rules (tracks/arcs must strictly overlap the hole shape; same-net
/// vias/pads must strictly overlap on common layers using full copper where unconditionally
/// flashed and hole shape elsewhere, without zone-forced full shapes or cross-layer bleed from
/// layers outside the hit item's span; merely touching at 0 nm does not flash), changing
/// inner-layer flashes on `vme-wren`. Re-recorded for T2.535 review fixes: Excellon drill files
/// now emit `DrillTool::number` from `DrillTable` globally across PTH/NPTH and without merging
/// distinct tools by `tool_size` (`ARCH_OUT_003`), changing tool numbers on boards with NPTH holes
/// or multiple tools of equal size.
const PREVIOUS_OUTPUT: &[(&str, &str)] = &[
    ("CM5_MINIMA_3", "83ed8fee083ee2ea"),
    ("RoyalBlue54L-NFC-Antenna", "e064c22c01711662"),
    ("RoyalBlue54L-Feather", "e8dc330f1bf87a9b"),
    ("StickHub", "5dfa275becacfd54"),
    ("complex_hierarchy", "696fe5ed0947db2d"),
    ("ecc83-pp", "b7498db76585da4c"),
    ("ecc83-pp_v2", "84bc87c4f8154213"),
    ("interf_u", "3565e97387de362b"),
    // T1.091: the footprint text "${REFERENCE}" on F.Fab is plotted as the designator now.
    ("jetson-agx-thor-baseboard", "bd5e798d23d2350a"),
    ("kit-dev-coldfire-xilinx_5213", "c75f379ed69393b1"),
    ("microwave", "3f36a2d8571be08e"),
    ("multichannel_mixer-unrouted", "2199d7a1a0ab354a"),
    ("multichannel_mixer", "7804e9859630c3f0"),
    ("One-Air-Max", "f7d99eba9d4121fd"),
    ("pic_programmer", "ad2d0e9c8be9975c"),
    ("sonde xilinx", "d280d1d911a2cb7d"),
    ("tinytapeout-demo", "8383315371bec9b4"),
    ("video", "75421ffcff182448"),
    ("vme-wren", "287e6f3e7c276f18"),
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
    let mut mismatches = Vec::new();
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
        if format!("{h:016x}") != want {
            mismatches.push(format!("{name}: {h:016x} (recorded {want})"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(mismatches.is_empty(), "output differs from the previous output:\n{}", mismatches.join("\n"));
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
