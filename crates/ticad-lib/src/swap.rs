//! Placed footprints changed for a different library footprint (T3.156, `ARCH_LIB_005`,
//! `REQ_BRD_181`, `REQ_LIB_110`).
//!
//! The new footprint is placed as [`crate::update`] places a new library version: position,
//! rotation, side, reference and value stay, pads are matched by number so that their nets
//! survive, and [`Keep`](crate::update::Keep) says which data of the old footprint stays. What
//! describes the old package (its description, heights and pad-to-die lengths) does not.
//! Attached copper is left where it is. Back-annotation sees the change in the footprint's library
//! identifier, which no longer is the netlist's.

use crate::harvest::{children_mut, retain, text_arg};
use crate::library::FootprintLibs;
use crate::update::{load, replace, Options, SkipReason, Update};
use ticad_core::session::Session;
use ticad_core::Op;
use ticad_model::{ext, footprint::HEIGHTS_KEY, pad::pad_to_die_key, Footprint, Item};
use ticad_sexpr::Sexpr;

/// Which placed footprints to change, each found from one component's reference. References need
/// not be unique on a board, so one that does not decide which footprints are meant is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// That component.
    Component(String),
    /// Every component with its value.
    SameValue(String),
    /// Every component with its current library footprint.
    SameFootprint(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwapError {
    /// No component is named.
    NoReference,
    /// No footprint has this reference.
    NoComponent(String),
    /// This many footprints have this reference and the scope cannot choose between them.
    Ambiguous(String, usize),
    /// The new library item is not named.
    NoItem,
    /// The new library item cannot be had.
    Item(String, SkipReason),
    /// The component names no library item that others could share.
    Unlinked(String),
}

impl std::fmt::Display for SwapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwapError::NoReference => f.write_str("name the component by its reference"),
            SwapError::NoComponent(r) => write!(f, "no footprint has the reference `{r}`"),
            SwapError::Ambiguous(r, n) => write!(f, "{n} footprints have the reference `{r}`; give them distinct references first"),
            SwapError::NoItem => f.write_str("name the new library footprint as `Library:Name`"),
            SwapError::Item(id, why) => write!(f, "`{id}`: {why}"),
            SwapError::Unlinked(r) => write!(f, "{r} names no library item, so no other footprint shares it"),
        }
    }
}

/// What a change does.
#[derive(Clone, Debug, Default)]
pub struct Swap {
    /// The footprints changed, with the pad numbers that are gone, those left alone, and the ops
    /// of the one commit.
    pub update: Update,
    /// (reference, pad number) of the new footprint's pads that the old one does not have; they
    /// have no net.
    pub new_pads: Vec<(String, String)>,
}

/// The change of the footprints of `session` that `scope` holds to the library item `new_id`.
/// Nothing is changed: applying `update.ops` as one commit does it.
pub fn swap(session: &Session, libs: &FootprintLibs, scope: &Scope, new_id: &str, options: &Options) -> Result<Swap, SwapError> {
    let board = &session.board;
    let new_id = new_id.trim();
    if new_id.is_empty() {
        return Err(SwapError::NoItem);
    }
    let (Scope::Component(reference) | Scope::SameValue(reference) | Scope::SameFootprint(reference)) = scope;
    if reference.is_empty() {
        return Err(SwapError::NoReference);
    }
    let namesakes: Vec<&Footprint> = board.footprints.iter().filter(|f| &f.reference == reference).collect();
    let named = *namesakes.first().ok_or_else(|| SwapError::NoComponent(reference.clone()))?;
    // Namesakes that agree on what the scope goes by name the same set of footprints.
    let agree = |f: &&Footprint| match scope {
        Scope::Component(_) => std::ptr::eq(*f, named),
        Scope::SameValue(_) => f.value == named.value,
        Scope::SameFootprint(_) => f.lib_id == named.lib_id,
    };
    if !namesakes.iter().all(agree) {
        return Err(SwapError::Ambiguous(reference.clone(), namesakes.len()));
    }
    if matches!(scope, Scope::SameFootprint(_)) && named.lib_id.is_empty() {
        return Err(SwapError::Unlinked(reference.clone()));
    }
    let holds = |f: &Footprint| match scope {
        Scope::Component(r) => &f.reference == r,
        Scope::SameValue(_) => f.value == named.value,
        Scope::SameFootprint(_) => f.lib_id == named.lib_id,
    };
    change(session, libs, &holds, new_id, options)
}

/// The change of each footprint that `holds` accepts to the library item `new_id`.
pub(crate) fn change(
    session: &Session,
    libs: &FootprintLibs,
    holds: &dyn Fn(&Footprint) -> bool,
    new_id: &str,
    options: &Options,
) -> Result<Swap, SwapError> {
    let board = &session.board;
    load(libs, new_id).map_err(|why| SwapError::Item(new_id.to_owned(), why))?;
    let update = replace(session, libs, holds, Some(new_id), options);

    let mut new_pads: Vec<(String, String)> = Vec::new();
    for op in &update.ops {
        let Op::Replace(Item::Footprint(new)) = op else { continue };
        let Some(old) = board.footprints.iter().find(|f| f.uuid == new.uuid) else { continue };
        for p in new.pads.iter().filter(|p| !p.number.is_empty() && !old.pads.iter().any(|o| o.number == p.number)) {
            let pad = (new.reference.clone(), p.number.clone());
            if !new_pads.contains(&pad) {
                new_pads.push(pad);
            }
        }
    }
    Ok(Swap { update, new_pads })
}

/// The placed node `old` of library item `from` without what describes that package, ready to
/// give its data to item `to`.
pub(crate) fn leave_footprint(old: &Sexpr, from: &str, to: &str) -> Sexpr {
    let mut old = old.clone();
    retain(&mut old, |c| !matches!(c.head(), Some("descr" | "tags")));
    ext::remove(&mut old, HEIGHTS_KEY);
    let die_lengths = format!("{}{}", ext::PREFIX, pad_to_die_key(""));
    retain(&mut old, |c| !(c.is("property") && text_arg(c, 0).starts_with(&die_lengths)));
    for c in children_mut(&mut old) {
        if c.is("pad") {
            retain(c, |w| !w.is("die_length") && !w.is("die_delay"));
        } else if c.is("property")
            && text_arg(c, 0) == "Footprint"
            && text_arg(c, 1) == from
            && let Some(list) = c.as_list_mut()
        {
            list[2] = Sexpr::Str(to.to_owned());
        }
    }
    old
}
