//! Text and text box annotation: one layout function for the renderer and the checks, the style
//! options (bold, italic, mirrored, knockout, keep-upright), and the board file node.

use crate::item::ItemKind;
use crate::layer::LayerId;
use crate::reflect::{Property, Reflect, Unit, Value, ValueError, ValueType};
use crate::text::stroke_styled;
use crate::units::{fmt_mm, Nm, Point, NM_PER_MM};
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

/// A text (`frame: None`) or a text box (`frame: Some((width, height))`) on any layer. For a
/// text, `at` is the anchor and `h`/`v` justify the text about it. For a box, `at` is the box's
/// unrotated top-left corner and the text is justified inside the box.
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
    /// The text is knocked out of its background. Drawing it as a polygon with holes needs the
    /// polygon boolean kernel (T1.012); the caller decides until then.
    pub knockout: bool,
}

impl TextItem {
    /// The one layout function: the renderer and the silkscreen checks both draw these strokes.
    /// `parent_pos` and `parent_angle` place the item in its parent (a footprint); on the board
    /// both are zero. Keep-upright turns the text by 180 degrees when its total angle (its own
    /// plus the parent's) lies in (90, 270]; the stored angle is not changed.
    pub fn layout(&self, parent_pos: Point, parent_angle: f64) -> TextLayout {
        let mut angle = self.angle + parent_angle;
        if self.style.keep_upright {
            let a = angle.rem_euclid(360.0);
            if a > 90.0 && a <= 270.0 {
                angle -= 180.0;
            }
        }
        let mirror = self.style.mirrored;
        let origin = self.at.rotated(parent_angle) + parent_pos;
        let pen = if self.style.bold { self.thickness.max(self.size.0.min(self.size.1) / 5) } else { self.thickness };
        let just = format!("{} {}", self.h.name(), self.v.name());

        let (anchor, frame) = match self.frame {
            None => (origin, Vec::new()),
            Some((w, h)) => {
                let ox = match self.h {
                    HAlign::Left => 0,
                    HAlign::Center => w / 2,
                    HAlign::Right => w,
                };
                let oy = match self.v {
                    VAlign::Top => 0,
                    VAlign::Center => h / 2,
                    VAlign::Bottom => h,
                };
                let (ox, (x0, x1)) = if mirror { (-ox, (-w, 0)) } else { (ox, (0, w)) };
                let corner = |x: Nm, y: Nm| Point::new(x, y).rotated(angle) + origin;
                let c = [corner(x0, 0), corner(x1, 0), corner(x1, h), corner(x0, h)];
                let frame = (0..4).map(|i| (c[i], c[(i + 1) % 4])).collect();
                (Point::new(ox, oy).rotated(angle) + origin, frame)
            }
        };
        let (strokes, bbox) = stroke_styled(anchor, &self.text, self.size, pen, angle, mirror, &just, self.style.italic);
        TextLayout { strokes, bbox, frame, pen, knockout: self.style.knockout }
    }

    /// The board file node: `(gr_text "..." (at x y a) (layer ..) (effects ...) (uuid ..))`, or
    /// `gr_text_box` with `(box_size w h)` for a text box. Keep-upright is `(keep_upright yes)`
    /// and knockout is `(knockout yes)` in effects; those names are ticad's until the save path
    /// (a later task) is checked against KiCad.
    pub fn to_node(&self) -> Sexpr {
        let head = if self.frame.is_some() { "gr_text_box" } else { "gr_text" };
        let mut font = vec![node("size", vec![num(self.size.0), num(self.size.1)]), node("thickness", vec![num(self.thickness)])];
        if self.style.bold {
            font.push(node("bold", vec![Sexpr::atom("yes")]));
        }
        if self.style.italic {
            font.push(node("italic", vec![Sexpr::atom("yes")]));
        }
        let mut justify = vec![Sexpr::atom(self.h.name()), Sexpr::atom(self.v.name())];
        if self.style.mirrored {
            justify.push(Sexpr::atom("mirror"));
        }
        let mut effects = vec![node("font", font), node("justify", justify)];
        if self.style.knockout {
            effects.push(node("knockout", vec![Sexpr::atom("yes")]));
        }
        let mut v = vec![
            Sexpr::atom(head),
            Sexpr::string(self.text.clone()),
            node("at", vec![num(self.at.x), num(self.at.y), Sexpr::atom(self.angle.to_string())]),
            node("layer", vec![Sexpr::string(self.layer.name())]),
        ];
        if let Some((w, h)) = self.frame {
            v.push(node("box_size", vec![num(w), num(h)]));
        }
        if self.style.keep_upright {
            v.push(node("keep_upright", vec![Sexpr::atom("yes")]));
        }
        v.push(node("effects", effects));
        v.push(node("uuid", vec![Sexpr::string(self.uuid.clone())]));
        Sexpr::list(v)
    }

    /// Reads a `gr_text` or `gr_text_box` node written by [`TextItem::to_node`]. None for any
    /// other node, a missing text or layer, or an unknown layer name.
    pub fn from_node(e: &Sexpr) -> Option<TextItem> {
        let head = e.head()?;
        if head != "gr_text" && head != "gr_text_box" {
            return None;
        }
        let text = e.arg(0)?.as_str()?.to_owned();
        let at = e.child("at")?;
        let layer = LayerId::from_name(e.child("layer")?.arg(0)?.as_str()?)?;
        let effects = e.child("effects");
        let font = effects.and_then(|f| f.child("font"));
        let justify = effects.and_then(|f| f.child("justify"));
        let words: Vec<&str> = justify.map(|j| j.args().iter().filter_map(|a| a.as_str()).collect()).unwrap_or_default();
        let flag = |n: Option<&Sexpr>, name: &str| n.and_then(|n| n.child_str(name)) == Some("yes");
        let size = font.and_then(|f| f.child("size")).map_or((1_000_000, 1_000_000), |s| (mm_at(s.arg(0)), mm_at(s.arg(1))));
        let frame = e.child("box_size").map(|b| (mm_at(b.arg(0)), mm_at(b.arg(1))));
        Some(TextItem {
            uuid: e.child_str("uuid").unwrap_or("").to_owned(),
            text,
            at: Point::new(mm_at(at.arg(0)), mm_at(at.arg(1))),
            angle: at.arg(2).and_then(|a| a.as_f64()).unwrap_or(0.0),
            layer,
            size,
            thickness: font.and_then(|f| f.child("thickness")).map_or(150_000, |t| mm_at(t.arg(0))),
            h: words.iter().find_map(|w| HAlign::from_name(w)).unwrap_or_default(),
            v: words.iter().find_map(|w| VAlign::from_name(w)).unwrap_or_default(),
            style: TextStyle {
                bold: flag(font, "bold"),
                italic: flag(font, "italic"),
                mirrored: justify.is_some_and(|j| j.has_flag("mirror")),
                knockout: flag(effects, "knockout"),
                keep_upright: flag(Some(e), "keep_upright"),
            },
            frame,
        })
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
