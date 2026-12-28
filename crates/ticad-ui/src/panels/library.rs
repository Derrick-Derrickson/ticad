//! The Libraries panel (T3.139, REQ_LIB_073 to REQ_LIB_076, ARCH_LIB_001, ARCH_UI_010): a tree
//! of favourite libraries, recently used footprints and every visible library, narrowed by a
//! wildcard or regular-expression search and by library, pad count and the symbol's footprint
//! filters, with a 2D preview and the metadata of the selected footprint.
//!
//! A catalogue thread reads the library tables, keeps each library's metadata index (refreshed
//! by a background job), follows the library change events and the user's lists, and runs the
//! search; a preview thread loads the selected footprint and draws it with the board renderer.
//! The UI thread only submits what was typed and lays out the rows that are visible (UIG-107).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use egui::{ComboBox, Rect, RichText, Sense, TextEdit, Vec2};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_edit::commands::lib_recent::recent_limit;
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_lib::table::KICAD_FORMAT;
use ticad_lib::{
    search, FootprintMeta, LibId, Library, LibraryChange, LibraryIndex, LibrarySources,
    LibraryWatcher, Pattern, PrettyLibrary, Resolver, SearchFilters, UserLibraries,
    DEFAULT_RECENT_LIMIT,
};
use ticad_model::par::{NoCtx, TaskCtx};
use ticad_model::{Board, Footprint, LayerDef, NetId, Rect as BoardRect};
use ticad_render::{Gpu, LayerFilter, Scene, TokenModel, ViewRequest};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show libraries` (UIG-021).
pub const PANEL_ID: &str = "libraries";

/// Pixel size of the rendered preview; it is scaled to the space the panel has.
const PREVIEW_PX: (u32, u32) = (480, 360);
/// How often the catalogue thread looks for changes of the favourite and recent lists.
const LISTS_POLL: Duration = Duration::from_millis(500);
/// Shortest time between two partial listings while the libraries are first read.
const PARTIAL_EVERY: Duration = Duration::from_millis(100);
/// Longest stall, each time round, to ask whether the file watcher has had its first look.
const BASELINE_WAIT: Duration = Duration::from_millis(10);
/// How often a wait for a first indexing looks whether the panel is closing.
const STOP_POLL: Duration = Duration::from_millis(20);
/// Tells the index jobs of one panel from those of another, so that each cancels its own.
static CATALOGUES: AtomicUsize = AtomicUsize::new(0);
/// From this width the preview sits beside the tree instead of below it.
const SIDE_BY_SIDE: f32 = 560.0;
/// Rows of height the tree and preview keep in a short dock; the panel scrolls to reach them.
const MIN_BODY_ROWS: f32 = 12.0;

/// What the tree should show.
#[derive(Clone, PartialEq)]
struct Query {
    board: Option<PathBuf>,
    text: String,
    regex: bool,
    library: Option<String>,
    pads: (Option<usize>, Option<usize>),
    filters: Vec<String>,
    recent_limit: usize,
}

impl Query {
    fn filtering(&self) -> bool {
        !self.text.trim().is_empty()
            || self.library.is_some()
            || self.pads != (None, None)
            || !self.filters.is_empty()
    }
}

/// One library of a listing.
struct Listed {
    nickname: String,
    dir: PathBuf,
    index: Arc<LibraryIndex>,
    /// Positions in the index of the footprints that pass the search and filters.
    hits: Vec<u32>,
    /// Whether the tree has a node for the library.
    shown: bool,
}

/// What the catalogue thread publishes.
struct Listing {
    /// The query this answers.
    seq: u64,
    /// More libraries are still being read.
    loading: bool,
    filtering: bool,
    libraries: Vec<Listed>,
    pinned: Vec<String>,
    /// Recent footprints that pass, newest first, as (library, index entry).
    recent: Vec<(usize, u32)>,
    /// Table entries and files that could not be read.
    problems: usize,
    total: usize,
}

impl Listing {
    fn library(&self, nickname: &str) -> Option<usize> {
        self.libraries.iter().position(|l| l.nickname == nickname)
    }

    fn entry(&self, lib: usize, entry: u32) -> Option<&FootprintMeta> {
        self.libraries.get(lib)?.index.entries().get(entry as usize)
    }

    fn find(&self, id: &LibId) -> Option<(&Listed, &FootprintMeta)> {
        let lib = &self.libraries[self.library(&id.nickname)?];
        Some((lib, lib.index.get(&id.name)?))
    }
}

// ---------------------------------------------------------------------------
// The catalogue thread.

enum Msg {
    Query(u64, Box<Query>, egui::Context),
    /// The library watcher has events.
    FilesChanged,
    /// A listing the panel no longer shows, to be freed off the UI thread.
    Dispose(Arc<Listing>),
    Stop,
}

struct Source {
    nickname: String,
    dir: PathBuf,
    index: Arc<LibraryIndex>,
}

struct Catalogue {
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    out: Sender<Arc<Listing>>,
    jobs: Arc<Jobs>,
    /// The key of this catalogue's index jobs.
    job_key: String,
    user: UserLibraries,
    query: Option<(u64, Query, egui::Context)>,
    new_query: bool,
    files_changed: bool,
    stop: bool,
    /// The user cancelled the first indexing of a library: the others are not started.
    cancelled: bool,
    /// The libraries are still to be looked at again once the watcher has its baseline.
    unverified: bool,
    /// The board whose tables were read last; `None` before the first read.
    board: Option<Option<PathBuf>>,
    resolver: Option<Resolver>,
    sources: Vec<Source>,
    table_problems: usize,
    watcher: Option<(LibraryWatcher, Receiver<LibraryChange>)>,
    pinned: Vec<String>,
    recent_seen: Vec<LibId>,
    recent: Vec<LibId>,
}

impl Catalogue {
    fn new(
        rx: Receiver<Msg>,
        tx: Sender<Msg>,
        out: Sender<Arc<Listing>>,
        jobs: Arc<Jobs>,
        user: UserLibraries,
    ) -> Self {
        Self {
            rx,
            tx,
            out,
            jobs,
            job_key: format!("lib.index:{}", CATALOGUES.fetch_add(1, Ordering::Relaxed)),
            user,
            query: None,
            new_query: false,
            files_changed: false,
            stop: false,
            cancelled: false,
            unverified: false,
            board: None,
            resolver: None,
            sources: Vec::new(),
            table_problems: 0,
            watcher: None,
            pinned: Vec::new(),
            recent_seen: Vec::new(),
            recent: Vec::new(),
        }
    }

    fn accept(&mut self, msg: Msg) {
        match msg {
            Msg::Query(seq, query, ctx) => {
                self.query = Some((seq, *query, ctx));
                self.new_query = true;
            }
            Msg::FilesChanged => self.files_changed = true,
            Msg::Dispose(listing) => drop(listing),
            Msg::Stop => self.stop = true,
        }
    }

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.accept(msg);
        }
    }

    fn run(mut self) {
        loop {
            match self.rx.recv_timeout(LISTS_POLL) {
                Ok(msg) => self.accept(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.drain();
            if self.stop {
                return;
            }
            let Some(board) = self.query.as_ref().map(|q| q.1.board.clone()) else {
                continue;
            };
            if self.board.as_ref() != Some(&board) {
                self.load(board);
                continue;
            }
            let mut publish = std::mem::take(&mut self.new_query);
            if std::mem::take(&mut self.files_changed) {
                publish |= self.follow_changes();
            }
            publish |= self.verify();
            publish |= self.read_lists(false);
            if publish {
                self.publish(false);
            }
        }
    }

    /// Read the library tables of `board` and bring the index of every visible library up to
    /// date, publishing what there is as it goes.
    fn load(&mut self, board: Option<PathBuf>) {
        self.board = Some(board.clone());
        self.cancelled = false;
        // Watch first, so that no change between indexing and watching is lost.
        let sources = LibrarySources::for_board(board.as_deref());
        match &self.watcher {
            Some((watcher, _)) => watcher.set_sources(sources),
            None => {
                let tx = self.tx.clone();
                let wake = Arc::new(move || {
                    let _ = tx.send(Msg::FilesChanged);
                });
                self.watcher = Some(LibraryWatcher::start(sources, wake));
            }
        }
        let (resolver, problems) = Resolver::for_board(board.as_deref());
        self.table_problems = problems.len();
        let mut wanted: Vec<(String, PathBuf)> = Vec::new();
        for resolved in resolver.entries() {
            let entry = &resolved.entry;
            if !entry.enabled || !entry.visible || !entry.format.eq_ignore_ascii_case(KICAD_FORMAT)
            {
                continue;
            }
            match resolved.location {
                Ok(dir) => wanted.push((entry.nickname.clone(), dir)),
                Err(_) => self.table_problems += 1,
            }
        }
        wanted.sort_by_cached_key(|(nickname, _)| (nickname.to_lowercase(), nickname.clone()));
        self.resolver = Some(resolver);
        let mut old = std::mem::take(&mut self.sources);
        let count = wanted.len();
        let mut published = Instant::now();
        for (i, (nickname, dir)) in wanted.into_iter().enumerate() {
            let index = old
                .iter()
                .position(|s| s.nickname == nickname && s.dir == dir)
                .map(|at| old.swap_remove(at).index);
            let index = self.refresh(&nickname, &dir, index);
            self.sources.push(Source {
                nickname,
                dir,
                index,
            });
            self.drain();
            if self.stop {
                return;
            }
            if published.elapsed() >= PARTIAL_EVERY && i + 1 < count {
                self.read_lists(true);
                self.publish(true);
                published = Instant::now();
            }
        }
        self.new_query = false;
        self.read_lists(true);
        self.publish(false);
        self.unverified = !self.cancelled;
    }

    /// Once the watcher has its baseline, look at the libraries again: a file changed while
    /// they were being indexed is in neither. True when an index changed.
    fn verify(&mut self) -> bool {
        let ready = self.unverified
            && self
                .watcher
                .as_ref()
                .is_some_and(|(w, _)| w.sync(BASELINE_WAIT));
        if !ready {
            return false;
        }
        self.unverified = false;
        let all: BTreeSet<String> = self.sources.iter().map(|s| s.nickname.clone()).collect();
        let changed = self.refresh_libraries(&all);
        if changed {
            self.read_lists(true);
        }
        changed
    }

    /// The index of one library, brought up to date with one task per file, only changed files
    /// being parsed. A library indexed for the first time is built by a background job, which
    /// shows its progress and can be cancelled; bringing a known index up to date mostly looks
    /// at file times, on this thread. A panel that closes meanwhile cancels the job and does not
    /// wait for it.
    fn refresh(
        &mut self,
        nickname: &str,
        dir: &Path,
        old: Option<Arc<LibraryIndex>>,
    ) -> Arc<LibraryIndex> {
        let cache = LibraryIndex::cache_file(nickname, dir);
        let known = old.map(Arc::unwrap_or_clone).or_else(|| {
            let cache = cache.as_deref().filter(|c| c.exists())?;
            Some(LibraryIndex::load(nickname, cache))
        });
        if let Some(mut index) = known {
            update(&mut index, dir, cache.as_deref(), &NoCtx);
            return Arc::new(index);
        }
        if self.cancelled {
            return Arc::new(LibraryIndex::new(nickname));
        }
        let nick = nickname.to_owned();
        let dir = dir.to_path_buf();
        let title = tr!("libraries-indexing", context: "Progress title while a library is indexed");
        let handle = self
            .jobs
            .spawn_titled(JobClass::Background, self.job_key.clone(), title, move |ctx| {
                let mut index = LibraryIndex::new(nick);
                update(&mut index, &dir, cache.as_deref(), &ctx.tasks());
                (Arc::new(index), ctx.cancelled())
            });
        loop {
            match handle.recv_timeout(STOP_POLL) {
                Some(Ok((index, cancelled))) => {
                    self.cancelled |= cancelled;
                    return index;
                }
                // The job panicked.
                Some(Err(_)) => break,
                // Still running: a background job is never superseded.
                None => {
                    self.drain();
                    if self.stop {
                        self.jobs.cancel(&self.job_key);
                        break;
                    }
                }
            }
        }
        self.cancelled = true;
        Arc::new(LibraryIndex::new(nickname))
    }

    /// Refresh the named libraries; true when an index changed.
    fn refresh_libraries(&mut self, names: &BTreeSet<String>) -> bool {
        let mut changed = false;
        for i in 0..self.sources.len() {
            let source = &self.sources[i];
            if !names.contains(&source.nickname) {
                continue;
            }
            let before = source.index.clone();
            let (nickname, dir) = (source.nickname.clone(), source.dir.clone());
            let index = self.refresh(&nickname, &dir, Some(before.clone()));
            if *index != *before {
                self.sources[i].index = index;
                changed = true;
            }
        }
        changed
    }

    /// Apply the library change events; true when the listing must be published again.
    fn follow_changes(&mut self) -> bool {
        let Some((_, events)) = &self.watcher else {
            return false;
        };
        let changes: Vec<LibraryChange> = events.try_iter().collect();
        if changes.iter().any(|c| !c.tables.is_empty()) {
            let board = self.board.clone().flatten();
            self.load(board);
            return false;
        }
        let names: BTreeSet<String> = changes
            .iter()
            .flat_map(|c| c.files.iter().map(|f| f.library.clone()))
            .collect();
        let changed = !names.is_empty() && self.refresh_libraries(&names);
        if changed {
            self.read_lists(true);
        }
        changed
    }

    /// Read the favourite and recent lists; true when they differ from what was last read.
    fn read_lists(&mut self, force: bool) -> bool {
        let (Some(resolver), Some((_, query, _))) = (&self.resolver, &self.query) else {
            return false;
        };
        let pinned = self.user.pinned();
        let seen = self.user.recent(query.recent_limit);
        if !force && pinned == self.pinned && seen == self.recent_seen {
            return false;
        }
        self.recent = self.user.recent_available(resolver, query.recent_limit);
        self.pinned = pinned;
        self.recent_seen = seen;
        true
    }

    fn publish(&self, loading: bool) {
        let Some((seq, query, ctx)) = &self.query else {
            return;
        };
        let pattern = if query.regex {
            // The panel only submits expressions that compile.
            Pattern::regex(&query.text).unwrap_or_else(|_| Pattern::wildcard(""))
        } else {
            Pattern::wildcard(&query.text)
        };
        let filters = SearchFilters {
            libraries: Vec::new(),
            min_pads: query.pads.0,
            max_pads: query.pads.1,
            footprint_filters: query.filters.clone(),
        };
        let filtering = query.filtering();
        let mut total = 0;
        let mut problems = self.table_problems;
        let libraries: Vec<Listed> = self
            .sources
            .iter()
            .map(|source| {
                let index = source.index.clone();
                let wanted = query
                    .library
                    .as_ref()
                    .is_none_or(|n| *n == source.nickname);
                let hits: Vec<u32> = if wanted {
                    search(std::slice::from_ref(index.as_ref()), &pattern, &filters)
                        .iter()
                        .filter_map(|hit| {
                            let entries = index.entries();
                            let at = entries.binary_search_by(|e| e.name.cmp(&hit.meta.name));
                            at.ok().and_then(|i| u32::try_from(i).ok())
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                total += hits.len();
                problems += index.problems().len();
                Listed {
                    nickname: source.nickname.clone(),
                    dir: source.dir.clone(),
                    index,
                    shown: wanted && (!filtering || !hits.is_empty()),
                    hits,
                }
            })
            .collect();
        let recent = self
            .recent
            .iter()
            .filter_map(|id| {
                let lib = libraries.iter().position(|l| l.nickname == id.nickname)?;
                let entries = libraries[lib].index.entries();
                let at = entries.binary_search_by(|e| e.name.cmp(&id.name)).ok()?;
                let at = u32::try_from(at).ok()?;
                libraries[lib].hits.binary_search(&at).ok()?;
                Some((lib, at))
            })
            .collect();
        let listing = Listing {
            seq: *seq,
            loading,
            filtering,
            libraries,
            pinned: self.pinned.clone(),
            recent,
            problems,
            total,
        };
        let _ = self.out.send(Arc::new(listing));
        ctx.request_repaint();
    }
}

/// Bring `index` up to date with `dir` and cache it. A library that cannot be read keeps what
/// was known of it.
fn update(index: &mut LibraryIndex, dir: &Path, cache: Option<&Path>, ctx: &dyn TaskCtx) {
    if let Ok(stats) = index.refresh(dir, ctx)
        && let Some(cache) = cache
        && (stats.parsed + stats.touched + stats.removed > 0 || !cache.exists())
    {
        // Without a cache the next session parses again; nothing else is lost.
        let _ = index.save(cache);
    }
}

struct CatalogueWorker {
    tx: Sender<Msg>,
    rx: Receiver<Arc<Listing>>,
    thread: Option<JoinHandle<()>>,
}

impl CatalogueWorker {
    fn new(jobs: Arc<Jobs>, user: UserLibraries) -> Self {
        let (tx, requests) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        let catalogue = Catalogue::new(requests, tx.clone(), out, jobs, user);
        let thread = std::thread::Builder::new()
            .name("ticad-lib-catalogue".into())
            .spawn(move || catalogue.run())
            .ok();
        Self { tx, rx, thread }
    }
}

impl Drop for CatalogueWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// ---------------------------------------------------------------------------
// The preview thread.

/// What a preview is a picture of; a changed file has another hash.
#[derive(Clone, PartialEq)]
struct PreviewKey {
    id: LibId,
    dir: PathBuf,
    hash: String,
}

type PreviewResult = (PreviewKey, Result<egui::ColorImage, String>);

/// A preview to draw: what of, the file's text when it is held in memory, and where to.
type PreviewRequest = (PreviewKey, Option<&'static str>, Gpu, egui::Context);

struct PreviewWorker {
    tx: Option<Sender<PreviewRequest>>,
    rx: Receiver<PreviewResult>,
    thread: Option<JoinHandle<()>>,
}

impl PreviewWorker {
    fn new() -> Self {
        let (tx, requests) = mpsc::channel::<PreviewRequest>();
        let (out, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("ticad-lib-preview".into())
            .spawn(move || {
                while let Ok(mut request) = requests.recv() {
                    while let Ok(newer) = requests.try_recv() {
                        request = newer;
                    }
                    let (key, text, gpu, ctx) = request;
                    let image = load_footprint(&key, text).map(|f| render_preview(&gpu, f));
                    if out.send((key, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            rx,
            thread,
        }
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The footprint to preview, parsed from `text` or else read from its library.
fn load_footprint(key: &PreviewKey, text: Option<&str>) -> Result<Footprint, String> {
    match text {
        Some(text) => ticad_model::read::read_footprint_file(text)
            .map(|(footprint, _)| footprint)
            .map_err(|e| e.to_string()),
        None => PrettyLibrary::open(&key.dir)
            .load(&key.id.name)
            .map_err(|e| e.to_string()),
    }
}

/// `footprint` alone on an empty board, drawn by the board renderer.
fn render_preview(gpu: &Gpu, mut footprint: Footprint) -> egui::ColorImage {
    let mut bounds = BoardRect::EMPTY;
    for pad in &mut footprint.pads {
        pad.net = NetId::NONE;
        bounds = bounds.union(&ticad_model::geom::pad_bbox(pad));
    }
    for graphic in &footprint.graphics {
        bounds = bounds.union(&ticad_model::geom::graphic_bbox(graphic));
    }
    let mut board = Board::new();
    board.layers = ticad_model::integrity::library_layers()
        .into_iter()
        .map(|id| LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        })
        .collect();
    board.footprints.push(footprint);
    let (center, size) = if bounds.is_empty() {
        ((0.0, 0.0), (10.0, 10.0))
    } else {
        let c = bounds.center();
        (
            (ticad_model::to_mm(c.x), ticad_model::to_mm(c.y)),
            (
                ticad_model::to_mm(bounds.width()) * 1.2 + 0.5,
                ticad_model::to_mm(bounds.height()) * 1.2 + 0.5,
            ),
        )
    };
    let view = ViewRequest {
        center_mm: Some(center),
        size_mm: Some(size),
        px: Some(PREVIEW_PX),
        layers: LayerFilter::All,
        grid: false,
        labels: false,
        ..ViewRequest::default()
    }
    .resolve(&board, &TokenModel::default());
    let scene = gpu.upload(&Scene::build(&board, ticad_model::font::FontDb::system()));
    let image = gpu.render(&scene, &view);
    egui::ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        &image.rgba,
    )
}

// ---------------------------------------------------------------------------
// The tree.

/// A node of the tree that opens and closes.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Node {
    Favourites,
    Recent,
    Favourite(String),
    Library(String),
}

#[derive(Clone, Copy)]
enum Note {
    NoFavourites,
    NoRecent,
}

/// A run of rows of the tree.
enum Part {
    Node {
        node: Node,
        lib: Option<usize>,
        open: bool,
        depth: usize,
    },
    /// The footprints of an open library node.
    Footprints { lib: usize, depth: usize },
    /// The recent footprints.
    Recent,
    Note(Note),
}

/// The rows of the tree as runs, so that laying out costs time in the number of libraries and a
/// frame in the number of visible rows, whatever the number of footprints.
#[derive(Default)]
struct Layout {
    /// First row of each part.
    starts: Vec<usize>,
    parts: Vec<Part>,
    rows: usize,
}

impl Layout {
    fn push(&mut self, part: Part, rows: usize) {
        if rows > 0 {
            self.starts.push(self.rows);
            self.parts.push(part);
            self.rows += rows;
        }
    }

    /// The part of row `row` and the row's position in it.
    fn part(&self, row: usize) -> Option<(usize, usize)> {
        if row >= self.rows {
            return None;
        }
        let at = self.starts.partition_point(|&s| s <= row) - 1;
        Some((at, row - self.starts[at]))
    }

    /// The row of the node that row `row`, at `depth`, is under.
    fn parent(&self, row: usize, depth: usize) -> Option<usize> {
        let (at, _) = self.part(row)?;
        (0..at)
            .rev()
            .find(|&p| matches!(self.parts[p], Part::Node { depth: d, .. } if d < depth))
            .map(|p| self.starts[p])
    }

    fn build(listing: &Listing, toggled: &HashSet<Node>) -> Layout {
        let mut out = Layout::default();
        let open = |node: &Node, default: bool| default != toggled.contains(node);
        let library = |out: &mut Layout, node: Node, lib: usize, depth: usize, default: bool| {
            let is_open = open(&node, default);
            out.push(
                Part::Node {
                    node,
                    lib: Some(lib),
                    open: is_open,
                    depth,
                },
                1,
            );
            if is_open {
                out.push(
                    Part::Footprints {
                        lib,
                        depth: depth + 1,
                    },
                    listing.libraries[lib].hits.len(),
                );
            }
        };

        let favourites_open = open(&Node::Favourites, true);
        out.push(
            Part::Node {
                node: Node::Favourites,
                lib: None,
                open: favourites_open,
                depth: 0,
            },
            1,
        );
        if favourites_open {
            if listing.pinned.is_empty() && !listing.filtering {
                out.push(Part::Note(Note::NoFavourites), 1);
            }
            for nickname in &listing.pinned {
                let node = Node::Favourite(nickname.clone());
                match listing.library(nickname) {
                    Some(lib) if listing.libraries[lib].shown => {
                        library(&mut out, node, lib, 1, false);
                    }
                    None if !listing.filtering => out.push(
                        Part::Node {
                            node,
                            lib: None,
                            open: false,
                            depth: 1,
                        },
                        1,
                    ),
                    _ => {}
                }
            }
        }

        let recent_open = open(&Node::Recent, true);
        out.push(
            Part::Node {
                node: Node::Recent,
                lib: None,
                open: recent_open,
                depth: 0,
            },
            1,
        );
        if recent_open {
            if listing.recent.is_empty() && !listing.filtering {
                out.push(Part::Note(Note::NoRecent), 1);
            }
            out.push(Part::Recent, listing.recent.len());
        }

        for (lib, listed) in listing.libraries.iter().enumerate() {
            if listed.shown {
                // A search opens the libraries it finds something in.
                let node = Node::Library(listed.nickname.clone());
                library(&mut out, node, lib, 0, listing.filtering);
            }
        }
        out
    }
}

/// One row, resolved for drawing and input.
struct Row {
    depth: usize,
    text: String,
    /// The accessible name (UIG-131).
    name: String,
    count: Option<usize>,
    kind: RowKind,
}

enum RowKind {
    /// `open` is `None` for a node with nothing to open.
    Node { node: Node, open: Option<bool> },
    Footprint(LibId),
    Note,
}

fn row_at(listing: &Listing, layout: &Layout, row: usize) -> Option<Row> {
    let (part, offset) = layout.part(row)?;
    let footprint = |lib: usize, entry: u32| {
        let meta = listing.entry(lib, entry)?;
        let id = LibId::new(listing.libraries[lib].nickname.as_str(), meta.name.as_str());
        Some((id, meta.name.clone()))
    };
    Some(match &layout.parts[part] {
        Part::Node {
            node,
            lib,
            open,
            depth,
        } => {
            let count = match node {
                Node::Favourites => None,
                Node::Recent => Some(listing.recent.len()),
                _ => lib.map(|l| listing.libraries[l].hits.len()),
            };
            let (text, name, open) = match node {
                Node::Favourites => {
                    let text = tr!("libraries-favourites", context: "Tree node: pinned libraries");
                    (text.clone(), text, Some(*open))
                }
                Node::Recent => {
                    let text = tr!("libraries-recent", context: "Tree node: recently used footprints");
                    (text.clone(), text, Some(*open))
                }
                Node::Favourite(n) if lib.is_none() => {
                    let text = tr!("libraries-unavailable", context: "A favourite library that is not there", name = n.as_str());
                    let name = tr!("libraries-row-favourite", context: "Accessible name of a favourite library row", name = n.as_str());
                    (text, name, None)
                }
                Node::Favourite(n) => {
                    let name = tr!("libraries-row-favourite", context: "Accessible name of a favourite library row", name = n.as_str());
                    (n.clone(), name, Some(*open))
                }
                Node::Library(n) => {
                    let name = tr!("libraries-row-library", context: "Accessible name of a library row", name = n.as_str());
                    (n.clone(), name, Some(*open))
                }
            };
            Row {
                depth: *depth,
                text,
                name,
                count,
                kind: RowKind::Node {
                    node: node.clone(),
                    open,
                },
            }
        }
        Part::Footprints { lib, depth } => {
            let (id, text) = footprint(*lib, *listing.libraries[*lib].hits.get(offset)?)?;
            Row {
                depth: *depth,
                text,
                name: id.to_string(),
                count: None,
                kind: RowKind::Footprint(id),
            }
        }
        Part::Recent => {
            let (lib, entry) = *listing.recent.get(offset)?;
            let (id, _) = footprint(lib, entry)?;
            let text = id.to_string();
            let name = tr!("libraries-row-recent", context: "Accessible name of a recently used footprint row", id = text.as_str());
            Row {
                depth: 1,
                text,
                name,
                count: None,
                kind: RowKind::Footprint(id),
            }
        }
        Part::Note(note) => {
            let text = match note {
                Note::NoFavourites => tr!("libraries-no-favourites", context: "Placeholder under Favourites"),
                Note::NoRecent => tr!("libraries-no-recent", context: "Placeholder under Recent"),
            };
            Row {
                depth: 1,
                text: text.clone(),
                name: text,
                count: None,
                kind: RowKind::Note,
            }
        }
    })
}

/// Draw one tree row: indent, the open or closed arrow, the text and the number of footprints.
fn draw_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    row: &Row,
    selected: bool,
    focused: bool,
) -> egui::Response {
    let width = ui.available_width();
    // A footprint can also be dragged onto the board (T3.140).
    let sense = match row.kind {
        RowKind::Footprint(_) => Sense::click_and_drag(),
        _ => Sense::click(),
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, tokens.row), sense);
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 0.0, tokens.sel_bg);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, tokens.bg_view_alt);
    }
    if focused {
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }
    let color = match row.kind {
        _ if selected => tokens.sel_fg,
        RowKind::Note | RowKind::Node { open: None, .. } => tokens.fg_inactive,
        _ => tokens.fg_text,
    };
    let indent = rect.left() + tokens.space_s + row.depth as f32 * tokens.space_l;
    if let RowKind::Node {
        open: Some(open), ..
    } = row.kind
    {
        let c = egui::pos2(indent + tokens.space_s, rect.center().y);
        let r = tokens.space_s;
        let points = if open {
            vec![
                c + egui::vec2(-r, -r * 0.5),
                c + egui::vec2(r, -r * 0.5),
                c + egui::vec2(0.0, r * 0.75),
            ]
        } else {
            vec![
                c + egui::vec2(-r * 0.5, -r),
                c + egui::vec2(r * 0.75, 0.0),
                c + egui::vec2(-r * 0.5, r),
            ]
        };
        painter.add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
    }
    let left = indent + tokens.space_l;
    let mut job = egui::text::LayoutJob::single_section(
        match row.count {
            Some(n) => format!("{} ({n})", row.text),
            None => row.text.clone(),
        },
        egui::TextFormat::simple(tokens.text_body.clone(), color),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: (rect.right() - left - tokens.space_s).max(0.0),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let elided = galley.elided;
    let pos = egui::pos2(left, rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley, color);
    crate::a11y::label_response_with(
        &response,
        egui::accesskit::Role::TreeItem,
        row.name.clone(),
        |node| {
            node.set_selected(selected);
            if let RowKind::Node {
                open: Some(open), ..
            } = row.kind
            {
                node.set_expanded(open);
            }
        },
    );
    if elided {
        response.on_hover_text(row.text.clone())
    } else {
        response
    }
}

// ---------------------------------------------------------------------------
// The panel.

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewTab {
    TwoD,
    ThreeD,
}

/// The preview shown, or why there is none.
type Shown = (PreviewKey, Result<egui::TextureHandle, String>);

/// What the 2D tab shows for the selected footprint.
enum Picture<'a> {
    Drawn(&'a egui::TextureHandle),
    Failed(&'a str),
    NoGpu,
    Drawing,
}

/// The picture of `id`. While a changed file is drawn again the old picture stays.
fn picture<'a>(shown: Option<&'a Shown>, id: &LibId, gpu: bool) -> Picture<'a> {
    match shown {
        Some((key, Ok(texture))) if key.id == *id => Picture::Drawn(texture),
        Some((key, Err(why))) if key.id == *id => Picture::Failed(why),
        _ if !gpu => Picture::NoGpu,
        _ => Picture::Drawing,
    }
}

/// A library held in memory, for [`LibrariesPanel::show_fixture`].
pub struct FixtureLibrary {
    pub nickname: &'static str,
    /// The names and texts of its `.kicad_mod` files.
    pub footprints: &'static [(&'static str, &'static str)],
}

/// The Libraries panel.
pub struct LibrariesPanel {
    search: String,
    regex: bool,
    library: Option<String>,
    pads: String,
    filters: String,
    /// Why "From Selection" did nothing.
    no_filters: bool,
    submitted: Option<Query>,
    seq: u64,
    listing: Option<Arc<Listing>>,
    layout: Layout,
    stale: bool,
    /// Nodes opened or closed by hand, while browsing and while searching.
    browse_toggled: HashSet<Node>,
    search_toggled: HashSet<Node>,
    selected: Option<LibId>,
    /// Row of the keyboard cursor.
    cursor: usize,
    scroll_to: Option<usize>,
    visible: std::ops::Range<usize>,
    tab: PreviewTab,
    requested: Option<PreviewKey>,
    shown: Option<Shown>,
    /// The footprint texts of fixed libraries, which are shown instead of the library tables'.
    fixture: Option<HashMap<LibId, &'static str>>,
    catalogue: Option<CatalogueWorker>,
    preview: Option<PreviewWorker>,
}

impl Default for LibrariesPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl LibrariesPanel {
    pub fn new() -> Self {
        Self {
            search: String::new(),
            regex: false,
            library: None,
            pads: String::new(),
            filters: String::new(),
            no_filters: false,
            submitted: None,
            seq: 0,
            listing: None,
            layout: Layout::default(),
            stale: false,
            browse_toggled: HashSet::new(),
            search_toggled: HashSet::new(),
            selected: None,
            cursor: 0,
            scroll_to: None,
            visible: 0..0,
            tab: PreviewTab::TwoD,
            requested: None,
            shown: None,
            fixture: None,
            catalogue: None,
            preview: None,
        }
    }

    /// Default placement: hidden on the trailing dock edge (shown by `panel.show libraries`).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Libraries panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Show `libraries`, held in memory, instead of reading the library tables, so that the
    /// screen catalogue has the same tree and preview on every machine. `favourite` is pinned;
    /// `selected` is the recently used footprint, previewed, with its library open. The search
    /// and filters do not narrow these libraries.
    pub fn show_fixture(
        &mut self,
        libraries: &[FixtureLibrary],
        favourite: &str,
        selected: LibId,
    ) {
        *self = Self::new();
        let mut texts = HashMap::new();
        let listed: Vec<Listed> = libraries
            .iter()
            .map(|library| {
                for (name, text) in library.footprints {
                    texts.insert(LibId::new(library.nickname, *name), *text);
                }
                let index = LibraryIndex::from_texts(library.nickname, library.footprints);
                Listed {
                    nickname: library.nickname.to_owned(),
                    dir: PathBuf::from(format!("{}.pretty", library.nickname)),
                    hits: (0u32..).take(index.len()).collect(),
                    index: Arc::new(index),
                    shown: true,
                }
            })
            .collect();
        let recent = listed
            .iter()
            .enumerate()
            .filter(|(_, l)| l.nickname == selected.nickname)
            .filter_map(|(at, l)| {
                let entry = l.index.entries().iter().position(|e| e.name == selected.name)?;
                Some((at, u32::try_from(entry).ok()?))
            })
            .collect();
        self.listing = Some(Arc::new(Listing {
            seq: 0,
            loading: false,
            filtering: false,
            total: listed.iter().map(|l| l.hits.len()).sum(),
            libraries: listed,
            pinned: vec![favourite.to_owned()],
            recent,
            problems: 0,
        }));
        self.browse_toggled
            .insert(Node::Library(selected.nickname.clone()));
        self.selected = Some(selected);
        self.fixture = Some(texts);
        self.stale = true;
    }

    /// The number of rows of the tree, visible or not.
    pub fn row_count(&self) -> usize {
        self.layout.rows
    }

    /// Whether the tree or the preview is still being worked out off the UI thread.
    pub fn is_pending_fetch(&self) -> bool {
        let tree = self.submitted.is_some()
            && self
                .listing
                .as_ref()
                .is_none_or(|l| l.loading || l.seq != self.seq);
        let preview = self.requested.is_some()
            && self.shown.as_ref().map(|s| &s.0) != self.requested.as_ref();
        tree || preview
    }

    /// Send what was typed to the catalogue thread and take what it published.
    fn exchange(&mut self, ctx: &egui::Context, query: Query) {
        if self.submitted.as_ref() != Some(&query) {
            self.seq += 1;
            self.search_toggled.clear();
            if let Some(worker) = &self.catalogue {
                let _ = worker
                    .tx
                    .send(Msg::Query(self.seq, Box::new(query.clone()), ctx.clone()));
            }
            self.submitted = Some(query);
        }
        let Some(worker) = &self.catalogue else {
            return;
        };
        while let Ok(listing) = worker.rx.try_recv() {
            if let Some(old) = self.listing.replace(listing) {
                let _ = worker.tx.send(Msg::Dispose(old));
            }
            self.stale = true;
        }
    }

    /// The query as typed. An invalid field keeps the value last submitted and returns why.
    fn query(&self, state: &ShellState) -> (Query, Option<String>, Option<String>) {
        let last = self.submitted.as_ref();
        let mut text = self.search.clone();
        let mut regex = self.regex;
        let mut search_error = None;
        if regex && Pattern::regex(&text).is_err() {
            search_error = Some(tr!("libraries-regex-invalid", context: "Why the search field is invalid"));
            text = last.map(|q| q.text.clone()).unwrap_or_default();
            regex = last.is_some_and(|q| q.regex);
        }
        let mut pads = (None, None);
        let mut pads_error = None;
        if !self.pads.trim().is_empty() {
            match SearchFilters::parse_pads(&self.pads) {
                Ok(p) => pads = p,
                Err(_) => {
                    pads_error = Some(tr!("libraries-pads-invalid", context: "Why the pad count field is invalid"));
                    pads = last.map(|q| q.pads).unwrap_or_default();
                }
            }
        }
        let query = Query {
            board: state.board_path.clone(),
            text,
            regex,
            library: self.library.clone(),
            pads,
            filters: self
                .filters
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|w| !w.is_empty())
                .map(str::to_owned)
                .collect(),
            recent_limit: state
                .prefs_handle()
                .map_or(DEFAULT_RECENT_LIMIT, recent_limit),
        };
        (query, search_error, pads_error)
    }

    /// The footprint filters of the first selected component that has any.
    fn selected_filters(state: &ShellState) -> Option<String> {
        let board = &state.snapshot.as_ref()?.board;
        let selection = &state.editor.selection;
        board
            .footprints
            .iter()
            .filter(|f| selection.contains(&f.uuid))
            .find_map(|f| f.prop("ki_fp_filters"))
            .map(str::to_owned)
    }

    fn search_fields(&mut self, ui: &mut egui::Ui, state: &ShellState) {
        let tokens = &state.ui_tokens;
        let (_, search_error, pads_error) = self.query(state);

        let label = tr!("libraries-search", context: "Name and placeholder of the library search field");
        let field = text_field(ui, tokens, &mut self.search, "libraries_search", &label, &label, search_error.is_some());
        crate::a11y::label_response(&field, egui::accesskit::Role::TextInput, &label);
        reason(ui, tokens, search_error);
        let label = tr!("libraries-regex", context: "Check box: the search is a regular expression");
        let check = ui.checkbox(&mut self.regex, &label);
        crate::a11y::label_response_with(&check, egui::accesskit::Role::CheckBox, &label, |n| {
            n.set_toggled(if self.regex {
                egui::accesskit::Toggled::True
            } else {
                egui::accesskit::Toggled::False
            });
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("libraries-library-label", context: "Label of the library filter"));
            let all = tr!("libraries-all", context: "Library filter: no narrowing");
            let selected = self.library.clone().unwrap_or_else(|| all.clone());
            let listing = self.listing.clone();
            let library = &mut self.library;
            let combo = ComboBox::from_id_salt("libraries_library")
                .selected_text(selected)
                .truncate()
                .width(ui.available_width().min(200.0))
                .show_ui(ui, |ui| {
                    ui.selectable_value(library, None, &all);
                    for listed in listing.iter().flat_map(|l| &l.libraries) {
                        let name = &listed.nickname;
                        ui.selectable_value(library, Some(name.clone()), name);
                    }
                });
            let label = tr!("libraries-library-filter", context: "Name of the library filter choice");
            crate::a11y::label_response(&combo.response, egui::accesskit::Role::ComboBox, &label);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("libraries-pads-label", context: "Label of the pad count filter"));
            let label = tr!("libraries-pads", context: "Name of the pad count filter field");
            let hint = tr!("libraries-pads-hint", context: "Placeholder of the pad count filter: a number or a range");
            let field = text_field(ui, tokens, &mut self.pads, "libraries_pads", &label, &hint, pads_error.is_some());
            crate::a11y::label_response(&field, egui::accesskit::Role::TextInput, &label);
        });
        reason(ui, tokens, pads_error);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("libraries-filters-label", context: "Label of the footprint filter patterns of the symbol"));
            let label = tr!("libraries-filters", context: "Name of the footprint filter patterns field");
            let hint = tr!("libraries-filters-hint", context: "Placeholder of the footprint filter patterns field");
            let field = text_field(ui, tokens, &mut self.filters, "libraries_filters", &label, &hint, false);
            crate::a11y::label_response(&field, egui::accesskit::Role::TextInput, &label);
            if field.changed() {
                self.no_filters = false;
            }
            let label = tr!("libraries-from-selection", context: "Button: take the footprint filters of the selected component");
            let button = ui.button(&label);
            crate::a11y::label_response(&button, egui::accesskit::Role::Button, &label);
            if button.clicked() {
                match Self::selected_filters(state) {
                    Some(filters) => {
                        self.filters = filters;
                        self.no_filters = false;
                        ui.ctx().request_repaint();
                    }
                    None => self.no_filters = true,
                }
            }
        });
        if self.no_filters {
            let text = tr!("libraries-no-filters", context: "Note: the selection has no footprint filters");
            let note = ui.label(RichText::new(&text).color(tokens.fg_inactive));
            crate::a11y::label_response(&note, egui::accesskit::Role::Label, &text);
        }
    }

    fn toggled(&mut self) -> &mut HashSet<Node> {
        if self.listing.as_ref().is_some_and(|l| l.filtering) {
            &mut self.search_toggled
        } else {
            &mut self.browse_toggled
        }
    }

    fn toggle(&mut self, node: Node) {
        let toggled = self.toggled();
        if !toggled.remove(&node) {
            toggled.insert(node);
        }
        self.stale = true;
    }

    /// Arrow keys, Home, End, Page Up and Down, Enter and Space on the focused tree.
    fn keys(&mut self, ui: &mut egui::Ui, listing: &Listing) {
        use egui::Key;
        let page = self.visible.len().max(2) - 1;
        let last = self.layout.rows.saturating_sub(1);
        let pressed = |ui: &mut egui::Ui, key| {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
        };
        let from = self.cursor.min(last);
        let mut to = None;
        if pressed(ui, Key::ArrowDown) {
            to = Some((from + 1).min(last));
        }
        if pressed(ui, Key::ArrowUp) {
            to = Some(from.saturating_sub(1));
        }
        if pressed(ui, Key::PageDown) {
            to = Some((from + page).min(last));
        }
        if pressed(ui, Key::PageUp) {
            to = Some(from.saturating_sub(page));
        }
        if pressed(ui, Key::Home) {
            to = Some(0);
        }
        if pressed(ui, Key::End) {
            to = Some(last);
        }
        let row = row_at(listing, &self.layout, from);
        let node = match &row {
            Some(Row {
                kind:
                    RowKind::Node {
                        node,
                        open: Some(open),
                    },
                ..
            }) => Some((node.clone(), *open)),
            _ => None,
        };
        let right = pressed(ui, Key::ArrowRight);
        let left = pressed(ui, Key::ArrowLeft);
        let flip = node.is_some() && (pressed(ui, Key::Enter) | pressed(ui, Key::Space));
        match node {
            Some((node, open)) if flip || (right && !open) || (left && open) => {
                self.toggle(node);
                ui.ctx().request_repaint();
            }
            Some(_) if right => to = Some((from + 1).min(last)),
            _ if left => to = row.and_then(|r| self.layout.parent(from, r.depth)),
            _ => {}
        }
        if let Some(to) = to {
            self.cursor = to;
            self.scroll_to = Some(to);
            if let Some(Row {
                kind: RowKind::Footprint(id),
                ..
            }) = row_at(listing, &self.layout, to)
            {
                self.selected = Some(id);
            }
            ui.ctx().request_repaint();
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(listing) = self.listing.clone() else {
            message(ui, &tokens, &tr!("libraries-loading", context: "Libraries panel while the libraries are read"));
            return;
        };
        if std::mem::take(&mut self.stale) {
            let toggled = if listing.filtering {
                &self.search_toggled
            } else {
                &self.browse_toggled
            };
            self.layout = Layout::build(&listing, toggled);
        }
        if listing.loading {
            message(ui, &tokens, &tr!("libraries-loading", context: "Libraries panel while the libraries are read"));
        } else if listing.libraries.is_empty() {
            message(ui, &tokens, &tr!("libraries-empty", context: "Libraries panel: no library table entries"));
        } else if listing.filtering && listing.total == 0 {
            message(ui, &tokens, &tr!("libraries-no-match", context: "Libraries panel: the search and filters match nothing"));
            return;
        } else if listing.filtering {
            message(ui, &tokens, &tr!("libraries-found", context: "Libraries panel: number of footprints found", count = listing.total));
        }
        if listing.problems > 0 {
            message(ui, &tokens, &tr!("libraries-problems", context: "Libraries panel: entries or files not read", count = listing.problems));
        }

        let body = egui::Id::unique("libraries_tree");
        let focused = ui.memory(|m| m.has_focus(body));
        if focused {
            ui.memory_mut(|m| {
                let filter = egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                };
                m.set_focus_lock_filter(body, filter);
            });
            self.keys(ui, &listing);
        }
        let area = ui.available_rect_before_wrap();
        ui.interact(area, body, Sense::focusable_noninteractive());
        let label = tr!("libraries-tree", context: "Accessible name of the tree of libraries");
        crate::a11y::label_widget(ui.ctx(), body, egui::accesskit::Role::Tree, label);

        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("libraries_tree_scroll")
            .auto_shrink([false, false]);
        if let Some(row) = self.scroll_to.take()
            && !(row > self.visible.start && row + 1 < self.visible.end)
        {
            let offset = row as f32 * tokens.row - (area.height() - tokens.row) * 0.5;
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        let mut clicked = None;
        let mut double_clicked = None;
        let mut dragged = None;
        scroll.show_rows(ui, tokens.row, self.layout.rows, |ui, range| {
            crate::a11y::record_scroll_clip(ui);
            self.visible = range.clone();
            for at in range {
                let Some(row) = row_at(&listing, &self.layout, at) else {
                    continue;
                };
                let selected = matches!(&row.kind, RowKind::Footprint(id) if self.selected.as_ref() == Some(id));
                let response = draw_row(ui, &tokens, &row, selected, focused && at == self.cursor);
                if response.secondary_clicked()
                    && matches!(row.kind, RowKind::Node { node: Node::Library(_) | Node::Favourite(_), .. })
                {
                    state.panel_context_menu_handled = true;
                }
                if let RowKind::Node { node: Node::Library(name) | Node::Favourite(name), .. } = &row.kind {
                    let pinned = listing.pinned.contains(name);
                    response.context_menu(|ui| pin_menu(ui, state, name, pinned));
                }
                if let RowKind::Footprint(id) = &row.kind {
                    if response.double_clicked() {
                        double_clicked = Some(id.to_string());
                    }
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        dragged = Some(id.to_string());
                    }
                }
                if response.clicked() {
                    clicked = Some((at, row.kind));
                }
            }
        });
        if let Some((at, kind)) = clicked {
            ui.memory_mut(|m| m.request_focus(body));
            self.cursor = at;
            match kind {
                RowKind::Footprint(id) => self.selected = Some(id),
                RowKind::Node { node, open: Some(_) } => self.toggle(node),
                RowKind::Node { .. } | RowKind::Note => {}
            }
            ui.ctx().request_repaint();
        }
        // Choosing a footprint to place puts it on the cursor; the keys then go to the canvas.
        if double_clicked.is_some() || dragged.is_some() {
            if let Some(id) = double_clicked {
                state.send_command("place.footprint", Params::new().text("footprint", &id));
            } else if let Some(id) = dragged {
                state.drag_footprint(&id);
            }
            ui.memory_mut(|m| m.surrender_focus(body));
            ui.ctx().request_repaint();
        }
    }

    /// Ask for the picture of the selected footprint when it is another or has changed, and take
    /// the latest one drawn.
    fn update_preview(&mut self, ctx: &egui::Context, state: &ShellState) {
        let key = self.selected.as_ref().and_then(|id| {
            let (lib, meta) = self.listing.as_ref()?.find(id)?;
            Some(PreviewKey {
                id: id.clone(),
                dir: lib.dir.clone(),
                hash: meta.hash.clone(),
            })
        });
        if let Some(key) = key
            && self.requested.as_ref() != Some(&key)
            && let Some(gpu) = state.gpu.clone()
        {
            let text = self.fixture.as_ref().and_then(|f| f.get(&key.id).copied());
            let worker = self.preview.get_or_insert_with(PreviewWorker::new);
            if let Some(tx) = &worker.tx
                && tx.send((key.clone(), text, gpu, ctx.clone())).is_ok()
            {
                self.requested = Some(key);
            }
        }
        let Some(worker) = &self.preview else {
            return;
        };
        while let Ok((key, image)) = worker.rx.try_recv() {
            if self.requested.as_ref() == Some(&key) {
                let texture = image.map(|i| {
                    ctx.load_texture("library-preview", i, egui::TextureOptions::LINEAR)
                });
                self.shown = Some((key, texture));
            }
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui, tokens: &Tokens, gpu: bool) {
        let found = self
            .selected
            .as_ref()
            .and_then(|id| Some((id, self.listing.as_ref()?.find(id)?)));
        let Some((id, (lib, meta))) = found else {
            return;
        };
        ui.horizontal(|ui| {
            for (tab, label) in [
                (PreviewTab::TwoD, tr!("libraries-tab-2d", context: "Preview tab: flat drawing")),
                (PreviewTab::ThreeD, tr!("libraries-tab-3d", context: "Preview tab: three-dimensional view")),
            ] {
                let selected = self.tab == tab;
                let response = ui.selectable_label(selected, &label);
                crate::a11y::label_response_with(&response, egui::accesskit::Role::Tab, &label, |n| {
                    n.set_selected(selected);
                });
                if response.clicked() {
                    self.tab = tab;
                    ui.ctx().request_repaint();
                }
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("libraries_preview_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                match self.tab {
                    // The stage 4 viewer (T4.216) fills this tab.
                    PreviewTab::ThreeD => message(ui, tokens, &tr!("libraries-no-3d", context: "3D preview tab before the 3D viewer exists")),
                    PreviewTab::TwoD => match picture(self.shown.as_ref(), id, gpu) {
                        Picture::Drawn(texture) => {
                            let aspect = PREVIEW_PX.1 as f32 / PREVIEW_PX.0 as f32;
                            let width = ui.available_width().min(PREVIEW_PX.0 as f32);
                            let size = Vec2::new(width, width * aspect);
                            let image = ui.add(egui::Image::new((texture.id(), size)).tint(tokens.image_tint));
                            let name = tr!("libraries-preview", context: "Accessible name of the preview picture", id = id.to_string());
                            crate::a11y::label_response(&image, egui::accesskit::Role::Image, name);
                        }
                        Picture::Failed(why) => {
                            message(ui, tokens, &tr!("libraries-preview-failed", context: "The footprint cannot be drawn", reason = why));
                        }
                        Picture::NoGpu => message(ui, tokens, &tr!("libraries-preview-no-gpu", context: "Why there is no preview picture")),
                        Picture::Drawing => message(ui, tokens, &tr!("libraries-preview-drawing", context: "While the preview is drawn")),
                    },
                }
                metadata(ui, tokens, id, &lib.dir, meta);
            });
    }
}

/// The description, keywords, pad count, attributes, library and path of a footprint.
fn metadata(ui: &mut egui::Ui, tokens: &Tokens, id: &LibId, dir: &Path, meta: &FootprintMeta) {
    let path = dir
        .join(format!("{}.kicad_mod", meta.name))
        .display()
        .to_string();
    let lines = [
        tr!("libraries-meta-description", context: "Footprint metadata", value = meta.description.as_str()),
        tr!("libraries-meta-keywords", context: "Footprint metadata", value = meta.keywords.as_str()),
        tr!("libraries-meta-pads", context: "Footprint metadata: number of pads", count = meta.pad_count),
        tr!("libraries-meta-attributes", context: "Footprint metadata", value = meta.attributes.join(", ")),
        tr!("libraries-meta-library", context: "Footprint metadata", value = id.nickname.as_str()),
        tr!("libraries-meta-path", context: "Footprint metadata: the footprint's file", value = path),
    ];
    for line in lines {
        let response = ui.add(egui::Label::new(RichText::new(&line).color(tokens.fg_text)).wrap());
        crate::a11y::label_response(&response, egui::accesskit::Role::Label, line);
    }
}

fn pin_menu(ui: &mut egui::Ui, state: &mut ShellState, library: &str, pinned: bool) {
    let (command, label) = if pinned {
        ("lib.unpin", tr!("libraries-unpin", context: "Context menu: remove a favourite library"))
    } else {
        ("lib.pin", tr!("libraries-pin", context: "Context menu: make a library a favourite"))
    };
    let button = ui.button(&label);
    crate::a11y::label_response(&button, egui::accesskit::Role::MenuItem, &label);
    if button.clicked() {
        state.send_command(command, Params::new().text("library", library));
        ui.close();
    }
}

/// A one-line text field; an invalid value has a `fg.negative` border (UIG-098).
fn text_field(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    text: &mut String,
    id: &str,
    name: &str,
    hint: &str,
    invalid: bool,
) -> egui::Response {
    ui.scope(|ui| {
        if invalid {
            let stroke = egui::Stroke::new(1.0, tokens.fg_negative);
            let visuals = ui.visuals_mut();
            visuals.widgets.inactive.bg_stroke = stroke;
            visuals.widgets.hovered.bg_stroke = stroke;
            visuals.selection.stroke = stroke;
        }
        // egui draws the placeholder in the weak colour, which is too faint in the light theme.
        ui.visuals_mut().weak_text_color = Some(tokens.fg_inactive);
        let width = ui.available_width().min(220.0);
        let field = TextEdit::singleline(text)
            .id_salt(id)
            .hint_text(hint)
            .desired_width(width);
        ui.add(field).on_hover_text(name)
    })
    .inner
}

/// Why a field is invalid, below it.
fn reason(ui: &mut egui::Ui, tokens: &Tokens, why: Option<String>) {
    if let Some(why) = why {
        let response = ui.label(RichText::new(&why).color(tokens.fg_negative));
        crate::a11y::label_response(&response, egui::accesskit::Role::Label, why);
    }
}

/// A wrapped line of secondary text.
fn message(ui: &mut egui::Ui, tokens: &Tokens, text: &str) {
    let response = ui.add(egui::Label::new(RichText::new(text).color(tokens.fg_inactive)).wrap());
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

impl LibrariesPanel {
    /// The tree and, for a selected footprint, the preview, beside or below it.
    fn body(&mut self, ui: &mut egui::Ui, state: &mut ShellState, height: f32) {
        let tokens = state.ui_tokens.clone();
        let area = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height));
        let previewable = self
            .selected
            .as_ref()
            .is_some_and(|id| self.listing.as_ref().is_some_and(|l| l.find(id).is_some()));
        let part = |ui: &mut egui::Ui, rect: Rect, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                add(ui);
            });
        };
        // The tree stays where it is whether or not a footprint is selected: a row that moved
        // on the first click could not be double clicked (T3.140).
        let (tree, preview) = if area.width() >= SIDE_BY_SIDE {
            let at = area.left() + area.width() * 0.45;
            (
                Rect::from_min_max(area.min, egui::pos2(at - tokens.space_s, area.bottom())),
                Rect::from_min_max(egui::pos2(at + tokens.space_s, area.top()), area.max),
            )
        } else {
            let at = area.top() + area.height() * 0.45;
            (
                Rect::from_min_max(area.min, egui::pos2(area.right(), at - tokens.space_s)),
                Rect::from_min_max(egui::pos2(area.left(), at + tokens.space_s), area.max),
            )
        };
        part(ui, tree, &mut |ui| self.tree(ui, state));
        if previewable {
            let gpu = state.gpu.is_some();
            part(ui, preview, &mut |ui| self.preview(ui, &tokens, gpu));
        } else {
            part(ui, preview, &mut |ui| {
                message(ui, &tokens, &tr!("libraries-select", context: "Placeholder of the preview"));
            });
        }
        ui.allocate_rect(area, Sense::hover());
    }
}

impl Panel for LibrariesPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-libraries-title", context: "Title of the Libraries dockable panel")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        if self.catalogue.is_none() && self.fixture.is_none() {
            let user = state
                .handle
                .dispatcher()
                .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.user_libraries()))
                .unwrap_or_default();
            self.catalogue = Some(CatalogueWorker::new(state.jobs(), user));
        }
        let view_height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt("libraries_panel")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                let top = ui.cursor().top();
                self.search_fields(ui, state);
                if self.fixture.is_none() {
                    let query = self.query(state).0;
                    self.exchange(ui.ctx(), query);
                }
                self.update_preview(ui.ctx(), state);
                ui.separator();
                let used = ui.cursor().top() - top;
                let height = (view_height - used).max(state.ui_tokens.row * MIN_BODY_ROWS);
                self.body(ui, state, height);
            });
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Infrastructure test, no requirement (T3.139: without a GPU the preview says so).
    #[test]
    fn preview_without_a_gpu_says_it_cannot_be_drawn() {
        let id = LibId::new("Lib", "R");
        assert!(matches!(picture(None, &id, false), Picture::NoGpu));
        assert!(matches!(picture(None, &id, true), Picture::Drawing));
        let key = PreviewKey {
            id: id.clone(),
            dir: PathBuf::new(),
            hash: String::new(),
        };
        let failed: Shown = (key, Err("broken".to_owned()));
        assert!(matches!(
            picture(Some(&failed), &id, false),
            Picture::Failed("broken")
        ));
    }

    // Infrastructure test, no requirement (T3.139: closing the panel does not wait for a first
    // indexing).
    #[test]
    fn closing_does_not_wait_for_a_first_indexing() {
        let dir = std::env::temp_dir().join(format!("ticad-libclose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("library dir");
        std::fs::write(dir.join("R.kicad_mod"), "(footprint \"R\" (layer \"F.Cu\"))")
            .expect("footprint");
        let cache = LibraryIndex::cache_file("T3139Close", &dir);
        // The only worker is busy, so the index job cannot start until it is released.
        let jobs = Arc::new(Jobs::new(1));
        let (release, held) = mpsc::channel::<()>();
        let blocker = jobs.spawn(JobClass::Foreground, "t3139.blocker", move |_| {
            let _ = held.recv_timeout(Duration::from_secs(60));
        });
        let (tx, rx) = mpsc::channel();
        let mut catalogue = Catalogue::new(
            rx,
            tx.clone(),
            mpsc::channel().0,
            jobs.clone(),
            UserLibraries::default(),
        );
        tx.send(Msg::Stop).expect("stop");
        let (done, finished) = mpsc::channel();
        let library = dir.clone();
        let thread = std::thread::spawn(move || {
            let index = catalogue.refresh("T3139Close", &library, None);
            let _ = done.send(index.len());
        });
        let indexed = finished.recv_timeout(Duration::from_secs(20));
        release.send(()).expect("release");
        thread.join().expect("refresh");
        assert_eq!(indexed, Ok(0), "refresh waited for the job");
        assert!(matches!(blocker.recv(), Some(Ok(()))));
        let start = Instant::now();
        while !jobs.list().is_empty() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let cached = cache.is_some_and(|c| c.exists());
        std::fs::remove_dir_all(&dir).expect("remove");
        assert!(!cached, "a cancelled indexing is not cached");
    }
}
