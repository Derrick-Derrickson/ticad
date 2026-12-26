//! Assembly variant commands on the engine: define, remove, change and select variants. A
//! variant's overlay is kept in the board's variant table, so each change is one commit of the
//! changed variant (or, for a selection, of the whole table) and moves no geometry.

use crate::{Engine, EngineError, R};
use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis, ItemRef};
use ticad_core::lock::{describe_item, is_locked};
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

    /// Make `reference` an alternate of `of` (REQ_BRD_200): move it to `of`'s position, rotation
    /// and side, and set the fitted states so that exactly one of the two is fitted on the base
    /// board and in every variant. `of` is the one fitted, except where it is already not fitted
    /// or `reference` is already set to fitted. When that would leave one of the two fitted
    /// nowhere, a variant `Alternate_REF` that fits it is added, so that both have a use (a part
    /// fitted nowhere is no alternate, see `ticad_drc::variant_filter`). One commit. A locked
    /// `reference` is not moved: the command is refused unless it is already in place.
    pub fn place_alternate(&mut self, reference: &str, of: &str) -> R<String> {
        let b = self.board()?;
        let find = |r: &str| b.footprint(r).ok_or_else(|| EngineError(format!("no component '{r}' on the board")));
        let (alt, main) = (find(reference)?, find(of)?);
        if alt.uuid == main.uuid {
            return Err(EngineError(format!("{reference} cannot be an alternate of itself")));
        }
        let main_base = !main.has_attr("dnp");
        let alt_base = !main_base;
        let mut ops = Vec::new();
        let mut alt_variants = 0;
        let mut variants = b.variants.len();
        for v in &b.variants {
            let choice = |uuid: &str| v.overlay.get(uuid).and_then(|o| o.fitted);
            let main_fitted = choice(&main.uuid).unwrap_or(main_base) && choice(&alt.uuid) != Some(true);
            if !main_fitted {
                alt_variants += 1;
            }
            let mut nv = v.clone();
            nv.set_fitted(&main.uuid, (main_fitted != main_base).then_some(main_fitted));
            nv.set_fitted(&alt.uuid, (main_fitted == alt_base).then_some(!main_fitted));
            if nv != *v {
                ops.push(Op::Replace(Item::Variant(nv)));
            }
        }
        // The part that no configuration fits yet gets a variant of its own.
        let unused = if !alt_base && alt_variants == 0 {
            Some((alt, main, reference))
        } else if !main_base && alt_variants == variants {
            Some((main, alt, of))
        } else {
            None
        };
        if let Some((used, other, used_ref)) = unused {
            let taken = |n: &str| b.variants.iter().any(|v| v.name == n);
            let mut name = format!("Alternate_{used_ref}");
            let mut k = 2;
            while taken(&name) {
                name = format!("Alternate_{used_ref}_{k}");
                k += 1;
            }
            let mut v = Variant { uuid: ticad_core::new_uuid(), name, active: false, overlay: Default::default() };
            // `used` is not fitted on the base board here and `other` is.
            v.set_fitted(&used.uuid, Some(true));
            v.set_fitted(&other.uuid, Some(false));
            ops.push(Op::Add(Item::Variant(v)));
            alt_variants += usize::from(used.uuid == alt.uuid);
            variants += 1;
        }
        let mut moved = alt.clone();
        if moved.layer != main.layer {
            flip_footprint_in_place(&mut moved, FlipAxis::TopBottom, &b.layer_pairs);
        }
        place_footprint_in_place(&mut moved, main.pos, main.angle);
        let displaced = (moved.pos, moved.angle, moved.layer) != (alt.pos, alt.angle, alt.layer);
        if displaced && is_locked(b, &alt.uuid) {
            return Err(EngineError(format!("{} is locked", describe_item(b, Some(ItemKind::Footprint), &alt.uuid))));
        }
        moved.attrs.dnp = !alt_base;
        ops.push(Op::Replace(Item::Footprint(moved)));
        self.apply(ops)?;
        self.variant_touched();
        Ok(format!(
            "placed {reference} as an alternate of {of}: {reference} is fitted {} the base board and in {alt_variants} of {variants} variant(s), {of} elsewhere. One undo step.",
            if alt_base { "on" } else { "not on" }
        ))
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
