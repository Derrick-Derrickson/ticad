//! Incremental scene update and bounded GPU upload tests (T2.024).

use std::collections::BTreeSet;
use std::path::PathBuf;
use ticad_core::{ChangeSet, Op, Session};
use ticad_model::{
    font::FontDb, Graphic, GraphicGeom, Item, ItemKind, LayerId, NetId, Point, Shape, Track, TrackGeom, Via,
};
use ticad_render::composite::{CompositeParams, LayerCache};
use ticad_render::update::{
    prepare_update, SceneUploader, DEFAULT_UPLOAD_BYTES_PER_FRAME,
};
use ticad_render::{Gpu, GpuScene, Image, Scene, SceneLayer, TokenModel, ViewRequest};

const BOARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("ticad-render-update-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn open_corpus_copy(tag: &str) -> (Session, TempDir) {
    let tmp = TempDir::new(tag);
    let dst = tmp.path.join("board.kicad_pcb");
    std::fs::copy(BOARD, &dst).expect("copy corpus board");
    let session = Session::open(&dst).expect("open copied board");
    (session, tmp)
}

fn open_gpu() -> Option<Gpu> {
    match Gpu::new(None) {
        Ok(g) => Some(g),
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(),
                "no graphics adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1"
            );
            None
        }
    }
}

fn assert_images_close(a: &Image, b: &Image, max_mean_diff: f64, max_bad_frac: f64) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let sum: u64 = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .map(|(p, q)| p[0].abs_diff(q[0]) as u64 + p[1].abs_diff(q[1]) as u64 + p[2].abs_diff(q[2]) as u64)
        .sum();
    let mean = sum as f64 / (a.width as f64 * a.height as f64 * 3.0);
    let bad = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p[0].abs_diff(q[0]) > 48 || p[1].abs_diff(q[1]) > 48 || p[2].abs_diff(q[2]) > 48)
        .count();
    assert!(mean < max_mean_diff, "mean channel difference {mean} >= {max_mean_diff}");
    assert!(
        (bad as f64) < max_bad_frac * (a.width * a.height) as f64,
        "{bad} pixels differ strongly"
    );
}

fn upload_all(gpu: &Gpu, gs: &mut GpuScene, upd: ticad_render::update::SceneUpdate) {
    let mut uploader = SceneUploader::new(upd, DEFAULT_UPLOAD_BYTES_PER_FRAME);
    loop {
        let stats = uploader.step(gpu, gs);
        if stats.done {
            break;
        }
    }
}

#[test]
fn incremental_scene_equals_full_rebuild() {
    let (mut session, _tmp) = open_corpus_copy("eq");
    let rx = session.subscribe();
    let fonts = FontDb::none();

    let mut inc_scene = Scene::build(&session.board, &fonts);
    let gpu = open_gpu();
    let mut gs = gpu.as_ref().map(|g| g.upload(&inc_scene));

    let step_check = |step: &str,
                      session: &Session,
                      inc_scene: &mut Scene,
                      gs: &mut Option<GpuScene>| {
        let changes = rx.try_recv().unwrap_or_else(|e| panic!("missing changeset at {step}: {e}"));
        assert!(rx.try_recv().is_err(), "unexpected extra changeset at {step}");
        let upd = prepare_update(&session.board, &fonts, &changes);
        if let (Some(g), Some(scene_gpu)) = (&gpu, gs.as_mut()) {
            assert!(inc_scene.apply_update(upd.clone()), "apply_update rejected rev at {step}");
            upload_all(g, scene_gpu, upd);
        } else {
            assert!(inc_scene.apply_update(upd), "apply_update rejected rev at {step}");
        }
        let full_scene = Scene::build(&session.board, &fonts);
        assert_eq!(inc_scene.bbox_mm, full_scene.bbox_mm, "scene bbox mismatch at {step}");
        assert_eq!(inc_scene.layers, full_scene.layers, "incremental scene layers differ at {step}");
        full_scene
    };

    // 1. Add a track on F.Cu
    let net = session.board.intern_net("N1");
    let track = Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0, 10.0), b: Point::mm(25.0, 15.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: "t2024-track-1".into(),
    };
    session.apply(vec![Op::AddTrack(track)]).expect("add track");
    step_check("add track", &session, &mut inc_scene, &mut gs);

    // 2. Add a via spanning F.Cu..B.Cu
    let via = Via {
        pos: Point::mm(25.0, 15.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "t2024-via-1".into(),
        drill_info: Default::default(),
    };
    session.apply(vec![Op::AddVia(via)]).expect("add via");
    step_check("add via", &session, &mut inc_scene, &mut gs);

    // 3. Add a graphic on B.SilkS
    let gr = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::mm(12.0, 12.0), b: Point::mm(18.0, 18.0) }),
        layer: LayerId::B_SILKS,
        width: 150_000,
        filled: false,
        net: NetId::NONE,
        uuid: "t2024-gr-1".into(),
    };
    session.apply(vec![Op::Add(Item::Graphic(gr))]).expect("add graphic");
    step_check("add graphic", &session, &mut inc_scene, &mut gs);

    // 4. Remove the graphic
    session
        .apply(vec![Op::Remove(ticad_core::ops::ItemRef::new(ItemKind::Graphic, "t2024-gr-1"))])
        .expect("remove graphic");
    step_check("remove graphic", &session, &mut inc_scene, &mut gs);

    // 5. Undo the remove
    assert!(session.undo(), "undo remove");
    let full_scene = step_check("undo remove", &session, &mut inc_scene, &mut gs);

    if let (Some(g), Some(scene_gpu)) = (&gpu, &gs) {
        let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&session.board, &TokenModel::default());
        let full_gpu = g.upload(&full_scene);
        let img_inc = g.render(scene_gpu, &view);
        let img_full = g.render(&full_gpu, &view);
        assert_images_close(&img_inc, &img_full, 0.5, 0.001);
    }
}

#[test]
fn upload_per_frame_is_bounded() {
    let Some(gpu) = open_gpu() else { return };
    let (session, _tmp) = open_corpus_copy("bounded");
    let fonts = FontDb::none();

    let whole = ChangeSet::whole_board(1);
    let update = prepare_update(&session.board, &fonts, &whole);

    let budget = 4096usize;
    let mut uploader = SceneUploader::new(update, budget);
    let mut gs = GpuScene::empty();

    let mut frames = 0usize;
    loop {
        let stats = uploader.step(&gpu, &mut gs);
        frames += 1;
        assert!(
            stats.bytes_uploaded <= budget,
            "frame {frames} uploaded {} bytes, exceeding budget {budget}",
            stats.bytes_uploaded
        );
        if stats.done {
            break;
        }
        assert!(frames < 10_000, "uploader did not terminate");
    }
    assert!(frames > 1, "expected multi-frame bounded upload, finished in {frames} frame(s)");

    let full_scene = Scene::build(&session.board, &fonts);
    let full_gpu = gpu.upload(&full_scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&session.board, &TokenModel::default());
    let img_inc = gpu.render(&gs, &view);
    let img_full = gpu.render(&full_gpu, &view);
    assert_images_close(&img_inc, &img_full, 0.5, 0.001);
}

#[test]
fn untouched_layers_not_rerendered() {
    let Some(gpu) = open_gpu() else { return };
    let (mut session, _tmp) = open_corpus_copy("untouched");
    let rx = session.subscribe();
    let fonts = FontDb::none();

    let scene = Scene::build(&session.board, &fonts);
    let mut gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }.resolve(&session.board, &TokenModel::default());
    let params = CompositeParams::from_view(&view);
    let target = gpu.target(view.px.0, view.px.1);

    let mut cache = LayerCache::new();
    let s1 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert!(s1.geometry_passes > 1, "expected multiple layers in initial draw");

    // Edit only F.Cu.
    let net = session.board.intern_net("N1");
    let track = Track {
        geom: TrackGeom::Segment { a: Point::mm(15.0, 15.0), b: Point::mm(30.0, 20.0) },
        width: 300_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: "t2024-only-fcu".into(),
    };
    session.apply(vec![Op::AddTrack(track)]).expect("add track on F.Cu");
    let changes = rx.recv().expect("changeset");

    let upd = prepare_update(&session.board, &fonts, &changes);
    let keys: BTreeSet<SceneLayer> = upd.layers.keys().copied().collect();
    assert_eq!(keys, BTreeSet::from([SceneLayer::Board(LayerId::F_CU)]));

    upload_all(&gpu, &mut gs, upd);

    let s2 = cache.draw(&gpu, &gs, &view, &params, &target);
    assert_eq!(s2.geometry_passes, 1, "only the 1 touched layer (F.Cu) should be re-rendered");
    assert_eq!(s2.composite_passes, 1);
}

#[test]
fn stale_gpu_upload_is_skipped() {
    let Some(gpu) = open_gpu() else { return };
    let (session, _tmp) = open_corpus_copy("stale");
    let fonts = FontDb::none();

    let mut gs = GpuScene::empty();
    let u2 = prepare_update(&session.board, &fonts, &ChangeSet::whole_board(2));
    upload_all(&gpu, &mut gs, u2);

    // An older revision (1) must be skipped immediately without uploading bytes.
    let u1 = prepare_update(&session.board, &fonts, &ChangeSet::whole_board(1));
    let mut stale_uploader = SceneUploader::new(u1, DEFAULT_UPLOAD_BYTES_PER_FRAME);
    let stats = stale_uploader.step(&gpu, &mut gs);
    assert!(stats.done);
    assert_eq!(stats.bytes_uploaded, 0);
    assert_eq!(stats.layers_completed, 0);
}
