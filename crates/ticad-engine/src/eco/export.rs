//! Export the board's current connectivity in the native S-expression netlist format
//! (`docs/reference/netlist.md`), sorted naturally and byte-deterministic (REQ_LIB_168).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use ticad_core::Snapshot;
use ticad_model::Footprint;
use ticad_sexpr::{to_compact, Sexpr};

type NaturalKey = Vec<(String, u64)>;

/// Natural sort key: splits ASCII digit runs into numeric values so `R2` precedes `R10`.
fn natural_key(s: &str) -> NaturalKey {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

fn kv(key: &str, val: &str) -> Sexpr {
    Sexpr::List(vec![Sexpr::Atom(key.into()), Sexpr::Str(val.into())])
}

#[derive(Clone)]
struct PadNode<'a> {
    reference: &'a str,
    pin: &'a str,
    pin_function: Option<&'a str>,
    pin_type: Option<&'a str>,
}

/// Export the board's current connectivity (components with footprint, value, user properties,
/// and symbol path; nets with their pads, including single-pad nets and unconnected pads) in
/// the documented native `.net` format, sorted naturally.
pub fn export_netlist(snapshot: &Snapshot) -> String {
    let board = &snapshot.board;

    let mut comps: Vec<&Footprint> = board
        .footprints
        .iter()
        .filter(|f| !f.is_board_only() && !f.reference.starts_with('#') && !f.reference.is_empty())
        .collect();
    comps.sort_by_cached_key(|f| {
        (
            natural_key(&f.reference),
            f.reference.clone(),
            f.symbol_path().to_owned(),
            f.uuid.clone(),
        )
    });

    // Collect pads per net (empty net name = unconnected pads).
    // Deduplicate (reference, pad_number) per footprint; if split pads share a number, keep the
    // first connected pad's info.
    let mut nets: BTreeMap<(NaturalKey, String), Vec<PadNode<'_>>> = BTreeMap::new();
    let mut unconnected: Vec<PadNode<'_>> = Vec::new();

    for fp in &comps {
        let mut seen_pins: BTreeSet<&str> = BTreeSet::new();
        let mut fp_pads: Vec<_> = fp
            .pads
            .iter()
            .filter(|p| !p.number.is_empty())
            .collect();
        fp_pads.sort_by_cached_key(|p| {
            (
                p.net.is_none(),
                natural_key(&p.number),
                p.number.clone(),
            )
        });
        for pad in fp_pads {
            if !seen_pins.insert(pad.number.as_str()) {
                continue;
            }
            let node = PadNode {
                reference: fp.reference.as_str(),
                pin: pad.number.as_str(),
                pin_function: pad
                    .pin_function
                    .as_deref()
                    .filter(|s| !s.is_empty() && *s != "~"),
                pin_type: pad
                    .pin_type
                    .as_deref()
                    .filter(|s| !s.is_empty() && *s != "~"),
            };
            let net_name = board.net_name(pad.net);
            if net_name.is_empty() {
                unconnected.push(node);
            } else {
                nets.entry((natural_key(net_name), net_name.to_owned()))
                    .or_default()
                    .push(node);
            }
        }
    }

    let mut out = String::from("(export (version \"E\")\n");

    // (components ...)
    out.push_str("  (components");
    for fp in &comps {
        let mut nodes = vec![
            Sexpr::Atom("comp".into()),
            kv("ref", &fp.reference),
            kv("value", &fp.value),
            kv("footprint", &fp.lib_id),
        ];
        let mut fields: Vec<(&str, &str)> = fp
            .user_fields()
            .filter(|f| !f.name.starts_with("ticad:"))
            .map(|f| (f.name.as_str(), f.text.as_str()))
            .collect();
        fields.sort_by_cached_key(|(k, _)| (natural_key(k), (*k).to_owned()));
        for (k, v) in fields {
            nodes.push(Sexpr::List(vec![
                Sexpr::Atom("property".into()),
                kv("name", k),
                kv("value", v),
            ]));
        }
        if !fp.symbol_path().is_empty() {
            nodes.push(kv("path", fp.symbol_path()));
        }
        let _ = write!(out, "\n    {}", to_compact(&Sexpr::List(nodes)));
    }
    out.push_str(")\n");

    // (nets ...)
    out.push_str("  (nets");
    if !unconnected.is_empty() {
        write_net_entry(&mut out, "0", "", None, &mut unconnected);
    }
    for (idx, ((_, net_name), mut pad_nodes)) in nets.into_iter().enumerate() {
        let code = (idx + 1).to_string();
        let cs = board.rules.netclasses();
        let net_class = ticad_model::netclass::classes_of(board, &net_name)
            .into_iter()
            .filter_map(|ci| cs.get(ci))
            .map(|c| c.name.as_str())
            .find(|name| !name.is_empty() && *name != "Default");
        write_net_entry(&mut out, &code, &net_name, net_class, &mut pad_nodes);
    }
    out.push_str("))\n");

    out
}

fn write_net_entry(
    out: &mut String,
    code: &str,
    name: &str,
    net_class: Option<&str>,
    nodes: &mut [PadNode<'_>],
) {
    nodes.sort_by_cached_key(|n| {
        (
            natural_key(n.reference),
            n.reference.to_owned(),
            natural_key(n.pin),
            n.pin.to_owned(),
        )
    });
    let mut net_sexpr = vec![
        Sexpr::Atom("net".into()),
        kv("code", code),
        kv("name", name),
    ];
    if let Some(cls) = net_class {
        net_sexpr.push(kv("class", cls));
    }
    for n in nodes.iter() {
        let mut node_sexpr = vec![
            Sexpr::Atom("node".into()),
            kv("ref", n.reference),
            kv("pin", n.pin),
        ];
        if let Some(pf) = n.pin_function {
            node_sexpr.push(kv("pinfunction", pf));
        }
        if let Some(pt) = n.pin_type {
            node_sexpr.push(kv("pintype", pt));
        }
        net_sexpr.push(Sexpr::List(node_sexpr));
    }
    let _ = write!(out, "\n    {}", to_compact(&Sexpr::List(net_sexpr)));
}
