//! Reader for generic keyword ASCII netlists (a parts section and a nets section).
//!
//! Supported grammar:
//! - Optional header line `*PADS-PCB*`.
//! - Parts section introduced by `*PART*` or `PARTS`, with lines `<ref> <footprint> [<value>]`.
//!   Optional `END_PARTS` closes the section.
//! - Nets section introduced by `*NET*` or `NETS`, containing net headers
//!   `*SIGNAL* <net_name> [<ref>.<pin> ...]`, `SIGNAL <net_name> [<ref>.<pin> ...]`, or
//!   `NET <net_name> [<ref>.<pin> ...]`, followed by lines of whitespace-separated `<ref>.<pin>`
//!   tokens. Optional `END_NETS` closes the section.
//! - Optional `*END*` or `END` terminates the netlist.

use std::collections::{BTreeMap, BTreeSet};

use crate::structure::{NetComp, Netlist};
use crate::{EngineError, R};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Parts,
    Nets,
    Ended,
}

fn strip_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\'')) {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn parse_pin_token(tok: &str, line_no: usize) -> R<(String, String)> {
    let Some((comp_ref, pin)) = tok.split_once('.') else {
        return Err(EngineError(format!(
            "line {line_no}: invalid pin node '{tok}', expected <ref>.<pin>"
        )));
    };
    if comp_ref.is_empty() || pin.is_empty() || pin.contains('.') {
        return Err(EngineError(format!(
            "line {line_no}: invalid pin node '{tok}', expected <ref>.<pin>"
        )));
    }
    Ok((comp_ref.to_owned(), pin.to_owned()))
}

fn parse_part_line(line: &str, line_no: usize) -> R<NetComp> {
    let mut tokens = line.split_whitespace();
    let Some(reference) = tokens.next() else {
        return Err(EngineError(format!("line {line_no}: empty part entry")));
    };
    let Some(footprint) = tokens.next() else {
        return Err(EngineError(format!(
            "line {line_no}: expected '<ref> <footprint> [<value>]' in parts section"
        )));
    };
    let after_ref = line.trim_start()[reference.len()..].trim_start();
    let value_raw = after_ref[footprint.len()..].trim();
    let value = strip_quotes(value_raw).to_owned();
    Ok(NetComp {
        reference: reference.to_owned(),
        value,
        footprint: footprint.to_owned(),
        props: Vec::new(),
        lib: String::new(),
        part: String::new(),
        symbol_path: String::new(),
        group: None,
    })
}

/// Parse a generic keyword ASCII netlist into [`Netlist`].
pub fn parse_ascii(src: &str) -> R<Netlist> {
    let trimmed_all = src.trim_start_matches('\u{feff}');
    let mut section = Section::Header;
    let mut saw_parts = false;
    let mut saw_nets = false;
    let mut current_net: Option<String> = None;
    let mut comps = Vec::new();
    let mut pins: BTreeMap<(String, String), String> = BTreeMap::new();

    for (idx, raw_line) in trimmed_all.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if section == Section::Ended {
            return Err(EngineError(format!(
                "line {line_no}: unexpected content after end marker"
            )));
        }

        if line.eq_ignore_ascii_case("*PADS-PCB*") {
            if section != Section::Header {
                return Err(EngineError(format!(
                    "line {line_no}: unexpected header '*PADS-PCB*' inside section"
                )));
            }
            continue;
        }
        if line.eq_ignore_ascii_case("*PART*") || line.eq_ignore_ascii_case("PARTS") {
            section = Section::Parts;
            saw_parts = true;
            current_net = None;
            continue;
        }
        if line.eq_ignore_ascii_case("END_PARTS") {
            if section != Section::Parts {
                return Err(EngineError(format!(
                    "line {line_no}: unexpected 'END_PARTS' outside parts section"
                )));
            }
            section = Section::Header;
            continue;
        }
        if line.eq_ignore_ascii_case("*NET*") || line.eq_ignore_ascii_case("NETS") {
            section = Section::Nets;
            saw_nets = true;
            current_net = None;
            continue;
        }
        if line.eq_ignore_ascii_case("END_NETS") {
            if section != Section::Nets {
                return Err(EngineError(format!(
                    "line {line_no}: unexpected 'END_NETS' outside nets section"
                )));
            }
            section = Section::Header;
            current_net = None;
            continue;
        }
        if line.eq_ignore_ascii_case("*END*") || line.eq_ignore_ascii_case("END") {
            section = Section::Ended;
            current_net = None;
            continue;
        }

        match section {
            Section::Header => {
                return Err(EngineError(format!(
                    "line {line_no}: unexpected content outside parts or nets section"
                )));
            }
            Section::Parts => {
                comps.push(parse_part_line(line, line_no)?);
            }
            Section::Nets => {
                let mut toks = line.split_whitespace();
                let first = toks.next().unwrap_or("");
                if first.eq_ignore_ascii_case("*SIGNAL*")
                    || first.eq_ignore_ascii_case("SIGNAL")
                    || first.eq_ignore_ascii_case("NET")
                {
                    let Some(net_tok) = toks.next() else {
                        return Err(EngineError(format!(
                            "line {line_no}: expected net name after '{first}'"
                        )));
                    };
                    let net_name = strip_quotes(net_tok);
                    if net_name.is_empty() {
                        return Err(EngineError(format!(
                            "line {line_no}: empty net name after '{first}'"
                        )));
                    }
                    current_net = Some(net_name.to_owned());
                    for pin_tok in toks {
                        let key = parse_pin_token(pin_tok, line_no)?;
                        pins.insert(key, net_name.to_owned());
                    }
                } else {
                    let Some(ref net_name) = current_net else {
                        return Err(EngineError(format!(
                            "line {line_no}: pin node outside of a net definition"
                        )));
                    };
                    for pin_tok in std::iter::once(first).chain(toks) {
                        let key = parse_pin_token(pin_tok, line_no)?;
                        pins.insert(key, net_name.clone());
                    }
                }
            }
            Section::Ended => unreachable!(),
        }
    }

    if !saw_parts && !saw_nets {
        return Err(EngineError(
            "line 1: missing parts or nets section in ASCII netlist".into(),
        ));
    }

    Ok(Netlist {
        comps,
        pins,
        no_connect: BTreeMap::<(String, String), BTreeSet<String>>::new(),
        pin_info: BTreeMap::new(),
        net_classes: BTreeMap::new(),
        design_blocks: BTreeMap::new(),
        source_text: src.to_owned(),
        rules: crate::eco::rules::NetlistRules::default(),
    })
}
