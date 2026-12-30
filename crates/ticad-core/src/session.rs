//! An editing session over one board.

use crate::branch::Branch;
use crate::changes::ChangeSet;
use crate::netfile;
use crate::pipeline::Pipeline;
use crate::history::{EntryId, History, Kind, Payload, Touched};
pub use crate::history::Entry;
use crate::snapshot::{Latest, Part, Snapshot};
use crate::ops::{self, BoardPart, ItemRef, Op, OpError};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use ticad_geom::CopperIndex;
use ticad_model::{Board, Item, ItemKind};
use ticad_sexpr::Sexpr;

type Subscriber = (mpsc::Sender<Arc<ChangeSet>>, Option<Arc<dyn Fn() + Send + Sync>>);

/// Why a read-only session refuses an edit.
pub const READ_ONLY_REASON: &str = "Board is open read-only";

pub struct Session {
    pub board: Board,
    /// Board as loaded (for lossless save diffing). Shared with working copies, as `tree` is.
    orig_board: Arc<Board>,
    tree: Arc<Sexpr>,
    pub path: Option<PathBuf>,
    hist: History,
    /// User recorded on commits made from now on.
    user: u32,
    /// Named versions of the board; each shares its storage with the board it was taken from.
    checkpoints: BTreeMap<String, Arc<Board>>,
    rev: u64,
    index: Option<(u64, Arc<CopperIndex>)>,
    /// Areas touched by each revision (None = the whole board), for incremental checks.
    dirty: Vec<(u64, Option<ticad_model::Rect>)>,
    /// Revisions at or below this have been dropped from `dirty`.
    dirty_floor: u64,
    /// Repairs made while loading (shown when the board is opened).
    pub notes: Vec<String>,
    /// Revision last loaded from or saved to `path` (no unsaved edits when equal to `rev`).
    saved_rev: u64,
    /// Change publication: one unbounded channel per subscriber, so sending never waits.
    subscribers: Vec<Subscriber>,
    /// The newest snapshot, shared with readers; republished after every commit.
    latest: Arc<Latest>,
    /// The derived-data stages run after every commit, if any (see `set_pipeline`).
    pipeline: Option<Arc<Pipeline>>,
    /// Generators that follow each commit, if any (see `set_follow_up`).
    follow_up: Option<FollowUp>,
    /// The netclass state the project file was last written with (or read from): a save writes
    /// the project file when the board's netclasses differ from it.
    saved_netclasses: netfile::NetclassState,
    /// The object-pair clearance table the project file was last written with (or read from): a
    /// save writes the table to the project file when the board's table differs from it (REQ_RUL_031).
    saved_pairs: Vec<(String, String, ticad_model::Nm)>,
    saved_sizes: ticad_model::defaults::PredefinedSizes,
    saved_tg_defaults: ticad_model::defaults::TextGraphicDefaults,
    saved_dim_defaults: ticad_model::annot::DimStyle,
    saved_mask_rules: (ticad_model::Nm, ticad_model::Nm),
    saved_rule_severities: std::collections::BTreeMap<String, String>,
    saved_waivers: String,
    saved_revision: ticad_model::RevisionInfo,
    saved_auto_refill: bool,
    saved_teardrop_off: bool,
    /// The Default class values and rule minimums last written to the project file; `None`
    /// for a board from an importer, whose first save writes them whatever they are.
    saved_board_rules: Option<netfile::BoardRuleState>,
    /// The rule file text (`custom_rules`) the `.kicad_dru` file was last written with (or read
    /// from): a save writes the rule file when the board's rule text differs from it, so a rule
    /// edit reaches the file the user edits.
    saved_rules: String,
    /// Length of the net table when history last moved (a commit, undo or redo): names past it
    /// were interned since, and belong to the next commit.
    net_mark: usize,
    /// Open commit scopes (nesting depth); commits made while one is open are held in `scope`.
    scope_depth: usize,
    /// Commits made inside the open scope, oldest first, not yet in the history.
    scope: Vec<ScopedCommit>,
    /// Every operation this session has applied, in order (undo and redo included), when the
    /// session is a working copy (see [`Session::working_copy`]). None on an ordinary session.
    log: Option<Vec<Op>>,
    /// On a working copy: the log as it stood when each checkpoint was taken, so a restore can cut
    /// the log back to match. None for a checkpoint the copy inherited: no operations lead to it.
    ck_logs: BTreeMap<String, Option<Vec<Op>>>,
    /// A working copy was restored to an inherited checkpoint, or had its whole board replaced,
    /// so its log no longer describes it.
    log_foreign: bool,
    /// Only review commits are accepted (see [`Session::set_read_only`]).
    read_only: bool,
    /// On a session over a snapshot, which has no history: the undo and redo answers of the
    /// session the snapshot came from.
    snapshot_moves: Option<(bool, bool)>,
    /// History entries made of review commits only: a read-only session may undo and redo them.
    review_entries: BTreeSet<EntryId>,
}

/// Which of the commit layer's object guards a commit passes through.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// An ordinary edit: locks and mechanical ownership.
    Electrical,
    /// An authorised system command that may change locked objects: mechanical ownership only.
    LockOverride,
    /// A change from mechanical CAD: locks only.
    MechanicalExchange,
    /// A change that was checked when first made (undo, redo, journal replay): neither.
    Replay,
}

impl Gate {
    fn check(self, b: &Board, op: &Op) -> Result<(), OpError> {
        if matches!(self, Gate::Electrical | Gate::MechanicalExchange) {
            crate::lock::check_op(b, op)?;
        }
        if matches!(self, Gate::Electrical | Gate::LockOverride) {
            crate::mech_owner::check_op(b, op)?;
        }
        Ok(())
    }
}

/// One commit made inside a scope: its flip payload and the net names it interned.
struct ScopedCommit {
    payload: Payload,
    nets: Vec<String>,
    touched: Touched,
    /// Made by [`Session::apply_review`].
    review: bool,
}

/// Bounding box of the geometry an op refers to on board `b` (None = unknown or everywhere).
fn op_bounds(b: &Board, op: &Op) -> Option<ticad_model::Rect> {
    use ticad_model::geom::{pad_bbox, track_bbox};
    use ticad_model::Rect;
    let (via, fp) = (via_bounds, footprint_bounds);
    let existing = match op {
        Op::Remove(r) => crate::ops::find_item(b, r),
        Op::Replace(i) => crate::ops::find_item(b, &crate::ops::ItemRef::new(i.kind(), i.uuid())),
        _ => None,
    };
    Some(match op {
        Op::AddTrack(t) => track_bbox(t),
        Op::AddVia(v) => via(v),
        Op::RemoveTrack { uuid } | Op::SetNet { uuid, .. } => match (b.tracks.by_uuid(uuid).and_then(|i| b.tracks.get(i)), b.vias.by_uuid(uuid).and_then(|i| b.vias.get(i))) {
            (Some(t), _) => track_bbox(t),
            (_, Some(v)) => via(v),
            _ => Rect::EMPTY,
        },
        Op::RemoveVia { uuid } => b.vias.by_uuid(uuid).and_then(|i| b.vias.get(i)).map_or(Rect::EMPTY, via),
        Op::PlaceFootprint { reference, .. } | Op::FlipFootprint { reference, .. } => b.footprint(reference).map_or(Rect::EMPTY, fp),
        Op::SetPadNet { reference, pad, .. } | Op::SetPadPin { reference, pad, .. } => b
            .footprint(reference)
            .and_then(|f| f.pads.iter().find(|p| p.number == *pad))
            .map_or(Rect::EMPTY, pad_bbox),
        Op::SetPadPinAt { reference, index, .. } => b.footprint(reference).and_then(|f| f.pads.get(*index)).map_or(Rect::EMPTY, pad_bbox),
        // The area the fills were and are: the old fills (on the board before the op) and the new.
        Op::SetZoneFills { uuid, fills } => {
            let old = b.zones.by_uuid(uuid).and_then(|i| b.zones.get(i));
            let mut r = Rect::EMPTY;
            for p in fills.iter().flat_map(|(_, p)| p).chain(old.into_iter().flat_map(|z| z.fills.iter()).flat_map(|(_, p)| p)) {
                r.add_point(*p);
            }
            r
        }
        Op::Add(item) | Op::Insert { item, .. } => return item_bounds(item),
        Op::AddPad { pad, .. } => pad_bbox(pad),
        Op::Remove(_) => return existing.and_then(|i| item_bounds(&i)),
        // Old and new bounds: the item as stored now, and the replacement.
        Op::Replace(item) => match (item_bounds(item), existing.and_then(|i| item_bounds(&i))) {
            (Some(a), Some(b)) => a.union(&b),
            _ => return None,
        },
        Op::SetSetting { path, .. } if crate::ops::is_non_copper_setting(path) => Rect::EMPTY,
        Op::SetBoardPart(BoardPart::Origins(_))
        | Op::SetBoardPart(BoardPart::ZoneCutouts(_))
        | Op::SetBoardPart(BoardPart::LibTexts(_))
        | Op::SetBoardPart(BoardPart::NeverMoved(_))
        | Op::SetBoardPart(BoardPart::FootprintNodes(_))
        | Op::SetBoardPart(BoardPart::MechanicalOwner(_))
        | Op::SetBoardPart(BoardPart::Bundles(_))
        | Op::SetBoardPart(BoardPart::ModelPaths(_))
        | Op::SetBoardPart(BoardPart::ModelPoses(_))
        | Op::SetBoardPart(BoardPart::RouteLayerPairs(_))
        | Op::SetBoardPart(BoardPart::Waivers(_)) => Rect::EMPTY,
        Op::SetSetting { .. } | Op::SetNetGroups(_) | Op::SetPairs { .. } | Op::SetNetclasses { .. } | Op::SetBoardPart(_) | Op::SetRooms(_) => return None,
        Op::SetLocked { items, .. } => {
            let mut r = Rect::EMPTY;
            for item_ref in items {
                if let Some(item) = crate::ops::find_item(b, item_ref) {
                    let ir = item_bounds(&item)?;
                    r = r.union(&ir);
                }
            }
            r
        }
        Op::Group(ops) => {
            let mut r = Rect::EMPTY;
            for o in ops {
                r = r.union(&op_bounds(b, o)?);
            }
            r
        }
    })
}

/// Whether an op can change what a generated table shows: the stack and the design settings, the
/// rules, the copper and holes the characteristics read, or a table itself. Ops on other things
/// (graphics, zone fills, net names) leave every generated table as it is.
fn feeds_tables(op: &Op) -> bool {
    let feeds_item = |i: &Item| matches!(i, Item::Track(_) | Item::Via(_) | Item::Pad(_) | Item::Footprint(_) | Item::Stackup(_) | Item::Table(_) | Item::Graphic(_));
    match op {
        Op::Group(ops) => ops.iter().any(feeds_tables),
        Op::SetZoneFills { .. } | Op::SetNet { .. } | Op::SetNetGroups(_) | Op::SetRooms(_) | Op::SetLocked { .. } => false,
        Op::SetSetting { path, .. } if crate::ops::is_non_copper_setting(path) => false,
        Op::SetBoardPart(BoardPart::Origins(_))
        | Op::SetBoardPart(BoardPart::ZoneCutouts(_))
        | Op::SetBoardPart(BoardPart::LibTexts(_))
        | Op::SetBoardPart(BoardPart::NeverMoved(_))
        | Op::SetBoardPart(BoardPart::FootprintNodes(_))
        | Op::SetBoardPart(BoardPart::MechanicalOwner(_))
        | Op::SetBoardPart(BoardPart::Bundles(_))
        | Op::SetBoardPart(BoardPart::ModelPaths(_))
        | Op::SetBoardPart(BoardPart::ModelPoses(_))
        | Op::SetBoardPart(BoardPart::RouteLayerPairs(_))
        | Op::SetBoardPart(BoardPart::Waivers(_)) => false,
        Op::AddTrack(_)
        | Op::RemoveTrack { .. }
        | Op::AddVia(_)
        | Op::RemoveVia { .. }
        | Op::AddPad { .. }
        | Op::PlaceFootprint { .. }
        | Op::FlipFootprint { .. }
        | Op::SetPadNet { .. }
        | Op::SetPadPin { .. }
        | Op::SetPadPinAt { .. }
        | Op::SetSetting { .. }
        | Op::SetPairs { .. }
        | Op::SetBoardPart(_)
        | Op::SetNetclasses { .. } => true,
        Op::Add(item) | Op::Insert { item, .. } | Op::Replace(item) => feeds_item(item),
        Op::Remove(r) => matches!(r.kind, ItemKind::Track | ItemKind::Via | ItemKind::Pad | ItemKind::Footprint | ItemKind::Stackup | ItemKind::Table | ItemKind::Graphic),
    }
}

/// Bounds of one item on its layers (None = affects the whole board; empty = no geometry).
fn item_bounds(item: &ticad_model::Item) -> Option<ticad_model::Rect> {
    use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
    use ticad_model::{Item, Rect};
    Some(match item {
        Item::Track(t) => track_bbox(t),
        Item::Via(v) => via_bounds(v),
        Item::Pad(p) => pad_bbox(p),
        Item::Graphic(g) => graphic_bbox(g),
        Item::Footprint(f) => footprint_bounds(f),
        Item::Zone(z) => {
            let mut r = Rect::EMPTY;
            for p in z.outline.iter().flatten().chain(z.fills.iter().flat_map(|(_, p)| p)) {
                r.add_point(*p);
            }
            r
        }
        // Kinds whose bounds are not known yet (or that other items reference): the whole board.
        // Listed explicitly so a new kind forces a decision here.
        Item::Stackup(_)
        | Item::Padstack(_)
        | Item::PadShape(_)
        | Item::Area(_)
        | Item::Variant(_)
        | Item::Group(_)
        | Item::Generated(_)
        | Item::FabNote(_)
        | Item::Region(_)
        | Item::Text(_)
        | Item::Dimension(_)
        | Item::Table(_)
        | Item::Barcode(_)
        | Item::Leader(_)
        | Item::WireBond(_) => return None,
    })
}

fn via_bounds(v: &ticad_model::Via) -> ticad_model::Rect {
    ticad_model::Rect::from_points(v.pos, v.pos).inflate(v.size / 2)
}

fn footprint_bounds(f: &ticad_model::Footprint) -> ticad_model::Rect {
    use ticad_model::geom::{graphic_bbox, pad_bbox};
    let r = f.pads.iter().fold(ticad_model::Rect::EMPTY, |r, p| r.union(&pad_bbox(p)));
    f.graphics.iter().fold(r, |r, g| r.union(&graphic_bbox(g)))
}

#[derive(Debug)]
pub struct SessionError(pub String);
impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SessionError {}
impl From<OpError> for SessionError {
    fn from(e: OpError) -> Self {
        SessionError(e.0)
    }
}

/// A working copy that is not finished yet (see [`Session::working_copy_seed`]).
pub struct WorkingCopySeed {
    /// The copy, but for its published snapshot, which is still the source's.
    copy: Session,
    /// Revision of the source when the seed was taken.
    rev: u64,
}

impl WorkingCopySeed {
    /// The branch of the source as it was when the seed was taken (see [`Session::branch`]).
    pub fn branch(&self) -> Branch {
        Branch::on(&self.copy.board, self.rev)
    }

    /// The working copy.
    pub fn finish(self) -> Session {
        let mut copy = self.copy;
        copy.latest = Arc::new(Latest::new(Arc::new(Snapshot::new(0, Arc::new(copy.board.clone())))));
        copy
    }
}

/// A generator that keeps derived objects in step with a commit (ARCH_CORE_003): given the board
/// before and after the commit's operations and what they changed, the operations that bring the
/// objects it owns up to date. It must give none for a board that is already up to date.
pub type FollowUp = Arc<dyn Fn(&Board, &Board, &ChangeSet) -> Vec<Op> + Send + Sync>;

impl Session {
    pub fn open(path: impl AsRef<Path>) -> Result<Session, SessionError> {
        let path = path.as_ref();
        let (mut board, tree, notes) = ticad_model::read::load_with_notes(path).map_err(|e| SessionError(format!("{}: {e}", path.display())))?;
        // The file's generated tables may be stale (the file was written by another tool, or
        // before the stack changed): regenerate them now, from the board as it is.
        let orig_board = board.clone();
        ticad_model::annot::table_gen::refresh_all(&mut board);
        let latest = Arc::new(Latest::new(Arc::new(Snapshot::new(0, Arc::new(board.clone())))));
        let net_mark = board.nets.len();
        let saved_netclasses = netclass_state(&board);
        let saved_pairs = board.rules.clearance_pairs.clone();
        let saved_sizes = board.sizes.clone();
        let saved_tg_defaults = board.text_graphic_defaults.clone();
        let saved_dim_defaults = board.dim_defaults.clone();
        let saved_mask_rules = (board.rules.min_mask_web, board.rules.mask_to_copper_clearance);
        let saved_rule_severities = board.rules.rule_severities.clone();
        let saved_waivers = board.waivers.clone();
        let saved_revision = board.project_revision.clone();
        let saved_auto_refill = board.auto_refill;
        let saved_teardrop_off = board.teardrop_update_off;
        let saved_board_rules = Some(netfile::BoardRuleState::of(&board.rules));
        let saved_rules = board.custom_rules.clone();
        Ok(Session {
            orig_board: Arc::new(orig_board),
            saved_netclasses,
            saved_pairs,
            saved_sizes,
            saved_tg_defaults,
            saved_dim_defaults,
            saved_mask_rules,
            saved_rule_severities,
            saved_waivers,
            saved_revision,
            saved_auto_refill,
            saved_teardrop_off,
            saved_board_rules,
            saved_rules,
            board,
            tree: Arc::new(tree),
            path: Some(path.to_owned()),
            hist: History::new(),
            user: 0,
            checkpoints: BTreeMap::new(),
            rev: 0,
            index: None,
            dirty: Vec::new(),
            dirty_floor: 0,
            notes,
            saved_rev: 0,
            subscribers: Vec::new(),
            latest,
            pipeline: None,
            follow_up: None,
            net_mark,
            scope_depth: 0,
            scope: Vec::new(),
            log: None,
            ck_logs: BTreeMap::new(),
            log_foreign: false,
            read_only: false,
            snapshot_moves: None,
            review_entries: BTreeSet::new(),
        })
    }

    /// Open a session directly on an in-memory [`Board`] (e.g. from a foreign board importer),
    /// with no backing file path yet.
    pub fn from_board(mut board: Board) -> Session {
        ticad_model::annot::table_gen::refresh_all(&mut board);
        let orig_board = Board::new();
        let tree = Sexpr::List(vec![
            Sexpr::Atom("kicad_pcb".into()),
            Sexpr::List(vec![Sexpr::Atom("version".into()), Sexpr::Atom("20260206".into())]),
            Sexpr::List(vec![Sexpr::Atom("generator".into()), Sexpr::Str("ticad".into())]),
        ]);
        let latest = Arc::new(Latest::new(Arc::new(Snapshot::new(0, Arc::new(board.clone())))));
        let net_mark = board.nets.len();
        // Nothing of the board is in a project or rule file yet: what was saved is a new
        // board's, so the first save writes every project setting and rule that differs.
        let saved_netclasses = netclass_state(&orig_board);
        let saved_pairs = orig_board.rules.clearance_pairs.clone();
        let saved_sizes = orig_board.sizes.clone();
        let saved_tg_defaults = orig_board.text_graphic_defaults.clone();
        let saved_dim_defaults = orig_board.dim_defaults.clone();
        let saved_mask_rules = (orig_board.rules.min_mask_web, orig_board.rules.mask_to_copper_clearance);
        let saved_rule_severities = orig_board.rules.rule_severities.clone();
        let saved_waivers = orig_board.waivers.clone();
        let saved_revision = orig_board.project_revision.clone();
        let saved_auto_refill = orig_board.auto_refill;
        let saved_teardrop_off = orig_board.teardrop_update_off;
        let saved_board_rules = None;
        let saved_rules = orig_board.custom_rules.clone();
        Session {
            orig_board: Arc::new(orig_board),
            saved_netclasses,
            saved_pairs,
            saved_sizes,
            saved_tg_defaults,
            saved_dim_defaults,
            saved_mask_rules,
            saved_rule_severities,
            saved_waivers,
            saved_revision,
            saved_auto_refill,
            saved_teardrop_off,
            saved_board_rules,
            saved_rules,
            board,
            tree: Arc::new(tree),
            path: None,
            hist: History::new(),
            user: 0,
            checkpoints: BTreeMap::new(),
            rev: 0,
            index: None,
            dirty: Vec::new(),
            dirty_floor: 0,
            notes: Vec::new(),
            saved_rev: 0,
            subscribers: Vec::new(),
            latest,
            pipeline: None,
            follow_up: None,
            net_mark,
            scope_depth: 0,
            scope: Vec::new(),
            log: None,
            ck_logs: BTreeMap::new(),
            log_foreign: false,
            read_only: false,
            snapshot_moves: None,
            review_entries: BTreeSet::new(),
        }
    }

    /// A session on a copy of this board, for a run that is not accepted yet (see
    /// [`Session::branch`] for the branch that takes the copy's changes). It has its own history,
    /// so undo reaches only the commits it made. It has no path, so it cannot save over the file.
    /// Every operation it applies is kept for [`Session::take_log`].
    pub fn working_copy(&self) -> Session {
        self.working_copy_seed().finish()
    }

    /// The first half of [`Session::working_copy`], the part that needs this session. It costs
    /// about one clone of the board however large the board file is, so it may be taken where
    /// others wait for this session, and the copy finished elsewhere.
    pub fn working_copy_seed(&self) -> WorkingCopySeed {
        let board = self.board.clone();
        let mut hist = History::new();
        hist.set_depth(self.depth());
        let copy = Session {
            net_mark: board.nets.len(),
            orig_board: self.orig_board.clone(),
            tree: self.tree.clone(),
            board,
            path: None,
            hist,
            user: self.user,
            checkpoints: self.checkpoints.clone(),
            rev: 0,
            index: None,
            dirty: Vec::new(),
            dirty_floor: 0,
            notes: self.notes.clone(),
            saved_rev: 0,
            subscribers: Vec::new(),
            // Replaced by `WorkingCopySeed::finish`, which publishes the copy's own board.
            latest: self.latest.clone(),
            pipeline: None,
            follow_up: self.follow_up.clone(),
            saved_netclasses: self.saved_netclasses.clone(),
            saved_pairs: self.saved_pairs.clone(),
            saved_sizes: self.saved_sizes.clone(),
            saved_tg_defaults: self.saved_tg_defaults.clone(),
            saved_dim_defaults: self.saved_dim_defaults.clone(),
            saved_mask_rules: self.saved_mask_rules,
            saved_rule_severities: self.saved_rule_severities.clone(),
            saved_waivers: self.saved_waivers.clone(),
            saved_revision: self.saved_revision.clone(),
            saved_auto_refill: self.saved_auto_refill,
            saved_teardrop_off: self.saved_teardrop_off,
            saved_board_rules: self.saved_board_rules.clone(),
            saved_rules: self.saved_rules.clone(),
            scope_depth: 0,
            scope: Vec::new(),
            log: Some(Vec::new()),
            ck_logs: self.checkpoints.keys().map(|k| (k.clone(), None)).collect(),
            log_foreign: false,
            read_only: self.read_only,
            snapshot_moves: None,
            review_entries: BTreeSet::new(),
        };
        WorkingCopySeed { copy, rev: self.rev }
    }

    /// The operations a working copy has applied since it was made (or since the last call), in
    /// order. Applying them to the board it was copied from gives the same board. Empty on an
    /// ordinary session.
    pub fn take_log(&mut self) -> Vec<Op> {
        self.log.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Does the log of a working copy still describe its board? False after a restore of a
    /// checkpoint that was taken before the copy was made, or a replacement of the whole board
    /// (even one undone since): the board is then not known to be the original plus the log, and
    /// the log must not be applied to the original.
    pub fn log_complete(&self) -> bool {
        !self.log_foreign
    }


    /// A read-only session over `snap`, for answering questions off the commit thread. It has no
    /// history and no pipeline, and its snapshot is `snap` for good: it never sees later commits.
    /// `path` is the file the board was opened from, as the live session reports it.
    pub fn from_snapshot(snap: &Arc<Snapshot>, path: Option<PathBuf>) -> Session {
        let board = (*snap.board).clone();
        Session {
            orig_board: Arc::new(board.clone()),
            saved_netclasses: netclass_state(&board),
            saved_pairs: board.rules.clearance_pairs.clone(),
            saved_sizes: board.sizes.clone(),
            saved_tg_defaults: board.text_graphic_defaults.clone(),
            saved_dim_defaults: board.dim_defaults.clone(),
            saved_mask_rules: (board.rules.min_mask_web, board.rules.mask_to_copper_clearance),
            saved_rule_severities: board.rules.rule_severities.clone(),
            saved_waivers: board.waivers.clone(),
            saved_revision: board.project_revision.clone(),
            saved_auto_refill: board.auto_refill,
            saved_teardrop_off: board.teardrop_update_off,
            saved_board_rules: Some(netfile::BoardRuleState::of(&board.rules)),
            saved_rules: board.custom_rules.clone(),
            net_mark: board.nets.len(),
            board,
            tree: Arc::new(Sexpr::List(Vec::new())),
            path,
            hist: History::new(),
            user: 0,
            checkpoints: BTreeMap::new(),
            rev: snap.rev,
            index: None,
            dirty: Vec::new(),
            dirty_floor: snap.rev,
            notes: Vec::new(),
            saved_rev: snap.rev,
            subscribers: Vec::new(),
            latest: Arc::new(Latest::new(snap.clone())),
            pipeline: None,
            follow_up: None,
            scope_depth: 0,
            scope: Vec::new(),
            log: None,
            ck_logs: BTreeMap::new(),
            log_foreign: false,
            read_only: snap.read_only.is_some(),
            snapshot_moves: snap.read_only,
            review_entries: BTreeSet::new(),
        }
    }

    /// The latest snapshot for readers (threads that hold it see new commits without locking).
    pub fn latest(&self) -> Arc<Latest> {
        self.latest.clone()
    }

    /// The derived-data pipeline of this session, if one is attached (see `set_pipeline`).
    pub fn pipeline(&self) -> Option<&Arc<Pipeline>> {
        self.pipeline.as_ref()
    }

    /// The board as of the current revision, as an immutable snapshot.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.latest.load()
    }

    /// Run `p`'s stages after every commit from now on, starting with the current board.
    pub fn set_pipeline(&mut self, p: Arc<Pipeline>) {
        p.on_commit(Arc::new(ChangeSet::whole_board(self.rev)));
        self.pipeline = Some(p);
    }

    /// Attach a derived part computed for revision `rev`. Refused (returns false) unless `rev`
    /// is the current revision, so a stale part is never published as current.
    /// The check and the publish are one atomic step on `Latest`, so a pipeline worker that
    /// attaches another part at the same time cannot be overwritten by this one.
    pub fn attach(&mut self, rev: u64, part: Part) -> bool {
        if rev != self.rev {
            return false;
        }
        self.latest.attach_if_current(rev, part)
    }

    /// The board as a `.kicad_pcb` tree, with every edit so far applied.
    pub fn current_tree(&self) -> Sexpr {
        let snap = self.snapshot();
        let b = if snap.rev == self.rev { snap.stage_board().map(|b| &**b).unwrap_or(&self.board) } else { &self.board };
        crate::save::update_tree(&self.tree, &self.orig_board, b)
    }

    /// The parsed `.kicad_pcb` S-expression tree as loaded.
    pub fn tree(&self) -> &Sexpr {
        &self.tree
    }

    /// Member UUIDs of all `(generated ...)` objects on the board.
    pub fn generated_member_uuids(&self) -> std::collections::HashSet<String> {
        self.board
            .generated
            .iter()
            .flat_map(|g| g.members.iter().cloned())
            .collect()
    }

    /// The nets of this board by the numbers a numbered-net file gives them now (the numbers
    /// `save` writes). Pass the result to [`Session::item_from_node`] for nodes that refer to nets
    /// by number.
    pub fn legacy_nets(&mut self) -> std::collections::HashMap<String, ticad_model::NetId> {
        let tree = self.current_tree();
        let mut map = std::collections::HashMap::new();
        for n in tree.children("net") {
            if let (Some(Sexpr::Atom(num)), Some(name)) = (n.arg(0), n.arg(1)) {
                let id = self.board.intern_net(name.as_str().unwrap_or(""));
                map.insert(num.clone(), id);
            }
        }
        map
    }

    /// Read one board element from its `.kicad_pcb` node, ready to be the item of an `Op::Add`,
    /// `Op::Insert` or `Op::Replace`. Its nets are interned in this board; `legacy` is from
    /// [`Session::legacy_nets`]. None if the node is not a kind of item, and then the nets it
    /// interned are dropped again. See also [`Session::discard_new_nets`].
    pub fn item_from_node(&mut self, node: &Sexpr, legacy: &std::collections::HashMap<String, ticad_model::NetId>) -> Option<ticad_model::Item> {
        let mark = self.board.nets.len();
        let item = ticad_model::read::item_from_node(&mut self.board, node, legacy);
        if item.is_none() {
            self.board.truncate_nets(mark);
        }
        item
    }

    /// Drop the net names interned since history last moved, when the edit that interned them
    /// is not going to be applied (an error before the commit). They would otherwise belong to
    /// the next commit.
    pub fn discard_new_nets(&mut self) {
        self.board.truncate_nets(self.net_mark);
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Subscribe to the change sets of every later revision, in revision order. Each subscriber
    /// has its own queue; a subscriber that stops reading only grows its own queue, and a
    /// dropped receiver is forgotten at the next commit.
    pub fn subscribe(&mut self) -> mpsc::Receiver<Arc<ChangeSet>> {
        let (tx, rx) = mpsc::channel();
        self.subscribers.push((tx, None));
        rx
    }

    /// Subscribe to change sets and invoke `wake` after each change set is queued.
    pub fn subscribe_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> mpsc::Receiver<Arc<ChangeSet>> {
        let (tx, rx) = mpsc::channel();
        self.subscribers.push((tx, Some(wake)));
        rx
    }

    /// Edits since the board was loaded or last saved to its own file?
    pub fn unsaved(&self) -> bool {
        self.rev != self.saved_rev
    }

    /// Make the session read-only: from now on the commit layer refuses every change except
    /// review commits ([`Session::apply_review`]), with [`READ_ONLY_REASON`]. There is no way
    /// back: an editable session is a new one, so no command can clear the flag.
    pub fn set_read_only(&mut self) {
        self.read_only = true;
        self.publish_read_only();
    }

    /// Readers on other threads ask the registry over the snapshot, so it carries the flag.
    fn publish_read_only(&self) {
        if self.read_only {
            self.latest.set_read_only((self.undo_allowed(), self.redo_allowed()));
        }
    }

    /// Whether only review commits are accepted.
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// May [`Session::undo`] move the history? On a read-only session only over a review entry.
    pub fn undo_allowed(&self) -> bool {
        if let Some((undo, _)) = self.snapshot_moves {
            return undo;
        }
        !self.read_only || self.hist.applied().checked_sub(1).is_some_and(|i| self.is_review_entry(i))
    }

    /// May [`Session::redo`] move the history? On a read-only session only over a review entry.
    pub fn redo_allowed(&self) -> bool {
        if let Some((_, redo)) = self.snapshot_moves {
            return redo;
        }
        !self.read_only || (self.hist.redo_len() > 0 && self.is_review_entry(self.hist.applied()))
    }

    fn is_review_entry(&self, i: usize) -> bool {
        self.review_entries.contains(&self.hist.commit(i).entry.id)
    }

    fn refuse_if_read_only(&self) -> Result<(), SessionError> {
        if self.read_only {
            return Err(SessionError(READ_ONLY_REASON.into()));
        }
        Ok(())
    }

    /// Re-read the project rules (`.kicad_pro` netclasses, `.kicad_dru`) next to the board.
    pub fn reload_rules(&mut self) -> Result<(), SessionError> {
        self.refuse_if_read_only()?;
        if self.log.is_some() {
            return Err(SessionError("the project rules cannot be re-read on a working copy".into()));
        }
        let Some(path) = self.path.clone() else { return Ok(()) };
        let fresh = ticad_model::read::board_from_tree(&self.tree, Some(&path)).map_err(|e| SessionError(e.to_string()))?;
        self.board.rules = fresh.rules.clone();
        self.board.custom_rules = fresh.custom_rules.clone();
        let orig = Arc::make_mut(&mut self.orig_board);
        orig.rules = fresh.rules;
        orig.custom_rules = fresh.custom_rules;
        self.index = None;
        self.saved_netclasses = netclass_state(&self.board);
        self.saved_pairs = self.board.rules.clearance_pairs.clone();
        self.saved_rule_severities = self.board.rules.rule_severities.clone();
        self.saved_rules = self.board.custom_rules.clone();
        self.saved_board_rules = Some(netfile::BoardRuleState::of(&self.board.rules));
        self.touch_whole_board();
        Ok(())
    }

    /// Replace the board's net classes and explicit net assignments as one undoable commit.
    /// They reach the project file on the next save of this board.
    pub fn set_netclasses(&mut self, classes: Vec<ticad_model::NetClass>, net_to_class: std::collections::HashMap<String, Vec<usize>>) -> Result<(), SessionError> {
        self.apply(vec![Op::SetNetclasses { classes, net_to_class }])
    }

    /// Set the user recorded on commits made from now on.
    pub fn set_user(&mut self, user: u32) {
        self.user = user;
    }

    /// Keep at most `n` undo entries (the oldest are dropped now).
    pub fn set_depth(&mut self, n: usize) {
        self.hist.set_depth(n);
    }

    /// The undo depth limit; `usize::MAX` when unlimited.
    pub fn depth(&self) -> usize {
        self.hist.depth()
    }

    /// The board as originally loaded or last saved (for recovery comparison).
    pub fn orig_board(&self) -> &Board {
        &self.orig_board
    }

    /// Replay a commit from the recovery journal onto this session, preserving its undo history
    /// entry and marking the session as having unsaved changes.
    pub fn replay_journal_commit(
        &mut self,
        title: &str,
        author: u32,
        added_nets: &[String],
        ops: Vec<Op>,
        removed_nets: usize,
    ) -> Result<(), SessionError> {
        for name in added_nets {
            self.board.intern_net(name);
        }
        let prev_user = self.user;
        self.user = author;
        // The journalled commit was checked when it was made, and the recorded operations already
        // hold what the follow-up did.
        let follow_up = self.follow_up.take();
        let res = self.commit(Some(title), ops, Gate::Replay, false);
        self.follow_up = follow_up;
        self.user = prev_user;
        res?;
        if removed_nets > 0 {
            let target = self.board.nets.len().saturating_sub(removed_nets);
            self.board.truncate_nets(target);
            self.net_mark = self.board.nets.len();
        }
        Ok(())
    }

    /// Apply a group of ops atomically (all or nothing); one undo step, titled by its operations.
    pub fn apply(&mut self, group: Vec<Op>) -> Result<(), SessionError> {
        self.commit(None, group, Gate::Electrical, false)
    }

    /// Apply a group of ops atomically, overriding object locks (for authorized system commands
    /// such as netlist updates).
    pub fn apply_with_lock_override(&mut self, group: Vec<Op>) -> Result<(), SessionError> {
        self.commit(None, group, Gate::LockOverride, false)
    }

    /// Apply a mechanical-exchange commit: a change that comes from mechanical CAD, which may
    /// move, rotate and delete mechanically owned objects (REQ_LIB_152). Object locks still apply.
    pub fn apply_mechanical_exchange(&mut self, title: &str, group: Vec<Op>) -> Result<(), SessionError> {
        self.commit(Some(title), group, Gate::MechanicalExchange, false)
    }

    /// Apply a group of ops atomically as one history entry with the given title (the command).
    /// Inside a commit scope the scope names the entry and this title is not used.
    pub fn apply_named(&mut self, title: &str, group: Vec<Op>) -> Result<(), SessionError> {
        self.commit(Some(title), group, Gate::Electrical, false)
    }

    /// Like [`Session::apply_named`], for a commit of the review kind (comments, review records
    /// and markup, which leave the design as it is). A read-only session accepts these.
    pub fn apply_review(&mut self, title: &str, group: Vec<Op>) -> Result<(), SessionError> {
        self.commit(Some(title), group, Gate::Electrical, true)
    }

    fn commit(&mut self, title: Option<&str>, group: Vec<Op>, gate: Gate, review: bool) -> Result<(), SessionError> {
        // Nothing to change (a refill that found no difference): no revision and no undo step.
        if group.is_empty() {
            return Ok(());
        }
        if !review && let Err(e) = self.refuse_if_read_only() {
            // As for a locked object: the names interned for this commit go with it.
            self.board.truncate_nets(self.net_mark);
            return Err(e);
        }
        // The latest snapshot holds the board as it is before these operations.
        let before = self.follow_up.clone().filter(|_| !review).map(|f| (f, self.latest.load()));
        let (mut inv, mut changes) = self.apply_group(group, gate)?;
        let nets = self.new_net_names();
        let resolved_title = title.map_or_else(|| label(&inv), str::to_owned);
        if let Some((follow_up, before)) = before {
            let ops = follow_up(&before.board, &self.board, &changes);
            self.apply_follow_up(ops, &mut inv, &mut changes);
        }
        changes.title = resolved_title.clone();
        changes.author = self.user;
        changes.added_nets = nets.clone();
        if self.scope_depth > 0 {
            self.scope.push(ScopedCommit { payload: Payload::Ops(inv), nets, touched: touched_of(&changes), review });
        } else {
            let id = self.hist.push(resolved_title, self.user, inv, nets, touched_of(&changes), Kind::Change);
            if review {
                self.review_entries.insert(id);
            }
        }
        self.touch(changes);
        Ok(())
    }

    /// Apply the follow-up operations of a commit, all or nothing, as part of that commit: they
    /// are published in its change set and `inv` undoes them before the commit's own operations.
    fn apply_follow_up(&mut self, group: Vec<Op>, inv: &mut Vec<Op>, changes: &mut ChangeSet) {
        if group.is_empty() {
            return;
        }
        let mut next = changes.clone();
        let mut back = Vec::with_capacity(group.len());
        for op in group {
            let before = op_bounds(&self.board, &op);
            let applied = op.clone();
            match ops::apply(&mut self.board, op) {
                Ok(i) => {
                    let after = op_bounds(&self.board, &i);
                    next.record(&self.board, &applied, &i, union_bounds(before, after));
                    next.ops.push(applied);
                    back.push(i);
                }
                Err(e) => {
                    // A generator fault must not lose the user's edit: leave the objects as they were.
                    debug_assert!(false, "follow-up operation failed: {e}", e = e.0);
                    for i in back.into_iter().rev() {
                        let r = ops::apply(&mut self.board, i);
                        debug_assert!(r.is_ok(), "rollback failed: {r:?}");
                    }
                    return;
                }
            }
        }
        if let Some(log) = self.log.as_mut() {
            log.extend(next.ops[changes.ops.len()..].iter().cloned());
        }
        *changes = next;
        back.reverse();
        back.append(inv);
        *inv = back;
    }

    /// Run `f` in every commit made from now on (not on undo, redo or journal replay, which
    /// restore what was recorded).
    pub fn set_follow_up(&mut self, f: FollowUp) {
        self.follow_up = Some(f);
    }

    /// Apply a group of ops all or nothing: a failing op rolls back the ones before it and
    /// returns its error. Returns the group's inverse (in undo order) and the change it made.
    fn apply_group(&mut self, group: Vec<Op>, gate: Gate) -> Result<(Vec<Op>, ChangeSet), SessionError> {
        let mark = self.log.as_ref().map(Vec::len);
        let mut inv = Vec::with_capacity(group.len());
        let mut changes = ChangeSet::new(self.rev + 1);
        let mut feeds = false;
        for mut op in group {
            // A new item's uuid is fixed before it is applied, so the logged op names the same item.
            crate::branch::fix_new_uuids(&mut op);
            if let Err(e) = gate.check(&self.board, &op) {
                for i in inv.into_iter().rev() {
                    let r = ops::apply(&mut self.board, i);
                    debug_assert!(r.is_ok(), "rollback failed: {r:?}");
                }
                if let (Some(log), Some(m)) = (self.log.as_mut(), mark) {
                    log.truncate(m);
                }
                self.board.truncate_nets(self.net_mark);
                return Err(e.into());
            }
            let before = op_bounds(&self.board, &op);
            let applied = op.clone();
            match ops::apply(&mut self.board, op) {
                Ok(i) => {
                    let after = op_bounds(&self.board, &i);
                    feeds |= feeds_tables(&applied);
                    changes.record(&self.board, &applied, &i, union_bounds(before, after));
                    changes.ops.push(applied.clone());
                    if let Some(log) = self.log.as_mut() {
                        log.push(applied);
                    }
                    inv.push(i);
                }
                Err(e) => {
                    for i in inv.into_iter().rev() {
                        let r = ops::apply(&mut self.board, i);
                        debug_assert!(r.is_ok(), "rollback failed: {r:?}");
                    }
                    // The rolled-back ops leave no trace in the log: the board is as it was.
                    if let (Some(log), Some(m)) = (self.log.as_mut(), mark) {
                        log.truncate(m);
                    }
                    self.board.truncate_nets(self.net_mark);
                    return Err(e.into());
                }
            }
        }
        inv.reverse();
        ticad_model::annot::dimension::refresh_all(&mut self.board);
        ticad_model::annot::leader::refresh_all(&mut self.board);
        self.refresh_tables(feeds, &mut changes);
        Ok((inv, changes))
    }

    /// Undo the newest edit of `user` that has not been undone yet, as a new commit of the
    /// inverse operations, credited to `user`. Refused, with the user and the objects or settings
    /// named, if a later commit by another user changed one of them. Returns false when `user`
    /// has nothing to undo. With one user this is [`Session::undo`] on the newest entry.
    pub fn undo_for(&mut self, user: u32) -> Result<bool, SessionError> {
        let Some(i) = self.hist.undo_candidate(user) else { return Ok(false) };
        let (id, title) = {
            let c = self.hist.commit(i);
            (c.entry.id, c.entry.title.clone())
        };
        let review = self.review_entries.contains(&id);
        if !review {
            self.refuse_if_read_only()?;
        }
        self.check_clashes(i, user, &format!("undo user {user}'s change '{title}'"))?;
        let flip = self.hist.flip_payload(i);
        self.commit_flip(user, flip, format!("Undo {title}"), Kind::Undo(id), review)?;
        Ok(true)
    }

    /// Redo the newest per-user undo of `user` that has not been redone yet: the edit it
    /// reverted is applied again, as a new commit credited to `user`. Refused under the same
    /// rule as [`Session::undo_for`]. Returns false when `user` has nothing to redo.
    pub fn redo_for(&mut self, user: u32) -> Result<bool, SessionError> {
        let Some(i) = self.hist.redo_candidate(user) else { return Ok(false) };
        let (id, title) = {
            let c = self.hist.commit(i);
            (c.entry.id, c.entry.title.clone())
        };
        let review = self.review_entries.contains(&id);
        if !review {
            self.refuse_if_read_only()?;
        }
        let base = title.strip_prefix("Undo ").unwrap_or(&title).to_owned();
        self.check_clashes(i, user, &format!("redo user {user}'s change '{base}'"))?;
        // The undo's flip operations are the ones that apply its reverted edit again.
        let flip = self.hist.flip_payload(i);
        self.commit_flip(user, flip, format!("Redo {base}"), Kind::Redo(id), review)?;
        Ok(true)
    }

    /// Refuse a per-user undo or redo of the commit at `i` when a later applied commit by another
    /// user changed one of the objects or settings it touches. `what` names the change in the error.
    fn check_clashes(&self, i: usize, user: u32, what: &str) -> Result<(), SessionError> {
        let target = self.hist.commit(i);
        for later in self.hist.applied_after(i) {
            if later.entry.user == user {
                continue;
            }
            let clash = target.touched.clashes(&later.touched);
            if !clash.is_empty() {
                return Err(SessionError(format!("cannot {what}: user {} has since changed {}", later.entry.user, clash.join(", "))));
            }
        }
        Ok(())
    }

    /// Apply the stored flip payload of a per-user undo or redo all or nothing, and record the
    /// result as a commit by `user` of kind `kind`. The board is unchanged when this fails.
    fn commit_flip(&mut self, user: u32, flip: Payload, title: String, kind: Kind, review: bool) -> Result<(), SessionError> {
        match flip {
            Payload::WholeBoard(b) => {
                self.board.truncate_nets(self.net_mark);
                let prev = std::mem::replace(&mut self.board, *b);
                self.net_mark = self.board.nets.len();
                self.hist.push_payload(title.clone(), user, Payload::WholeBoard(Box::new(prev)), Vec::new(), Touched::whole(), kind);
                let c = self.whole_board_changeset(title, user);
                self.touch(c);
                Ok(())
            }
            Payload::Ops(ops) => {
                // Names interned since history last moved belong to no entry: drop them first.
                self.board.truncate_nets(self.net_mark);
                // Undoing or redoing an already-applied history entry is never lock-gated.
                let (inv, mut changes) = self.apply_group(ops, Gate::Replay)?;
                let nets = self.new_net_names();
                changes.title = title.clone();
                changes.author = user;
                changes.added_nets = nets.clone();
                let id = self.hist.push(title, user, inv, nets, touched_of(&changes), kind);
                if review {
                    self.review_entries.insert(id);
                }
                self.touch(changes);
                Ok(())
            }
        }
    }

    /// Open a commit scope: until the matching [`Session::end_scope`] or [`Session::abort_scope`],
    /// every commit is applied and published as usual but held back from the history. Scopes
    /// nest. Returns the mark that `abort_scope` takes to roll back this scope's own commits.
    pub fn begin_scope(&mut self) -> usize {
        self.scope_depth += 1;
        self.scope.len()
    }

    /// Close a scope opened by [`Session::begin_scope`]. Closing the outermost scope makes the
    /// commits made in it one history entry titled `title` (none if there were none). Nested
    /// closes only decrease the depth: the outermost scope gives the entry.
    pub fn end_scope(&mut self, title: &str) {
        if self.scope_depth == 0 {
            return;
        }
        self.scope_depth -= 1;
        if self.scope_depth > 0 || self.scope.is_empty() {
            return;
        }
        let mut commits = std::mem::take(&mut self.scope);
        if let Some(wb_idx) = commits.iter().position(|c| matches!(c.payload, Payload::WholeBoard(_))) {
            let earlier_nets: usize = commits[..wb_idx].iter().map(|c| c.nets.len()).sum();
            let older_ops: Vec<Op> = commits[..wb_idx]
                .iter_mut()
                .rev()
                .flat_map(|c| match std::mem::replace(&mut c.payload, Payload::Ops(Vec::new())) {
                    Payload::Ops(ops) => ops,
                    Payload::WholeBoard(_) => unreachable!(),
                })
                .collect();
            let Payload::WholeBoard(mut pre_board) =
                std::mem::replace(&mut commits[wb_idx].payload, Payload::Ops(Vec::new()))
            else {
                unreachable!()
            };
            for op in older_ops {
                let r = ops::apply(&mut pre_board, op);
                debug_assert!(r.is_ok(), "end_scope unwind failed: {r:?}");
            }
            if earlier_nets > 0 {
                pre_board.truncate_nets(pre_board.nets.len().saturating_sub(earlier_nets));
            }
            if wb_idx > 0 {
                ticad_model::annot::dimension::refresh_all(&mut pre_board);
                ticad_model::annot::leader::refresh_all(&mut pre_board);
                ticad_model::annot::table_gen::refresh_all(&mut pre_board);
            }
            self.hist.push_payload(
                title.to_owned(),
                self.user,
                Payload::WholeBoard(pre_board),
                Vec::new(),
                Touched::whole(),
                Kind::Change,
            );
            return;
        }
        let review = commits.iter().all(|c| c.review);
        let mut inv = Vec::new();
        let mut nets = Vec::new();
        let mut touched = Touched::default();
        for c in &commits {
            nets.extend(c.nets.iter().cloned());
            touched.items.extend(c.touched.items.iter().cloned());
            touched.settings.extend(c.touched.settings.iter().cloned());
        }
        // Undo order: the last commit's inverse first.
        for c in commits.into_iter().rev() {
            if let Payload::Ops(ops) = c.payload {
                inv.extend(ops);
            }
        }
        let id = self.hist.push(title.to_owned(), self.user, inv, nets, touched, Kind::Change);
        if review {
            self.review_entries.insert(id);
        }
        self.publish_read_only();
    }

    /// Close a scope opened by [`Session::begin_scope`] whose command failed: the commits made
    /// since `mark` are rolled back, and they leave no history entry.
    pub fn abort_scope(&mut self, mark: usize) {
        if self.scope_depth == 0 {
            return;
        }
        self.scope_depth -= 1;
        if self.scope.len() <= mark {
            return;
        }
        let removed = self.scope.split_off(mark);
        let mut inv = Vec::new();
        let mut count = 0;
        let mut rolled_back_whole = false;
        for c in removed.into_iter().rev() {
            match c.payload {
                Payload::WholeBoard(b) => {
                    self.board = *b;
                    self.net_mark = self.board.nets.len();
                    inv.clear();
                    count = 0;
                    rolled_back_whole = true;
                }
                Payload::Ops(ops) => {
                    inv.extend(ops);
                    count += c.nets.len();
                }
            }
        }
        if inv.is_empty() && count == 0 {
            self.touch_whole_board();
            return;
        }
        self.board.truncate_nets(self.net_mark);
        let (_, mut changes) = self.replay(inv);
        self.board.truncate_nets(self.board.nets.len().saturating_sub(count));
        self.net_mark = self.board.nets.len();
        if rolled_back_whole {
            self.touch_whole_board();
        } else {
            changes.removed_nets = count;
            self.touch(changes);
        }
    }

    /// Names interned since history last moved, which the commit being made takes over.
    fn new_net_names(&mut self) -> Vec<String> {
        let from = self.net_mark.min(self.board.nets.len());
        let names = self.board.nets[from..].to_vec();
        self.net_mark = self.board.nets.len();
        names
    }

    /// Replace the whole board (e.g. accepting an agent's branch) as one revision.
    /// False, leaving the board as it was, on a read-only session.
    pub fn replace_board(&mut self, b: Board) -> bool {
        if self.read_only {
            return false;
        }
        self.scope.clear();
        self.replaced_on_copy();
        self.board = b;
        self.net_mark = self.board.nets.len();
        ticad_model::annot::dimension::refresh_all(&mut self.board);
        ticad_model::annot::leader::refresh_all(&mut self.board);
        ticad_model::annot::table_gen::refresh_all(&mut self.board);
        self.hist.clear();
        self.touch_whole_board();
        true
    }

    /// Replace the whole board as one undoable history entry (REQ_UI_185, REQ_UI_186).
    /// False, leaving the board as it was, on a read-only session.
    pub fn replace_board_undoable(&mut self, title: &str, b: Board) -> bool {
        if self.read_only {
            return false;
        }
        self.replaced_on_copy();
        let old_board = std::mem::replace(&mut self.board, b);
        self.net_mark = self.board.nets.len();
        ticad_model::annot::dimension::refresh_all(&mut self.board);
        ticad_model::annot::leader::refresh_all(&mut self.board);
        ticad_model::annot::table_gen::refresh_all(&mut self.board);
        if self.scope_depth > 0 {
            self.scope.push(ScopedCommit {
                payload: Payload::WholeBoard(Box::new(old_board)),
                nets: Vec::new(),
                touched: Touched::whole(),
                review: false,
            });
        } else {
            self.hist.push_payload(
                title.to_owned(),
                self.user,
                Payload::WholeBoard(Box::new(old_board)),
                Vec::new(),
                Touched::whole(),
                Kind::Change,
            );
        }
        let c = self.whole_board_changeset(title.to_owned(), self.user);
        self.touch(c);
        true
    }

    /// A working copy's board is about to be replaced by one that no logged operation leads to.
    /// Undo and redo of the replacement need no mark of their own: the copy's history starts
    /// empty, so every whole-board entry in it was made by a replacement that left this one.
    fn replaced_on_copy(&mut self) {
        if self.log.is_some() {
            self.log_foreign = true;
        }
    }

    /// Mark the current revision as matching the saved file on disk.
    pub fn mark_saved(&mut self) {
        self.saved_rev = self.rev;
    }

    /// Areas changed after revision `rev`, or None if unknown (whole board, or log dropped).
    pub fn dirty_since(&self, rev: u64) -> Option<Vec<ticad_model::Rect>> {
        if rev < self.dirty_floor {
            return None;
        }
        let mut out = Vec::new();
        for (r, a) in self.dirty.iter().filter(|(r, _)| *r > rev) {
            let _ = r;
            match a {
                Some(a) if !a.is_empty() => out.push(*a),
                Some(_) => {}
                None => return None,
            }
        }
        Some(out)
    }

    /// Apply a stored group (undo/redo), returning its inverse and the change it made.
    fn replay(&mut self, g: Vec<Op>) -> (Vec<Op>, ChangeSet) {
        let mut inv = Vec::new();
        let mut changes = ChangeSet::new(self.rev + 1);
        let mut feeds = false;
        for op in g {
            let before = op_bounds(&self.board, &op);
            let applied = op.clone();
            let r = ops::apply(&mut self.board, op);
            debug_assert!(r.is_ok(), "replay failed: {r:?}");
            if let Ok(i) = r {
                let after = op_bounds(&self.board, &i);
                feeds |= feeds_tables(&applied);
                changes.record(&self.board, &applied, &i, union_bounds(before, after));
                changes.ops.push(applied.clone());
                if let Some(log) = self.log.as_mut() {
                    log.push(applied);
                }
                inv.push(i);
            }
        }
        inv.reverse();
        ticad_model::annot::dimension::refresh_all(&mut self.board);
        ticad_model::annot::leader::refresh_all(&mut self.board);
        self.refresh_tables(feeds, &mut changes);
        (inv, changes)
    }

    /// Regenerate the generated tables when the ops of this commit (`feeds`, see [`feeds_tables`])
    /// can have changed what they show. Each table that changed is recorded in `changes` as a
    /// modified item, with its area, so subscribers and the pipeline see it. It joins the commit:
    /// it adds no history entry of its own.
    fn refresh_tables(&mut self, feeds: bool, changes: &mut ChangeSet) {
        if !feeds {
            return;
        }
        for r in ticad_model::annot::table_gen::refresh_all(&mut self.board) {
            changes.modified.push(ItemRef::new(ItemKind::Table, r.uuid));
            changes.touch_area(r.layer, r.bounds);
        }
    }

    pub fn undo(&mut self) -> bool {
        // Commits held by an open scope are not in the history yet.
        if !self.scope.is_empty() || !self.undo_allowed() {
            return false;
        }
        let Some((i, payload, nets)) = self.hist.step_back() else { return false };
        let entry_title = self.hist.commit(i).entry.title.clone();
        // Names interned since the last commit belong to no entry: drop them first.
        self.board.truncate_nets(self.net_mark);
        match payload {
            Payload::WholeBoard(b) => {
                let prev = std::mem::replace(&mut self.board, *b);
                self.net_mark = self.board.nets.len();
                self.hist.put(i, Payload::WholeBoard(Box::new(prev)));
                let c = self.whole_board_changeset(format!("Undo {entry_title}"), self.user);
                self.touch(c);
            }
            Payload::Ops(g) => {
                let (inv, mut changes) = self.replay(g);
                changes.title = format!("Undo {entry_title}");
                changes.author = self.user;
                changes.removed_nets = nets.len();
                // The names this commit interned leave the net table with it.
                self.board.truncate_nets(self.board.nets.len().saturating_sub(nets.len()));
                self.net_mark = self.board.nets.len();
                self.hist.put(i, Payload::Ops(inv));
                self.touch(changes);
            }
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.scope.is_empty() || !self.redo_allowed() {
            return false;
        }
        let Some((i, payload, nets)) = self.hist.step_forward() else { return false };
        let entry_title = self.hist.commit(i).entry.title.clone();
        self.board.truncate_nets(self.net_mark);
        match payload {
            Payload::WholeBoard(b) => {
                let prev = std::mem::replace(&mut self.board, *b);
                self.net_mark = self.board.nets.len();
                self.hist.put(i, Payload::WholeBoard(Box::new(prev)));
                let c = self.whole_board_changeset(format!("Redo {entry_title}"), self.user);
                self.touch(c);
            }
            Payload::Ops(g) => {
                // The same names, in the same order, so they get the ids the commit's operations use.
                for n in &nets {
                    self.board.intern_net(n);
                }
                let (inv, mut changes) = self.replay(g);
                changes.title = format!("Redo {entry_title}");
                changes.author = self.user;
                changes.added_nets = nets;
                self.net_mark = self.board.nets.len();
                self.hist.put(i, Payload::Ops(inv));
                self.touch(changes);
            }
        }
        true
    }

    /// Move the board to the state after entry `id` (undoing or redoing as many steps as needed).
    /// Not a new entry. False if no such entry is kept.
    pub fn jump_to(&mut self, id: EntryId) -> bool {
        if !self.scope.is_empty() {
            return false;
        }
        let Some(target) = self.hist.index_of(id).map(|i| i + 1) else { return false };
        // All or nothing: a read-only session crosses review entries only.
        let applied = self.hist.applied();
        if self.read_only && !(applied.min(target)..applied.max(target)).all(|i| self.is_review_entry(i)) {
            return false;
        }
        while self.hist.applied() > target {
            self.undo();
        }
        while self.hist.applied() < target {
            self.redo();
        }
        true
    }

    /// Build a whole-board `ChangeSet` for the next revision.
    fn whole_board_changeset(&self, title: String, author: u32) -> ChangeSet {
        let mut c = ChangeSet::whole_board(self.rev + 1);
        c.title = title;
        c.author = author;
        c.events.push(crate::changes::Event::Whole);
        if !self.subscribers.is_empty() {
            c.whole_board_kicad = Some(self.to_kicad_string());
        }
        c
    }

    /// A change that is not described per item: the whole board may have changed.
    fn touch_whole_board(&mut self) {
        let c = self.whole_board_changeset(String::new(), self.user);
        self.touch(c);
    }

    /// Record a new revision made of `changes` and publish it to every subscriber.
    fn touch(&mut self, mut changes: ChangeSet) {
        self.rev += 1;
        changes.rev = self.rev;
        self.dirty.push((self.rev, changes.area));
        let mut snap = Snapshot::new(self.rev, Arc::new(self.board.clone()));
        snap.read_only = self.read_only.then(|| (self.undo_allowed(), self.redo_allowed()));
        self.latest.store(Arc::new(snap));
        if self.dirty.len() > 4096 {
            let cut = self.dirty.len() - 2048;
            self.dirty_floor = self.dirty[cut - 1].0;
            self.dirty.drain(..cut);
        }
        let changes = Arc::new(changes);
        if let Some(p) = &self.pipeline {
            p.on_commit(changes.clone());
        }
        self.subscribers.retain(|(tx, wake)| {
            if tx.send(changes.clone()).is_ok() {
                if let Some(w) = wake {
                    w();
                }
                true
            } else {
                false
            }
        });
    }

    pub fn checkpoint(&mut self, name: &str) {
        self.checkpoints.insert(name.to_owned(), Arc::new(self.board.clone()));
        if let Some(log) = &self.log {
            self.ck_logs.insert(name.to_owned(), if self.log_foreign { None } else { Some(log.clone()) });
        }
    }

    pub fn restore(&mut self, name: &str) -> Result<(), SessionError> {
        self.refuse_if_read_only()?;
        let b = self.checkpoints.get(name).ok_or_else(|| SessionError(format!("no checkpoint '{name}'")))?;
        self.scope.clear();
        if self.log.is_some() {
            // The operations after the checkpoint are rolled back, as undo does.
            match self.ck_logs.get(name).cloned().flatten() {
                Some(l) => {
                    self.log = Some(l);
                    self.log_foreign = false;
                }
                None => self.log_foreign = true,
            }
        }
        self.board = Board::clone(b);
        self.net_mark = self.board.nets.len();
        self.hist.clear();
        self.touch_whole_board();
        Ok(())
    }

    /// Undo history, oldest first, as the titles of the applied entries ("+3 tracks +1 via",
    /// "move U3", or the command's title). Undone entries are in [`Session::entries`].
    pub fn history(&self) -> Vec<String> {
        self.entries().into_iter().filter(|e| e.applied).map(|e| e.title).collect()
    }

    /// Every entry of the history, oldest first, applied and undone alike, with stable IDs.
    pub fn entries(&self) -> Vec<Entry> {
        self.hist.entries()
    }

    pub fn redo_len(&self) -> usize {
        self.hist.redo_len()
    }

    pub fn checkpoints(&self) -> impl Iterator<Item = &str> {
        self.checkpoints.keys().map(|s| s.as_str())
    }

    pub fn checkpoint_board(&self, name: &str) -> Option<&Board> {
        self.checkpoints.get(name).map(|b| b.as_ref())
    }

    /// Copper index for the current revision (rebuilt lazily).
    pub fn index(&mut self) -> Arc<CopperIndex> {
        if let Some((r, i)) = &self.index
            && *r == self.rev {
                return i.clone();
            }
        // Reuse what the previous index can share (zone fills, unless they changed).
        let i = Arc::new(match &self.index {
            Some((_, prev)) => prev.rebuild(&self.board),
            None => CopperIndex::build(&self.board),
        });
        self.index = Some((self.rev, i.clone()));
        self.attach(self.rev, Part::Index(i.clone()));
        i
    }

    pub fn to_kicad_string(&self) -> String {
        let t = self.current_tree();
        ticad_sexpr::to_kicad_string(&t, ticad_sexpr::FormatMode::Normal)
    }

    pub fn save(&mut self, path: Option<&Path>) -> Result<PathBuf, SessionError> {
        // A working copy that was told its board's file (an API commit group's) holds changes that
        // are not committed: they reach no file.
        if self.log.is_some() && self.path.is_some() {
            return Err(SessionError("not saved: this is a private copy of the board, and its changes are not committed".into()));
        }
        let p = path.map(Path::to_owned).or_else(|| self.path.clone()).ok_or_else(|| SessionError("board not saved: no path".into()))?;
        let snap = self.snapshot();
        let save_board = if snap.rev == self.rev { snap.stage_board().map(|b| &**b).unwrap_or(&self.board) } else { &self.board };
        let refused = crate::save::unwritable(&self.orig_board, save_board);
        if !refused.is_empty() {
            return Err(SessionError(format!("not saved, the board has changes this save cannot write:\n{}", refused.join("\n"))));
        }
        let s = self.to_kicad_string();
        write_atomic_file(&p, s.as_bytes()).map_err(|e| SessionError(format!("board not saved: {}: {e}", p.display())))?;
        let own = Some(&p) == self.path.as_ref();
        // From here the board file is written, so a failure must not say that the board was not
        // saved.
        self.save_project_settings(&p, own).map_err(|e| {
            let what = if self.board.custom_rules != self.saved_rules { "project settings and rules were" } else { "project settings were" };
            SessionError(format!("board file {} was saved, but its {what} not: {e}", p.display()))
        })?;
        self.save_rule_file(&p, own)
            .map_err(|e| SessionError(format!("board file {} was saved, but its rules were not: {e}", p.display())))?;
        if own {
            self.saved_rev = self.rev;
        }
        Ok(p)
    }

    /// Write the project file (`.kicad_pro`) beside the board file `p`, or copy it there. `own`
    /// is whether `p` is the session's own board file.
    fn save_project_settings(&mut self, p: &Path, own: bool) -> Result<(), SessionError> {
        // The netclasses are written to the project file when they changed since it was last
        // written; otherwise the project file is copied alongside if saving elsewhere.
        // The object-pair table (REQ_RUL_031) is written to the project file with the netclasses.
        let now = netclass_state(&self.board);
        let pairs_now = self.board.rules.clearance_pairs.clone();
        let sizes_now = self.board.sizes.clone();
        let tg_now = self.board.text_graphic_defaults.clone();
        let dim_now = self.board.dim_defaults.clone();
        let mask_now = (self.board.rules.min_mask_web, self.board.rules.mask_to_copper_clearance);
        let sev_now = self.board.rules.rule_severities.clone();
        let waivers_now = self.board.waivers.clone();
        let auto_refill_now = self.board.auto_refill;
        let teardrop_off_now = self.board.teardrop_update_off;
        let board_rules_now = netfile::BoardRuleState::of(&self.board.rules);
        let revision_now = self.board.project_revision.clone();
        let revision_changed = revision_now != self.saved_revision;
        let saved_br = self.saved_board_rules.as_ref();
        let defaults_changed = saved_br.is_none_or(|s| board_rules_now.defaults != s.defaults);
        let minimums_changed = saved_br.is_none_or(|s| board_rules_now.minimums != s.minimums || board_rules_now.resolved_spokes != s.resolved_spokes);
        let (classes_changed, pairs_changed, sizes_changed, tg_changed, dim_changed, mask_changed, sev_changed, waivers_changed, auto_refill_changed, teardrop_changed) = (
            now != self.saved_netclasses,
            pairs_now != self.saved_pairs,
            sizes_now != self.saved_sizes,
            tg_now != self.saved_tg_defaults,
            dim_now != self.saved_dim_defaults,
            mask_now != self.saved_mask_rules,
            sev_now != self.saved_rule_severities,
            waivers_now != self.saved_waivers,
            auto_refill_now != self.saved_auto_refill,
            teardrop_off_now != self.saved_teardrop_off,
        );
        let (sp, dp) = (self.path.as_ref().map(|s| s.with_extension("kicad_pro")), p.with_extension("kicad_pro"));
        if classes_changed || pairs_changed || sizes_changed || tg_changed || dim_changed || mask_changed || sev_changed || waivers_changed || auto_refill_changed || teardrop_changed || defaults_changed || minimums_changed || revision_changed {
            let base = match sp.as_ref().filter(|s| s.exists()).or(Some(&dp).filter(|d| d.exists())) {
                Some(src) => {
                    let text = std::fs::read_to_string(src).map_err(|e| SessionError(format!("read {}: {e}", src.display())))?;
                    serde_json::from_str(&text).map_err(|e| SessionError(format!("{}: {e}", src.display())))?
                }
                None => netfile::new_project_doc(dp.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default().as_str()),
            };
            let mut doc = base;
            if classes_changed {
                doc = netfile::with_netclasses(doc, &now.0, &now.1).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            // KiCad keeps the board's clearance, track width and via size in the Default class.
            // A board with a Default class holds the same values in it (the edits keep the
            // two together), so the classes above wrote them. A board whose classes have
            // none (one imported, or set up in ticad) gets one written from its rules.
            if !now.0.iter().any(|c| c.name == "Default") && (defaults_changed || classes_changed) {
                doc = netfile::with_default_class(doc, board_rules_now.defaults).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if minimums_changed {
                doc = netfile::with_rule_minimums(doc, &board_rules_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if pairs_changed {
                doc = netfile::with_clearance_pairs(doc, &pairs_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if sizes_changed {
                doc = netfile::with_predefined_sizes(doc, &sizes_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if tg_changed {
                doc = netfile::with_text_graphic_defaults(doc, &tg_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if dim_changed {
                doc = netfile::with_dim_defaults(doc, &dim_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if mask_changed {
                doc = netfile::with_mask_settings(doc, mask_now.0, mask_now.1).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if sev_changed {
                doc = netfile::with_rule_severities(doc, &sev_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if waivers_changed {
                let excl = ticad_model::waivers::kicad_exclusions(&waivers_now);
                let prev_keys: Vec<String> = ticad_model::waivers::kicad_exclusions(&self.saved_waivers)
                    .into_iter()
                    .map(|(k, _)| k)
                    .collect();
                doc = netfile::with_drc_exclusions(doc, &excl, &prev_keys).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if auto_refill_changed {
                doc = netfile::with_auto_refill(doc, auto_refill_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            if revision_changed {
                revision_now.write_pro(&mut doc);
            }
            if teardrop_changed {
                doc = netfile::with_teardrop_update_off(doc, teardrop_off_now).map_err(|e| SessionError(format!("{}: {e}", dp.display())))?;
            }
            let mut text = serde_json::to_string_pretty(&doc).map_err(|e| SessionError(e.to_string()))?;
            text.push('\n');
            std::fs::write(&dp, text).map_err(|e| SessionError(format!("write {}: {e}", dp.display())))?;
            if own {
                if classes_changed {
                    self.saved_netclasses = now;
                }
                if pairs_changed {
                    self.saved_pairs = pairs_now;
                }
                if sizes_changed {
                    self.saved_sizes = sizes_now;
                }
                if tg_changed {
                    self.saved_tg_defaults = tg_now;
                }
                if dim_changed {
                    self.saved_dim_defaults = dim_now;
                }
                if mask_changed {
                    self.saved_mask_rules = mask_now;
                }
                if sev_changed {
                    self.saved_rule_severities = sev_now;
                }
                if waivers_changed {
                    self.saved_waivers = waivers_now;
                }
                if auto_refill_changed {
                    self.saved_auto_refill = auto_refill_now;
                }
                if revision_changed {
                    self.saved_revision = revision_now;
                }
                if teardrop_changed {
                    self.saved_teardrop_off = teardrop_off_now;
                }
                self.saved_board_rules = Some(board_rules_now);
            }
        } else if let Some(sp) = sp.filter(|sp| *sp != dp && sp.exists() && !dp.exists()) {
            let _ = std::fs::copy(sp, dp);
        }
        Ok(())
    }

    /// Write the rule file beside the board file `p`, or copy it there.
    fn save_rule_file(&mut self, p: &Path, own: bool) -> Result<(), SessionError> {
        // The rule file (`.kicad_dru`) is written when the rule text changed since it was last
        // written; otherwise it is copied alongside when saving elsewhere, as the project is.
        let rules_now = self.board.custom_rules.clone();
        let (sd, dd) = (self.path.as_ref().map(|s| s.with_extension("kicad_dru")), p.with_extension("kicad_dru"));
        if rules_now != self.saved_rules {
            std::fs::write(&dd, &rules_now).map_err(|e| SessionError(format!("write {}: {e}", dd.display())))?;
            if own {
                self.saved_rules = rules_now;
            }
        } else if let Some(sd) = sd.filter(|sd| *sd != dd && sd.exists() && !dd.exists()) {
            let _ = std::fs::copy(sd, dd);
        }
        Ok(())
    }
}

/// The netclass state of a board (what the project file holds of its rules).
fn netclass_state(b: &Board) -> netfile::NetclassState {
    (b.rules.netclasses().to_vec(), b.rules.net_to_class().clone())
}

/// The objects a change set added, removed or changed, and the settings it changed.
fn touched_of(c: &ChangeSet) -> Touched {
    Touched { whole: false, items: c.added.iter().chain(&c.removed).chain(&c.modified).cloned().collect(), settings: c.settings.clone() }
}

/// Describe an undo group by what the forward edit did (the group holds its inverse).
fn label(inv: &[Op]) -> String {
    let (mut at, mut rt, mut av, mut rv, mut fills) = (0, 0, 0, 0, 0);
    let mut moved: Vec<&str> = Vec::new();
    let (mut nets, mut other) = (0, 0);
    for op in inv {
        match op {
            Op::RemoveTrack { .. } => at += 1,
            Op::AddTrack(_) => rt += 1,
            Op::RemoveVia { .. } => av += 1,
            Op::AddVia(_) => rv += 1,
            Op::PlaceFootprint { reference, .. } | Op::FlipFootprint { reference, .. } => moved.push(reference),
            Op::SetZoneFills { .. } => fills += 1,
            Op::SetNet { .. } | Op::SetPadNet { .. } => nets += 1,
            Op::Add(_) | Op::Insert { .. } | Op::AddPad { .. } | Op::Remove(_) | Op::Replace(_) | Op::SetSetting { .. } | Op::SetPadPin { .. } | Op::SetPadPinAt { .. } | Op::Group(_) | Op::SetNetGroups(_) | Op::SetPairs { .. } | Op::SetNetclasses { .. } | Op::SetBoardPart(_) | Op::SetRooms(_) | Op::SetLocked { .. } => other += 1,
        }
    }
    let mut parts = Vec::new();
    for (n, what) in [(at, "+{} tracks"), (rt, "-{} tracks"), (av, "+{} vias"), (rv, "-{} vias")] {
        if n > 0 {
            parts.push(what.replace("{}", &n.to_string()));
        }
    }
    if !moved.is_empty() {
        parts.push(format!("move {}", moved.join(" ")));
    }
    if fills > 0 {
        parts.push(format!("refill {fills} zones"));
    }
    if nets > 0 {
        parts.push(format!("{nets} net changes"));
    }
    if other > 0 {
        parts.push(format!("{other} item edits"));
    }
    if parts.is_empty() {
        "(no change)".into()
    } else {
        parts.join(" ")
    }
}

/// Atomically write `bytes` to `path` using strict fsync ordering for power-loss safety:
/// 1. Write and flush all bytes to a sibling temporary file in the same directory.
/// 2. `sync_file` flushes the temporary file's data and inode metadata to stable storage before
///    the directory entry is updated, preventing zero-length or torn files on power loss.
/// 3. `rename(&tmp, path)` atomically swaps the directory entry so readers see either the old
///    complete file or the new complete file.
/// 4. `sync_dir(parent)` persists the updated directory entry before returning.
fn write_atomic_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("board");
    let tmp = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
        ticad_platform::sync_file(&f)?;
    }
    std::fs::rename(&tmp, path)?;
    ticad_platform::sync_dir(parent)?;
    Ok(())
}

fn union_bounds(a: Option<ticad_model::Rect>, b: Option<ticad_model::Rect>) -> Option<ticad_model::Rect> {
    Some(a?.union(&b?))
}
