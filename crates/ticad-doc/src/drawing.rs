//! The drawing document (ARCH_OUT_007): sheets of views, annotations and tables.
//!
//! A view holds no geometry: [`ViewRef::resolve`] reads it from the board it is given, so a view
//! shows the board as it is now. Annotations are the board's own annotation types; their anchors
//! name board features by UUID (a reference point is named by its name, as on a board).

use crate::file;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
use ticad_model::guides::SnapPoint;
use ticad_model::sheet::Sheet as Paper;
use ticad_model::{Board, Graphic, LayerId, Pad, Point, Rect, Track, Via, Zone};
use ticad_project::{Project, board_hash};
use ticad_sexpr::Sexpr;

/// Why a drawing could not be read, written or changed.
#[derive(Debug)]
pub struct DocError(pub String);

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for DocError {}

/// The revision of a board: the SHA-256 of its file's bytes, in hex. A drawing whose recorded
/// revision differs from the board's is out of date.
pub fn board_revision(board_file: &[u8]) -> String {
    board_hash(board_file).iter().map(|b| format!("{b:02x}")).collect()
}

/// Drawing length to board length, as the ratio `paper : board` (2:1 enlarges).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub paper: u32,
    pub board: u32,
}

impl Default for Scale {
    fn default() -> Self {
        Scale { paper: 1, board: 1 }
    }
}

/// A view of the board placed on a sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewRef {
    pub uuid: String,
    /// Where the region's top-left corner sits on the sheet.
    pub at: Point,
    /// The part of the board shown, in board coordinates; None shows the whole board.
    pub region: Option<Rect>,
    /// The layers shown.
    pub layers: BTreeSet<LayerId>,
    /// The serialised appearance the plot back-end draws with, kept verbatim; empty for the
    /// default appearance.
    pub appearance: String,
    pub scale: Scale,
}

/// One board object a view shows, borrowed from the board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewItem<'a> {
    Track(&'a Track),
    Via(&'a Via),
    Pad(&'a Pad),
    Zone(&'a Zone),
    /// A board graphic or a footprint graphic (which includes the footprint's texts).
    Graphic(&'a Graphic),
    Text(&'a TextItem),
    Dimension(&'a Dimension),
    Leader(&'a Leader),
    Table(&'a Table),
    Barcode(&'a Barcode),
}

fn around(points: impl IntoIterator<Item = Point>) -> Rect {
    let mut r = Rect::EMPTY;
    for p in points {
        r.add_point(p);
    }
    r
}

/// Whether a via passes through copper layer `l`: front, then the inner layers, then back.
fn via_on(v: &Via, l: LayerId) -> bool {
    let depth = |l: LayerId| if l == LayerId::B_CU { u8::MAX } else { l.0 };
    let (a, b) = (depth(v.layers.0), depth(v.layers.1));
    l.is_copper() && (a.min(b)..=a.max(b)).contains(&depth(l))
}

impl ViewRef {
    /// The objects of `board` on the view's layers that reach into its region, by kind and then
    /// in board order.
    pub fn resolve<'a>(&self, board: &'a Board) -> Vec<ViewItem<'a>> {
        let on = |l: LayerId| self.layers.contains(&l);
        let inside = |r: Rect| self.region.is_none_or(|region| !r.is_empty() && region.intersects(&r));
        let mut out = Vec::new();
        out.extend(board.tracks.iter().filter(|t| on(t.layer) && inside(track_bbox(t))).map(ViewItem::Track));
        out.extend(
            board
                .vias
                .iter()
                .filter(|v| self.layers.iter().any(|l| via_on(v, *l)) && inside(Rect::from_points(v.pos, v.pos).inflate(v.size / 2)))
                .map(ViewItem::Via),
        );
        out.extend(
            board
                .footprints
                .iter()
                .flat_map(|f| f.pads.iter())
                .filter(|p| self.layers.iter().any(|l| p.layers.contains(*l)) && inside(pad_bbox(p)))
                .map(ViewItem::Pad),
        );
        out.extend(
            board
                .zones
                .iter()
                .filter(|z| {
                    self.layers.iter().any(|l| z.layers.contains(*l))
                        && inside(around(z.outline.iter().flatten().chain(z.fills.iter().flat_map(|(_, p)| p)).copied()))
                })
                .map(ViewItem::Zone),
        );
        // Text is measured as it is shown, with its variables resolved; a footprint's private
        // layers are not part of the board's outputs.
        out.extend(
            board
                .graphics
                .iter()
                .map(|g| (None, g))
                .chain(board.footprints.iter().flat_map(|f| f.board_graphics().map(move |(_, g)| (Some(f), g))))
                .filter(|(f, g)| on(g.layer) && inside(graphic_bbox(&resolved_graphic(board, *f, g))))
                .map(|(_, g)| ViewItem::Graphic(g)),
        );
        out.extend(
            board
                .texts
                .iter()
                .filter(|t| on(t.layer) && inside(around(resolved_text(board, None, t).layout(Point::ZERO, 0.0).bbox)))
                .map(ViewItem::Text),
        );
        out.extend(
            board
                .dimensions
                .iter()
                .filter(|d| {
                    on(d.layer) && {
                        let l = d.layout(board);
                        inside(around(l.lines.iter().flat_map(|(a, b)| [*a, *b]).chain(l.texts.iter().map(|(p, _)| *p))))
                    }
                })
                .map(ViewItem::Dimension),
        );
        out.extend(
            board
                .leaders
                .iter()
                .filter(|x| {
                    on(x.callout.layer) && {
                        let l = x.layout(board);
                        inside(around(l.lines.iter().flat_map(|(a, b)| [*a, *b]).chain(l.text.bbox)))
                    }
                })
                .map(ViewItem::Leader),
        );
        out.extend(
            board
                .tables
                .iter()
                .filter(|t| on(t.layer) && inside(around(t.layout(board).lines.iter().flat_map(|(a, b)| [*a, *b]))))
                .map(ViewItem::Table),
        );
        out.extend(
            board
                .barcodes
                .iter()
                .map(|c| (None, c))
                .chain(board.footprints.iter().flat_map(|f| f.barcodes.iter().map(move |c| (Some(f), c))))
                .filter(|(f, c)| on(c.layer) && c.layout_in(board, *f).is_ok_and(|l| inside(around(l.polygons.into_iter().flatten()))))
                .map(|(_, c)| ViewItem::Barcode(c)),
        );
        out
    }
}

/// A manual annotation on a sheet, in sheet coordinates except for what its anchors resolve to.
#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Text(TextItem),
    Dimension(Dimension),
    Leader(Leader),
    Barcode(Barcode),
    RefPoint(SnapPoint),
}

impl Annotation {
    /// The annotation's UUID; None for a reference point, which is named instead.
    pub fn uuid(&self) -> Option<&str> {
        match self {
            Annotation::Text(x) => Some(&x.uuid),
            Annotation::Dimension(x) => Some(&x.uuid),
            Annotation::Leader(x) => Some(&x.uuid),
            Annotation::Barcode(x) => Some(&x.uuid),
            Annotation::RefPoint(_) => None,
        }
    }
}

/// One sheet of a drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingSheet {
    pub uuid: String,
    pub name: String,
    pub paper: Paper,
    pub views: Vec<ViewRef>,
    pub annotations: Vec<Annotation>,
    /// Tables; each names its source in [`Table::source`].
    pub tables: Vec<Table>,
    /// The UUIDs of the sheet's views, annotations and tables that are locked.
    pub locked: BTreeSet<String>,
    /// Nodes of the file this version does not know, written back as they were.
    pub extra: Vec<Sexpr>,
}

/// The drawing document. Sheets are shared between revisions until one is changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    /// The board revision the drawing was last updated from (see [`board_revision`]).
    pub board_revision: Option<String>,
    pub sheets: Vec<Arc<DrawingSheet>>,
    /// Nodes of the file this version does not know, written back as they were.
    pub extra: Vec<Sexpr>,
}

impl Drawing {
    /// Whether the board file differs from the one the drawing was last updated from.
    pub fn is_out_of_date(&self, board_file: &[u8]) -> bool {
        self.board_revision.as_deref() != Some(board_revision(board_file).as_str())
    }

    /// Refuses a drawing that its file could not hold exactly.
    pub(crate) fn check(&self) -> Result<(), DocError> {
        self.validate()?;
        if file::parse(&file::to_text(self))? != *self {
            return Err(DocError("the drawing holds a value its file cannot store".to_owned()));
        }
        Ok(())
    }

    /// The rules every drawing keeps, whether it was edited or read from a file.
    pub(crate) fn validate(&self) -> Result<(), DocError> {
        let mut seen = HashSet::new();
        let mut unique = |id: &str| {
            if id.is_empty() || !seen.insert(id.to_owned()) {
                return Err(DocError(format!("missing or repeated uuid {id:?}")));
            }
            Ok(())
        };
        for sheet in &self.sheets {
            unique(&sheet.uuid)?;
            for v in &sheet.views {
                unique(&v.uuid)?;
                if v.scale.paper == 0 || v.scale.board == 0 {
                    return Err(DocError("a view's scale must not be zero".to_owned()));
                }
                if v.region.is_some_and(|r| r.is_empty()) {
                    return Err(DocError("a view's region must not be empty".to_owned()));
                }
            }
            for a in &sheet.annotations {
                if let Some(id) = a.uuid() {
                    unique(id)?;
                }
            }
            for t in &sheet.tables {
                unique(&t.uuid)?;
                if t.cells.is_empty() || t.cells.len() != t.rows() * t.columns() {
                    return Err(DocError("a table needs one cell for every row and column".to_owned()));
                }
            }
            let held: HashSet<&str> = sheet
                .views
                .iter()
                .map(|v| v.uuid.as_str())
                .chain(sheet.annotations.iter().filter_map(Annotation::uuid))
                .chain(sheet.tables.iter().map(|t| t.uuid.as_str()))
                .collect();
            if let Some(id) = sheet.locked.iter().find(|id| !held.contains(id.as_str())) {
                return Err(DocError(format!("a lock names {id:?}, which is not on its sheet")));
            }
        }
        Ok(())
    }

    /// Drops the outline-font render caches, which the file does not keep.
    pub(crate) fn drop_caches(&mut self) {
        let cached = |a: &Annotation| match a {
            Annotation::Text(t) => t.outline.is_some(),
            Annotation::Leader(l) => l.callout.outline.is_some(),
            _ => false,
        };
        for sheet in &mut self.sheets {
            if !sheet.annotations.iter().any(cached) {
                continue;
            }
            for a in &mut Arc::make_mut(sheet).annotations {
                match a {
                    Annotation::Text(t) => t.outline = None,
                    Annotation::Leader(l) => l.callout.outline = None,
                    _ => {}
                }
            }
        }
    }
}

/// An open drawing: the current revision, its commits for undo and redo, and what was last saved.
#[derive(Debug)]
pub struct DrawingSession {
    current: Arc<Drawing>,
    saved: Arc<Drawing>,
    undo: Vec<(String, Arc<Drawing>)>,
    redo: Vec<(String, Arc<Drawing>)>,
    rev: u64,
}

impl DrawingSession {
    /// A session on `drawing`, taken to be what is on disk.
    pub fn new(drawing: Drawing) -> DrawingSession {
        let current = Arc::new(drawing);
        DrawingSession { saved: current.clone(), current, undo: Vec::new(), redo: Vec::new(), rev: 0 }
    }

    /// Opens the project's drawing `name`.
    pub fn open(project: &Project, name: &str) -> Result<DrawingSession, DocError> {
        Ok(DrawingSession::new(file::load(project, name)?))
    }

    /// Writes the current revision as the project's drawing `name`.
    pub fn save(&mut self, project: &Project, name: &str) -> Result<(), DocError> {
        file::save(project, name, &self.current)?;
        self.saved = self.current.clone();
        Ok(())
    }

    /// The current revision. It never changes; later commits make new ones.
    pub fn snapshot(&self) -> Arc<Drawing> {
        self.current.clone()
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn unsaved(&self) -> bool {
        self.current != self.saved
    }

    /// Applies `edit` as one commit titled `title`. A failed edit, or one that leaves a drawing
    /// its file cannot hold, changes nothing; one that changes nothing makes no commit.
    pub fn commit(&mut self, title: &str, edit: impl FnOnce(&mut Drawing) -> Result<(), DocError>) -> Result<(), DocError> {
        let mut next = Drawing::clone(&self.current);
        edit(&mut next)?;
        next.drop_caches();
        next.check()?;
        if next != *self.current {
            let before = std::mem::replace(&mut self.current, Arc::new(next));
            self.undo.push((title.to_owned(), before));
            self.redo.clear();
            self.rev += 1;
        }
        Ok(())
    }

    /// Takes back the newest commit. False when there is none.
    pub fn undo(&mut self) -> bool {
        let Some((title, before)) = self.undo.pop() else { return false };
        let after = std::mem::replace(&mut self.current, before);
        self.redo.push((title, after));
        self.rev += 1;
        true
    }

    /// Applies the newest undone commit again. False when there is none.
    pub fn redo(&mut self) -> bool {
        let Some((title, after)) = self.redo.pop() else { return false };
        let before = std::mem::replace(&mut self.current, after);
        self.undo.push((title, before));
        self.rev += 1;
        true
    }

    /// Titles of the applied commits, oldest first.
    pub fn history(&self) -> Vec<&str> {
        self.undo.iter().map(|(t, _)| t.as_str()).collect()
    }
}
