//! Reader for Telesis netlist files (`$PACKAGES`, `$NETS`, `$END`).
//!
//! Supported grammar:
//! - `$PACKAGES`: lines of `<footprint> [! [<part> !] <value>] ; <ref1> [<ref2> ...]`,
//!   with trailing `,` continuing the entry onto the next line.
//! - `$NETS`: lines of `<net_name> ; <ref1>.<pin1> [<ref2>.<pin2> ...]`, with trailing `,`
//!   continuing the entry onto the next line.
//! - `$END`: terminates the netlist.

use std::collections::{BTreeMap, BTreeSet};

use crate::structure::{NetComp, Netlist};
use crate::{EngineError, R};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Before,
    Packages,
    Nets,
    Ended,
}

fn strip_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2
        && ((b[0] == b'"' && b[b.len() - 1] == b'"') || (b[0] == b'\'' && b[b.len() - 1] == b'\''))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn parse_package_record(record: &str, line_no: usize, comps: &mut Vec<NetComp>) -> R<()> {
    let Some((lhs, rhs)) = record.split_once(';') else {
        return Err(EngineError(format!(
            "line {line_no}: expected ';' in $PACKAGES entry"
        )));
    };
    let fields: Vec<&str> = lhs.split('!').map(str::trim).collect();
    let (footprint, part, value) = match fields.as_slice() {
        [fp] => (*fp, "", ""),
        [fp, val] => (*fp, "", *val),
        [fp, pt, val] => (*fp, *pt, *val),
        _ => {
            return Err(EngineError(format!(
                "line {line_no}: too many '!' fields in $PACKAGES entry"
            )));
        }
    };
    if footprint.is_empty() {
        return Err(EngineError(format!(
            "line {line_no}: empty footprint in $PACKAGES entry"
        )));
    }
    let refs: Vec<&str> = rhs
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if refs.is_empty() {
        return Err(EngineError(format!(
            "line {line_no}: expected at least one component reference after ';'"
        )));
    }
    for r in refs {
        comps.push(NetComp {
            reference: r.to_owned(),
            value: strip_quotes(value).to_owned(),
            footprint: strip_quotes(footprint).to_owned(),
            props: Vec::new(),
            lib: String::new(),
            part: strip_quotes(part).to_owned(),
            symbol_path: String::new(),
            group: None,
        });
    }
    Ok(())
}

fn parse_net_record(
    record: &str,
    line_no: usize,
    pins: &mut BTreeMap<(String, String), String>,
) -> R<()> {
    let Some((lhs, rhs)) = record.split_once(';') else {
        return Err(EngineError(format!(
            "line {line_no}: expected ';' in $NETS entry"
        )));
    };
    let net_name = strip_quotes(lhs.trim());
    if net_name.is_empty() {
        return Err(EngineError(format!(
            "line {line_no}: empty net name in $NETS entry"
        )));
    }
    for tok in rhs
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
    {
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
        pins.insert((comp_ref.to_owned(), pin.to_owned()), net_name.to_owned());
    }
    Ok(())
}

fn flush_record(
    section: Section,
    pending: &mut String,
    start_line: usize,
    comps: &mut Vec<NetComp>,
    pins: &mut BTreeMap<(String, String), String>,
) -> R<()> {
    if pending.is_empty() {
        return Ok(());
    }
    let rec = std::mem::take(pending);
    match section {
        Section::Packages => parse_package_record(&rec, start_line, comps),
        Section::Nets => parse_net_record(&rec, start_line, pins),
        Section::Before | Section::Ended => Ok(()),
    }
}

/// Parse a Telesis netlist into [`Netlist`].
pub fn parse_telesis(src: &str) -> R<Netlist> {
    let trimmed_all = src.trim_start_matches('\u{feff}');
    let mut section = Section::Before;
    let mut saw_section = false;
    let mut pending = String::new();
    let mut pending_start_line = 1usize;
    let mut last_line = 1usize;
    let mut comps = Vec::new();
    let mut pins: BTreeMap<(String, String), String> = BTreeMap::new();

    for (idx, raw_line) in trimmed_all.lines().enumerate() {
        let line_no = idx + 1;
        last_line = line_no;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if section == Section::Ended {
            return Err(EngineError(format!(
                "line {line_no}: unexpected content after $END"
            )));
        }

        if line.starts_with('$') {
            if !pending.is_empty() {
                return Err(EngineError(format!(
                    "line {line_no}: unexpected section '{line}' while continuing entry from line {pending_start_line}"
                )));
            }
            if line.eq_ignore_ascii_case("$PACKAGES") {
                section = Section::Packages;
                saw_section = true;
            } else if line.eq_ignore_ascii_case("$NETS") {
                section = Section::Nets;
                saw_section = true;
            } else if line.eq_ignore_ascii_case("$END") {
                section = Section::Ended;
            } else {
                return Err(EngineError(format!(
                    "line {line_no}: unknown Telesis section '{line}'"
                )));
            }
            continue;
        }

        if section == Section::Before {
            return Err(EngineError(format!(
                "line {line_no}: unexpected content outside $PACKAGES or $NETS"
            )));
        }

        if pending.is_empty() {
            pending_start_line = line_no;
        } else {
            pending.push(' ');
        }

        if let Some(without_comma) = line.strip_suffix(',') {
            pending.push_str(without_comma.trim_end());
            pending.push(',');
        } else {
            pending.push_str(line);
            flush_record(section, &mut pending, pending_start_line, &mut comps, &mut pins)?;
        }
    }

    if !pending.is_empty() {
        return Err(EngineError(format!(
            "line {last_line}: unexpected end of file after continuation ','"
        )));
    }
    if !saw_section {
        return Err(EngineError("line 1: empty Telesis netlist".into()));
    }
    if section != Section::Ended {
        return Err(EngineError(format!(
            "line {last_line}: missing $END in Telesis netlist"
        )));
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
