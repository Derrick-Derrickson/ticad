//! What a PDF plot carries besides its drawing (REQ_OUT_046 to 048, ARCH_OUT_005): bookmarks for
//! the pages, layers and components, the document metadata, and on request a pop-up over each
//! component listing its properties.
//!
//! A document has one bookmark and at most one pop-up for each footprint of the board, on the page
//! that shows the part best: the assembly, silkscreen or copper page of its side, in that order,
//! before any other that draws it. Nothing in the file runs, opens or fetches anything: a pop-up
//! is a plain markup annotation that paints nothing and is not printed.
//!
//! Dates are only those the job gives, so that a plot can be made again byte for byte.

use crate::pdf::{num, pdf_string, File};
use crate::plotter::Placed;
use std::fmt::Write as _;
use ticad_fab::framework::{Settings, Snapshot};
use ticad_model::annot::vars::{resolve_text, variable_value};
use ticad_model::annot::TextItem;
use ticad_model::variant::resolve_footprint;
use ticad_model::{Board, Footprint, LayerId, Nm, Rect};

/// Points per board millimetre.
const PT_PER_MM: f64 = 72.0 / 25.4;
/// Board shown around a component that its bookmark is followed to.
const VIEW_MARGIN: Nm = 5_000_000;
/// The annotation flags: not moved and not rewritten by the reader, and not printed.
const ANNOTATION_FLAGS: u32 = 128 | 512;

/// The options of the metadata and the pop-ups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfExtraOptions {
    /// None: the board's title, else the name of the plot.
    pub title: Option<String>,
    /// None: the project variable `AUTHOR`, else the board's company.
    pub author: Option<String>,
    /// None: the project variable `SUBJECT`.
    pub subject: Option<String>,
    /// None: the project variable `KEYWORDS`.
    pub keywords: Option<String>,
    /// None: ticad.
    pub creator: Option<String>,
    /// The modification date, as a PDF date. None: the creation date.
    pub modified: Option<String>,
    /// Whether each component gets a pop-up.
    pub popups: bool,
    /// Footprint fields a pop-up lists after reference, value and footprint, in this order.
    pub popup_fields: Vec<String>,
    /// The assembly variant whose values the pop-ups show. None: the board's active one.
    pub variant: Option<String>,
}

impl PdfExtraOptions {
    /// The options from the settings of an output definition: `title`, `author`, `subject`,
    /// `keywords`, `creator`, `modified`, `popups`, `popup_fields` and `variant`.
    pub fn from_settings(settings: &Settings) -> PdfExtraOptions {
        let text = |key: &str| settings.get_str(key).map(str::to_owned);
        PdfExtraOptions {
            title: text("title"),
            author: text("author"),
            subject: text("subject"),
            keywords: text("keywords"),
            creator: text("creator"),
            modified: text("modified"),
            popups: settings.get_bool("popups") == Some(true),
            popup_fields: settings.get_str_list("popup_fields").unwrap_or_default().into_iter().map(str::to_owned).collect(),
            variant: text("variant"),
        }
    }
}

/// One footprint in a document.
struct Component {
    reference: String,
    /// Title of the bookmark.
    label: String,
    /// Text of the pop-up, if there are pop-ups.
    contents: Option<String>,
    /// How well `page` shows it; less is better.
    rank: u8,
    page: usize,
    /// Where it lies on that page, board coordinates as plotted.
    area: Rect,
}

/// What one document holds besides its drawing, gathered as its pages are drawn.
#[derive(Default)]
pub(crate) struct Extras {
    /// The layer of each page and its name.
    pages: Vec<(LayerId, String)>,
    /// In the order of the board's footprints.
    components: Vec<Component>,
    /// Title, author, subject and keywords as the board gives them.
    board: [Option<String>; 4],
}

impl Extras {
    /// The next page draws `layer`.
    pub(crate) fn page(&mut self, layer: LayerId, name: &str) {
        self.pages.push((layer, name.to_owned()));
    }

    /// The footprints as they lie on the current page.
    pub(crate) fn components(&mut self, options: &PdfExtraOptions, snapshot: &Snapshot, placed: &[Placed]) {
        let board = &*snapshot.board;
        let Some(&(layer, _)) = self.pages.last() else { return };
        let page = self.pages.len() - 1;
        if page == 0 {
            self.board = of_board(snapshot);
        }
        let variant = match &options.variant {
            Some(name) => board.variants.iter().find(|v| v.name == *name),
            None => board.active_variant(),
        };
        for (index, place) in placed.iter().enumerate() {
            let Some(footprint) = board.footprints.get(place.footprint) else { continue };
            let rank = rank(layer, footprint.layer, place.shown);
            match self.components.get_mut(index) {
                Some(c) if rank < c.rank => (c.rank, c.page, c.area) = (rank, page, place.area),
                Some(_) => {}
                None => {
                    let overlay = variant.and_then(|v| v.overlay.get(&footprint.uuid));
                    let fields = resolve_footprint(footprint, overlay).fields;
                    // A field of any case of letters, its variables substituted.
                    let field = |name: &str| {
                        let text = fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
                        text.or_else(|| match name.to_ascii_lowercase().as_str() {
                            "description" => Some(footprint.description.as_str()),
                            "datasheet" => Some(footprint.datasheet.as_str()),
                            _ => None,
                        })
                        .map(|text| resolved(board, footprint, text))
                    };
                    let reference = footprint.reference.clone();
                    let value = field("Value").unwrap_or_else(|| resolved(board, footprint, &footprint.value));
                    let label = match (reference.is_empty(), value.is_empty()) {
                        (false, false) => format!("{reference} ({value})"),
                        (false, true) => reference.clone(),
                        (true, false) => value.clone(),
                        (true, true) => footprint.lib_id.clone(),
                    };
                    let contents = options.popups.then(|| {
                        // A carriage return ends a line of an annotation's text.
                        let mut out = format!("Reference: {reference}\rValue: {value}\rFootprint: {}", footprint.lib_id);
                        for name in &options.popup_fields {
                            if let Some(text) = field(name).filter(|t| !t.is_empty()) {
                                let _ = write!(out, "\r{}: {text}", written(footprint, name));
                            }
                        }
                        out
                    });
                    self.components.push(Component { reference, label, contents, rank, page, area: place.area });
                }
            }
        }
    }

    /// The document information dictionary.
    pub(crate) fn info(&self, options: &PdfExtraOptions, created: Option<&str>) -> String {
        let mut info = String::from("<< /Producer (ticad)");
        let [title, author, subject, keywords] = &self.board;
        let creator = options.creator.as_deref().or(Some("ticad"));
        for (key, value) in [
            ("Title", options.title.as_deref().or(title.as_deref())),
            ("Author", options.author.as_deref().or(author.as_deref())),
            ("Subject", options.subject.as_deref().or(subject.as_deref())),
            ("Keywords", options.keywords.as_deref().or(keywords.as_deref())),
            ("Creator", creator),
            ("CreationDate", created),
            ("ModDate", options.modified.as_deref().or(created)),
        ] {
            if let Some(value) = value {
                let _ = write!(info, " /{key} {}", pdf_string(value));
            }
        }
        info.push_str(" >>");
        info
    }

    /// Add the bookmarks of the pages, whose objects are `objects` and whose parts of the board
    /// are `windows`; the object number of the outline.
    pub(crate) fn outline(&self, file: &mut File, objects: &[usize], windows: &[Rect]) -> Option<usize> {
        if objects.is_empty() {
            return None;
        }
        let pages: Vec<(String, String)> =
            objects.iter().enumerate().map(|(i, &o)| (format!("Page {}", i + 1), format!("[{o} 0 R /Fit]"))).collect();
        let layers: Vec<(String, String)> =
            self.pages.iter().zip(objects).map(|((_, name), &o)| (name.clone(), format!("[{o} 0 R /Fit]"))).collect();
        let mut order: Vec<&Component> = self.components.iter().collect();
        order.sort_by_cached_key(|c| natural(&c.reference));
        let components: Vec<(String, String)> = order
            .into_iter()
            .map(|c| {
                let view = page_rect(windows[c.page], c.area.inflate(VIEW_MARGIN));
                (c.label.clone(), format!("[{} 0 R /FitR {view}]", objects[c.page]))
            })
            .collect();
        // Title, entries, and whether the group is shown unfolded.
        let groups: Vec<_> = [("Pages", pages, true), ("Layers", layers, true), ("Components", components, false)]
            .into_iter()
            .filter(|(_, entries, _)| !entries.is_empty())
            .collect();

        let root = file.reserve();
        let numbers: Vec<usize> = groups.iter().map(|_| file.reserve()).collect();
        let mut visible = groups.len();
        for (i, (title, entries, open)) in groups.iter().enumerate() {
            let items: Vec<usize> = entries.iter().map(|_| file.reserve()).collect();
            for (j, (title, dest)) in entries.iter().enumerate() {
                let body = format!("<< /Title {} /Parent {} 0 R{} /Dest {dest} >>", pdf_string(title), numbers[i], siblings(&items, j));
                file.set(items[j], body);
            }
            if *open {
                visible += entries.len();
            }
            // A negative count folds the group.
            let count = if *open { entries.len() as isize } else { -(entries.len() as isize) };
            let body = format!(
                "<< /Title {} /Parent {root} 0 R{} /First {} 0 R /Last {} 0 R /Count {count} >>",
                pdf_string(title),
                siblings(&numbers, i),
                items[0],
                items[items.len() - 1],
            );
            file.set(numbers[i], body);
        }
        let (first, last) = (numbers[0], numbers[numbers.len() - 1]);
        file.set(root, format!("<< /Type /Outlines /First {first} 0 R /Last {last} 0 R /Count {visible} >>"));
        Some(root)
    }

    /// Add the pop-ups; the annotations of each page.
    pub(crate) fn popups(&self, file: &mut File, objects: &[usize], windows: &[Rect]) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); objects.len()];
        // Larger ones first: a reader picks the topmost, so a part inside another stays reachable.
        let mut order: Vec<&Component> = self.components.iter().filter(|c| c.contents.is_some()).collect();
        order.sort_by_key(|c| std::cmp::Reverse(i128::from(c.area.width()) * i128::from(c.area.height())));
        if order.is_empty() {
            return out;
        }
        // An appearance that paints nothing, so that no reader makes up its own.
        let blank = file.add_stream_with("/Type /XObject /Subtype /Form /BBox [0 0 1 1] ", b"");
        for c in order {
            let rect = page_rect(windows[c.page], c.area);
            let body = format!(
                "<< /Type /Annot /Subtype /Square /Rect [{rect}] /P {} 0 R /T {} /Contents {} /Border [0 0 0] /F {ANNOTATION_FLAGS} /AP << /N {blank} 0 R >> >>",
                objects[c.page],
                pdf_string(&c.reference),
                pdf_string(c.contents.as_deref().unwrap_or_default()),
            );
            out[c.page].push(file.add(body));
        }
        out
    }
}

/// Title, author, subject and keywords of the board.
fn of_board(snapshot: &Snapshot) -> [Option<String>; 4] {
    let var = |name: &str| variable_value(&snapshot.board, name, &|_| None).filter(|v| !v.is_empty());
    [
        var("TITLE").or_else(|| Some(snapshot.name.clone())),
        var("AUTHOR").or_else(|| var("COMPANY")),
        var("SUBJECT"),
        var("KEYWORDS"),
    ]
}

/// `text` of a field of `footprint` with its variables substituted.
fn resolved(board: &Board, footprint: &Footprint, text: &str) -> String {
    if !text.contains("${") {
        return text.to_owned();
    }
    let item = TextItem { text: text.to_owned(), layer: footprint.layer, ..TextItem::default() };
    resolve_text(board, &item, Some(footprint))
}

/// The field `name` as the footprint writes it, else as asked for.
fn written<'a>(footprint: &'a Footprint, name: &'a str) -> &'a str {
    footprint.fields.iter().find(|f| f.name.eq_ignore_ascii_case(name)).map_or(name, |f| f.name.as_str())
}

/// How well a page of `layer` shows a footprint on `side`, which it draws or not; less is better.
fn rank(layer: LayerId, side: LayerId, shown: bool) -> u8 {
    let own = if side == LayerId::B_CU {
        [LayerId::B_FAB, LayerId::B_SILKS, LayerId::B_CU, LayerId::B_CRTYD, LayerId::B_MASK, LayerId::B_PASTE]
    } else {
        [LayerId::F_FAB, LayerId::F_SILKS, LayerId::F_CU, LayerId::F_CRTYD, LayerId::F_MASK, LayerId::F_PASTE]
    };
    match (shown, own.iter().position(|&l| l == layer)) {
        (true, Some(at)) => at.min(3) as u8,
        (true, None) => 4,
        (false, Some(_)) => 5,
        (false, None) => 6,
    }
}

/// `area` of the board as `left bottom right top` in points on the page showing `window`.
fn page_rect(window: Rect, area: Rect) -> String {
    let pt = |v: Nm| v as f64 / 1e6 * PT_PER_MM;
    let height = pt(window.height());
    [
        pt(area.min.x - window.min.x),
        height - pt(area.max.y - window.min.y),
        pt(area.max.x - window.min.x),
        height - pt(area.min.y - window.min.y),
    ]
    .map(num)
    .join(" ")
}

/// The links of entry `i` among the objects `siblings`.
fn siblings(siblings: &[usize], i: usize) -> String {
    let mut out = String::new();
    if i > 0 {
        let _ = write!(out, " /Prev {} 0 R", siblings[i - 1]);
    }
    if let Some(next) = siblings.get(i + 1) {
        let _ = write!(out, " /Next {next} 0 R");
    }
    out
}

/// A key that orders R2 before R10: the text before each number, and the number by its length
/// and digits.
fn natural(s: &str) -> Vec<(String, usize, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let text = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let (text, tail) = rest.split_at(text);
        let digits = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
        let (digits, tail) = tail.split_at(digits);
        let number = digits.trim_start_matches('0');
        out.push((text.to_owned(), number.len(), number.to_owned()));
        rest = tail;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_sort_by_their_numbers() {
        let mut got = ["R10", "R2", "C1", "R1", "U3B", "U3A", "R", "R02"];
        got.sort_by_cached_key(|s| natural(s));
        assert_eq!(got, ["C1", "R", "R1", "R2", "R02", "R10", "U3A", "U3B"]);
    }

    #[test]
    fn the_assembly_page_of_the_side_shows_a_part_best() {
        let front = |layer, shown| rank(layer, LayerId::F_CU, shown);
        assert!(front(LayerId::F_FAB, true) < front(LayerId::F_SILKS, true));
        assert!(front(LayerId::F_SILKS, true) < front(LayerId::F_CU, true));
        assert!(front(LayerId::F_CU, true) < front(LayerId::B_CU, true));
        assert!(front(LayerId::B_CU, true) < front(LayerId::F_FAB, false));
        assert!(front(LayerId::F_FAB, false) < front(LayerId::B_FAB, false));
        assert_eq!(rank(LayerId::B_FAB, LayerId::B_CU, true), 0);
    }
}
