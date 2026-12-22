//! Large-board pan and zoom frame-rate acceptance and correctness tests (REQ_UI_253, T2.127).

use std::path::PathBuf;
use ticad_agent::refboard::{self, RefSpec};
use ticad_render::gpu::{hardware_adapters, DeviceKind};
use ticad_ui::fps::{run_tour, FpsConfig, FpsReport};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-fps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_253
#[test]
fn req_ui_253_pan_zoom_30_fps_on_large_board() {
    let dir = Scratch::new("req253");
    let board_path = dir.path("refboard.kicad_pcb");
    let spec = RefSpec::default();
    refboard::write(&spec, &board_path).expect("write default reference board");

    let (board, _) = ticad_model::load(&board_path).expect("load default reference board");
    assert!(
        board.footprints.len() >= 20_000,
        "expected >= 20,000 components, got {}",
        board.footprints.len()
    );
    assert!(
        board.tracks.len() >= 200_000,
        "expected >= 200,000 track segments, got {}",
        board.tracks.len()
    );
    assert!(
        board.layers.len() >= 50,
        "expected >= 50 layers, got {}",
        board.layers.len()
    );

    let hw_adapters = hardware_adapters();
    let require_gpu = std::env::var("TICAD_REQUIRE_GPU").is_ok();
    if hw_adapters.is_empty() {
        assert!(
            !require_gpu,
            "TICAD_REQUIRE_GPU is set but no hardware GPU adapter was found"
        );
        // On CI (lavapipe), run a shortened tour for correctness only; the 30 fps bound applies to GPU rendering.
        let cfg = FpsConfig {
            size: [1024, 640],
            pan_frames: 6,
            zoom_frames: 6,
            prefer_adapter: Some("software".into()),
            capture_keyframes: false,
            ..FpsConfig::default()
        };
        let res = run_tour(&board_path, &cfg).expect("run software tour");
        assert_eq!(res.report.kind, DeviceKind::Software.to_string());
        assert_eq!(
            res.report.geometry_passes, 0,
            "tour must not redraw geometry on the UI thread"
        );
        assert!(res.report.composite_passes >= 12);
        return;
    }

    if require_gpu {
        assert!(
            hw_adapters.iter().any(|a| a.discrete),
            "TICAD_REQUIRE_GPU is set but no discrete GPU adapter was found"
        );
    }

    for adapter in hw_adapters {
        let cfg = FpsConfig {
            size: [1280, 720],
            pan_frames: 30,
            zoom_frames: 30,
            prefer_adapter: Some(adapter.physical_key.clone()),
            capture_keyframes: false,
            ..FpsConfig::default()
        };
        let res = run_tour(&board_path, &cfg)
            .unwrap_or_else(|e| panic!("run tour on hardware adapter '{}' ({}): {e}", adapter.name, adapter.physical_key));
        assert_eq!(
            res.report.adapter, adapter.name,
            "requested adapter '{}' ({}) opened '{}' instead",
            adapter.name, adapter.physical_key, res.report.adapter
        );
        assert_eq!(
            res.report.kind,
            DeviceKind::Hardware.to_string(),
            "adapter '{}' must open as hardware",
            adapter.name
        );
        assert_eq!(
            res.report.geometry_passes, 0,
            "tour on '{}' must not redraw geometry on the UI thread",
            adapter.name
        );
        assert_eq!(res.report.composite_passes, 60);
        // Enforce the 30 fps (<= 33.3 ms p99) bound on discrete target GPUs in release builds.
        // Integrated GPUs (e.g. Intel UHD 630) are not target cards, and debug builds are
        // unoptimised; the gating acceptance run is `scripts/gpu_bench.sh` in release.
        if adapter.discrete && !cfg!(debug_assertions) {
            res.report.check().unwrap_or_else(|e| {
                panic!(
                    "adapter '{}' ({}) failed 30 fps check: {e}\n{}",
                    adapter.name,
                    adapter.physical_key,
                    res.report.to_text()
                )
            });
        }
    }
}

#[test]
fn fps_board_meets_required_size() {
    let dir = Scratch::new("size");
    let board_path = dir.path("refboard.kicad_pcb");
    refboard::write(&RefSpec::default(), &board_path).expect("write default reference board");

    let (board, _) = ticad_model::load(&board_path).expect("load default reference board");
    assert!(
        board.footprints.len() >= 20_000,
        "reference board must have >= 20,000 components, got {}",
        board.footprints.len()
    );
    assert!(
        board.tracks.len() >= 200_000,
        "reference board must have >= 200,000 track segments, got {}",
        board.tracks.len()
    );
    assert!(
        board.layers.len() >= 50,
        "reference board must have >= 50 layers, got {}",
        board.layers.len()
    );
}

#[test]
fn fps_tour_images_match_reference() {
    let dir = Scratch::new("images");
    let board_path = dir.path("small_ref.kicad_pcb");
    let spec = RefSpec {
        components: 120,
        tracks: 800,
        layers: 8,
        seed: 3,
    };
    refboard::write(&spec, &board_path).expect("write small reference board");

    let cfg = FpsConfig {
        size: [960, 640],
        pan_frames: 10,
        zoom_frames: 10,
        prefer_adapter: Some("software".into()),
        capture_keyframes: true,
        ..FpsConfig::default()
    };

    let run_a = run_tour(&board_path, &cfg).expect("first lavapipe tour");
    let run_b = run_tour(&board_path, &cfg).expect("second lavapipe tour");

    assert_eq!(run_a.report.frames, 20);
    assert_eq!(
        run_a.report.geometry_passes, 0,
        "pan/zoom tour must not redraw geometry on the UI thread"
    );
    assert_eq!(run_a.report.composite_passes, 20);

    // Stage-1 report format round-trips cleanly.
    let text = run_a.report.to_text();
    assert!(text.starts_with("ticad-report 1 fps\n"), "{text}");
    let parsed = FpsReport::parse(&text).expect("parse fps report");
    assert_eq!(parsed, run_a.report);

    // Deterministic replay on lavapipe: both runs produce identical keyframes.
    assert_eq!(run_a.keyframes.len(), 4);
    assert_eq!(run_a.keyframes.len(), run_b.keyframes.len());
    for ((name_a, img_a), (name_b, img_b)) in run_a.keyframes.iter().zip(&run_b.keyframes) {
        assert_eq!(name_a, name_b);
        assert_eq!(img_a, img_b, "keyframe '{name_a}' must be deterministic");
    }

    // Panning and zooming must actually change the rendered board image.
    let initial = &run_a.keyframes[0].1;
    let mid_pan = &run_a.keyframes[1].1;
    let mid_zoom = &run_a.keyframes[2].1;
    assert_ne!(initial, mid_pan, "panning must change the rendered image");
    assert_ne!(mid_pan, mid_zoom, "zooming must change the rendered image");
}

#[test]
fn fps_sequence_crosses_cache_levels() {
    let dir = Scratch::new("cross-cache");
    let board_path = dir.path("small_ref.kicad_pcb");
    let spec = RefSpec {
        components: 120,
        tracks: 800,
        layers: 8,
        seed: 3,
    };
    refboard::write(&spec, &board_path).expect("write small reference board");

    let cfg = FpsConfig {
        size: [960, 640],
        pan_frames: 4,
        zoom_frames: 4,
        rerender_steps: 6,
        prefer_adapter: Some("software".into()),
        capture_keyframes: false,
    };

    let res = run_tour(&board_path, &cfg).expect("run cache-crossing tour");
    assert_eq!(
        res.report.geometry_passes, 0,
        "pan/zoom frames must keep 0 geometry passes on the UI thread"
    );
    assert_eq!(res.report.rerender_samples, 6);
    assert!(
        res.cached_layer_count > 0,
        "expected non-zero cached layers on reference board"
    );
    assert!(
        res.max_step_geometry_passes >= res.cached_layer_count as u64,
        "expected at least one zoom step to invalidate every cached layer (got max_step_geometry_passes={}, cached_layer_count={})",
        res.max_step_geometry_passes,
        res.cached_layer_count
    );
    assert!(
        res.report.rerender_geometry_passes >= res.cached_layer_count as u64,
        "expected rerender_geometry_passes ({}) >= cached_layer_count ({})",
        res.report.rerender_geometry_passes,
        res.cached_layer_count
    );
    for (i, &dt) in res.rerender_frame_times_ms.iter().enumerate() {
        assert!(dt.is_finite() && dt >= 0.0, "zoom-cross frame {i} time invalid: {dt}");
    }
    assert!(
        res.report.rerender_frame_p99_ms.is_finite() && res.report.rerender_frame_p99_ms > 0.0,
        "rerender_frame_p99_ms must be finite and > 0, got {}",
        res.report.rerender_frame_p99_ms
    );

    let mut slow_zoom = res.report.clone();
    slow_zoom.p99_ms = 10.0;
    slow_zoom.fps = 100.0;
    slow_zoom.rerender_frame_p99_ms = ticad_ui::fps::MAX_P99_FRAME_MS + 1.0;
    assert!(
        slow_zoom.check().is_err(),
        "FpsReport::check() must fail when rerender_frame_p99_ms exceeds MAX_P99_FRAME_MS"
    );
}

#[test]
fn rerender_time_reported_and_bounded() {
    let dir = Scratch::new("rerender-bound");
    let board_path = dir.path("small_ref.kicad_pcb");
    let spec = RefSpec {
        components: 120,
        tracks: 800,
        layers: 8,
        seed: 3,
    };
    refboard::write(&spec, &board_path).expect("write small reference board");

    let cfg = FpsConfig {
        size: [960, 640],
        pan_frames: 4,
        zoom_frames: 4,
        rerender_steps: 6,
        prefer_adapter: Some("software".into()),
        capture_keyframes: false,
    };

    let res = run_tour(&board_path, &cfg).expect("run tour for rerender metrics");
    assert_eq!(res.report.rerender_samples, 6);
    assert!(res.report.rerender_p95_ms > 0.0, "rerender_p95_ms must be > 0");
    assert!(
        res.report.rerender_max_ms >= res.report.rerender_p95_ms,
        "rerender_max_ms ({}) must be >= rerender_p95_ms ({})",
        res.report.rerender_max_ms,
        res.report.rerender_p95_ms
    );
    assert!(
        res.report.rerender_bound_ms > 0.0,
        "rerender_bound_ms must be recorded and > 0"
    );

    // Report round-trip and summary include rerender metrics.
    let text = res.report.to_text();
    assert!(text.contains("rerender_p95_ms "), "{text}");
    assert!(text.contains("rerender_max_ms "), "{text}");
    assert!(text.contains("rerender_bound_ms "), "{text}");
    assert!(text.contains("rerender_frame_p99_ms "), "{text}");
    let parsed = FpsReport::parse(&text).expect("parse fps report with rerender fields");
    assert_eq!(parsed, res.report);
    let summary = res.report.summary();
    assert!(summary.contains("rerender"), "{summary}");

    // FpsReport::check() must fail if rerender_max_ms exceeds rerender_bound_ms.
    let mut over_bound = res.report.clone();
    over_bound.p99_ms = 10.0;
    over_bound.fps = 100.0;
    over_bound.rerender_max_ms = over_bound.rerender_bound_ms + 1.0;
    assert!(
        over_bound.check().is_err(),
        "FpsReport::check() must fail when rerender_max_ms exceeds rerender_bound_ms"
    );
}
