//! Vulkan 1.2 baseline rendering test (REQ_UI_282).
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

fn render_and_compare_golden(gpu: &Gpu) {
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&board, &TokenModel::default());
    let img = gpu.render(&gs, &view);
    let png_bytes = img.to_png();

    let (w, h, gold) = decode(&std::fs::read(GOLDEN).expect("golden image"));
    let (w2, h2, got) = decode(&png_bytes);
    assert_eq!((w, h), (w2, h2));

    let bg = [got[0], got[1], got[2]];
    assert!(got.as_chunks::<3>().0.iter().any(|p| p != &bg), "image is blank");

    let sum: u64 = gold.iter().zip(&got).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    let mean = sum as f64 / gold.len() as f64;
    let bad = gold
        .as_chunks::<3>()
        .0
        .iter()
        .zip(got.as_chunks::<3>().0)
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 48))
        .count();
    assert!(mean < 2.0, "mean channel difference {mean}");
    assert!((bad as f64) < 0.01 * (w * h) as f64, "{bad} pixels differ strongly");
}

// req: REQ_UI_282
#[test]
fn req_ui_282_runs_on_vulkan_1_2_baseline() {
    let sel = match ticad_gpu::device::select(None) {
        Ok(s) => s,
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(),
                "no graphics adapter ({e}); set TICAD_ALLOW_NO_ADAPTER=1 to skip"
            );
            return;
        }
    };
    let info = sel.adapter.get_info();
    let (device, queue) = pollster::block_on(sel.adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("vk12-baseline-test"),
        required_features: ticad_render::gpu::BASELINE_FEATURES,
        required_limits: ticad_render::gpu::baseline_limits(),
        ..Default::default()
    }))
    .expect("Vulkan 1.2 baseline device creation must succeed");

    assert_eq!(device.features(), wgpu::Features::empty(), "baseline device must not require optional features");

    let gpu = Gpu::from_adapter(device, queue, &sel.adapter);
    let summary = gpu.startup_summary();
    assert!(summary.contains(&info.name), "summary missing adapter name: {summary}");
    assert!(summary.contains("driver:"), "summary missing driver: {summary}");
    assert!(summary.contains("api:"), "summary missing api: {summary}");
    if info.backend == wgpu::Backend::Vulkan {
        let after = summary.split("api: Vulkan ").nth(1).expect("Vulkan summary must include version");
        assert_eq!(after.split('.').count(), 3, "expected major.minor.patch in {summary}");
    }

    render_and_compare_golden(&gpu);
}

#[test]
fn checked_features_never_requests_unsupported() {
    let Ok(sel) = ticad_gpu::device::select(None) else {
        assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter");
        return;
    };
    let desc = ticad_render::gpu::baseline_device_descriptor(
        Some("checked"),
        &sel.adapter,
        wgpu::Features::all(),
    );
    assert!(
        sel.adapter.features().contains(desc.required_features),
        "checked descriptor requested unsupported features"
    );
}
