//! The first-run tour model (REQ_UI_271): the steps, the state machine and the `help.tour`
//! commands.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_edit::tour::{TourHandle, TourState, TourTarget, TryIt, TOUR_STEPS};
use ticad_engine::command::Params;
use ticad_engine::Engine;

/// A state directory under the temp dir, removed on drop.
struct StateDir(PathBuf);

impl StateDir {
    fn new(tag: &str) -> StateDir {
        let dir = std::env::temp_dir().join(format!("ticad_tour_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        StateDir(dir)
    }
}

impl Drop for StateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn attached(dir: &Path) -> TourHandle {
    let tour = TourHandle::default();
    tour.attach(dir);
    tour
}

fn current_id(tour: &TourHandle) -> &'static str {
    tour.current().expect("a running step").target.id()
}

// req: REQ_UI_271
#[test]
fn req_ui_271_tour_offered_on_first_launch_only() {
    let dir = StateDir::new("offer");

    let first = attached(&dir.0);
    assert!(first.offer_on_launch(), "the first launch offers the tour");
    assert_eq!(first.state(), TourState::Offered);
    assert!(first.current().is_none(), "offered, not started");
    assert!(!first.offer_on_launch(), "offered once");

    // The next launch reads the flag, even though the offer was never answered.
    let second = attached(&dir.0);
    assert!(!second.offer_on_launch());
    assert_eq!(second.state(), TourState::Idle);

    // The tour can still be started by hand.
    assert!(second.start().is_some());

    // Starting it before any offer also counts as having seen it.
    let other = StateDir::new("started");
    assert!(attached(&other.0).start().is_some());
    assert!(!attached(&other.0).offer_on_launch());
}

// req: REQ_UI_271
#[test]
fn req_ui_271_tour_covers_main_panels_and_navigation() {
    let panels: BTreeSet<&str> = TOUR_STEPS
        .iter()
        .filter_map(|s| match s.target {
            TourTarget::Panel(id) => Some(id),
            TourTarget::Region(_) => None,
        })
        .collect();
    // The default panels of the layout (UI design guide, "Panels and the agent pane").
    for id in ["properties", "layers", "object_list", "nets", "select_filter", "console", "violations", "history"] {
        assert!(panels.contains(id), "no step for panel {id}");
    }
    // The Agent panel is in the layout too, and needs a step once it exists.
    assert!(!ui_panel_ids().contains("agent") || panels.contains("agent"), "no step for the Agent panel");

    let tried: Vec<TryIt> = TOUR_STEPS.iter().filter_map(|s| s.try_it).collect();
    let tries = |prefix: &str| tried.iter().any(|t| matches!(t, TryIt::Command(c) if c.starts_with(prefix)));
    assert!(tries("view.pan"), "no step invites a pan");
    assert!(tries("view.zoom"), "no step invites a zoom");
    assert!(tried.contains(&TryIt::OpenPalette), "no step invites opening the palette");
}

fn ui_source(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ticad-ui").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The stable IDs of the panels `ticad-ui` defines, read from its sources.
fn ui_panel_ids() -> BTreeSet<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ticad-ui/src/panels");
    let mut ids = BTreeSet::new();
    for entry in std::fs::read_dir(dir).expect("panel sources") {
        let text = std::fs::read_to_string(entry.expect("entry").path()).unwrap_or_default();
        for line in text.lines().filter(|l| l.contains("PANEL_ID: &str")) {
            ids.insert(line.split('"').nth(1).expect("panel id literal").to_string());
        }
    }
    ids
}

#[test]
fn tour_steps_reference_existing_ids() {
    let panels = ui_panel_ids();
    let app = ui_source("src/app.rs");
    let regions = app.split("pub struct RegionRects {").nth(1).and_then(|s| s.split('}').next()).expect("RegionRects");
    let en = ui_source("locales/en.ftl");
    let qps = ui_source("locales/qps.ftl");
    let reg = registry();

    let mut keys = BTreeSet::new();
    for step in TOUR_STEPS {
        match step.target {
            TourTarget::Panel(id) => assert!(panels.contains(id), "unknown panel {id}"),
            TourTarget::Region(id) => {
                assert!(regions.contains(&format!("pub {id}: Option<egui::Rect>")), "unknown region {id}")
            }
        }
        if let Some(TryIt::Command(id)) = step.try_it {
            assert!(reg.get(id).is_some(), "unknown command {id}");
        }
        for (key, english) in [(step.title_key, step.title), (step.text_key, &step.text.join(" "))] {
            assert!(keys.insert(key), "key {key} used twice");
            assert!(en.lines().any(|l| l == format!("{key} = {english}")), "en.ftl: {key} = {english}");
            assert!(qps.lines().any(|l| l.starts_with(&format!("{key} = ["))), "qps.ftl lacks {key}");
        }
        for sentence in step.text {
            assert!(sentence.ends_with('.'), "not a sentence: {sentence}");
            assert_eq!(sentence.matches(". ").count(), 0, "more than one sentence: {sentence}");
        }
    }
}

#[test]
fn next_back_and_finish_walk_the_steps() {
    let tour = TourHandle::default();
    assert!(tour.next().is_none(), "nothing runs yet");
    assert_eq!(tour.start(), Some(&TOUR_STEPS[0]));
    assert_eq!(tour.back(), Some(&TOUR_STEPS[0]), "back on the first step stays there");
    assert_eq!(tour.next(), Some(&TOUR_STEPS[1]));
    assert_eq!(tour.back(), Some(&TOUR_STEPS[0]));
    for step in &TOUR_STEPS[1..] {
        assert_eq!(tour.next(), Some(step));
    }
    assert!(tour.next().is_none());
    assert_eq!(tour.state(), TourState::Finished);
    assert!(tour.back().is_none());
    assert!(!tour.skip(), "a finished tour cannot be skipped");
    assert_eq!(tour.start(), Some(&TOUR_STEPS[0]), "it can be started again");
}

#[test]
fn skip_declines_an_offer_and_ends_a_running_tour() {
    let dir = StateDir::new("skip");
    let tour = attached(&dir.0);
    assert!(!tour.skip(), "nothing to skip");
    assert!(tour.offer_on_launch());
    assert!(tour.skip());
    assert_eq!(tour.state(), TourState::Skipped);
    assert!(!attached(&dir.0).offer_on_launch(), "a declined tour is not offered again");

    tour.start();
    assert!(tour.skip());
    assert!(tour.current().is_none());
    assert!(tour.next().is_none());
}

#[test]
fn steps_of_closed_panels_are_skipped() {
    let tour = TourHandle::default();
    tour.set_closed(["properties", "layers", "history"]);
    let mut seen = vec![tour.start().expect("first step").target.id()];
    while let Some(step) = tour.next() {
        seen.push(step.target.id());
    }
    assert!(seen.contains(&"nets") && seen.contains(&"console"));
    assert!(!seen.iter().any(|id| ["properties", "layers", "history"].contains(id)), "{seen:?}");
    assert_eq!(tour.state(), TourState::Finished);

    // back passes over a closed panel too
    tour.start();
    while current_id(&tour) != "object_list" {
        tour.next();
    }
    assert_eq!(tour.back().map(|s| s.target), Some(TourTarget::Region("canvas")));

    // closing the panel of the current step moves on to the next one
    tour.next();
    tour.set_closed(["object_list"]);
    assert_eq!(current_id(&tour), "nets");

    // closing the last panel while its step shows finishes the tour
    tour.set_closed(std::iter::empty::<&str>());
    while current_id(&tour) != "history" {
        tour.next();
    }
    tour.set_closed(["history"]);
    assert_eq!(tour.state(), TourState::Finished);
}

#[test]
fn help_commands_start_and_end_the_tour() {
    let reg = registry();
    let mut engine = Engine::new();
    let tour = reg.tour();
    // `registry()` attaches no state directory, so nothing is written here.
    let reply = reg.invoke(&mut engine, "help.tour_skip", Params::new());
    assert!(!reply.is_error);
    assert_eq!(reply.text, "no tour to end");

    let reply = reg.invoke(&mut engine, "help.tour", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(reply.text, format!("tour started: {}", TOUR_STEPS[0].title));
    tour.next();
    reg.invoke(&mut engine, "help.tour", Params::new());
    assert_eq!(tour.current(), Some(&TOUR_STEPS[0]), "help.tour starts again from the first step");

    let reply = reg.invoke(&mut engine, "help.tour_skip", Params::new());
    assert_eq!(reply.text, "tour ended");
    assert_eq!(tour.state(), TourState::Skipped);
    for id in ["help.tour", "help.tour_skip"] {
        let spec = reg.get(id).expect(id);
        assert!(spec.read_only, "{id}");
        assert_eq!(spec.menu.as_deref(), Some("Help"));
    }
}

#[test]
fn plugin_reload_keeps_the_tour() {
    let dir = StateDir::new("reload");
    let reg = registry();
    let tour = reg.tour();
    tour.attach(&dir.0);
    let mut engine = Engine::new();
    engine.set_dispatch(std::sync::Arc::new(reg));
    tour.start();
    tour.next();

    let reply = engine.invoke("plugin.reload", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(tour.current(), Some(&TOUR_STEPS[1]), "the running tour carries on");

    // The new registry's commands act on the tour the UI already holds.
    let reply = engine.invoke("help.tour_skip", Params::new());
    assert_eq!(reply.text, "tour ended");
    assert_eq!(tour.state(), TourState::Skipped);
}
