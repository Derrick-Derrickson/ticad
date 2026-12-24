//! Design review records loaded with a board (REQ_RUL_201, ARCH_UI_018).
//!
//! The records are not part of the board: they live in `review/` in the project
//! ([`ticad_project::review_file`]) and never enter the board file, its history or its content
//! hash. A [`ReviewCommit`] is the commit of the review kind: [`ReviewSet::apply`] is the only
//! way to change the records, and it returns the commit that undoes the change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use ticad_model::{Board, Point, Rect};
pub use ticad_project::review_file::{Anchor, Comment, Reply, Review, ReviewFileError, Status};
use ticad_project::review_file::ReviewRecord;
use ticad_project::review_file::{read_records, record_exists, remove_record, valid_id, write_record};

/// One change to the review records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewCommit {
    AddComment(Comment),
    RemoveComment { comment: String },
    /// Add a reply at `index`, or after the others when `None`.
    AddReply { comment: String, index: Option<usize>, reply: Reply },
    RemoveReply { comment: String, reply: String },
    SetStatus { comment: String, status: Status },
    Assign { comment: String, assignee: Option<String> },
    SetAnchor { comment: String, anchor: Anchor },
    AddReview(Review),
    RemoveReview { review: String },
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReviewError(pub String);

impl std::fmt::Display for ReviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReviewError {}

/// An anchor on a board location.
pub fn anchor_at(at: Point) -> Anchor {
    Anchor { x: at.x, y: at.y, object: None }
}

/// An anchor on the object with `uuid`; `None` if the board has no such object with a position.
pub fn anchor_on(board: &Board, uuid: &str) -> Option<Anchor> {
    let at = object_position(board, uuid)?;
    Some(Anchor { object: Some(uuid.to_owned()), ..anchor_at(at) })
}

/// Where the comment is on `board`: at its object, or at the stored location when it has no
/// object or the object is gone.
pub fn anchor_position(anchor: &Anchor, board: &Board) -> Point {
    anchor
        .object
        .as_deref()
        .and_then(|uuid| object_position(board, uuid))
        .unwrap_or(Point::new(anchor.x, anchor.y))
}

fn centre<'a>(points: impl IntoIterator<Item = &'a Point>) -> Option<Point> {
    let mut r = Rect::EMPTY;
    let mut any = false;
    for p in points {
        r.add_point(*p);
        any = true;
    }
    any.then(|| Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2))
}

/// The point a comment on the object with `uuid` is shown at.
fn object_position(b: &Board, uuid: &str) -> Option<Point> {
    use ticad_model::board::{GraphicGeom, TrackGeom};
    use ticad_model::geom::graphic_bbox;
    if uuid.is_empty() {
        return None;
    }
    if let Some(f) = b.footprints.by_uuid(uuid).and_then(|i| b.footprints.get(i)) {
        return Some(f.pos);
    }
    if let Some(t) = b.tracks.by_uuid(uuid).and_then(|i| b.tracks.get(i)) {
        return match t.geom {
            TrackGeom::Segment { a, b } => centre([&a, &b]),
            TrackGeom::Arc { mid, .. } => Some(mid),
        };
    }
    if let Some(v) = b.vias.by_uuid(uuid).and_then(|i| b.vias.get(i)) {
        return Some(v.pos);
    }
    if let Some(z) = b.zones.by_uuid(uuid).and_then(|i| b.zones.get(i)) {
        return centre(z.outline.iter().flatten());
    }
    if let Some(t) = b.texts.by_uuid(uuid).and_then(|i| b.texts.get(i)) {
        return Some(t.at);
    }
    if let Some(t) = b.tables.by_uuid(uuid).and_then(|i| b.tables.get(i)) {
        return Some(t.at);
    }
    if let Some(x) = b.barcodes.by_uuid(uuid).and_then(|i| b.barcodes.get(i)) {
        return Some(x.at);
    }
    if let Some(d) = b.dimensions.by_uuid(uuid).and_then(|i| b.dimensions.get(i)) {
        // The middle of the measured line, from the last known points if an anchor is gone.
        let [p, q] = d.anchored_points(b).map_or(d.last, |[p, q, _]| [p, q]);
        return centre([&p, &q]);
    }
    if let Some(l) = b.leaders.by_uuid(uuid).and_then(|i| b.leaders.get(i)) {
        return Some(l.callout.at);
    }
    for f in b.footprints.iter() {
        // Barcodes and zones of a footprint are stored in the footprint's frame.
        if let Some(x) = f.barcodes.iter().find(|x| x.uuid == uuid) {
            return Some(x.at.rotated(f.angle) + f.pos);
        }
        if let Some(z) = f.zones.iter().find(|z| z.uuid == uuid) {
            return centre(f.zone_on_board(z).outline.iter().flatten());
        }
    }
    if let Some(p) = b.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid == uuid) {
        return Some(p.pos);
    }
    let g = b.graphics.iter().chain(b.footprints.iter().flat_map(|f| &f.graphics)).find(|g| g.uuid == uuid)?;
    if let GraphicGeom::Text { item, .. } = &g.geom {
        return Some(item.at);
    }
    let r = graphic_bbox(g);
    centre([&r.min, &r.max])
}

/// Which record a commit touched.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Touched {
    Comment(String),
    Review(String),
}

/// The review records of one project, in memory.
///
/// The caller keeps two things true. Call [`ReviewSet::follow_objects`] after the board changes,
/// so that a comment on an object that is later deleted stays at its last location. Open the set
/// again when the files under `review/` change (for example after `git pull`):
/// [`ReviewSet::save`] writes each changed thread from memory, so it overwrites, or deletes, a
/// thread file that changed on disk since [`ReviewSet::open`].
#[derive(Debug)]
pub struct ReviewSet {
    dir: PathBuf,
    comments: BTreeMap<String, Comment>,
    reviews: BTreeMap<String, Review>,
    /// Records changed since the last save; only their files are written.
    unsaved: BTreeSet<Touched>,
    problems: Vec<ReviewFileError>,
}

fn missing(id: &str) -> ReviewError {
    ReviewError(format!("no review record {id}"))
}

fn check_new(id: &str, taken: bool) -> Result<(), ReviewError> {
    if !valid_id(id) {
        return Err(ReviewError(ReviewFileError::BadId(id.to_owned()).to_string()));
    }
    if taken {
        return Err(ReviewError(format!("review record {id} already exists")));
    }
    Ok(())
}

impl ReviewSet {
    /// Load the records stored with the board file `board`. Files that cannot be read are kept
    /// in [`ReviewSet::problems`] and the other threads still load.
    pub fn open(board: &Path) -> Result<ReviewSet, ReviewFileError> {
        let dir = match board.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_owned(),
            _ => PathBuf::from("."),
        };
        let (comments, mut problems) = read_records::<Comment>(&dir)?;
        let (reviews, more) = read_records::<Review>(&dir)?;
        problems.extend(more);
        Ok(ReviewSet {
            dir,
            comments: comments.into_iter().map(|c| (c.id.clone(), c)).collect(),
            reviews: reviews.into_iter().map(|r| (r.id.clone(), r)).collect(),
            unsaved: BTreeSet::new(),
            problems,
        })
    }

    /// Comments in id order.
    pub fn comments(&self) -> impl Iterator<Item = &Comment> {
        self.comments.values()
    }

    pub fn comment(&self, id: &str) -> Option<&Comment> {
        self.comments.get(id)
    }

    /// Reviews in id order.
    pub fn reviews(&self) -> impl Iterator<Item = &Review> {
        self.reviews.values()
    }

    pub fn problems(&self) -> &[ReviewFileError] {
        &self.problems
    }

    /// Refuse a new record whose id is in use: by a loaded record, or by a file that did not
    /// load (merge conflict markers, a thread pulled since [`ReviewSet::open`]), which saving
    /// would overwrite.
    fn check_free<T: ReviewRecord>(&self, id: &str, loaded: bool, touched: Touched) -> Result<(), ReviewError> {
        // A record removed since the last save still has its file; undoing that is allowed.
        check_new(id, loaded || (!self.unsaved.contains(&touched) && record_exists::<T>(&self.dir, id)))
    }

    fn comment_mut(&mut self, id: &str) -> Result<&mut Comment, ReviewError> {
        self.comments.get_mut(id).ok_or_else(|| missing(id))
    }

    /// Apply one commit and return its inverse. A refused commit changes nothing.
    pub fn apply(&mut self, commit: ReviewCommit) -> Result<ReviewCommit, ReviewError> {
        use ReviewCommit as C;
        let (touched, inverse) = match commit {
            C::AddComment(c) => {
                self.check_free::<Comment>(&c.id, self.comments.contains_key(&c.id), Touched::Comment(c.id.clone()))?;
                let id = c.id.clone();
                self.comments.insert(id.clone(), c);
                (Touched::Comment(id.clone()), C::RemoveComment { comment: id })
            }
            C::RemoveComment { comment } => {
                let old = self.comments.remove(&comment).ok_or_else(|| missing(&comment))?;
                (Touched::Comment(comment), C::AddComment(old))
            }
            C::AddReply { comment, index, reply } => {
                let replies = &mut self.comment_mut(&comment)?.replies;
                check_new(&reply.id, replies.iter().any(|r| r.id == reply.id))?;
                let id = reply.id.clone();
                let index = index.unwrap_or(replies.len()).min(replies.len());
                replies.insert(index, reply);
                (Touched::Comment(comment.clone()), C::RemoveReply { comment, reply: id })
            }
            C::RemoveReply { comment, reply } => {
                let replies = &mut self.comment_mut(&comment)?.replies;
                let index = replies.iter().position(|r| r.id == reply).ok_or_else(|| missing(&reply))?;
                let old = replies.remove(index);
                (Touched::Comment(comment.clone()), C::AddReply { comment, index: Some(index), reply: old })
            }
            C::SetStatus { comment, status } => {
                let old = std::mem::replace(&mut self.comment_mut(&comment)?.status, status);
                (Touched::Comment(comment.clone()), C::SetStatus { comment, status: old })
            }
            C::Assign { comment, assignee } => {
                let old = std::mem::replace(&mut self.comment_mut(&comment)?.assignee, assignee);
                (Touched::Comment(comment.clone()), C::Assign { comment, assignee: old })
            }
            C::SetAnchor { comment, anchor } => {
                let old = std::mem::replace(&mut self.comment_mut(&comment)?.anchor, anchor);
                (Touched::Comment(comment.clone()), C::SetAnchor { comment, anchor: old })
            }
            C::AddReview(r) => {
                self.check_free::<Review>(&r.id, self.reviews.contains_key(&r.id), Touched::Review(r.id.clone()))?;
                let id = r.id.clone();
                self.reviews.insert(id.clone(), r);
                (Touched::Review(id.clone()), C::RemoveReview { review: id })
            }
            C::RemoveReview { review } => {
                let old = self.reviews.remove(&review).ok_or_else(|| missing(&review))?;
                (Touched::Review(review), C::AddReview(old))
            }
        };
        self.unsaved.insert(touched);
        Ok(inverse)
    }

    /// Record where the commented objects are now, so that a comment on an object that is later
    /// deleted stays at the object's last location. Call after the board changes. Returns the
    /// inverses of the commits made.
    pub fn follow_objects(&mut self, board: &Board) -> Result<Vec<ReviewCommit>, ReviewError> {
        let moved: Vec<ReviewCommit> = self
            .comments
            .values()
            .filter_map(|c| {
                let at = anchor_position(&c.anchor, board);
                (at != Point::new(c.anchor.x, c.anchor.y)).then(|| ReviewCommit::SetAnchor {
                    comment: c.id.clone(),
                    anchor: Anchor { x: at.x, y: at.y, object: c.anchor.object.clone() },
                })
            })
            .collect();
        moved.into_iter().map(|commit| self.apply(commit)).collect()
    }

    /// Write the files of the records changed since the last save, and delete the files of
    /// removed records. Threads that were not changed are not touched.
    pub fn save(&mut self) -> Result<(), ReviewFileError> {
        while let Some(next) = self.unsaved.first() {
            match next {
                Touched::Comment(id) => match self.comments.get(id) {
                    Some(c) => write_record(&self.dir, c)?,
                    None => remove_record::<Comment>(&self.dir, id)?,
                },
                Touched::Review(id) => match self.reviews.get(id) {
                    Some(r) => write_record(&self.dir, r)?,
                    None => remove_record::<Review>(&self.dir, id)?,
                },
            }
            self.unsaved.pop_first();
        }
        Ok(())
    }
}
