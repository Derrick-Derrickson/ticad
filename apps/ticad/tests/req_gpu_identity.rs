//! GPU and CPU identity check (T3.135, ARCH_CORE_010, ARCH_CORE_009, ARCH_REND_006, REQ_UI_297):
//! `ticad bench identity` and `scripts/gpu_identity.sh`. The corpus boards are only read. The
//! lavapipe test needs a software Vulkan adapter and fails without one unless
//! `TICAD_ALLOW_NO_ADAPTER` is set; the hardware test says so and passes where there is no GPU.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const STAGES: [&str; 6] = ["connectivity", "drc", "zone-fill", "autoroute", "files", "raster"];

/// The stages with a GPU path (the file writers have none).
const GPU_STAGES: [&str; 5] = ["connectivity", "drc", "zone-fill", "autoroute", "raster"];

/// The corpus directory: `corpus/` of this checkout, else of the main checkout.
fn corpus_boards() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let local = manifest.join("../../corpus/boards");
    if local.exists() {
        return local;
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(manifest)
        .output()
        .expect("git");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    common.parent().expect("main checkout").join("corpus/boards")
}

fn boards_under(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
        let p = entry.path();
        if p.is_dir() {
            boards_under(&p, out);
        } else if p.extension().is_some_and(|e| e == "kicad_pcb") {
            out.push(p.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
}

fn identity(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticad")).args(["bench", "identity"]).args(args).env_remove("TICAD_GPU").output().expect("run ticad")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// The adapters of `kind` (`software` or `hardware`): where each sits and the driver's name for it.
fn adapters(kind: &str) -> Vec<(String, String)> {
    let o = identity(&["--list-adapters"]);
    assert!(o.status.success(), "{}", text(&o));
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| match l.split('\t').collect::<Vec<_>>()[..] {
            [k, _, key, name] if k == kind => Some((key.to_owned(), name.to_owned())),
            _ => None,
        })
        .collect()
}

fn no_software_adapter() -> bool {
    let none = adapters("software").is_empty();
    assert!(!none || std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no software Vulkan adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
    none
}

/// The GPU passes of the lines `BOARD: STAGE: identical on ...`, summed; `None` without a line.
fn gpu_passes(report: &str, board: Option<&str>, stage: &str) -> Option<u64> {
    let want = format!(": {stage}: identical on ");
    let passes: Vec<u64> = report
        .lines()
        .filter(|l| l.contains(&want) && board.is_none_or(|b| l.starts_with(&format!("{b}: "))))
        .map(|l| {
            assert!(l.ends_with("fallbacks 0"), "a GPU pass fell back to the CPU: {l}");
            let n = l.split("gpu passes ").nth(1).and_then(|r| r.split(',').next()).unwrap_or_else(|| panic!("no pass count: {l}"));
            n.parse().unwrap()
        })
        .collect();
    (!passes.is_empty()).then(|| passes.iter().sum())
}

// req: REQ_UI_297
#[test]
fn req_ui_297_identity_on_lavapipe_for_corpus() {
    if no_software_adapter() {
        return;
    }
    let corpus = corpus_boards();
    let mut boards = Vec::new();
    boards_under(&corpus, &mut boards);
    assert!(boards.len() >= 6, "too few corpus boards under {}: {boards:?}", corpus.display());
    let o = identity(&["--gpu", "software", "--corpus", corpus.to_str().unwrap()]);
    let report = text(&o);
    assert!(o.status.success(), "{report}");
    for b in &boards {
        for s in STAGES {
            assert!(gpu_passes(&report, Some(b), s).is_some(), "{b}: no identical result for {s}:\n{report}");
        }
    }
    for s in GPU_STAGES {
        assert!(gpu_passes(&report, None, s).unwrap() > 0, "{s} never ran on the GPU:\n{report}");
    }
    assert!(report.contains(&format!("identity: identical on {} board(s)", boards.len())), "{report}");
}

// req: REQ_UI_297
#[test]
fn req_ui_297_identity_on_each_hardware_adapter() {
    let hardware = adapters("hardware");
    if hardware.is_empty() {
        eprintln!("skipped: no hardware adapter on this machine");
        return;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/gpu_identity.sh");
    let o = Command::new("sh")
        .arg(&script)
        .arg("--corpus")
        .arg(corpus_boards())
        .env("TICAD", env!("CARGO_BIN_EXE_ticad"))
        .env_remove("TICAD_GPU")
        .output()
        .expect("run the script");
    let report = text(&o);
    assert!(o.status.success(), "{report}");
    for (key, name) in &hardware {
        assert!(report.contains(&format!("identical on {name} [hardware {key}]:")), "{name} at {key} was not run:\n{report}");
    }
    for s in GPU_STAGES {
        assert!(gpu_passes(&report, None, s).unwrap_or(0) > 0, "{s} never ran on a hardware GPU:\n{report}");
    }
    if hardware.len() >= 2 {
        assert!(report.contains("] (together):"), "no run with the adapters together:\n{report}");
    }
}

#[test]
fn identity_check_fails_when_a_stage_is_made_to_differ() {
    if no_software_adapter() {
        return;
    }
    // A board with violations, a filled zone, connections to route and copper to draw.
    let board = corpus_boards().join("pic_programmer/pic_programmer.kicad_pcb");
    let board = board.to_str().unwrap();
    let clean = identity(&["--gpu", "software", board]);
    assert_eq!(clean.status.code(), Some(0), "{}", text(&clean));
    for stage in STAGES {
        let o = identity(&["--gpu", "software", "--fault", stage, board]);
        let report = text(&o);
        assert_eq!(o.status.code(), Some(1), "a changed {stage} result passed:\n{report}");
        let differs: Vec<&str> = report.lines().filter(|l| l.contains(": DIFFERS on ")).collect();
        assert_eq!(differs.len(), 1, "{stage}: exactly its own result differs:\n{report}");
        assert!(differs[0].contains(&format!(": {stage}: DIFFERS on ")), "{stage}:\n{report}");
        assert!(report.contains("identity: FAILED, 1 stage run(s)"), "{report}");
    }
}
