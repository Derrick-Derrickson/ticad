//! Footprints.

use crate::board::{Graphic, Pad, Zone};
use crate::layer::LayerId;
use crate::units::{Nm, Point};

/// Text style of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldStyle {
    pub thickness: Nm,
    pub bold: bool,
    pub italic: bool,
    pub mirror: bool,
    /// Justification words as written, e.g. "left bottom".
    pub justify: String,
    /// Rotation in degrees, relative to the footprint.
    pub angle: f64,
}

impl Default for FieldStyle {
    fn default() -> Self {
        FieldStyle { thickness: 150_000, bold: false, italic: false, mirror: false, justify: String::new(), angle: 0.0 }
    }
}

/// A footprint field (`(property "Name" "text" ...)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub text: String,
    pub layer: LayerId,
    /// Offset from the footprint origin, in the footprint's own frame.
    pub position: Point,
    /// Text height and width.
    pub size: (Nm, Nm),
    pub style: FieldStyle,
    pub visible: bool,
}

impl Field {
    /// A new hidden user field on F.Fab.
    pub fn user(name: &str, text: &str) -> Field {
        Field {
            name: name.to_owned(),
            text: text.to_owned(),
            layer: LayerId::F_FAB,
            position: Point::default(),
            size: (1_000_000, 1_000_000),
            style: FieldStyle::default(),
            visible: false,
        }
    }
    /// Reference and Value are the two fixed fields. Matched by exact name, like the reader and
    /// `field()`; `prop()` is case-insensitive. A footprint whose reference comes only from a
    /// legacy `fp_text reference` has no Reference field, so its `reference` is not written by
    /// the field save path (follow-up).
    pub fn is_fixed(&self) -> bool {
        self.name == "Reference" || self.name == "Value"
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub lib_id: String,
    pub reference: String,
    pub value: String,
    pub pos: Point,
    pub angle: f64,
    /// F.Cu or B.Cu.
    pub layer: LayerId,
    pub locked: bool,
    pub pads: Vec<Pad>,
    pub graphics: Vec<Graphic>,
    /// Zones and rule areas (`zone` nodes), in the footprint's own frame: they move and rotate
    /// with the footprint. Board coordinates come from [`Footprint::zone_on_board`].
    pub zones: Vec<Zone>,
    /// Private layers (`private_layers`): their graphics stay in the model and the file but are
    /// not part of the board's scene, checks or outputs; see `board_graphics`.
    pub private_layers: Vec<LayerId>,
    /// Net-tie pad groups (`net_tie_pad_groups`): copper graphics may join these pads' nets.
    pub net_tie_groups: Vec<Vec<String>>,
    /// Footprint attributes (`(attr smd exclude_from_pos_files dnp ...)`).
    pub attrs: Attrs,
    /// Free-text description (`descr`, or the `Description` property).
    pub description: String,
    /// Keywords (`tags`), space separated as KiCad stores them.
    pub keywords: String,
    /// Datasheet link (the `Datasheet` property).
    pub datasheet: String,
    /// Every `(property ...)` node in file order: Reference, Value and user fields. The text of
    /// Reference and Value lives in `reference` and `value` (which win on save); these entries
    /// carry their layer, position, size, style and visibility.
    pub fields: Vec<Field>,
    /// Component classes the footprint belongs to (`component_class` nodes, KiCad 9 and later);
    /// design-rule scopes select them with `A.ComponentClass` (REQ_LIB_055, REQ_RUL_032).
    pub component_class: Vec<String>,
    pub uuid: String,
}

impl Footprint {
    pub fn has_attr(&self, a: &str) -> bool {
        self.attrs.has(a)
    }
    /// A board-only footprint (mounting hole, logo, drawing format, outline template) has no
    /// place in the netlist and is kept when a netlist is imported.
    pub fn is_board_only(&self) -> bool {
        self.attrs.board_only
    }
    /// Whether the layer is one of this footprint's private layers.
    pub fn is_private(&self, l: LayerId) -> bool {
        self.private_layers.contains(&l)
    }
    /// A zone of this footprint in board coordinates. The outline and the fills are transformed
    /// by the footprint's position and rotation; uuid, layers and flags are kept.
    pub fn zone_on_board(&self, z: &Zone) -> Zone {
        let xf = |p: Point| p.rotated(self.angle) + self.pos;
        let mut out = z.clone();
        out.outline = z.outline.iter().map(|r| r.iter().map(|&p| xf(p)).collect()).collect();
        out.fills = std::sync::Arc::new(z.fills.iter().map(|(l, r)| (*l, r.iter().map(|&p| xf(p)).collect())).collect());
        out
    }
    /// The graphics that belong to the board (scene, checks, outputs), each with its index in
    /// `graphics` (the index an `ItemRef` refers to). The one place private layers are excluded.
    pub fn board_graphics(&self) -> impl Iterator<Item = (usize, &Graphic)> {
        self.graphics.iter().enumerate().filter(|(_, g)| !self.is_private(g.layer))
    }
    /// A user property by name (case-insensitive); Reference and Value are not user properties.
    pub fn prop(&self, name: &str) -> Option<&str> {
        self.user_fields().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.text.as_str())
    }
    /// The user-defined fields, in file order.
    pub fn user_fields(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| !f.is_fixed())
    }
    /// Set a user property's text, adding a hidden field if it does not exist.
    pub fn set_prop(&mut self, name: &str, text: &str) {
        match self.fields.iter_mut().find(|f| !f.is_fixed() && f.name.eq_ignore_ascii_case(name)) {
            Some(f) => f.text = text.to_owned(),
            None => self.fields.push(Field::user(name, text)),
        }
    }
    /// The field with this exact name (Reference, Value or a user field).
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Field> {
        self.fields.iter_mut().find(|f| f.name == name)
    }
    /// The fields as they are saved: Reference and Value text taken from `reference`, `value`.
    pub fn fields_for_save(&self) -> Vec<Field> {
        let mut v = self.fields.clone();
        for f in &mut v {
            match f.name.as_str() {
                "Reference" => f.text = self.reference.clone(),
                "Value" => f.text = self.value.clone(),
                _ => {}
            }
        }
        v
    }
}

/// How a footprint is mounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MountType {
    Smd,
    ThroughHole,
    /// Neither (mechanical, graphical).
    #[default]
    Other,
}

/// Typed footprint attributes. Words this version does not know are kept in `unknown` (in file
/// order among themselves); saving keeps the whole `(attr ...)` node, so they survive a round trip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    pub mount: MountType,
    pub exclude_from_pos_files: bool,
    pub exclude_from_bom: bool,
    /// Not in the netlist.
    pub board_only: bool,
    pub dnp: bool,
    pub allow_missing_courtyard: bool,
    pub allow_soldermask_bridges: bool,
    pub unknown: Vec<String>,
}

impl Attrs {
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Attrs {
        let mut a = Attrs::default();
        for w in words {
            match w {
                "smd" => a.mount = MountType::Smd,
                "through_hole" => a.mount = MountType::ThroughHole,
                "exclude_from_pos_files" => a.exclude_from_pos_files = true,
                "exclude_from_bom" => a.exclude_from_bom = true,
                "board_only" => a.board_only = true,
                "dnp" => a.dnp = true,
                "allow_missing_courtyard" => a.allow_missing_courtyard = true,
                "allow_soldermask_bridges" => a.allow_soldermask_bridges = true,
                other => a.unknown.push(other.to_owned()),
            }
        }
        a
    }

    /// The words of an `(attr ...)` node: known words in KiCad's order, then unknown ones.
    /// File order is not kept when known and unknown words are mixed.
    pub fn to_words(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        match self.mount {
            MountType::Smd => v.push("smd".into()),
            MountType::ThroughHole => v.push("through_hole".into()),
            MountType::Other => {}
        }
        for (on, w) in [
            (self.board_only, "board_only"),
            (self.exclude_from_pos_files, "exclude_from_pos_files"),
            (self.exclude_from_bom, "exclude_from_bom"),
            (self.allow_missing_courtyard, "allow_missing_courtyard"),
            (self.allow_soldermask_bridges, "allow_soldermask_bridges"),
            (self.dnp, "dnp"),
        ] {
            if on {
                v.push(w.into());
            }
        }
        v.extend(self.unknown.iter().cloned());
        v
    }

    /// Whether the attribute word is set (known or unknown).
    pub fn has(&self, word: &str) -> bool {
        match word {
            "smd" => self.mount == MountType::Smd,
            "through_hole" => self.mount == MountType::ThroughHole,
            "exclude_from_pos_files" => self.exclude_from_pos_files,
            "exclude_from_bom" => self.exclude_from_bom,
            "board_only" => self.board_only,
            "dnp" => self.dnp,
            "allow_missing_courtyard" => self.allow_missing_courtyard,
            "allow_soldermask_bridges" => self.allow_soldermask_bridges,
            other => self.unknown.iter().any(|x| x == other),
        }
    }
}
