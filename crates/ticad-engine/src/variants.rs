//! Assembly variant commands on the engine: define, remove, change and select variants. A
//! variant's overlay is kept in the board's variant table, so each change is one commit of the
//! changed variant (or, for a selection, of the whole table) and moves no geometry.

use crate::{Engine, EngineError, R};
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_model::variant::Variant;
use ticad_model::{Item, ItemKind};

/// The name that selects the board without a variant (compared case-insensitively).
pub const BASE: &str = "base";

/// Whether `name` is the reserved name `base`, in any letter case.
fn is_base(name: &str) -> bool {
    name.eq_ignore_ascii_case(BASE)
}

impl Engine {
    /// Add a variant named `name` with no changes from the base board.
    pub fn variant_add(&mut self, name: &str) -> R<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(EngineError("a variant needs a name".into()));
        }
        if is_base(name) {
            return Err(EngineError("'base' names the board without a variant; choose another name".into()));
        }
        let b = self.board()?;
        if b.variants.iter().any(|v| v.name == name) {
            return Err(EngineError(format!("a variant named '{name}' exists")));
        }
        let v = Variant { uuid: ticad_core::new_uuid(), name: name.to_owned(), active: false, overlay: Default::default() };
        self.apply(vec![Op::Add(Item::Variant(v))])?;
        self.variant_touched();
        Ok(format!("added variant '{name}'. One undo step."))
    }

    /// Remove the variant named `name`, with its overlay. Removing the active variant selects the base board.
    pub fn variant_remove(&mut self, name: &str) -> R<String> {
        let uuid = self.variant_uuid(name)?;
        self.apply(vec![Op::Remove(ItemRef::new(ItemKind::Variant, uuid))])?;
        self.variant_touched();
        Ok(format!("removed variant '{name}'. One undo step."))
    }

    /// Change one component in a variant. `variant` names it (empty: the active variant). `setting`
    /// is a list of words: `fitted`, `fitted=yes`, `fitted=no` (or `not_fitted`, `dnp`), `fitted=base`
    /// to drop the fitted override, and `Field=value` to override a field; an empty value drops
    /// that field's override.
    pub fn variant_set(&mut self, component: &str, variant: &str, setting: &str) -> R<String> {
        let b = self.board()?;
        let f = b.footprint(component).ok_or_else(|| EngineError(format!("no component '{component}' on the board")))?;
        let uuid = f.uuid.clone();
        let target = if variant.trim().is_empty() {
            b.active_variant().map(|v| v.name.clone()).ok_or_else(|| EngineError("no variant is active: name one with variant= or select one with variant.select".into()))?
        } else {
            variant.trim().to_owned()
        };
        let mut v = self.variant_by_name(&target)?.clone();
        let words: Vec<&str> = setting.split_whitespace().collect();
        if words.is_empty() {
            return Err(EngineError("give fitted, fitted=yes|no|base or Field=value".into()));
        }
        for w in &words {
            match *w {
                "fitted" | "fitted=yes" | "fitted=true" => v.set_fitted(&uuid, Some(true)),
                "fitted=no" | "fitted=false" | "not_fitted" | "dnp" => v.set_fitted(&uuid, Some(false)),
                "fitted=base" => v.set_fitted(&uuid, None),
                _ => {
                    let Some((k, val)) = w.split_once('=') else {
                        return Err(EngineError(format!("'{w}': expected fitted, fitted=yes|no|base or Field=value")));
                    };
                    if k.is_empty() {
                        return Err(EngineError(format!("'{w}': the field name is missing")));
                    }
                    v.set_field(&uuid, k, if val.is_empty() { None } else { Some(val) });
                }
            }
        }
        self.apply(vec![Op::Replace(Item::Variant(v))])?;
        self.variant_touched();
        Ok(format!("changed {} setting(s) of {component} in variant '{target}'. One undo step.", words.len()))
    }

    /// Make the variant named `name` the active one; `base` (or an empty name) selects the
    /// board without a variant. One commit that moves no geometry.
    pub fn variant_select(&mut self, name: &str) -> R<String> {
        let name = name.trim();
        let id = if name.is_empty() || is_base(name) { None } else { Some(self.variant_uuid(name)?) };
        let ops: Vec<Op> = self
            .board()?
            .variants
            .iter()
            .map(|v| {
                let mut nv = v.clone();
                nv.active = Some(&v.uuid) == id.as_ref();
                Op::Replace(Item::Variant(nv))
            })
            .collect();
        if ops.is_empty() {
            return Err(EngineError("the board has no variants to select".into()));
        }
        self.apply(ops)?;
        self.variant_touched();
        Ok(format!("active variant: {}. One undo step.", if id.is_some() { name } else { BASE }))
    }

    fn variant_by_name(&self, name: &str) -> R<&Variant> {
        self.board()?.variants.iter().find(|v| v.name == name).ok_or_else(|| EngineError(format!("no variant named '{name}' (see variant.add)")))
    }

    fn variant_uuid(&self, name: &str) -> R<String> {
        Ok(self.variant_by_name(name.trim())?.uuid.clone())
    }

    fn variant_touched(&mut self) {
        self.scene = None;
        self.invalidate_drc();
    }
}
