//! Text and text box annotation: one layout function for the renderer and the checks, the style
//! options (bold, italic, mirrored, knockout, keep-upright), and the board file node.

use crate::item::ItemKind;
use crate::layer::LayerId;
use crate::reflect::{Property, Reflect, Unit, Value, ValueError, ValueType};
use crate::text::stroke_styled;
use crate::units::{fmt_mm, Nm, Point, Rect, NM_PER_MM};
use ticad_sexpr::Sexpr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

impl HAlign {
    pub fn name(self) -> &'static str {
        match self {
            HAlign::Left => "left",
            HAlign::Center => "center",
            HAlign::Right => "right",
        }
    }
    pub fn from_name(s: &str) -> Option<HAlign> {
        Some(match s {
            "left" => HAlign::Left,
            "center" => HAlign::Center,
            "right" => HAlign::Right,
            _ => return None,
        })
    }
}

impl VAlign {
    pub fn name(self) -> &'static str {
        match self {
            VAlign::Top => "top",
            VAlign::Center => "center",
            VAlign::Bottom => "bottom",
        }
    }
    pub fn from_name(s: &str) -> Option<VAlign> {
        Some(match s {
            "top" => VAlign::Top,
            "center" => VAlign::Center,
            "bottom" => VAlign::Bottom,
            _ => return None,
        })
    }
}

/// The five style options. Keep-upright is a flag, never a stored angle change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub mirrored: bool,
    pub knockout: bool,
    pub keep_upright: bool,
}

/// The outline a board file's `render_cache` gives an outline-font text (KiCad writes one for every
/// such text). `polygons` are relative to the text's anchor, at the text angle `angle` they were
/// written with; `key` is the text's shape when they were read (see [`TextItem::shape_key`]), so an
/// edited text drops them and is drawn with the stroke font again.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineCache {
    pub angle: f64,
    pub key: String,
    pub polygons: Vec<Vec<Point>>,
}

/// A text (`frame: None`) or a text box (`frame: Some((width, height))`) on any layer. For a
/// text, `at` is the anchor and `h`/`v` justify the text about it. For a box, `at` is the box's
/// unrotated top-left corner (KiCad's `start`) and the text is justified inside the box. `angle`
/// is the real rotation about `at`; keep-upright never changes it.
#[derive(Clone, Debug, PartialEq)]
pub struct TextItem {
    pub uuid: String,
    pub text: String,
    pub at: Point,
    /// Degrees, relative to the parent (0 on the board).
    pub angle: f64,
    pub layer: LayerId,
    /// (height, width), as KiCad writes it.
    pub size: (Nm, Nm),
    pub thickness: Nm,
    pub h: HAlign,
    pub v: VAlign,
    pub style: TextStyle,
    pub frame: Option<(Nm, Nm)>,
    /// Family name of an outline font (system or listed file); None draws the stroke font. The
    /// name is the only font data a board holds (see `crate::font`).
    pub font: Option<String>,
    /// The file's outline of an outline-font text (`render_cache`); None when the file has none.
    pub outline: Option<OutlineCache>,
}

impl Default for TextItem {
    fn default() -> Self {
        TextItem {
            uuid: String::new(),
            text: String::new(),
            at: Point::ZERO,
            angle: 0.0,
            layer: LayerId::F_SILKS,
            size: (1_000_000, 1_000_000),
            thickness: 150_000,
            h: HAlign::Center,
            v: VAlign::Center,
            style: TextStyle::default(),
            frame: None,
            font: None,
            outline: None,
        }
    }
}

/// Laid-out text in board coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    /// Pen-down polylines (stroke font); one inner Vec per stroke.
    pub strokes: Vec<Vec<Point>>,
    /// Bounding box corners including the pen, rotated.
    pub bbox: [Point; 4],
    /// The four edges of a text box's frame (empty for plain text).
    pub frame: Vec<(Point, Point)>,
    /// Pen width after the bold option.
    pub pen: Nm,
    /// The text is knocked out of its background: the renderer draws `ticad_geom::text::knockout`
    /// (the background minus these strokes) instead of the strokes.
    pub knockout: bool,
    /// The text's outline from the file's render cache, in board coordinates, when the text has
    /// one that still matches its shape (empty otherwise). The silk checks use these polygons,
    /// and `bbox` is their bounding box.
    pub outline: Vec<Vec<Point>>,
}

impl TextItem {
    /// The fields that change the glyphs (keep-upright is left out: it turns the text, see layout).
    pub fn shape_key(&self) -> String {
        let style = TextStyle { keep_upright: false, ..self.style };
        format!("{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", self.text, self.size, self.thickness, self.font, style, self.h, self.v)
    }

    /// Where the text is drawn from: the anchor the stroke layout is justified about, and the
    /// direction of reading in degrees (keep-upright applied). See [`TextItem::layout`].
    pub fn placement(&self, parent_pos: Point, parent_angle: f64) -> (Point, f64) {
        let angle = self.angle + parent_angle;
        let flip = self.style.keep_upright && {
            let a = angle.rem_euclid(360.0);
            a > 90.0 && a <= 270.0
        };
        // Anchor in the frame's unrotated coordinates (box: x in [x0, x1], y in [0, h]).
        let local = match self.frame {
            None => Point::ZERO,
            Some((w, h)) => {
                let (x0, x1) = if self.style.mirrored { (-w, 0) } else { (0, w) };
                let ox = match self.h {
                    HAlign::Left => x0,
                    HAlign::Center => (x0 + x1) / 2,
                    HAlign::Right => x1,
                };
                let oy = match self.v {
                    VAlign::Top => 0,
                    VAlign::Center => h / 2,
                    VAlign::Bottom => h,
                };
                // Turning the text 180 degrees about the frame centre maps the anchor p to 2c - p.
                if flip { Point::new(x0 + x1 - ox, h - oy) } else { Point::new(ox, oy) }
            }
        };
        let anchor = local.rotated(angle) + self.at.rotated(parent_angle) + parent_pos;
        (anchor, if flip { angle + 180.0 } else { angle })
    }

    /// The one layout function: the renderer, the checks and the outputs all draw these strokes.
    /// `parent_pos` and `parent_angle` place the item in its parent; on the board both are zero.
    /// The frame of a text box always uses the real rotation (own angle plus the parent's).
    /// Keep-upright changes only the text's direction: when the real angle lies in (90, 270] the
    /// text is turned 180 degrees about the centre of its frame (the anchor of a plain text), and
    /// nothing stored changes.
    pub fn layout(&self, parent_pos: Point, parent_angle: f64) -> TextLayout {
        let angle = self.angle + parent_angle;
        let (anchor, text_angle) = self.placement(parent_pos, parent_angle);
        let mirror = self.style.mirrored;
        let origin = self.at.rotated(parent_angle) + parent_pos;
        let m = self.size.0.min(self.size.1).max(0);
        let w = self.size.1.max(0);
        let raw_pen = if self.thickness > 0 {
            self.thickness
        } else if self.style.bold {
            w / 5
        } else {
            w / 8
        };
        let pen = raw_pen.min(m / 4);
        let just = format!("{} {}", self.h.name(), self.v.name());

        let frame = match self.frame {
            None => Vec::new(),
            Some((w, h)) => {
                let (x0, x1) = if mirror { (-w, 0) } else { (0, w) };
                let corner = |x: Nm, y: Nm| Point::new(x, y).rotated(angle) + origin;
                let c = [corner(x0, 0), corner(x1, 0), corner(x1, h), corner(x0, h)];
                (0..4).map(|i| (c[i], c[(i + 1) % 4])).collect()
            }
        };
        let (strokes, mut bbox) = stroke_styled(anchor, &self.text, self.size, pen, text_angle, mirror, &just, self.style.italic);
        // A cached outline is placed the same way as the text: it was written relative to the
        // anchor, so only a change of angle (keep-upright included) turns it.
        let outline = match &self.outline {
            Some(c) if self.frame.is_none() && c.key == self.shape_key() => {
                let turn = text_angle - c.angle;
                c.polygons
                    .iter()
                    .map(|poly| poly.iter().map(|p| (if turn == 0.0 { *p } else { p.rotated(turn) }) + origin).collect::<Vec<Point>>())
                    .collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        if !outline.is_empty() {
            let mut r = Rect::EMPTY;
            for p in outline.iter().flatten() {
                r.add_point(*p);
            }
            bbox = [Point::new(r.min.x, r.min.y), Point::new(r.max.x, r.min.y), Point::new(r.max.x, r.max.y), Point::new(r.min.x, r.max.y)];
        }
        TextLayout { strokes, bbox, frame, pen, knockout: self.style.knockout, outline }
    }

    /// The board file node, in KiCad's syntax: `(gr_text "..." (at x y [angle]) (layer "F.SilkS"
    /// [knockout]) (effects (font (size h w) (thickness t) [bold] [italic]) (justify ... [mirror]))
    /// (uuid ..))`, or `gr_text_box` with `(start ..) (end ..) [(angle ..)]` for a text box.
    /// Keep-upright is not a board property; see [`TextItem::to_fp_node`].
    pub fn to_node(&self) -> Sexpr {
        self.node(None)
    }

    /// The footprint form, `(fp_text user "..." ...)` or `(fp_text_box user ...)`. KiCad keeps
    /// footprint text upright unless it carries `(unlocked yes)`, so an item with keep-upright off
    /// writes that flag.
    pub fn to_fp_node(&self) -> Sexpr {
        self.node(Some(!self.style.keep_upright))
    }

    fn node(&self, footprint: Option<bool>) -> Sexpr {
        let boxed = self.frame.is_some();
        let head = match (footprint.is_some(), boxed) {
            (false, false) => "gr_text",
            (false, true) => "gr_text_box",
            (true, false) => "fp_text",
            (true, true) => "fp_text_box",
        };
        let mut font = Vec::new();
        if let Some(face) = &self.font {
            font.push(node("face", vec![Sexpr::string(face.clone())]));
        }
        font.extend([node("size", vec![num(self.size.0), num(self.size.1)]), node("thickness", vec![num(self.thickness)])]);
        if self.style.bold {
            font.push(Sexpr::atom("bold"));
        }
        if self.style.italic {
            font.push(Sexpr::atom("italic"));
        }
        // KiCad's justify takes only left, right, top, bottom and mirror: centre is the default
        // and is written as nothing (KiCad rejects `(justify center)`).
        let mut justify = Vec::new();
        if self.h != HAlign::Center {
            justify.push(Sexpr::atom(self.h.name()));
        }
        if self.v != VAlign::Center {
            justify.push(Sexpr::atom(self.v.name()));
        }
        if self.style.mirrored {
            justify.push(Sexpr::atom("mirror"));
        }
        let mut effects_nodes = vec![node("font", font)];
        if !justify.is_empty() {
            effects_nodes.push(node("justify", justify));
        }
        let effects = node("effects", effects_nodes);
        let mut layer = vec![Sexpr::string(self.layer.name())];
        if self.style.knockout {
            layer.push(Sexpr::atom("knockout"));
        }
        let mut v = vec![Sexpr::atom(head)];
        if footprint.is_some() {
            v.push(Sexpr::atom("user"));
        }
        v.push(Sexpr::string(self.text.clone()));
        match self.frame {
            None => v.push(node("at", vec![num(self.at.x), num(self.at.y), Sexpr::atom(fmt_f(self.angle))])),
            Some((w, h)) => {
                v.push(node("start", vec![num(self.at.x), num(self.at.y)]));
                v.push(node("end", vec![num(self.at.x + w), num(self.at.y + h)]));
                if self.angle != 0.0 {
                    v.push(node("angle", vec![Sexpr::atom(fmt_f(self.angle))]));
                }
            }
        }
        // KiCad writes a footprint text as at, unlocked, layer, uuid, effects (a board text keeps
        // its own order: layer, effects, uuid).
        if footprint == Some(true) {
            v.push(node("unlocked", vec![Sexpr::atom("yes")]));
        }
        v.push(node("layer", layer));
        if footprint.is_some() {
            v.push(node("uuid", vec![Sexpr::string(self.uuid.clone())]));
            v.push(effects);
        } else {
            v.push(effects);
            v.push(node("uuid", vec![Sexpr::string(self.uuid.clone())]));
        }
        Sexpr::list(v)
    }

    /// Reads a board text node (`gr_text`, `gr_text_box`) written by [`TextItem::to_node`] or by
    /// KiCad. A footprint text node (`fp_text user`, `fp_text_box user`, `property`) is read by
    /// [`TextItem::from_fp_node`]. None for any other node or a missing text, `at` or `start`.
    /// An unknown layer name reads as the user drawings layer, as the file reader always did.
    pub fn from_node(e: &Sexpr) -> Option<TextItem> {
        let head = e.head()?;
        match head {
            "gr_text" | "gr_text_box" => read_item(e, e.arg(0)?.as_str()?.to_owned()),
            _ => None,
        }
    }

    /// Reads a footprint text node (`fp_text`, `fp_text_box`, `property`) in footprint-local
    /// coordinates. The keep-upright default
    /// follows KiCad: footprint text is kept upright unless `(unlocked yes)`. The caller moves
    /// the item to board coordinates (`at` and `angle` add the footprint's pose). KiCad writes a
    /// footprint text's `render_cache` points in absolute board coordinates, so they are kept
    /// as read; the caller calls [`TextItem::anchor_outline`] once `at` is in board coordinates.
    pub fn from_fp_node(e: &Sexpr) -> Option<TextItem> {
        let head = e.head()?;
        // The text is the second argument for every kind: user, reference, value, or a field name.
        let text = match head {
            "fp_text" | "fp_text_box" | "property" => e.arg(1)?.as_str()?.to_owned(),
            _ => return None,
        };
        let mut item = read_item(e, text)?;
        // Undo the anchor subtraction of `read_item`: `at` is footprint-local here, the points are not.
        if let Some(c) = &mut item.outline {
            c.polygons.iter_mut().flatten().for_each(|p| *p = *p + item.at);
        }
        item.style.keep_upright = e.child_str("unlocked") != Some("yes");
        Some(item)
    }

    /// Makes the outline's points (absolute board coordinates, see [`TextItem::from_fp_node`])
    /// relative to the anchor `at`, which must already be in board coordinates.
    pub fn anchor_outline(&mut self) {
        let at = self.at;
        if let Some(c) = &mut self.outline {
            c.polygons.iter_mut().flatten().for_each(|p| *p = *p - at);
        }
    }
}

/// The shared part of the readers: geometry, effects and the layer, from any text-like node.
fn read_item(e: &Sexpr, text: String) -> Option<TextItem> {
    let mut item = read_geometry(e, text)?;
    item.outline = read_outline(e, &item);
    Some(item)
}

/// The `render_cache` child: `(render_cache "text" angle (polygon (pts (xy x y) ...)) ...)`, with
/// the points made relative to the text's anchor. None for a text without one or with no polygon.
fn read_outline(e: &Sexpr, item: &TextItem) -> Option<OutlineCache> {
    let rc = e.child("render_cache")?;
    let angle = rc.arg(1).and_then(|a| a.as_f64()).unwrap_or(0.0);
    let polygons: Vec<Vec<Point>> = rc
        .children("polygon")
        .filter_map(|poly| {
            let pts: Vec<Point> = poly.child("pts")?.children("xy").map(|xy| Point::new(mm_at(xy.arg(0)), mm_at(xy.arg(1))) - item.at).collect();
            (pts.len() >= 3).then_some(pts)
        })
        .collect();
    (!polygons.is_empty()).then(|| OutlineCache { angle, key: item.shape_key(), polygons })
}

fn read_geometry(e: &Sexpr, text: String) -> Option<TextItem> {
    let (at, angle, frame) = if let Some(start) = e.child("start") {
        let end = e.child("end")?;
        let s = Point::new(mm_at(start.arg(0)), mm_at(start.arg(1)));
        let en = Point::new(mm_at(end.arg(0)), mm_at(end.arg(1)));
        let angle = e.child("angle").and_then(|a| a.arg(0)).and_then(|a| a.as_f64()).unwrap_or(0.0);
        (s, angle, Some((en.x - s.x, en.y - s.y)))
    } else {
        let at = e.child("at")?;
        let p = Point::new(mm_at(at.arg(0)), mm_at(at.arg(1)));
        (p, at.arg(2).and_then(|a| a.as_f64()).unwrap_or(0.0), None)
    };
    let layer_node = e.child("layer")?;
    let layer = layer_node.arg(0).and_then(|a| a.as_str()).and_then(LayerId::from_name).unwrap_or(LayerId::DWGS_USER);
    let effects = e.child("effects");
    let font = effects.and_then(|f| f.child("font"));
    let justify = effects.and_then(|f| f.child("justify"));
    let words: Vec<&str> = justify.map(|j| j.args().iter().filter_map(|a| a.as_str()).collect()).unwrap_or_default();
    // Flags are bare (`bold`) in KiCad 7 and later and `(bold yes)` before that.
    let flag = |n: Option<&Sexpr>, name: &str| n.is_some_and(|n| n.has_flag(name) || n.child_str(name) == Some("yes"));
    let size = font.and_then(|f| f.child("size")).map_or((1_000_000, 1_000_000), |s| (mm_at(s.arg(0)), mm_at(s.arg(1))));
    Some(TextItem {
        uuid: e.child_str("uuid").unwrap_or("").to_owned(),
        text,
        at,
        angle,
        layer,
        size,
        thickness: font.and_then(|f| f.child("thickness")).map_or(150_000, |t| mm_at(t.arg(0))),
        h: words.iter().find_map(|w| HAlign::from_name(w)).unwrap_or_default(),
        v: words.iter().find_map(|w| VAlign::from_name(w)).unwrap_or_default(),
        style: TextStyle {
            bold: flag(font, "bold"),
            italic: flag(font, "italic"),
            mirrored: justify.is_some_and(|j| j.has_flag("mirror")),
            knockout: layer_node.has_flag("knockout"),
            keep_upright: false,
        },
        frame,
        font: font.and_then(|f| f.child_str("face")).map(str::to_owned),
        outline: None,
    })
}

/// KiCad writes angles as plain numbers; a fractional angle keeps its digits.
fn fmt_f(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}

fn num(nm: Nm) -> Sexpr {
    Sexpr::atom(fmt_mm(nm))
}

fn mm_at(e: Option<&Sexpr>) -> Nm {
    e.and_then(|x| x.as_f64()).map_or(0, |v| (v * NM_PER_MM as f64).round() as Nm)
}

fn invalid(property: &'static str, got: &str) -> ValueError {
    ValueError::Invalid { property, got: got.to_owned() }
}

fn wrong(property: &'static str, expected: ValueType) -> ValueError {
    ValueError::Type { property, expected }
}

impl Reflect for TextItem {
    const KIND: ItemKind = ItemKind::Text;
    fn properties() -> &'static [Property<TextItem>] {
        static P: [Property<TextItem>; 15] = [
            Property {
                name: "Text",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.text.clone()),
                set: Some(|t, v| match v {
                    Value::Str(s) => {
                        t.text = s;
                        Ok(())
                    }
                    _ => Err(wrong("Text", ValueType::Str)),
                }),
            },
            Property {
                name: "Position",
                ty: ValueType::Point,
                unit: Unit::Length,
                get: |t| Value::Point(t.at),
                set: Some(|t, v| match v {
                    Value::Point(p) => {
                        t.at = p;
                        Ok(())
                    }
                    _ => Err(wrong("Position", ValueType::Point)),
                }),
            },
            Property {
                name: "Orientation",
                ty: ValueType::Angle,
                unit: Unit::Degrees,
                get: |t| Value::Angle(t.angle),
                set: Some(|t, v| match v {
                    Value::Angle(a) => {
                        t.angle = a;
                        Ok(())
                    }
                    _ => Err(wrong("Orientation", ValueType::Angle)),
                }),
            },
            Property {
                name: "Layer",
                ty: ValueType::Layer,
                unit: Unit::None,
                get: |t| Value::Layer(t.layer),
                set: Some(|t, v| match v {
                    Value::Layer(l) => {
                        t.layer = l;
                        Ok(())
                    }
                    _ => Err(wrong("Layer", ValueType::Layer)),
                }),
            },
            Property {
                name: "Size",
                ty: ValueType::Size,
                unit: Unit::Length,
                get: |t| Value::Size(t.size.0, t.size.1),
                set: Some(|t, v| match v {
                    Value::Size(h, w) => {
                        t.size = (h, w);
                        Ok(())
                    }
                    _ => Err(wrong("Size", ValueType::Size)),
                }),
            },
            Property {
                name: "Thickness",
                ty: ValueType::Length,
                unit: Unit::Length,
                get: |t| Value::Length(t.thickness),
                set: Some(|t, v| match v {
                    Value::Length(x) => {
                        t.thickness = x;
                        Ok(())
                    }
                    _ => Err(wrong("Thickness", ValueType::Length)),
                }),
            },
            Property {
                name: "Horizontal_Justify",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.h.name().to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Horizontal_Justify", ValueType::Str)) };
                    t.h = HAlign::from_name(&s).ok_or_else(|| invalid("Horizontal_Justify", &s))?;
                    Ok(())
                }),
            },
            Property {
                name: "Vertical_Justify",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.v.name().to_owned()),
                set: Some(|t, v| {
                    let Value::Str(s) = v else { return Err(wrong("Vertical_Justify", ValueType::Str)) };
                    t.v = VAlign::from_name(&s).ok_or_else(|| invalid("Vertical_Justify", &s))?;
                    Ok(())
                }),
            },
            Property {
                name: "Bold",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.style.bold),
                set: Some(|t, v| match v {
                    Value::Bool(b) => {
                        t.style.bold = b;
                        Ok(())
                    }
                    _ => Err(wrong("Bold", ValueType::Bool)),
                }),
            },
            Property {
                name: "Italic",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.style.italic),
                set: Some(|t, v| match v {
                    Value::Bool(b) => {
                        t.style.italic = b;
                        Ok(())
                    }
                    _ => Err(wrong("Italic", ValueType::Bool)),
                }),
            },
            Property {
                name: "Mirrored",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.style.mirrored),
                set: Some(|t, v| match v {
                    Value::Bool(b) => {
                        t.style.mirrored = b;
                        Ok(())
                    }
                    _ => Err(wrong("Mirrored", ValueType::Bool)),
                }),
            },
            Property {
                name: "Knockout",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.style.knockout),
                set: Some(|t, v| match v {
                    Value::Bool(b) => {
                        t.style.knockout = b;
                        Ok(())
                    }
                    _ => Err(wrong("Knockout", ValueType::Bool)),
                }),
            },
            Property {
                name: "Keep_Upright",
                ty: ValueType::Bool,
                unit: Unit::None,
                get: |t| Value::Bool(t.style.keep_upright),
                set: Some(|t, v| match v {
                    Value::Bool(b) => {
                        t.style.keep_upright = b;
                        Ok(())
                    }
                    _ => Err(wrong("Keep_Upright", ValueType::Bool)),
                }),
            },
            // (0, 0) reads as a plain text; setting (0, 0) makes it a plain text again.
            Property {
                name: "Box_Size",
                ty: ValueType::Size,
                unit: Unit::Length,
                get: |t| {
                    let (w, h) = t.frame.unwrap_or((0, 0));
                    Value::Size(w, h)
                },
                set: Some(|t, v| match v {
                    Value::Size(0, 0) => {
                        t.frame = None;
                        Ok(())
                    }
                    Value::Size(w, h) => {
                        t.frame = Some((w, h));
                        Ok(())
                    }
                    _ => Err(wrong("Box_Size", ValueType::Size)),
                }),
            },
            Property {
                name: "UUID",
                ty: ValueType::Str,
                unit: Unit::None,
                get: |t| Value::Str(t.uuid.clone()),
                set: None,
            },
        ];
        &P
    }
}
