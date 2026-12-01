//! Software (CPU) adapter rendering. Set TICAD_UPDATE_GOLDEN=1 to rewrite the golden image.
use ticad_render::*;

const BOARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/exittest-route/ecc83-pp.kicad_pcb");
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/ecc83-pp-software.png");

fn decode(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("png header");
    let mut buf = vec![0; r.output_buffer_size().expect("png size")];
    let info = r.next_frame(&mut buf).expect("png frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

// req: REQ_UI_002
#[test]
fn req_ui_002_software_renderer_draws_board() {
    let gpu = match Gpu::new(Some("software")) {
        Ok(g) => g,
        Err(e) => {
            // CI has lavapipe; a machine without it must opt out explicitly.
            assert!(std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(), "no software adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1");
            return;
        }
    };
    assert_eq!(gpu.kind(), ticad_gpu::device::DeviceKind::Software);
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());
    let img = gpu.render(&gs, &view);
    let png_bytes = img.to_png();
    if std::env::var("TICAD_UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(std::path::Path::new(GOLDEN).parent().unwrap()).unwrap();
        std::fs::write(GOLDEN, &png_bytes).unwrap();
    }
    let (w, h, gold) = decode(&std::fs::read(GOLDEN).expect("golden image (run with TICAD_UPDATE_GOLDEN=1)"));
    let (w2, h2, got) = decode(&png_bytes);
    assert_eq!((w, h), (w2, h2));
    // Not blank: the board draws something other than the background.
    let bg = [got[0], got[1], got[2]];
    assert!(got.as_chunks::<3>().0.iter().any(|p| p != &bg), "image is blank");
    // Within tolerance: mean absolute channel difference and share of strongly differing pixels.
    let sum: u64 = gold.iter().zip(&got).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = sum as f64 / gold.len() as f64;
    let bad = gold.as_chunks::<3>().0.iter().zip(got.as_chunks::<3>().0).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 48)).count();
    assert!(mean < 2.0, "mean channel difference {mean}");
    assert!((bad as f64) < 0.01 * (w * h) as f64, "{bad} pixels differ strongly");
}

/// The lavapipe ICD file; distributions name it `lvp_icd.json` or `lvp_icd.<arch>.json`.
fn lvp_icd() -> Option<String> {
    let dir = std::fs::read_dir("/usr/share/vulkan/icd.d").ok()?;
    let mut found: Vec<String> = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("lvp_icd") && n.ends_with(".json")).collect();
    found.sort();
    found.into_iter().next().map(|n| format!("/usr/share/vulkan/icd.d/{n}"))
}

/// Re-run this binary's `child_select` with the given Vulkan ICD list and return its output.
fn run_child(mode: &str, icd: &str) -> std::process::Output {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["child_select", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .env("TICAD_CHILD", mode)
        .env("VK_ICD_FILENAMES", icd)
        .env("VK_DRIVER_FILES", icd)
        .output()
        .expect("spawn child")
}

/// Runs only in a child process started by the tests below (ignored in normal runs).
#[test]
#[ignore]
fn child_select() {
    let Ok(mode) = std::env::var("TICAD_CHILD") else { return };
    match (mode.as_str(), ticad_gpu::device::select(None)) {
        ("software", Ok(s)) => println!("RESULT software {}", s.info.kind == ticad_gpu::device::DeviceKind::Software),
        ("none", Err(e)) => println!("RESULT error {e}"),
        (m, r) => panic!("mode {m}: unexpected {:?}", r.map(|s| s.info)),
    }
}

// automatic fallback: no hardware adapter, software is chosen
// req: REQ_UI_002
#[test]
fn automatic_fallback_to_software() {
    let Some(icd) = lvp_icd() else {
        assert!(std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(), "lavapipe ICD missing in /usr/share/vulkan/icd.d");
        return;
    };
    let out = run_child("software", &icd);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("RESULT software true"), "{text}{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn no_adapter_is_an_error_not_a_panic() {
    let out = run_child("none", "/nonexistent/none_icd.json");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("RESULT error no graphics adapter"), "{text}{}", String::from_utf8_lossy(&out.stderr));
}
