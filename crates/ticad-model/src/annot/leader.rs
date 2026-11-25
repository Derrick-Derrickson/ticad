//! Leaders: an arrow that points to a board object, and a callout text at its other end.
//!
//! The arrow tip is an [`Anchor`], resolved on every layout, so the arrow follows its object
//! when the object moves. The callout is an ordinary [`TextItem`]: it may contain text
//! variables, it may have a frame (a text box), and it is laid out with the common text layout
//! ([`TextItem::layout`] after [`vars::resolved_text`]). The arrow runs from the callout's anchor
//! point (`TextItem::at`) to the tip. When the target does not resolve, the arrow is drawn to the
//! last known tip and the layout reports `anchored: false`.
//!
//! KiCad node: `(dimension (type leader) (layer ..) (uuid ..) (pts (xy tip) (xy elbow))
//! (format (override_value "callout")) (style (text_frame N)) (gr_text "callout" ..))`, where
//! `tip` is the last known tip; the callout's anchor point is the `gr_text` position. The
//! full callout (frame, size, alignment, font) and the tip anchor are kept in the extension
//! property `ticad:leader.<uuid>`, a map with `callout` (the callout's `gr_text` node) and
//! `anchor` (the target, see [`write`] and [`read`]).

use std::collections::BTreeMap;

use crate::annot::anchor::Anchor;
use crate::annot::dimension::arrowhead;
use crate::annot::text::{TextItem, TextLayout};
use crate::annot::vars;
use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::units::{mm_f64, Point};
use ticad_sexpr::Sexpr;

/// A leader: the anchor of its arrow tip, the callout text, and the last known tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Leader {
    pub uuid: String,
    /// The board object the arrow points to. `None` until the leader is attached to geometry.
    pub target: Option<Anchor>,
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

/// Extension-property key prefix of the leaders (`ticad:leader.<uuid>`).
const KEY: &str = "leader.";

fn key(uuid: &str) -> String {
    format!("{KEY}{uuid}")
}

impl Leader {
    /// A leader to `target` with `callout`, its last known tip set from the board now.
    pub fn new(uuid: &str, target: Anchor, callout: TextItem, b: &Board) -> Leader {
        let mut l = Leader { uuid: uuid.to_owned(), target: Some(target), callout, last: Point::ZERO };
        l.refresh(b);
        l
    }

    /// Stores the resolved tip as the last known one. An unresolved target keeps the old tip.
    pub fn refresh(&mut self, b: &Board) {
        if let Some(p) = self.tip(b) {
            self.last = p;
        }
    }

    /// The tip at the target's current position, or None if the target does not resolve.
    fn tip(&self, b: &Board) -> Option<Point> {
        self.target.as_ref()?.resolve(b)
    }

    /// The callout text with its variables substituted.
    pub fn callout_text(&self, b: &Board) -> String {
        vars::resolve_text(b, &self.callout, None)
    }

    /// The arrow and the callout at the target's current position.
    pub fn layout(&self, b: &Board) -> LeaderLayout {
        let (anchored, tip) = match self.tip(b) {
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
            lines.extend(arrowhead(tip, (dx / len, dy / len), crate::annot::DimStyle::default().arrow_size as f64));
        }
        let resolved = vars::resolved_text(b, None, &self.callout);
        LeaderLayout { lines, text: resolved.layout(Point::ZERO, 0.0), anchored }
    }

    /// The KiCad leader node, in the format KiCad itself writes: `pts` holds the last known tip
    /// and the callout's anchor point, `format` the override value, `style` the frame kind
    /// (`text_frame` 1 for a framed callout) and `gr_text` the callout. KiCad's dimension parser
    /// rejects any other child. The full callout (frame size, alignment, font) is in the extension
    /// property, as a text box cannot be a child of a dimension.
    pub fn to_node(&self) -> Sexpr {
        let mut plain = self.callout.clone();
        plain.frame = None;
        plain.uuid = self.uuid.clone();
        let frame = if self.callout.frame.is_some() { "1" } else { "0" };
        Sexpr::list(vec![
            Sexpr::atom("dimension"),
            node("type", vec![Sexpr::atom("leader")]),
            node("layer", vec![Sexpr::string(self.callout.layer.name())]),
            node("uuid", vec![Sexpr::string(self.uuid.clone())]),
            node("pts", vec![xy(self.last), xy(self.callout.at)]),
            node(
                "format",
                vec![
                    node("prefix", vec![Sexpr::string("")]),
                    node("suffix", vec![Sexpr::string("")]),
                    node("units", vec![Sexpr::atom("0")]),
                    node("units_format", vec![Sexpr::atom("0")]),
                    node("precision", vec![Sexpr::atom("4")]),
                    node("override_value", vec![Sexpr::string(self.callout.text.clone())]),
                ],
            ),
            node(
                "style",
                vec![
                    node("thickness", vec![Sexpr::atom("0.1")]),
                    node("arrow_length", vec![Sexpr::atom("1.27")]),
                    node("text_position_mode", vec![Sexpr::atom("0")]),
                    node("text_frame", vec![Sexpr::atom(frame)]),
                    node("extension_offset", vec![Sexpr::atom("0.5")]),
                ],
            ),
            plain.to_node(),
        ])
    }

    /// Reads a leader node written by KiCad or by [`Leader::to_node`]. None for any other
    /// dimension kind. The callout is the `gr_text` child (its position is the callout's anchor
    /// point; the second `pts` point is only the elbow), with `format`'s `override_value` as the
    /// text when there is no `gr_text`, and `style`'s `text_frame` giving the frame. The target
    /// and the full callout are restored by [`read`] from the extension property.
    pub fn from_node(e: &Sexpr) -> Option<Leader> {
        if !e.is("dimension") || e.child("type")?.arg(0)?.as_str()? != "leader" {
            return None;
        }
        let mut last = Point::ZERO;
        let mut elbow = Point::ZERO;
        if let Some(pts) = e.child("pts") {
            let xys: Vec<Point> = pts.children("xy").filter_map(point_of).collect();
            if let Some(p) = xys.first() {
                last = *p;
            }
            if let Some(p) = xys.get(1) {
                elbow = *p;
            }
        }
        let uuid = e.child_str("uuid").unwrap_or("").to_owned();
        let layer = e
            .child("layer")
            .and_then(|l| l.arg(0))
            .and_then(Sexpr::as_str)
            .and_then(crate::layer::LayerId::from_name)
            .unwrap_or(crate::layer::LayerId::DWGS_USER);
        let over = e.child("format").and_then(|f| f.child_str("override_value")).map(str::to_owned);
        let mut callout = match e.child("gr_text").and_then(TextItem::from_node) {
            Some(t) => t,
            None => TextItem { text: over.unwrap_or_default(), at: elbow, layer, ..Default::default() },
        };
        if callout.uuid.is_empty() {
            callout.uuid = uuid.clone();
        }
        let framed = e.child("style").and_then(|s| s.child_str("text_frame")).and_then(|f| f.parse::<i32>().ok()).unwrap_or(0) > 0;
        if framed && callout.frame.is_none() {
            // A rough box around the text: the exact size is in the extension property.
            let (h, w) = callout.size;
            let n = callout.text.chars().count() as i64;
            callout.frame = Some((n * w * 3 / 5 + w, h * 3 / 2));
        }
        Some(Leader { uuid, target: None, callout, last })
    }
}

/// Stores the resolved tip of every leader as its last known one. Targets that do not resolve
/// keep the value they had.
pub fn refresh_all(b: &mut Board) {
    let tips: Vec<Option<Point>> = b.leaders.iter().map(|l| l.tip(b)).collect();
    for (l, p) in b.leaders.iter_mut().zip(tips) {
        if let Some(p) = p {
            l.last = p;
        }
    }
}

/// Writes the callout and the target of every leader into the `kicad_pcb` node `root` as
/// `leader.<uuid>` extension properties, and removes those of leaders that are gone.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut wanted = Vec::new();
    for l in b.leaders.iter() {
        let mut m = BTreeMap::new();
        m.insert("callout".to_owned(), Value::Str(ticad_sexpr::to_compact(&l.callout.to_node())));
        if let Some(a) = &l.target {
            m.insert("anchor".to_owned(), Value::Str(a.encode()));
        }
        let k = key(&l.uuid);
        ext::set_value(root, &k, &Value::Map(m))?;
        wanted.push(k);
    }
    for k in ext::keys(root) {
        if k.starts_with(KEY) && !wanted.contains(&k) {
            ext::remove(root, &k);
        }
    }
    Ok(())
}

/// Reads the callouts and targets of the leaders of `b` from the extension properties of `root`,
/// then refreshes the last known tips. A leader with no property keeps the callout read from its
/// node (text and anchor point only) and has no target.
pub fn read(b: &mut Board, root: &Sexpr) {
    for l in b.leaders.iter_mut() {
        let Some(Value::Map(m)) = ext::get_value(root, &key(&l.uuid)) else { continue };
        if let Some(Value::Str(s)) = m.get("callout") {
            if let Some(t) = ticad_sexpr::parse(s).ok().and_then(|n| TextItem::from_node(&n)) {
                l.callout = t;
            }
        }
        if let Some(Value::Str(s)) = m.get("anchor") {
            l.target = Anchor::decode(s);
        }
    }
    refresh_all(b);
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn xy(p: Point) -> Sexpr {
    node("xy", vec![Sexpr::atom(crate::units::fmt_mm(p.x)), Sexpr::atom(crate::units::fmt_mm(p.y))])
}

fn point_of(e: &Sexpr) -> Option<Point> {
    let (x, y) = (e.arg(0)?.as_f64()?, e.arg(1)?.as_f64()?);
    Some(Point::new(mm_f64(x), mm_f64(y)))
}
