//! Rule-set exchange (REQ_RUL_021): a complete rule set or a chosen subset written to a file, and
//! the plan for reading such a file into another board.
//!
//! The file is an ordinary rules file (see `file`) followed by one comment line per net class the
//! chosen rules depend on: `# ticad: netclass {json}`. KiCad ignores the comment. The JSON holds
//! the class's name, its parameters in nanometres and its patterns. Net groups are not written:
//! a rule that names a group the target lacks is reported on import.
//!
//! Import never overwrites silently. A rule or class that exists in the target with other values
//! is kept in `Mode::Merge`, and replaced in `Mode::Replace`; either way it is listed as a clash.

use crate::file::{parse_rules_checked, same_rule, write_rules};
use crate::model::{Layout, Rule, RuleSet};
use crate::scope::{net_group_names, Expr};
use serde::{Deserialize, Serialize};
use ticad_model::netgroup::NetGroups;
use ticad_model::{NetClass, Nm};

const TAG: &str = "# ticad: netclass ";

#[derive(Serialize, Deserialize)]
struct ClassFile {
    name: String,
    clearance: Option<Nm>,
    track_width: Option<Nm>,
    via_diameter: Option<Nm>,
    via_drill: Option<Nm>,
    microvia_diameter: Option<Nm>,
    microvia_drill: Option<Nm>,
    diff_pair_width: Option<Nm>,
    diff_pair_gap: Option<Nm>,
    diff_pair_via_gap: Option<Nm>,
    priority: Option<i64>,
    patterns: Vec<String>,
}

impl From<&NetClass> for ClassFile {
    fn from(c: &NetClass) -> ClassFile {
        ClassFile {
            name: c.name.clone(),
            clearance: c.clearance,
            track_width: c.track_width,
            via_diameter: c.via_diameter,
            via_drill: c.via_drill,
            microvia_diameter: c.microvia_diameter,
            microvia_drill: c.microvia_drill,
            diff_pair_width: c.diff_pair_width,
            diff_pair_gap: c.diff_pair_gap,
            diff_pair_via_gap: c.diff_pair_via_gap,
            priority: c.priority,
            patterns: c.patterns.clone(),
        }
    }
}

impl From<ClassFile> for NetClass {
    fn from(c: ClassFile) -> NetClass {
        NetClass {
            name: c.name,
            clearance: c.clearance,
            track_width: c.track_width,
            via_diameter: c.via_diameter,
            via_drill: c.via_drill,
            microvia_diameter: c.microvia_diameter,
            microvia_drill: c.microvia_drill,
            diff_pair_width: c.diff_pair_width,
            diff_pair_gap: c.diff_pair_gap,
            diff_pair_via_gap: c.diff_pair_via_gap,
            priority: c.priority,
            patterns: c.patterns,
        }
    }
}

/// The net classes a condition names: `A.NetClass == 'x'` (either side of the comparison).
pub fn class_refs(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Bin(l, op, r) => {
            if let (Expr::Prop('A', n), Expr::Str(s)) | (Expr::Str(s), Expr::Prop('A', n)) =
                (&**l, &**r)
            {
                if n == "NetClass" && op == "==" {
                    out.push(s.clone());
                }
            }
            class_refs(l, out);
            class_refs(r, out);
        }
        Expr::Call(_, _, args) => args.iter().for_each(|a| class_refs(a, out)),
        Expr::Not(x) => class_refs(x, out),
        _ => {}
    }
}

/// The net classes and net groups a rule's condition names.
fn refs(r: &Rule) -> (Vec<String>, Vec<String>) {
    let (mut classes, mut groups) = (Vec::new(), Vec::new());
    if let Some(e) = &r.condition {
        class_refs(e, &mut classes);
        net_group_names(e, &mut groups);
    }
    (classes, groups)
}

/// The names of the net groups of a board.
pub fn group_names(ng: &NetGroups) -> Vec<String> {
    ng.groups.iter().map(|g| g.name.clone()).collect()
}

/// What a selection picks: the rules, the net classes they and the terms need, the net groups the
/// rules use (not written; the target must have them), and the terms that match nothing.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub rules: Vec<Rule>,
    pub classes: Vec<NetClass>,
    pub groups: Vec<String>,
    pub unmatched: Vec<String>,
}

/// The rules and classes a selection picks. With no terms everything is picked. A term picks a
/// rule by its name or its kind, and a net class or net group by its name (every rule whose
/// condition names it). A selected rule brings in the net classes its condition names.
pub fn select(rs: &RuleSet, classes: &[NetClass], terms: &[&str]) -> Selection {
    let rules: Vec<Rule> = if terms.is_empty() {
        rs.0.clone()
    } else {
        rs.iter()
            .filter(|r| {
                let (c, g) = refs(r);
                terms.iter().any(|t| {
                    r.name == *t
                        || r.kind.as_str() == *t
                        || c.iter().any(|x| x == t)
                        || g.iter().any(|x| x == t)
                })
            })
            .cloned()
            .collect()
    };
    let mut needed: Vec<String> = terms.iter().map(|t| t.to_string()).collect();
    let mut groups: Vec<String> = Vec::new();
    for r in &rules {
        let (c, g) = refs(r);
        needed.extend(c);
        for x in g {
            if !groups.contains(&x) {
                groups.push(x);
            }
        }
    }
    let picked = classes
        .iter()
        .filter(|c| terms.is_empty() || needed.contains(&c.name))
        .cloned()
        .collect();
    let matched = |t: &str| {
        classes.iter().any(|c| c.name == t)
            || rs.iter().any(|r| {
                let (c, g) = refs(r);
                r.name == t
                    || r.kind.as_str() == t
                    || c.iter().any(|x| x == t)
                    || g.iter().any(|x| x == t)
            })
    };
    let unmatched = terms
        .iter()
        .filter(|t| !matched(t))
        .map(|t| t.to_string())
        .collect();
    Selection {
        rules,
        classes: picked,
        groups,
        unmatched,
    }
}

/// The text of a selection: the rules in the usual rules-file form, then one `# ticad: netclass`
/// line per class.
pub fn export_text(sel: &Selection) -> String {
    let mut out = write_rules(&RuleSet(sel.rules.clone(), Layout::default()));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    for c in &sel.classes {
        out.push_str(TAG);
        out.push_str(&serde_json::to_string(&ClassFile::from(c)).expect("a net class is JSON"));
        out.push('\n');
    }
    out
}

/// The net classes an exported file carries.
fn file_classes(src: &str) -> Result<Vec<NetClass>, String> {
    src.lines()
        .filter_map(|l| l.strip_prefix(TAG))
        .map(|j| {
            serde_json::from_str::<ClassFile>(j)
                .map(NetClass::from)
                .map_err(|e| format!("net class line: {e}"))
        })
        .collect()
}

/// How an import treats a name that exists in the target with other values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Keep the target's rule or class and report the clash.
    Merge,
    /// Take the file's rule or class and report the clash.
    Replace,
}

impl std::str::FromStr for Mode {
    type Err = String;
    fn from_str(s: &str) -> Result<Mode, String> {
        match s {
            "merge" => Ok(Mode::Merge),
            "replace" => Ok(Mode::Replace),
            o => Err(format!("import mode '{o}': expected merge or replace")),
        }
    }
}

/// The result of planning an import: the target's rule set and net classes after it, and what
/// the reader must tell the user.
#[derive(Clone, Debug)]
pub struct Plan {
    pub rules: RuleSet,
    pub classes: Vec<NetClass>,
    pub added_rules: usize,
    pub added_classes: usize,
    /// One message per name that exists in the target with other values.
    pub clashes: Vec<String>,
    /// One message per net class or net group a rule names that the target does not have.
    pub unresolved: Vec<String>,
    /// Whether the rules or the classes differ from the target's.
    pub changed: bool,
}

/// Plan the import of the exported file `src` into a target with rule set `target`, net classes
/// `classes` and net groups `groups` (names). `Err` when the file does not parse.
pub fn plan_import(
    src: &str,
    target: &RuleSet,
    classes: &[NetClass],
    groups: &[String],
    mode: Mode,
) -> Result<Plan, String> {
    let (incoming, errors) = parse_rules_checked(src);
    if !errors.is_empty() {
        return Err(format!("rules file: {}", errors.join("; ")));
    }
    let in_classes = file_classes(src)?;
    let mut out_classes = classes.to_vec();
    let mut clashes = Vec::new();
    let mut added_classes = 0;
    for c in in_classes {
        match out_classes.iter().position(|x| x.name == c.name) {
            None => {
                out_classes.push(c);
                added_classes += 1;
            }
            Some(i) if out_classes[i] == c => {}
            Some(i) => match mode {
                Mode::Merge => clashes.push(format!(
                    "net class {} exists in the target with other values: kept",
                    c.name
                )),
                Mode::Replace => {
                    clashes.push(format!("net class {} replaced", c.name));
                    out_classes[i] = c;
                }
            },
        }
    }
    let mut rules = target.0.clone();
    let mut added_rules = 0;
    for r in &incoming {
        match rules.iter().position(|x| x.name == r.name) {
            None => {
                rules.push(r.clone());
                added_rules += 1;
            }
            Some(i) if same_rule(&rules[i], r) => {}
            Some(i) => match mode {
                Mode::Merge => clashes.push(format!(
                    "rule {} exists in the target with other values: kept",
                    r.name
                )),
                Mode::Replace => {
                    clashes.push(format!("rule {} replaced", r.name));
                    rules[i] = r.clone();
                }
            },
        }
    }
    let mut unresolved: Vec<String> = Vec::new();
    for r in &incoming {
        let (c, g) = refs(r);
        let missing = c
            .iter()
            .filter(|x| !out_classes.iter().any(|k| &k.name == *x))
            .map(|x| format!("rule {}: net class {x} is not in the target", r.name))
            .chain(
                g.iter()
                    .filter(|x| !groups.contains(x))
                    .map(|x| format!("rule {}: net group {x} is not in the target", r.name)),
            );
        for m in missing {
            if !unresolved.contains(&m) {
                unresolved.push(m);
            }
        }
    }
    let changed = rules != target.0 || out_classes != classes;
    Ok(Plan {
        rules: RuleSet(rules, target.1.clone()),
        classes: out_classes,
        added_rules,
        added_classes,
        clashes,
        unresolved,
        changed,
    })
}
