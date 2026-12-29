//! An auto-routing run on screen (T3.071, UIG-023): the canvas draws the branch, the message bar
//! offers keeping or discarding it, and the board changes only on keep.

mod common;

use std::time::{Duration, Instant};

use ticad_engine::command::Params;
use ticad_ui::panels::overview::{OverviewPanel, PANEL_ID};
use ticad_ui::testkit::{compare_screenshots, CompareTolerance, UiTestKit};

/// A kit on a copy of pic_programmer with its routes removed.
fn unrouted_kit() -> (BoardDir, UiTestKit) {
    let src = common::corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let dir = std::env::temp_dir().join(format!("ticad-ui-autoroute-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = BoardDir(dir);
    for ext in ["kicad_pcb", "kicad_pro"] {
        let f = src.with_extension(ext);
        if f.exists() {
            std::fs::copy(&f, dir.0.join(f.file_name().unwrap())).unwrap();
        }
    }
    let mut engine = ticad_dsl::front_end_engine();
    engine.set_online_drc(false);
    engine.open(&dir.0.join("pic_programmer.kicad_pcb")).unwrap();
    let r = engine.invoke("route.unroute", Params::new().text("scope", "board"));
    assert!(!r.is_error, "{}", r.text);
    let mut kit = UiTestKit::with_engine(engine, [1200, 800]).expect("kit");
    kit.render_initial();
    (dir, kit)
}

struct BoardDir(std::path::PathBuf);

impl Drop for BoardDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Step frames until a widget whose name starts with `start` is (not) there.
fn wait_for(kit: &mut UiTestKit, start: &str, there: bool) {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        // An idle tick takes in what the engine published, as the window's event loop does.
        kit.step_frame();
        if kit.widget_tree().iter().any(|n| n.name.as_deref().is_some_and(|s| s.starts_with(start))) == there {
            return;
        }
        let names: Vec<_> = kit.widget_tree().into_iter().filter_map(|n| n.name).collect();
        assert!(Instant::now() < deadline, "waiting for {start:?} ({there}): {names:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn tracks(kit: &UiTestKit) -> usize {
    kit.shell().state.handle.latest().unwrap().board.tracks.len()
}

// req: REQ_RTE_157
#[test]
fn req_rte_157_message_bar_stops_and_keeps_the_routes() {
    let (_dir, mut kit) = unrouted_kit();
    kit.shell_mut().state.send_command("route.auto", Params::new().text("scope", "all").text("seconds", "600"));
    wait_for(&mut kit, "Stop and keep", true);
    let deadline = Instant::now() + Duration::from_secs(180);
    while kit.shell().state.handle.route_run().expect("running").view().board.tracks.is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(tracks(&kit), 0);
    // UIG-110: the status bar lists the job under its own name, with determinate progress and
    // Cancel.
    wait_for(&mut kit, "Cancel", true);
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        kit.step_frame();
        let job = kit.shell().state.status.jobs.iter().find(|j| j.title == "Auto-routing").cloned();
        if let Some((done, total)) = job.and_then(|j| j.progress).filter(|&(_, total)| total > 0) {
            assert!(done <= total, "{done}/{total}");
            let bar = kit.widget_tree().into_iter().find(|n| n.role == egui::accesskit::Role::ProgressIndicator);
            let text = bar.and_then(|n| n.name).unwrap_or_default();
            if text.split_once('/').is_some_and(|(d, t)| d.parse::<usize>().is_ok() && t == total.to_string()) {
                break;
            }
        }
        assert!(Instant::now() < deadline, "no determinate progress: {:?}", kit.shell().state.status.jobs);
        std::thread::sleep(Duration::from_millis(20));
    }
    kit.click_by_name("Stop and keep").expect("the bar's button");
    wait_for(&mut kit, "Stop and keep", false);
    let deadline = Instant::now() + Duration::from_secs(180);
    while kit.shell().state.handle.route_run().is_some() {
        assert!(Instant::now() < deadline);
        kit.step_frame();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(tracks(&kit) > 0);
}

/// The canvas shows the branch of a stopped run while the board is unchanged; discarding brings
/// the board back.
#[test]
fn canvas_draws_the_branch_until_it_is_discarded() {
    let (_dir, mut kit) = unrouted_kit();
    kit.settle();
    let canvas = kit.regions().dock_area.expect("canvas");
    // Below where the message bar goes, so that only the board's drawing differs.
    let area = egui::Rect::from_min_max(canvas.min + egui::vec2(0.0, canvas.height() * 0.25), canvas.max);
    let board_only = kit.screenshot_region(area);
    kit.shell_mut().state.send_command("route.auto", Params::new().text("scope", "all").text("seconds", "600"));
    wait_for(&mut kit, "Stop and keep", true);
    let deadline = Instant::now() + Duration::from_secs(180);
    let run = kit.shell().state.handle.route_run().expect("running");
    while run.view().board.tracks.len() < 3 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(kit.shell().state.handle.jobs().cancel(run.job_key()));
    wait_for(&mut kit, "Keep routes", true);
    kit.settle();
    assert_eq!(tracks(&kit), 0);
    let strict = CompareTolerance::strict();
    let branch = compare_screenshots(&kit.screenshot_region(area), &board_only, &strict);
    assert!(branch.differing_pixels > 100, "the branch is not drawn: {} pixels differ", branch.differing_pixels);

    kit.click_by_name("Discard routes").expect("the bar's button");
    wait_for(&mut kit, "Keep routes", false);
    kit.settle();
    assert!(kit.shell().state.handle.route_run().is_none());
    assert_eq!(tracks(&kit), 0);
    let back = compare_screenshots(&kit.screenshot_region(area), &board_only, &strict);
    assert!(back.differing_pixels < branch.differing_pixels / 10, "{} pixels still differ", back.differing_pixels);
}

/// Whether the window goes idle: no frame is asked for during half a second, within 30 s.
fn goes_idle(kit: &mut UiTestKit) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut quiet = 0;
    while quiet < 25 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        quiet = if kit.step_frame() { 0 } else { quiet + 1 };
    }
    quiet == 25
}

/// The overview shares the canvas's scene, whose cache key is not the board's revision once a
/// run's branch has been drawn: after keeping the routes the thumbnail must still be of the new
/// revision and the window must go idle (UIG-109).
#[test]
fn overview_is_ready_and_the_window_idle_after_keeping_a_shown_branch() {
    let (_dir, mut kit) = unrouted_kit();
    kit.settle();
    let base_rev = kit.shell().state.snapshot.as_ref().expect("board").rev;
    kit.shell_mut().state.send_command("route.auto", Params::new().text("scope", "all").text("seconds", "600"));
    wait_for(&mut kit, "Stop and keep", true);
    let deadline = Instant::now() + Duration::from_secs(180);
    let run = kit.shell().state.handle.route_run().expect("running");
    while run.view().board.tracks.len() < 3 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(kit.shell().state.handle.jobs().cancel(run.job_key()));
    wait_for(&mut kit, "Keep routes", true);
    // The canvas has drawn the branch of this revision.
    kit.settle();
    kit.click_by_name("Keep routes").expect("the bar's button");
    wait_for(&mut kit, "Keep routes", false);
    let deadline = Instant::now() + Duration::from_secs(180);
    while kit.shell().state.handle.route_run().is_some() || tracks(&kit) == 0 {
        assert!(Instant::now() < deadline);
        kit.step_frame();
        std::thread::sleep(Duration::from_millis(20));
    }
    kit.settle();
    assert!(goes_idle(&mut kit), "the window keeps asking for frames");
    let rev = kit.shell().state.snapshot.as_ref().expect("board").rev;
    assert!(rev > base_rev);
    let overview = kit.shell().workspace.panel::<OverviewPanel>(PANEL_ID).expect("overview");
    assert!(overview.is_ready_for_rev(rev), "no thumbnail of revision {rev}");
}
