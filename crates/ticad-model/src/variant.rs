//! Assembly variants: named sparse overlays on the base components.
//!
//! A variant never copies component data. It holds, per component (keyed by footprint uuid),
//! only the entries that differ from the base: a fitted state and field value overrides. The
//! base fitted state is "fitted" unless the footprint carries the `dnp` attribute. The table is
//! stored as the `ticad:variants` extension property on the board node, so KiCad keeps it and
//! switching the active variant changes no geometry.

use std::collections::BTreeMap;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::footprint::Footprint;
use ticad_sexpr::Sexpr;

const KEY: &str = "variants";

/// What a variant changes on one component. Empty entries are not kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    /// Fitted state, or `None` for the base state.
    pub fitted: Option<bool>,
    /// Field text overrides by field name.
    pub fields: BTreeMap<String, String>,
}

impl Overlay {
    fn is_empty(&self) -> bool {
        self.fitted.is_none() && self.fields.is_empty()
    }
}

/// Assembly variant.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variant {
    pub uuid: String,
    pub name: String,
    /// True for the variant in use. At most one variant on a board is active.
    pub active: bool,
    /// Overlay per component, keyed by footprint uuid.
    pub overlay: BTreeMap<String, Overlay>,
}

/// The effective state of one component under a variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub fitted: bool,
    /// The component is left out of the bill of materials. A component flag, not a variant
    /// state: it is the same under every variant and whether or not the part is fitted.
    pub exclude_from_bom: bool,
    /// The component is left out of the pick-and-place file. Like `exclude_from_bom`, it is
    /// independent of the fitted state.
    pub exclude_from_pos_files: bool,
    /// Every field of the component (Reference and Value included) with the variant's
    /// overrides applied.
    pub fields: BTreeMap<String, String>,
}

impl Variant {
    /// Set (or with `None` clear) the fitted state of `component` in this variant.
    pub fn set_fitted(&mut self, component: &str, fitted: Option<bool>) {
        self.edit(component, |o| o.fitted = fitted);
    }

    /// Set (or with `None` clear) the override of field `name` on `component`.
    pub fn set_field(&mut self, component: &str, name: &str, text: Option<&str>) {
        let name = name.to_owned();
        let text = text.map(str::to_owned);
        self.edit(component, |o| match text {
            Some(t) => {
                o.fields.insert(name, t);
            }
            None => {
                o.fields.remove(&name);
            }
        });
    }

    fn edit(&mut self, component: &str, f: impl FnOnce(&mut Overlay)) {
        let o = self.overlay.entry(component.to_owned()).or_default();
        f(o);
        if o.is_empty() {
            self.overlay.remove(component);
        }
    }
}

/// Resolve one footprint's effective state under an optional variant overlay.
pub fn resolve_footprint(f: &Footprint, overlay: Option<&Overlay>) -> Resolved {
    let fitted = overlay.and_then(|o| o.fitted).unwrap_or(!f.has_attr("dnp"));
    // The primitive 3D bodies are geometry, not a field that outputs may list.
    let own = f.fields_for_save().into_iter().filter(|x| x.name != crate::footprint::BODIES_PROP);
    let mut fields: BTreeMap<String, String> = own.map(|x| (x.name, x.text)).collect();
    if let Some(o) = overlay {
        fields.extend(o.fields.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    Resolved {
        fitted,
        exclude_from_bom: f.attrs.exclude_from_bom,
        exclude_from_pos_files: f.attrs.exclude_from_pos_files,
        fields,
    }
}

impl Board {
    /// Add a variant with a fresh uuid and no overlay; returns its uuid.
    pub fn add_variant(&mut self, name: &str) -> String {
        let uuid = crate::uuids::new_uuid();
        self.variants.push(Variant { uuid: uuid.clone(), name: name.to_owned(), ..Default::default() });
        uuid
    }

    pub fn variant(&self, id: &str) -> Option<&Variant> {
        self.variants.iter().find(|v| v.uuid == id)
    }

    pub fn variant_mut(&mut self, id: &str) -> Option<&mut Variant> {
        self.variants.iter_mut().find(|v| v.uuid == id)
    }

    /// The active variant, if one is selected.
    pub fn active_variant(&self) -> Option<&Variant> {
        self.variants.iter().find(|v| v.active)
    }

    /// Make the variant `id` the active one (`None` selects the base board). Returns false if
    /// no variant has that uuid; the selection is then unchanged.
    pub fn set_active_variant(&mut self, id: Option<&str>) -> bool {
        if let Some(id) = id
            && self.variant(id).is_none() {
                return false;
            }
        for v in self.variants.iter_mut() {
            v.active = id == Some(v.uuid.as_str());
        }
        true
    }

    /// The effective state of footprint `component` (uuid) under variant `variant` (uuid), or
    /// the base board when `variant` is `None`. `None` if the component or the variant does not
    /// exist.
    pub fn resolved(&self, component: &str, variant: Option<&str>) -> Option<Resolved> {
        let f: &Footprint = self.footprints.iter().find(|f| f.uuid == component)?;
        let overlay = match variant {
            Some(id) => self.variant(id)?.overlay.get(component),
            None => None,
        };
        Some(resolve_footprint(f, overlay))
    }
}

fn encode(v: &Variant) -> Value {
    let mut m = BTreeMap::new();
    m.insert("uuid".to_string(), Value::Str(v.uuid.clone()));
    m.insert("name".to_string(), Value::Str(v.name.clone()));
    m.insert("active".to_string(), Value::Bool(v.active));
    let overlay = v
        .overlay
        .iter()
        .map(|(c, o)| {
            let mut e = BTreeMap::new();
            if let Some(f) = o.fitted {
                e.insert("fitted".to_string(), Value::Bool(f));
            }
            if !o.fields.is_empty() {
                e.insert("fields".to_string(), Value::Map(o.fields.iter().map(|(k, t)| (k.clone(), Value::Str(t.clone()))).collect()));
            }
            (c.clone(), Value::Map(e))
        })
        .collect();
    m.insert("overlay".to_string(), Value::Map(overlay));
    Value::Map(m)
}

fn decode(v: &Value) -> Option<Variant> {
    let Value::Map(m) = v else { return None };
    let Some(Value::Str(uuid)) = m.get("uuid") else { return None };
    let name = match m.get("name") {
        Some(Value::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let active = matches!(m.get("active"), Some(Value::Bool(true)));
    let mut overlay = BTreeMap::new();
    if let Some(Value::Map(ov)) = m.get("overlay") {
        for (c, e) in ov {
            let Value::Map(e) = e else { continue };
            let fitted = match e.get("fitted") {
                Some(Value::Bool(b)) => Some(*b),
                _ => None,
            };
            let mut fields = BTreeMap::new();
            if let Some(Value::Map(fm)) = e.get("fields") {
                for (k, t) in fm {
                    if let Value::Str(t) = t {
                        fields.insert(k.clone(), t.clone());
                    }
                }
            }
            let o = Overlay { fitted, fields };
            if !o.is_empty() {
                overlay.insert(c.clone(), o);
            }
        }
    }
    Some(Variant { uuid: uuid.clone(), name, active, overlay })
}

/// Read the variant table from the `kicad_pcb` node into `b`. Absent data leaves no variants.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::List(vs)) = ext::get_value(root, KEY) {
        b.variants = vs.iter().filter_map(decode).collect();
    }
}

/// Write the variant table into `root` (the `kicad_pcb` node). An empty table removes the
/// property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.variants.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::List(b.variants.iter().map(encode).collect()))
}

/// True if the variant table differs between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.variants != b.variants
}
