//! Leaders: an arrow that points to a board object, and a callout text at its other end.
//!
//! The arrow tip is an [`Anchor`], resolved on every layout, so the arrow follows its object
//! when the object moves. The callout is an ordinary [`TextItem`]: it may contain text
//! variables, it may have a frame (a text box), and it is laid out with the common text layout
//! ([`TextItem::layout`] after [`vars::resolved_text`]). The arrow runs from the callout's anchor
//! point (`TextItem::at`) to the tip. When the target does not resolve, the arrow is drawn to the
//! last known tip and the layout reports `anchored: false`.

use crate::annot::anchor::Anchor;
use crate::annot::dimension::arrowhead;
use crate::annot::text::{TextItem, TextLayout};
use crate::annot::vars;
use crate::board::Board;
use crate::units::Point;

/// A leader: the anchor of its arrow tip, the callout text, and the last known tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Leader {
    pub uuid: String,
    /// The board object the arrow points to.
    pub target: Anchor,
    /// The callout text and its anchor point (where the arrow starts).
    pub callout: TextItem,
    /// Last resolved tip, drawn when the target does not resolve.
    pub last: Point,
}

/// The drawn form of a leader: the arrow lines (shaft and arrowhead) and the laid-out callout.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LeaderLayout {
    pub lines: Vec<(Point, Point)>,
    pub text: TextLayout,
    /// False when the target does not resolve; the arrow is then drawn to the last known tip.
    pub anchored: bool,
}

impl Leader {
    /// A leader to `target` with `callout`, its last known tip set from the board now.
    pub fn new(uuid: &str, target: Anchor, callout: TextItem, b: &Board) -> Leader {
        let mut l = Leader { uuid: uuid.to_owned(), target, callout, last: Point::ZERO };
        l.refresh(b);
        l
    }

    /// Stores the resolved tip as the last known one. An unresolved target keeps the old tip.
    pub fn refresh(&mut self, b: &Board) {
        if let Some(p) = self.target.resolve(b) {
            self.last = p;
        }
    }

    /// The callout text with its variables substituted.
    pub fn callout_text(&self, b: &Board) -> String {
        vars::resolve_text(b, &self.callout, None)
    }

    /// The arrow and the callout at the target's current position.
    pub fn layout(&self, b: &Board) -> LeaderLayout {
        let (anchored, tip) = match self.target.resolve(b) {
            Some(p) => (true, p),
            None => (false, self.last),
        };
        let start = self.callout.at;
        let mut lines = Vec::new();
        if start != tip {
            lines.push((start, tip));
            // The arrowhead at the tip; its direction is from the tip back along the shaft.
            let (dx, dy) = ((start.x - tip.x) as f64, (start.y - tip.y) as f64);
            let len = dx.hypot(dy);
            lines.extend(arrowhead(tip, (dx / len, dy / len)));
        }
        let resolved = vars::resolved_text(b, None, &self.callout);
        LeaderLayout { lines, text: resolved.layout(Point::ZERO, 0.0), anchored }
    }
}
