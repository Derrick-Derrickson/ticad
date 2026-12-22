//! The first-run tour as data and its state machine (REQ_UI_271, ARCH_UI_015), with the
//! `help.tour` and `help.tour_skip` commands. The UI draws it: it offers the tour, outlines each
//! step's target and reports the panels the user has closed.

use crate::registry::{CommandSpec, Registry};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_engine::Reply;

/// The file in the user's state directory whose presence means the tour has been offered.
const SEEN_FILE: &str = "tour_seen";

/// What a step points at: a panel ID (UIG-021) or a region of the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourTarget {
    Panel(&'static str),
    Region(&'static str),
}

impl TourTarget {
    pub fn id(self) -> &'static str {
        match self {
            TourTarget::Panel(id) | TourTarget::Region(id) => id,
        }
    }
}

/// What a step invites the user to try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TryIt {
    /// A registry command ID.
    Command(&'static str),
    /// The command palette, which is part of the window and has no command.
    OpenPalette,
}

/// One step of the tour. `title` and `text` are the English of the messages `title_key` and
/// `text_key` in the UI catalogues.
#[derive(Debug, PartialEq, Eq)]
pub struct TourStep {
    pub target: TourTarget,
    pub title_key: &'static str,
    pub title: &'static str,
    pub text_key: &'static str,
    pub text: [&'static str; 2],
    pub try_it: Option<TryIt>,
}

macro_rules! step {
    ($target:expr, $slug:literal, $title:literal, $first:literal, $second:literal, $try_it:expr) => {
        TourStep {
            target: $target,
            title_key: concat!("tour-", $slug, "-title"),
            title: $title,
            text_key: concat!("tour-", $slug, "-text"),
            text: [$first, $second],
            try_it: $try_it,
        }
    };
}

/// The steps in order: navigation first, then the default panels of the layout.
pub const TOUR_STEPS: &[TourStep] = &[
    step!(
        TourTarget::Region("canvas"), "pan", "Pan the Board",
        "Drag with the middle mouse button to move around the board.",
        "The arrow keys pan too.",
        Some(TryIt::Command("view.pan_left"))
    ),
    step!(
        TourTarget::Region("canvas"), "zoom", "Zoom the Board",
        "Turn the mouse wheel to zoom about the pointer.",
        "Zoom to Fit Board shows the whole board again.",
        Some(TryIt::Command("view.zoom_in"))
    ),
    step!(
        TourTarget::Region("canvas"), "palette", "Command Palette",
        "Press Ctrl+Shift+P to search every command by name.",
        "Choose a result to run it.",
        Some(TryIt::OpenPalette)
    ),
    step!(
        TourTarget::Panel("properties"), "properties", "Properties",
        "This panel shows the properties of the selection.",
        "With nothing selected, it shows the board.",
        None
    ),
    step!(
        TourTarget::Panel("layers"), "layers", "Layers",
        "Choose the active layer here.",
        "You can also show, hide and colour each layer.",
        None
    ),
    step!(
        TourTarget::Panel("object_list"), "objects", "Object List",
        "This table lists the selected or filtered objects.",
        "You can change many of its values here.",
        None
    ),
    step!(
        TourTarget::Panel("nets"), "nets", "Nets",
        "This table lists the nets of the board.",
        "Use it to find a net and see its length.",
        None
    ),
    step!(
        TourTarget::Panel("select_filter"), "select-filter", "Selection Filter",
        "Choose which types of object a click can select.",
        "Clear a type to leave those objects alone.",
        None
    ),
    step!(
        TourTarget::Panel("console"), "console", "Console",
        "Every command you run is shown here as tl text.",
        "Command output and messages appear here too.",
        None
    ),
    step!(
        TourTarget::Panel("violations"), "violations", "Violations",
        "DRC results are listed here by rule.",
        "Choose a violation to see it on the board.",
        None
    ),
    step!(
        TourTarget::Panel("history"), "history", "History",
        "This panel lists your changes to the board.",
        "Go back to any of them from the list.",
        None
    ),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TourState {
    /// Not offered or started in this session.
    #[default]
    Idle,
    /// Offered at first launch and not yet answered.
    Offered,
    /// Showing the step at this index of [`TOUR_STEPS`].
    Running(usize),
    /// Declined or ended early.
    Skipped,
    Finished,
}

#[derive(Debug, Default)]
struct Tour {
    state: TourState,
    /// The first-run flag: the tour has been offered or started.
    seen: bool,
    seen_file: Option<PathBuf>,
    closed: BTreeSet<String>,
}

impl Tour {
    fn open(&self, index: &usize) -> bool {
        !self.closed.contains(TOUR_STEPS[*index].target.id())
    }

    /// Show the first step at or after `from` whose target is not closed, or finish.
    fn run_from(&mut self, from: usize) {
        self.state = match (from..TOUR_STEPS.len()).find(|i| self.open(i)) {
            Some(i) => TourState::Running(i),
            None => TourState::Finished,
        };
    }

    fn current(&self) -> Option<&'static TourStep> {
        match self.state {
            TourState::Running(i) => Some(&TOUR_STEPS[i]),
            _ => None,
        }
    }

    /// A failed write is ignored: the only cost is that the tour is offered again.
    fn mark_seen(&mut self) {
        self.seen = true;
        if let Some(file) = &self.seen_file {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, "");
        }
    }
}

/// The tour of one front end, shared by the registry commands and the UI.
#[derive(Clone, Debug, Default)]
pub struct TourHandle(Arc<Mutex<Tour>>);

impl TourHandle {
    /// The state directory of the current user.
    pub fn default_state_dir() -> Option<PathBuf> {
        ticad_platform::data_dir().map(|d| d.join("ticad"))
    }

    /// Keep the first-run flag in `state_dir`. Without this it lasts as long as the handle.
    pub fn attach(&self, state_dir: &Path) {
        let mut tour = self.0.lock().unwrap();
        let file = state_dir.join(SEEN_FILE);
        tour.seen = file.exists();
        tour.seen_file = Some(file);
    }

    /// Call at launch: `true` on the first launch only, when the UI should offer the tour.
    pub fn offer_on_launch(&self) -> bool {
        let mut tour = self.0.lock().unwrap();
        if tour.seen || tour.state != TourState::Idle {
            return false;
        }
        tour.mark_seen();
        tour.state = TourState::Offered;
        true
    }

    /// Start, or start again, from the first step; also the answer "yes" to the offer.
    pub fn start(&self) -> Option<&'static TourStep> {
        let mut tour = self.0.lock().unwrap();
        tour.mark_seen();
        tour.run_from(0);
        tour.current()
    }

    /// The following step; after the last one the tour is finished.
    pub fn next(&self) -> Option<&'static TourStep> {
        let mut tour = self.0.lock().unwrap();
        if let TourState::Running(i) = tour.state {
            tour.run_from(i + 1);
        }
        tour.current()
    }

    /// The step before; the first step stays.
    pub fn back(&self) -> Option<&'static TourStep> {
        let mut tour = self.0.lock().unwrap();
        if let TourState::Running(i) = tour.state
            && let Some(before) = (0..i).rev().find(|j| tour.open(j))
        {
            tour.state = TourState::Running(before);
        }
        tour.current()
    }

    /// Decline the offer or end the running tour; `false` when there is neither.
    pub fn skip(&self) -> bool {
        let mut tour = self.0.lock().unwrap();
        let active = matches!(tour.state, TourState::Offered | TourState::Running(_));
        if active {
            tour.state = TourState::Skipped;
        }
        active
    }

    /// Replace the set of panels and regions the user has closed. Their steps are passed over, and
    /// a running tour moves on if its own step is among them.
    pub fn set_closed<I>(&self, ids: I)
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        let mut tour = self.0.lock().unwrap();
        tour.closed = ids.into_iter().map(Into::into).collect();
        if let TourState::Running(i) = tour.state {
            tour.run_from(i);
        }
    }

    pub fn state(&self) -> TourState {
        self.0.lock().unwrap().state
    }

    /// The step being shown, while the tour runs.
    pub fn current(&self) -> Option<&'static TourStep> {
        self.0.lock().unwrap().current()
    }
}

/// Register `help.tour` and `help.tour_skip`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut start = CommandSpec::new("help.tour", "Take the Tour");
    start.description = "Start the tour of the main panels and navigation from its first step.".into();
    start.keywords = vec!["tour".into(), "help".into(), "introduction".into(), "first run".into()];
    start.menu = Some("Help".into());
    start.example = Some("help.tour".into());
    start.read_only = true;
    let tour = r.tour();
    r.register(
        start,
        Box::new(move |_, _| match tour.start() {
            Some(step) => Reply::text(format!("tour started: {}", step.title)),
            None => Reply::text("tour finished: every step's panel is closed"),
        }),
    )?;

    let mut skip = CommandSpec::new("help.tour_skip", "End Tour");
    skip.description = "End the running tour or decline the offer of one.".into();
    skip.keywords = vec!["tour".into(), "help".into(), "skip".into(), "stop".into()];
    skip.menu = Some("Help".into());
    skip.example = Some("help.tour_skip".into());
    skip.read_only = true;
    let tour = r.tour();
    r.register(
        skip,
        Box::new(move |_, _| Reply::text(if tour.skip() { "tour ended" } else { "no tour to end" })),
    )
}
