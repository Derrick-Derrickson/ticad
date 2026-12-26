//! Assembly variants: `variant.add`, `variant.remove`, `variant.set`, `variant.select` and
//! `place.alternate`, over the engine's variant methods. A variant holds only its differences from the base board (REQ_BRD_193
//! to REQ_BRD_195).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;

fn text_or(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("variant.add", "Add Variant");
    s.description = "Add an assembly variant named `name` with no changes from the base board; it is not selected.".into();
    s.keywords = vec!["variant".into(), "assembly".into(), "option".into()];
    s.menu = Some("Edit/Variants/Add".into());
    s.params = vec![ParamSpec::required("name", ParamType::Text).doc("Name of the new variant; unique on the board.")];
    s.example = Some("variant.add Production".into());
    r.register(s, Box::new(|e, p| reply(e.variant_add(p.str("name").unwrap_or("")))))?;

    let mut s = CommandSpec::new("variant.remove", "Remove Variant");
    s.description = "Remove the variant named `name` and its overlay; the base board stays as it is.".into();
    s.keywords = vec!["variant".into(), "delete".into()];
    s.menu = Some("Edit/Variants/Remove".into());
    s.params = vec![ParamSpec::required("name", ParamType::Text).doc("Name of the variant to remove.")];
    s.example = Some("variant.remove Production".into());
    r.register(s, Box::new(|e, p| reply(e.variant_remove(p.str("name").unwrap_or("")))))?;

    let mut s = CommandSpec::new("variant.set", "Set a Component in a Variant");
    s.description = "Change one component in a variant: `setting` words are fitted, fitted=yes|no|base (fitted, not fitted, or the base state; not_fitted and dnp mean not fitted) and Field=value to override a field (an empty value drops the override). `variant` names the variant; without it the active variant is changed.".into();
    s.keywords = vec!["variant".into(), "fitted".into(), "dnp".into(), "override".into(), "field".into()];
    s.menu = Some("Edit/Variants/Set component".into());
    s.params = vec![
        ParamSpec::required("component", ParamType::Text).doc("Reference designator of the component, e.g. U1."),
        ParamSpec::required("setting", ParamType::Text).rest().doc("Words: fitted, fitted=no, fitted=base, or Field=value."),
        text_or("variant").doc("Variant to change; empty for the active variant."),
    ];
    s.example = Some("variant.set R3 fitted=no".into());
    r.register(s, Box::new(|e, p| reply(e.variant_set(p.str("component").unwrap_or(""), p.str("variant").unwrap_or(""), p.str("setting").unwrap_or("")))))?;

    let mut s = CommandSpec::new("variant.select", "Select Active Variant");
    s.description = "Make the variant named `name` the active one, or `base` for the board without a variant; selecting changes no geometry and is one undo step.".into();
    s.keywords = vec!["variant".into(), "active".into(), "select".into(), "base".into()];
    s.menu = Some("Edit/Variants/Select".into());
    s.params = vec![ParamSpec::required("name", ParamType::Text).doc("Variant name, or base.")];
    s.example = Some("variant.select Production".into());
    r.register(s, Box::new(|e, p| reply(e.variant_select(p.str("name").unwrap_or("")))))?;

    let mut s = CommandSpec::new("place.alternate", "Place as Alternate Component");
    s.description = "Make component `ref` an alternate of component `of`: move it to the other's position, rotation and side and set the fitted states so that exactly one of the two is fitted on the base board and in each variant (`of`, unless it is already not fitted there or `ref` is already set to fitted), adding a variant `Alternate_REF` when one of the two would be fitted nowhere, so that DRC does not check them against each other.".into();
    s.keywords = vec!["alternate".into(), "variant".into(), "place".into(), "option".into()];
    s.menu = Some("Place/Alternate".into());
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text).doc("Reference designator of the alternate, e.g. R2."),
        ParamSpec::required("of", ParamType::Text).doc("Reference designator of the component it replaces, e.g. R1."),
    ];
    s.example = Some("place.alternate R2 of=R1".into());
    r.register(s, Box::new(|e, p| reply(e.place_alternate(p.str("ref").unwrap_or(""), p.str("of").unwrap_or("")))))
}
