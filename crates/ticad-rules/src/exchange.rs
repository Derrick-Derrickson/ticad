//! Rule-set exchange (REQ_RUL_021): a complete rule set or a chosen subset written to a file, and
//! the plan for reading such a file into another board.
//!
//! The file is an ordinary rules file (see `file`) followed by one comment line per net class the
//! chosen rules depend on: `# ticad: netclass {json}`. KiCad ignores the comment. The JSON holds
//! the class's name, its parameters in nanometres and its patterns.
//!
//! Net groups and component classes are not written. A rule that names a net group or a component
//! class the target lacks is reported on import, and so is a net class the target lacks. Net
//! groups hold nets and pads of the board they are defined on, so they are a limitation of the
//! exchange, not a silent drop (see docs/plan/stages/stage1.md, T1.123).
//!
//! Import never overwrites silently. A rule or class that exists in the target with other values
//! is kept in `Mode::Merge`, and replaced in `Mode::Replace`; either way it is listed as a clash.

use crate::file::{parse_rules_checked, same_rule, write_rules};
use crate::model::{Layout, Rule, RuleSet};
use crate::scope::{net_group_names, wild_eq, Expr};
use serde::{Deserialize, Serialize};
use ticad_model::netgroup::NetGroups;
use ticad_model::{Board, NetClass, Nm};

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

/// The strings a condition names for the property `prop` (`X.prop == 'p'` or `!=`, either side)
/// or for one of the functions `funcs` (`X.func('p')`, the first argument).
fn named_refs(e: &Expr, prop: &str, funcs: &[&str], out: &mut Vec<String>) {
    match e {
        Expr::Bin(l, op, r) => {
            if op == "==" || op == "!=" {
                if let (Expr::Prop(_, n), Expr::Str(s)) | (Expr::Str(s), Expr::Prop(_, n)) =
                    (&**l, &**r)
                {
                    if n == prop {
                        out.push(s.clone());
                    }
                }
            }
            named_refs(l, prop, funcs, out);
            named_refs(r, prop, funcs, out);
        }
        Expr::Call(_, n, args) => {
            if funcs.contains(&n.as_str()) {
                if let Some(Expr::Str(s)) = args.first() {
                    out.push(s.clone());
                }
            }
            args.iter().for_each(|a| named_refs(a, prop, funcs, out));
        }
        Expr::Not(x) => named_refs(x, prop, funcs, out),
        _ => {}
    }
}

/// The net classes a condition names: `A.NetClass == 'x'` or `!=` on either side, `B.NetClass`
/// too, and `hasNetclass('x')` / `hasExactNetclass('x')`. The strings are patterns.
pub fn class_refs(e: &Expr, out: &mut Vec<String>) {
    named_refs(e, "NetClass", &["hasNetclass", "hasExactNetclass"], out)
}

/// The component classes a condition names: `A.ComponentClass == 'x'` and `hasComponentClass`.
fn comp_class_refs(e: &Expr, out: &mut Vec<String>) {
    named_refs(e, "ComponentClass", &["hasComponentClass"], out)
}

/// The references one rule's condition makes. The strings are patterns (see `wild_eq`).
#[derive(Default)]
struct Refs {
    classes: Vec<String>,
    groups: Vec<String>,
    comps: Vec<String>,
}

fn refs(r: &Rule) -> Refs {
    let mut f = Refs::default();
    if let Some(e) = &r.condition {
        class_refs(e, &mut f.classes);
        net_group_names(e, &mut f.groups);
        comp_class_refs(e, &mut f.comps);
    }
    f
}

/// The net classes of `classes` that a pattern matches.
fn classes_of<'a>(pat: &str, classes: &'a [NetClass]) -> Vec<&'a NetClass> {
    classes.iter().filter(|c| wild_eq(pat, &c.name)).collect()
}

/// Whether the target has the net class or classes a pattern names. The built-in `Default`
/// class is always there: every net without a class of its own holds it.
fn has_class(pat: &str, classes: &[NetClass]) -> bool {
    !classes_of(pat, classes).is_empty() || wild_eq(pat, "Default")
}

/// The names of the net groups of a board.
pub fn group_names(ng: &NetGroups) -> Vec<String> {
    ng.groups.iter().map(|g| g.name.clone()).collect()
}

/// The names of the component classes of a board: the classes its footprints belong to (KiCad 9).
pub fn comp_class_names(b: &Board) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in b.footprints.iter() {
        for c in &f.component_class {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
    }
    out
}

fn push_unique(v: &mut Vec<String>, xs: Vec<String>) {
    for x in xs {
        if !v.contains(&x) {
            v.push(x);
        }
    }
}

/// What a selection picks: the rules, the net classes they and the terms need, the net groups and
/// component classes the rules use (not written; the target must have them), and the terms that
/// match nothing.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub rules: Vec<Rule>,
    pub classes: Vec<NetClass>,
    pub groups: Vec<String>,
    pub comps: Vec<String>,
    pub unmatched: Vec<String>,
}

/// Whether a term picks a rule: by its name or kind, by a net class its condition names (a class
/// the board has that the term matches, or the term itself), or by a net group it names.
fn rule_hit(r: &Rule, term: &str, classes: &[NetClass]) -> bool {
    let f = refs(r);
    r.name == term
        || r.kind.as_str() == term
        || f.classes
            .iter()
            .any(|x| x == term || classes_of(x, classes).iter().any(|c| wild_eq(term, &c.name)))
        || f.groups.iter().any(|x| x == term)
}

/// The rules and classes a selection picks. With no terms everything is picked. A term picks a
/// rule by its name or its kind, a net group or net class it names, and a net class by its name
/// or by a wildcard pattern (`zse*`) matched against the class names. A selected rule brings in
/// the net classes its condition names.
pub fn select(rs: &RuleSet, classes: &[NetClass], terms: &[&str]) -> Selection {
    let rules: Vec<Rule> = if terms.is_empty() {
        rs.0.clone()
    } else {
        rs.iter()
            .filter(|r| terms.iter().any(|t| rule_hit(r, t, classes)))
            .cloned()
            .collect()
    };
    let (mut needed, mut groups, mut comps) = (Vec::new(), Vec::new(), Vec::new());
    for r in &rules {
        let f = refs(r);
        needed.extend(f.classes);
        push_unique(&mut groups, f.groups);
        push_unique(&mut comps, f.comps);
    }
    let picked = classes
        .iter()
        .filter(|c| {
            terms.is_empty()
                || terms.iter().any(|t| wild_eq(t, &c.name))
                || needed.iter().any(|p| wild_eq(p, &c.name))
        })
        .cloned()
        .collect();
    let unmatched = terms
        .iter()
        .filter(|t| {
            !classes.iter().any(|c| wild_eq(t, &c.name))
                && !rs.iter().any(|r| rule_hit(r, t, classes))
        })
        .map(|t| t.to_string())
        .collect();
    Selection {
        rules,
        classes: picked,
        groups,
        comps,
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
    /// One message per net class, net group or component class a rule names that the target does
    /// not have.
    pub unresolved: Vec<String>,
    /// Whether the rules or the classes differ from the target's.
    pub changed: bool,
}

/// Plan the import of the exported file `src` into a target with rule set `target`, net classes
/// `classes`, net groups `groups` and component classes `comps` (names). `Err` when the file does
/// not parse.
pub fn plan_import(
    src: &str,
    target: &RuleSet,
    classes: &[NetClass],
    groups: &[String],
    comps: &[String],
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
        let f = refs(r);
        let missing = f
            .classes
            .iter()
            .filter(|x| !has_class(x, &out_classes))
            .map(|x| format!("rule {}: net class {x} is not in the target", r.name))
            .chain(
                f.groups
                    .iter()
                    .filter(|x| !groups.contains(x))
                    .map(|x| format!("rule {}: net group {x} is not in the target", r.name)),
            )
            .chain(
                f.comps
                    .iter()
                    .filter(|x| !comps.iter().any(|c| wild_eq(x, c)))
                    .map(|x| format!("rule {}: component class {x} is not in the target", r.name)),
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
