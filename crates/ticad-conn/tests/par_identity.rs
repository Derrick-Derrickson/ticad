//! Connectivity on the parallel helpers (ARCH_CORE_009, ARCH_CONN_001): the result does not
//! depend on the number of threads or on the layer split of large nets, and it equals the result
//! recorded before the rebuild.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ticad_geom::CopperIndex;
use ticad_model::Board;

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

/// A corpus board with its tracks and zone fills removed in memory (the file is not touched).
/// Pads and vias stay, so most nets are unrouted and their ratsnest is non-trivial.
fn stripped(path: &Path) -> Board {
    let (mut b, _) = ticad_model::load(path).unwrap();
    b.tracks = Default::default();
    for z in b.zones.iter_mut() {
        std::sync::Arc::make_mut(&mut z.fills).clear();
    }
    b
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
        check_threads(&path, &b);
        check_threads(&path, &stripped(&path));
    }
}

fn check_threads(path: &Path, b: &Board) {
    let idx = CopperIndex::build(b);
    let reference = fingerprint(&pool(1).install(|| ticad_conn::compute(b, &idx)));
    for n in [2, 8] {
        let got = fingerprint(&pool(n).install(|| ticad_conn::compute(b, &idx)));
        assert!(got == reference, "{}: differs at {n} threads", path.display());
    }
}

/// Splitting every net by layer (threshold 0) or never (threshold max) gives the same result.
// req: REQ_UI_293
#[test]
fn conn_split_identical_to_unsplit() {
    for path in corpus_boards() {
        let (b, _) = ticad_model::load(&path).unwrap();
        for b in [b, stripped(&path)] {
            let idx = CopperIndex::build(&b);
            let whole = fingerprint(&ticad_conn::compute_with_split(&b, &idx, usize::MAX));
            let split = fingerprint(&pool(8).install(|| ticad_conn::compute_with_split(&b, &idx, 0)));
            assert!(split == whole, "{}: layer split differs from the single task per net", path.display());
        }
    }
}

/// The parallel steps of a net's join and final pass (taken from a net size of 0 here, from a few
/// thousand members in `compute`) give the result of the serial steps (T1.153).
// req: REQ_UI_293
#[test]
fn conn_parallel_net_steps_identical_to_serial() {
    for path in corpus_boards() {
        let (b, _) = ticad_model::load(&path).unwrap();
        for b in [b, stripped(&path)] {
            let idx = CopperIndex::build(&b);
            let serial = fingerprint(&ticad_conn::compute_with_limits(&b, &idx, ticad_conn::SPLIT_MIN_ITEMS, usize::MAX));
            let par = fingerprint(&pool(8).install(|| ticad_conn::compute_with_limits(&b, &idx, ticad_conn::SPLIT_MIN_ITEMS, 0)));
            assert!(par == serial, "{}: the parallel net steps differ from the serial ones", path.display());
        }
    }
}

/// (board path under corpus/boards, digest of the clusters, digest of the ratsnest and dangling
/// items), taken from the connectivity code before the per-net rebuild. Some ratsnest digests were
/// recorded again when ties came to be broken by position: clusters, dangling items and the net and
/// length of every edge did not change, only which of the equally long edges are chosen and listed
/// first. `multichannel_mixer-unrouted` was recorded once more when tracks that end at one point
/// came to be told apart by their geometry: the same lines, naming another of the tracks there.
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
    ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0xb2b9722f51339863, 0xf0701f535148f181),
    ("multichannel/multichannel_mixer.kicad_pcb", 0x50793a313e3616a6, 0xc210e8160d4f329d),
    ("openair-max/One-Air-Max.kicad_pcb", 0xed6d1279b8f74163, 0xc210e8160d4f329d),
    ("pic_programmer/pic_programmer.kicad_pcb", 0xe6eeb9e35a1a576e, 0xc210e8160d4f329d),
    ("royalblue54L_feather/RoyalBlue54L-Feather.kicad_pcb", 0xc46713c4b93a0930, 0xc210e8160d4f329d),
    ("sonde_xilinx/sonde xilinx.kicad_pcb", 0x9fa197f9b1500d1d, 0xc210e8160d4f329d),
    ("stickhub/StickHub.kicad_pcb", 0x5c3edce92da25b8e, 0xc210e8160d4f329d),
    ("tiny_tapeout/tinytapeout-demo.kicad_pcb", 0x1bd35544ce7e1289, 0x6bf6cbc1dd1cfad5),
    ("video/video.kicad_pcb", 0xbc81ab014965563b, 0xc210e8160d4f329d),
    // T2.487: vias that keep their inner-layer flashes (KiCad 10 hole-contact / strict-overlap rule) no longer
    // leave hole-only items, so the cluster numbering changes; the ratsnest and dangling items are unchanged.
    ("vme-wren/vme-wren.kicad_pcb", 0x3ea3bd31c76afb54, 0xc210e8160d4f329d),
];

/// The same, for the boards of [`stripped`] (tracks and zone fills removed): many nets with
/// non-trivial ratsnest, so the per-net MST and the edge order are compared on many nets.
/// Recorded from the connectivity code before the per-net rebuild of the join.
const RECORDED_STRIPPED: &[(&str, u64, u64)] = &[
    ("RoyalBlue54L-NFC-Antenna/RoyalBlue54L-NFC-Antenna.kicad_pcb", 0x13307617cdf7a4a7, 0x365c5d464fa5abd8),
    ("cm5_minima/CM5_MINIMA_3.kicad_pcb", 0x4ed55038ea09a63a, 0x2427b5696192460f),
    ("complex_hierarchy/complex_hierarchy.kicad_pcb", 0xb5aae7727619c7eb, 0x59767f71212abf1),
    ("ecc83/ecc83-pp.kicad_pcb", 0x2f800552c2ca804a, 0x65d12e9d19c982a0),
    ("interf_u/interf_u.kicad_pcb", 0x3759359fc5e6862f, 0x658b5ce454d9257f),
    ("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb", 0xa9183e62faa6edaa, 0x560bffcd9e29bc30),
    ("microwave/microwave.kicad_pcb", 0x4c5d2da469086f59, 0xc210e8160d4f329d),
    ("multichannel/multichannel_mixer.kicad_pcb", 0xb468c2315fbe64d7, 0xa5265d259596b12),
    ("openair-max/One-Air-Max.kicad_pcb", 0xdf768f75b5ae8896, 0x229242df50f97d2a),
    ("pic_programmer/pic_programmer.kicad_pcb", 0x20d569e3ff02291, 0xf1762a23615758b8),
    ("royalblue54L_feather/RoyalBlue54L-Feather.kicad_pcb", 0x2da21009766b09f4, 0xed9d7dc0313df91a),
    ("sonde_xilinx/sonde xilinx.kicad_pcb", 0x3f590aa1210c51d6, 0x331cba636f1179ad),
    ("stickhub/StickHub.kicad_pcb", 0x7d15ae7016bf1cde, 0xd37cae5c1e4ea7d6),
    ("tiny_tapeout/tinytapeout-demo.kicad_pcb", 0x50f5990d9a7bba8a, 0xbdd24de66eac7ee0),
    ("video/video.kicad_pcb", 0xd08dcef190fa180f, 0x2b480af8cb4d764e),
    // T2.487: as above; the ratsnest is unchanged, only the dangling items' index ids shift.
    ("vme-wren/vme-wren.kicad_pcb", 0xc70e65fbbfca0312, 0x6a63efe31295abb3),
];

fn check_recorded(table: &[(&str, u64, u64)], stripped_boards: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    assert!(!table.is_empty(), "no recorded results");
    let mut mismatches = Vec::new();
    for (name, cluster_digest, rest_digest) in table {
        let path = root.join(name);
        let b = if stripped_boards { stripped(&path) } else { ticad_model::load(&path).unwrap().0 };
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

// req: REQ_UI_293
#[test]
fn conn_matches_previous_result_on_corpus() {
    check_recorded(RECORDED, false);
}

// req: REQ_UI_293
#[test]
fn conn_matches_previous_result_without_routing() {
    check_recorded(RECORDED_STRIPPED, true);
}

/// A net tie: two touching items of one net, where the second is given another net in the index
/// and the first gets that net as an extra net (as footprint copper touching a pad of another net
/// does). The pair is a cross-net contact, so it goes through the net-tie join: the two items must
/// share a cluster, and the result must be the same at 1, 2 and 8 threads and with the layer split.
// req: REQ_UI_293
#[test]
fn conn_net_tie_joins_nets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for name in ["ecc83/ecc83-pp.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "cm5_minima/CM5_MINIMA_3.kicad_pcb"] {
        let (b, _) = ticad_model::load(root.join(name)).unwrap();
        let base = CopperIndex::build(&b);
        for i in 0..base.items.len() {
            for j in i + 1..base.items.len() {
                let (x, y) = (&base.items[i], &base.items[j]);
                if x.net.is_none() || x.net != y.net || x.hole_only || y.hole_only || x.fill.is_some() || y.fill.is_some() {
                    continue;
                }
                let common = x.layers.intersect(y.layers);
                if common.is_empty() || !x.bbox.intersects(&y.bbox) || base.gap_items(i as u32, j as u32, common.iter().next().unwrap(), 1.0) > 0.5 {
                    continue;
                }
                let other = base.items.iter().map(|it| it.net).find(|&n| !n.is_none() && n != x.net).expect("a second net");
                let mut idx = CopperIndex::build(&b);
                idx.items[j].net = other;
                idx.items[i].alt_nets.push(other);
                let c = ticad_conn::compute(&b, &idx);
                assert_eq!(c.cluster[i], c.cluster[j], "{name}: the net tie joins the two items");
                let reference = fingerprint(&pool(1).install(|| ticad_conn::compute(&b, &idx)));
                for n in [2, 8] {
                    assert!(fingerprint(&pool(n).install(|| ticad_conn::compute(&b, &idx))) == reference, "{name}: net tie differs at {n} threads");
                }
                let split = fingerprint(&ticad_conn::compute_with_split(&b, &idx, 0));
                assert!(split == reference, "{name}: net tie differs with the layer split");
                return;
            }
        }
    }
    panic!("no touching pair of one net on the boards tried");
}
