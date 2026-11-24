//! Connectivity on the parallel helpers (ARCH_CORE_009, ARCH_CONN_001): the result does not
//! depend on the number of threads, and it equals the result recorded before the rebuild.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ticad_geom::CopperIndex;

fn pool(n: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap()
}

/// Every reference board in the corpus (one directory level), sorted by path.
fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut out = Vec::new();
    for dir in std::fs::read_dir(&root).unwrap() {
        let dir = dir.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(&dir).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "kicad_pcb") {
                out.push(f);
            }
        }
    }
    out.sort();
    out
}

/// Everything `compute` returns, rendered exactly (clusters, ratsnest edges, dangling items).
fn fingerprint(c: &ticad_conn::Connectivity) -> String {
    format!("{:?}\n{:?}\n{:?}", c.cluster, c.ratsnest, c.dangling)
}

/// The clusters as a partition: each item labelled by the lowest item index in its cluster.
fn partition(cluster: &[u32]) -> Vec<u32> {
    let mut first: HashMap<u32, u32> = HashMap::new();
    cluster.iter().enumerate().map(|(i, &c)| *first.entry(c).or_insert(i as u32)).collect()
}

/// FNV-1a, 64 bit: a fixed digest that does not change with the Rust version.
fn digest(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

// req: REQ_UI_293
#[test]
fn conn_identical_at_1_2_8_threads() {
    for path in corpus_boards() {
        let (b, _) = ticad_model::load(&path).unwrap();
        let idx = CopperIndex::build(&b);
        let reference = fingerprint(&pool(1).install(|| ticad_conn::compute(&b, &idx)));
        for n in [2, 8] {
            let got = fingerprint(&pool(n).install(|| ticad_conn::compute(&b, &idx)));
            assert!(got == reference, "{}: differs at {n} threads", path.display());
        }
    }
}

/// (board path under corpus/boards, digest of the clusters, digest of the ratsnest and dangling
/// items), taken from the connectivity code before the per-net rebuild.
const RECORDED: &[(&str, u64, u64)] = &[
    ("RoyalBlue54L-NFC-Antenna/RoyalBlue54L-NFC-Antenna.kicad_pcb", 0xe9784c241d205b61, 0xc210e8160d4f329d),
    ("cm5_minima/CM5_MINIMA_3.kicad_pcb", 0xed8be19c5dca92, 0xc210e8160d4f329d),
    ("complex_hierarchy/complex_hierarchy.kicad_pcb", 0x997f53c9c41ff5d6, 0xc210e8160d4f329d),
    ("ecc83/ecc83-pp.kicad_pcb", 0x4616e7f569fa97e4, 0xc210e8160d4f329d),
    ("ecc83/ecc83-pp_v2.kicad_pcb", 0xd45f6e8a420030bd, 0xc210e8160d4f329d),
    ("interf_u/interf_u.kicad_pcb", 0x290e78539ceff21d, 0xc210e8160d4f329d),
    ("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb", 0x89928bf7f0fe9fd4, 0xc210e8160d4f329d),
    ("kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb", 0xb887d7ecbda08bbd, 0xc210e8160d4f329d),
    ("microwave/microwave.kicad_pcb", 0x4c5d2da469086f59, 0xc210e8160d4f329d),
    ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0xb2b9722f51339863, 0x570d9279a2c797e0),
    ("multichannel/multichannel_mixer.kicad_pcb", 0x50793a313e3616a6, 0xc210e8160d4f329d),
    ("openair-max/One-Air-Max.kicad_pcb", 0xed6d1279b8f74163, 0xc210e8160d4f329d),
    ("pic_programmer/pic_programmer.kicad_pcb", 0xe6eeb9e35a1a576e, 0xc210e8160d4f329d),
    ("royalblue54L_feather/RoyalBlue54L-Feather.kicad_pcb", 0xc46713c4b93a0930, 0xc210e8160d4f329d),
    ("sonde_xilinx/sonde xilinx.kicad_pcb", 0x9fa197f9b1500d1d, 0xc210e8160d4f329d),
    ("stickhub/StickHub.kicad_pcb", 0x5c3edce92da25b8e, 0xc210e8160d4f329d),
    ("tiny_tapeout/tinytapeout-demo.kicad_pcb", 0x1bd35544ce7e1289, 0x1bbbfac12173722f),
    ("video/video.kicad_pcb", 0xbc81ab014965563b, 0xc210e8160d4f329d),
    ("vme-wren/vme-wren.kicad_pcb", 0xa5559f448683ce39, 0xc210e8160d4f329d),
];

// req: REQ_UI_293
#[test]
fn conn_matches_previous_result_on_corpus() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    assert!(!RECORDED.is_empty(), "no recorded results");
    let mut mismatches = Vec::new();
    for (name, cluster_digest, rest_digest) in RECORDED {
        let (b, _) = ticad_model::load(&root.join(name)).unwrap();
        let idx = CopperIndex::build(&b);
        let c = ticad_conn::compute(&b, &idx);
        let got_clusters = digest(&format!("{:?}", partition(&c.cluster)));
        let got_rest = digest(&format!("{:?}\n{:?}", c.ratsnest, c.dangling));
        eprintln!("RECORD (\"{name}\", {got_clusters:#x}, {got_rest:#x}),");
        if got_clusters != *cluster_digest || got_rest != *rest_digest {
            mismatches.push(name);
        }
    }
    assert!(mismatches.is_empty(), "connectivity differs from the recorded result: {mismatches:?}");
}
