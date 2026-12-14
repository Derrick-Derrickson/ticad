//! Rule exchange family: `rules.export` writes the rule set or a chosen subset to a rules file,
//! `rules.import` reads such a file into the open board as one commit (REQ_RUL_021). Import never
//! overwrites silently: clashes and references the board cannot satisfy are in the reply.

use super::object::{resolve, Target};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::{ItemRef, Op};
use ticad_engine::command::{Params, Value};
use ticad_engine::structure::NetclassSettings;
use ticad_engine::{Engine, Reply};
use ticad_geom::{CopperIndex, CopperItem, ItemRef as GeomRef};
use ticad_model::board::Board;
use ticad_model::diffpair::define_pair;
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, Reference};
use ticad_model::reflect::Value as Reflect;
use ticad_model::units::Nm;
use ticad_model::{to_mm, LayerId};
use ticad_rules::exchange::{
    comp_class_names, export_text, group_names, plan_import, select, Mode,
};
use ticad_rules::groups::within_tolerance;
use ticad_rules::pairs::ObjectType;
use ticad_rules::pinpair::define as define_pin_pair;
use ticad_rules::precedence;
use ticad_rules::sets::{Assignee, RuleSets, SetValues};
use ticad_rules::resolver::copper_subject;
use ticad_rules::trace::{Considered, LayerTrace, Reject, Resolved, Step, Verdict};
use ticad_rules::{
    write_rules, Expr, LayerSel, LayerValues, MinOptMax, Resolver, Rule, RuleKind, RuleSet, Severity,
};

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn text(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

fn export(e: &Engine, file: &str, select_terms: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let rs = RuleSet::parse(&b.custom_rules);
    let terms: Vec<&str> = select_terms.split_whitespace().collect();
    let sel = select(&rs, b.rules.netclasses(), &terms);
    if !sel.unmatched.is_empty() {
        return Err(format!(
            "no rule, net class or net group named {}",
            sel.unmatched.join(", ")
        ));
    }
    std::fs::write(file, export_text(&sel)).map_err(|x| format!("{file}: {x}"))?;
    let mut msg = format!(
        "exported {} rule(s) and {} net class(es) to {file}",
        sel.rules.len(),
        sel.classes.len()
    );
    if !sel.groups.is_empty() {
        msg.push_str(&format!(
            "; the rules use net group(s) {} that the file does not carry",
            sel.groups.join(", ")
        ));
    }
    if !sel.comps.is_empty() {
        msg.push_str(&format!(
            "; the rules use component class(es) {} that the file does not carry",
            sel.comps.join(", ")
        ));
    }
    Ok(msg)
}

fn import(e: &mut Engine, file: &str, mode: &str) -> Result<String, String> {
    let mode: Mode = mode.parse()?;
    let src = std::fs::read_to_string(file).map_err(|x| format!("{file}: {x}"))?;
    let plan = {
        let b = e.board().map_err(|x| x.0)?;
        let rs = RuleSet::parse(&b.custom_rules);
        plan_import(
            &src,
            &rs,
            b.rules.netclasses(),
            &group_names(&b.net_groups),
            &comp_class_names(b),
            mode,
        )?
    };
    if plan.changed {
        let net_to_class = e.board().map_err(|x| x.0)?.rules.net_to_class().clone();
        let ops = vec![
            Op::SetSetting {
                path: "rules.custom_text".into(),
                value: Reflect::Str(ticad_rules::write_rules(&plan.rules)),
            },
            Op::SetNetclasses {
                classes: plan.classes.clone(),
                net_to_class,
            },
        ];
        // Inside the command's scope the entry takes the command's title ("Import rules:
        // rules.import ...", which names the file), so the ops are applied without a name.
        e.apply(ops).map_err(|x| x.0)?;
    }
    let mut msg = format!(
        "imported {} rule(s) and {} net class(es) from {file}",
        plan.added_rules, plan.added_classes
    );
    for c in plan.clashes.iter().chain(plan.unresolved.iter()) {
        msg.push('\n');
        msg.push_str(c);
    }
    Ok(msg)
}

/// The kind a rule of this name sets; unknown names are refused.
fn kind_named(name: &str) -> Result<RuleKind, String> {
    match name.parse::<RuleKind>() {
        Ok(RuleKind::Other(_)) | Err(_) => Err(format!("rule.add: unknown rule kind {name}")),
        Ok(k) => Ok(k),
    }
}

/// The condition of a rule: the two scopes joined with `&&`. Each scope is parsed on its own, so
/// a bad one is refused with its argument name (`scope_a` or `scope_b`) and its position in the
/// text the user typed, and the rejection does not depend on the joined text. `-` stands for an
/// empty scope.
fn condition_of(scope_a: &str, scope_b: &str) -> Result<Option<Expr>, String> {
    let mut parts = Vec::new();
    for (arg, scope) in [("scope_a", scope_a), ("scope_b", scope_b)] {
        if scope.is_empty() || scope == "-" {
            continue;
        }
        Expr::parse(scope).map_err(|m| format!("rule.add: {arg}: {m}"))?;
        parts.push(format!("({scope})"));
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Expr::parse(&parts.join(" && ")).map(Some).map_err(|m| format!("rule.add: scope: {m}"))
}

/// The choices of a placement rule (`allowed_side`: top or bottom; `allowed_rotation`: angles in
/// degrees), from words separated by spaces or commas.
fn choices_of(kind: &RuleKind, words: &str) -> Result<Vec<String>, String> {
    let list: Vec<String> = words.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).map(str::to_owned).collect();
    if list.is_empty() {
        return Err(format!("rule.add: {} needs at least one choice", kind.as_str()));
    }
    for w in &list {
        let ok = match kind {
            RuleKind::AllowedSide => w == "top" || w == "bottom",
            _ => w.parse::<f64>().is_ok(),
        };
        if !ok {
            return Err(format!("rule.add: {w} is not a choice for {}", kind.as_str()));
        }
    }
    Ok(list)
}

/// The values of a rule from words `min=0.2 opt=0.3 max=0.5` (mm); a bare number is the minimum.
fn values_of(words: &str) -> Result<MinOptMax, String> {
    let mut v = MinOptMax::default();
    for w in words.split_whitespace() {
        let (key, num) = w.split_once('=').unwrap_or(("min", w));
        let mm: f64 = num.trim_end_matches("mm").parse().map_err(|_| format!("rule.add: {w} is not a length in mm"))?;
        let slot = match key {
            "min" => &mut v.min,
            "opt" => &mut v.opt,
            "max" => &mut v.max,
            _ => return Err(format!("rule.add: {key} is not min, opt or max")),
        };
        *slot = Some(ticad_model::units::mm_f64(mm));
    }
    if v == MinOptMax::default() {
        return Err("rule.add: give at least one value (min=0.2 or 0.2)".into());
    }
    Ok(v)
}

/// Replace the rule file text with `rs`, as one undoable commit.
fn set_rules(e: &mut Engine, rs: &RuleSet) -> Result<(), String> {
    let text = write_rules(rs);
    e.apply(vec![Op::SetSetting { path: "rules.custom_text".into(), value: Reflect::Str(text) }]).map_err(|x| x.0)
}

fn rules_of(e: &Engine) -> Result<RuleSet, String> {
    Ok(RuleSet::parse(&e.board().map_err(|x| x.0)?.custom_rules))
}

fn rule_index(rs: &RuleSet, name: &str) -> Result<usize, String> {
    rs.iter().position(|r| r.name == name).ok_or_else(|| format!("no rule named {name}"))
}

fn rule_add(e: &mut Engine, name: &str, kind: &str, scope_a: &str, scope_b: &str, values: &str) -> Result<String, String> {
    let kind = kind_named(kind)?;
    let condition = condition_of(scope_a, scope_b)?;
    // Placement kinds take their allowed sides or rotations as the choices; the others take values.
    let (layer_values, choices) = match kind {
        RuleKind::AllowedSide | RuleKind::AllowedRotation => (LayerValues(Vec::new()), choices_of(&kind, values)?),
        _ => (LayerValues(vec![(LayerSel::Any, values_of(values)?)]), Vec::new()),
    };
    let mut rs = rules_of(e)?;
    if rs.iter().any(|r| r.name == name) {
        return Err(format!("rule.add: a rule named {name} exists"));
    }
    let priority = rs.len();
    rs.0.push(Rule {
        name: name.to_owned(),
        kind,
        condition,
        values: layer_values,
        choices,
        message: None,
        severity: Severity::Error,
        enabled: true,
        priority,
    });
    set_rules(e, &rs)?;
    Ok(format!("added rule {name}"))
}

fn rule_remove(e: &mut Engine, name: &str) -> Result<String, String> {
    let mut rs = rules_of(e)?;
    let k = rule_index(&rs, name)?;
    rs.0.remove(k);
    set_rules(e, &rs)?;
    Ok(format!("removed rule {name}"))
}

fn rule_enable(e: &mut Engine, name: &str, state: &str) -> Result<String, String> {
    let on = match state {
        "on" => true,
        "off" => false,
        _ => return Err("rule.enable: state is on or off".into()),
    };
    let mut rs = rules_of(e)?;
    let k = rule_index(&rs, name)?;
    rs.0[k].enabled = on;
    set_rules(e, &rs)?;
    Ok(format!("rule {name} {}", if on { "enabled" } else { "disabled" }))
}

/// Add the net class `class` to every net matching `pattern`; the nets keep the classes they are in.
fn netclass_assign(e: &mut Engine, pattern: &str, class: &str) -> Result<String, String> {
    let n = NetclassSettings { also: vec![pattern.to_owned()], ..Default::default() };
    e.set_netclass(class, &n).map_err(|x| x.0)
}

/// Run `f` on a copy of the board and commit its pair lists as one step.
fn with_pairs(e: &mut Engine, f: impl FnOnce(&mut ticad_model::Board) -> Result<String, String>) -> Result<String, String> {
    let mut nb = e.board().map_err(|x| x.0)?.clone();
    let msg = f(&mut nb)?;
    e.apply(vec![Op::SetPairs { diff_pairs: nb.diff_pairs, pin_pairs: nb.pin_pairs }]).map_err(|x| x.0)?;
    Ok(msg)
}

fn diffpair_define(e: &mut Engine, name: &str, positive: &str, negative: &str) -> Result<String, String> {
    with_pairs(e, |b| {
        define_pair(b, name, positive, negative).map_err(|x| format!("diffpair.define: {x}"))?;
        Ok(format!("defined differential pair {name}"))
    })
}

/// A pad is written `REF.PAD`, for example `U1.7`.
fn pad_of(t: &str) -> Result<(&str, &str), String> {
    t.split_once('.').ok_or_else(|| format!("pinpair.define: {t} is not REF.PAD"))
}

fn pinpair_define(e: &mut Engine, name: &str, net: &str, from: &str, to: &str) -> Result<String, String> {
    let (from, to) = (pad_of(from)?, pad_of(to)?);
    with_pairs(e, |b| {
        define_pin_pair(b, name, net, from, to).map_err(|x| format!("pinpair.define: {x}"))?;
        Ok(format!("defined pin pair {name}"))
    })
}

/// Define the rule set `name` from `key=value` words (clearance, track_width, via_diameter and
/// via_drill, in mm), as one commit on the design settings.
fn ruleset_define(e: &mut Engine, name: &str, values: &str) -> Result<String, String> {
    let mut v = SetValues::default();
    for w in values.split_whitespace() {
        let (k, x) = w.split_once('=').ok_or_else(|| format!("ruleset.define: '{w}' is not key=value"))?;
        let mm: f64 = x.parse().ok().filter(|f: &f64| f.is_finite() && *f >= 0.0).ok_or_else(|| format!("ruleset.define: {k}: '{x}' is not a length in mm"))?;
        let nm = Some(ticad_model::mm_f64(mm));
        match k {
            "clearance" => v.clearance = nm,
            "track_width" => v.track_width = nm,
            "via_diameter" => v.via_diameter = nm,
            "via_drill" => v.via_drill = nm,
            _ => return Err(format!("ruleset.define: unknown value '{k}' (clearance, track_width, via_diameter, via_drill)")),
        }
    }
    let mut sets = RuleSets::of_board(e.board().map_err(|x| x.0)?);
    sets.add(name, v).map_err(|x| format!("ruleset.define: {x:?}"))?;
    e.apply(vec![Op::SetSetting { path: "rules.sets".into(), value: Reflect::Str(sets.to_text()) }]).map_err(|x| x.0)?;
    Ok(format!("defined rule set {name}"))
}

/// Assign the rule set `set` to a net (`net:NAME`) or a net class (`class:NAME`), replacing that
/// target's previous set; `-` as the set removes the assignment.
fn ruleset_assign(e: &mut Engine, set: &str, target: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let who = match target.split_once(':') {
        Some(("net", n)) if b.net(n).is_some() => Assignee::Net(n.to_owned()),
        Some(("net", n)) => return Err(format!("ruleset.assign: no net named {n}")),
        Some(("class", c)) if b.rules.netclasses().iter().any(|k| k.name == c) => Assignee::Class(c.to_owned()),
        Some(("class", c)) => return Err(format!("ruleset.assign: no net class named {c}")),
        _ => return Err(format!("ruleset.assign: '{target}' is not net:NAME or class:NAME")),
    };
    let mut sets = RuleSets::of_board(b);
    if set == "-" {
        sets.unassign(&who);
    } else {
        sets.assign(who, set).map_err(|x| format!("ruleset.assign: {x:?}"))?;
    }
    e.apply(vec![Op::SetSetting { path: "rules.sets".into(), value: Reflect::Str(sets.to_text()) }]).map_err(|x| x.0)?;
    Ok(format!("assigned rule set {set} to {target}"))
}

/// A net group from comma-separated members, each a net name or a differential pair name.
fn netgroup_define(e: &mut Engine, name: &str, members: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    if b.net_groups.group(name).is_some() {
        return Err(format!("netgroup.define: a group named {name} exists"));
    }
    let mut list = Vec::new();
    for m in members.split(',').filter(|m| !m.is_empty()) {
        if b.net(m).is_some() {
            list.push(Member::Net(m.to_owned()));
        } else if b.diff_pairs.iter().any(|p| p.name == m) {
            list.push(Member::DiffPair(m.to_owned()));
        } else {
            return Err(format!("netgroup.define: no net or differential pair named {m}"));
        }
    }
    let mut groups = b.net_groups.clone();
    groups.groups.push(NetGroup { name: name.to_owned(), members: list });
    e.apply(vec![Op::SetNetGroups(groups)]).map_err(|x| x.0)?;
    Ok(format!("defined net group {name}"))
}

/// The object type a clearance cell names (REQ_RUL_031), or the list of the names that are valid.
fn object_type_named(cmd: &str, name: &str) -> Result<(), String> {
    if ObjectType::parse(name).is_some() {
        return Ok(());
    }
    let names: Vec<&str> = ObjectType::ALL.iter().map(|t| t.as_str()).collect();
    Err(format!("{cmd}: {name} is not an object type ({})", names.join(", ")))
}

/// Whether the cells `(x, y)` and `(a, b)` name the same unordered pair of object types.
fn same_pair(x: &str, y: &str, a: &str, b: &str) -> bool {
    (x == a && y == b) || (x == b && y == a)
}

/// Replace the object-pair clearance table as one undoable commit (REQ_RUL_031).
fn set_pair_table(e: &mut Engine, pairs: &[(String, String, Nm)]) -> Result<(), String> {
    let text = serde_json::to_string(pairs).map_err(|x| x.to_string())?;
    e.apply(vec![Op::SetSetting { path: "rules.clearance_pairs".into(), value: Reflect::Str(text) }]).map_err(|x| x.0)
}

/// Set the clearance between object types `a` and `b` to `clearance` (a length), replacing the
/// cell the unordered pair already has.
fn clearance_set_pair(e: &mut Engine, a: &str, b: &str, clearance: Nm) -> Result<String, String> {
    object_type_named("clearance.set_pair", a)?;
    object_type_named("clearance.set_pair", b)?;
    if clearance < 0 {
        return Err("clearance.set_pair: the clearance cannot be negative".into());
    }
    let mut pairs = e.board().map_err(|x| x.0)?.rules.clearance_pairs.clone();
    pairs.retain(|(x, y, _)| !same_pair(x, y, a, b));
    pairs.push((a.to_owned(), b.to_owned(), clearance));
    set_pair_table(e, &pairs)?;
    Ok(format!("clearance between {a} and {b} set to {} mm", to_mm(clearance)))
}

/// Remove the clearance cell of the unordered pair `a`, `b`; the board default applies again.
fn clearance_clear_pair(e: &mut Engine, a: &str, b: &str) -> Result<String, String> {
    object_type_named("clearance.clear_pair", a)?;
    object_type_named("clearance.clear_pair", b)?;
    let mut pairs = e.board().map_err(|x| x.0)?.rules.clearance_pairs.clone();
    let before = pairs.len();
    pairs.retain(|(x, y, _)| !same_pair(x, y, a, b));
    if pairs.len() == before {
        return Err(format!("clearance.clear_pair: no clearance is set between {a} and {b}"));
    }
    set_pair_table(e, &pairs)?;
    Ok(format!("cleared the clearance between {a} and {b}"))
}

/// A measure word as its matched-group measure (`length` or `delay`).
fn measure_named(cmd: &str, name: &str) -> Result<Measure, String> {
    match name {
        "length" => Ok(Measure::Length),
        "delay" => Ok(Measure::Delay),
        _ => Err(format!("{cmd}: the measure is length or delay, not {name}")),
    }
}

/// A number of a measure's unit as the stored value: millimetres for a length (nanometres), and
/// picoseconds for a delay.
fn measured(cmd: &str, m: Measure, text: &str) -> Result<i64, String> {
    let v: f64 = text.trim().parse().ok().filter(|v: &f64| v.is_finite()).ok_or_else(|| format!("{cmd}: {text} is not a number"))?;
    Ok(match m {
        Measure::Length => ticad_model::mm_f64(v),
        Measure::Delay => v.round() as i64,
    })
}

/// A value of a measure for display: millimetres or picoseconds.
fn shown(m: Measure, v: i64) -> String {
    match m {
        Measure::Length => format!("{} mm", to_mm(v)),
        Measure::Delay => format!("{v} ps"),
    }
}

/// Define or change the matched group of the net group `group` (REQ_RTE_069): the measure, the
/// reference (`longest`, or a value of the measure) and the tolerance of the measure. One commit.
fn matched_set(e: &mut Engine, group: &str, measure: &str, reference: &str, tolerance: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    if b.net_groups.group(group).is_none() {
        return Err(format!("matched.set: no net group named {group}"));
    }
    let m = measure_named("matched.set", measure)?;
    let reference = if reference == "longest" { Reference::Longest } else { Reference::Target(measured("matched.set", m, reference)?) };
    let tol = measured("matched.set", m, tolerance)?;
    if tol < 0 {
        return Err("matched.set: the tolerance cannot be negative".into());
    }
    let cell = MatchedGroup { group: group.to_owned(), measure: m, reference, tolerance: tol };
    let mut groups = b.net_groups.clone();
    match groups.matched.iter().position(|x| x.group == group) {
        Some(k) => groups.matched[k] = cell,
        None => groups.matched.push(cell),
    }
    e.apply(vec![Op::SetNetGroups(groups)]).map_err(|x| x.0)?;
    Ok(format!("matched group {group} set: {measure} within {} of the reference", shown(m, tol)))
}

/// Delete the matched group of the net group `group`; the net group itself stays. One commit.
fn matched_delete(e: &mut Engine, group: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let mut groups = b.net_groups.clone();
    let k = groups.matched.iter().position(|x| x.group == group).ok_or_else(|| format!("matched.delete: no matched group for {group}"))?;
    groups.matched.remove(k);
    e.apply(vec![Op::SetNetGroups(groups)]).map_err(|x| x.0)?;
    Ok(format!("deleted the matched group of {group}"))
}

/// Report, for each given value of the matched group's measure, whether it is within the group's
/// tolerance (`within_tolerance`). The values are the members' lengths in mm or delays in ps; the
/// measuring of the board is not done here.
fn matched_check(e: &Engine, group: &str, values: &str) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let m = b.net_groups.matched.iter().find(|x| x.group == group).ok_or_else(|| format!("matched.check: no matched group for {group}"))?;
    let vals = values.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| measured("matched.check", m.measure, s)).collect::<Result<Vec<i64>, String>>()?;
    let within = within_tolerance(m, &vals);
    if within.is_empty() {
        return Err("matched.check: give at least one value".into());
    }
    let reference = match m.reference {
        Reference::Longest => vals.iter().copied().max().unwrap_or_default(),
        Reference::Target(t) => t,
    };
    let mut out = format!("matched group {group}: reference {}, tolerance {}", shown(m.measure, reference), shown(m.measure, m.tolerance));
    for (k, (v, ok)) in vals.iter().zip(&within).enumerate() {
        out.push_str(&format!("\nmember {}: {} {}", k + 1, shown(m.measure, *v), if *ok { "within" } else { "outside" }));
    }
    Ok(out)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("rules.export", "Export Rules");
    s.description = "Write the complete rule set, or only the rules and net classes that the words in `select` name (a rule name, a rule kind, a net class or a net group), to the rules file `file` together with the net classes they depend on.".into();
    s.menu = Some("File/Export rules".into());
    s.keywords = ["rules", "export", "subset", "netclass", "copy"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.params = vec![ParamSpec::required("file", ParamType::Text), text("select")];
    s.example = Some("rules.export /tmp/zse.kicad_dru zse_50R_outer zse_50r".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            done(export(
                e,
                p.str("file").unwrap_or_default(),
                p.str("select").unwrap_or_default(),
            ))
        }),
    )?;

    let mut s = CommandSpec::new("rules.import", "Import Rules");
    s.description = "Read the rules file `file` into the open board as one undoable commit, keeping the board's own rules on a name clash unless `mode` is replace, and listing clashes and missing net classes or groups in the reply.".into();
    s.menu = Some("File/Import rules".into());
    s.keywords = ["rules", "import", "subset", "netclass", "paste"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.params = vec![
        ParamSpec::required("file", ParamType::Text),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("merge".into())),
    ];
    s.example = Some("rules.import /tmp/zse.kicad_dru replace".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            done(import(
                e,
                p.str("file").unwrap_or_default(),
                p.str("mode").unwrap_or("merge"),
            ))
        }),
    )?;
    let mut s = CommandSpec::new("rules.explain_clearance", "Explain Clearance");
    s.description = "Explain the clearance between copper items `a` and `b` on each shared layer, with the value, its source, the precedence levels in order and the rules considered with why each lost.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["clearance", "explain", "rule", "inspect", "why", "resolution"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("a", ParamType::Text).doc("First copper item: a reference and pad such as U3.7, a UUID or a name."),
        ParamSpec::required("b", ParamType::Text).doc("Second copper item, same forms as `a`."),
        text("layer").doc("Layer name such as F.Cu; empty for every layer the two items share."),
        limit_param(),
    ];
    s.example = Some("rules.explain_clearance U1.1 R2.1 F.Cu 5".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            done(explain_clearance(e, p.str("a").unwrap_or_default(), p.str("b").unwrap_or_default(), p.str("layer").unwrap_or_default(), limit_of(p)))
        }),
    )?;

    let mut s = CommandSpec::new("rules.explain_item", "Explain Rules of an Item");
    s.description = "List every design rule that applies to one copper object, with its resolved minimum, preferred and maximum value, the rule or default that set each and the custom rules considered for it.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["rules", "explain", "item", "constraints", "inspect", "applicable"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("target", ParamType::Text).doc("The object: a UUID, a reference such as U3, a pad such as U3.7, a name or a track or via UUID."),
        text("kind").doc("Rule kind to keep, such as clearance, track_width or hole_size; empty for every kind."),
        text("layer").doc("Layer name for layer-dependent values; empty for none."),
        limit_param(),
    ];
    s.example = Some("rules.explain_item U1.1 clearance F.Cu".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            done(explain_item(e, p.str("target").unwrap_or_default(), p.str("kind").unwrap_or_default(), p.str("layer").unwrap_or_default(), limit_of(p)))
        }),
    )?;

    let mut s = CommandSpec::new("rules.precedence", "Show Rule Precedence");
    s.description = "Print the order in which clearance rules take precedence, highest first, from the object override down to the board minimum.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["precedence", "order", "priority", "rules", "explain"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.example = Some("rules.precedence".into());
    reg.register(s, Box::new(|_: &mut Engine, _: &Params| Reply::text(precedence::describe())))?;

    let hl = reg.highlight();
    let mut s = CommandSpec::new("rule.preview_scope", "Preview Rule Scope");
    s.description = "Highlight the objects a rule's scope matches, given a rule name or a condition expression, and reply with their count by kind.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["rule", "scope", "condition", "preview", "matches", "highlight", "query"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.long = true;
    s.params = vec![ParamSpec::required("scope", ParamType::Text)
        .rest()
        .doc("A custom rule's name, or a condition such as A.NetClass == 'Power'.")];
    s.example = Some("rule.preview_scope A.NetClass == 'Power'".into());
    reg.register(s, Box::new(move |e: &mut Engine, p| done(preview_scope(e, &hl, p.str("scope").unwrap_or_default()))))?;

    let mut s = CommandSpec::new("rule.unreachable", "List Rules Matching Nothing");
    s.description = "List the enabled custom rules whose scope matches no object on the board, with their conditions.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["rule", "unreachable", "unused", "scope", "matches", "nothing", "dead"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.long = true;
    s.example = Some("rule.unreachable".into());
    reg.register(s, Box::new(|e: &mut Engine, _: &Params| done(unreachable_rules(e))))?;
    register_edits(reg)
}

/// `rule.preview_scope`: highlight what `scope` (a rule name or a condition) matches and count it
/// (REQ_RUL_020).
fn preview_scope(e: &mut Engine, hl: &crate::highlight::HighlightHandle, scope: &str) -> Result<String, String> {
    let scope = scope.trim();
    if scope.is_empty() {
        return Err("rule.preview_scope: give a rule name or a condition such as A.NetClass == 'Power'".into());
    }
    let rules = rules_of(e)?;
    let (label, expr) = match rules.iter().find(|r| r.name == scope) {
        Some(r) => (format!("rule '{scope}'"), r.condition.clone()),
        None => {
            let expr = ticad_rules::scope::Expr::parse_located(scope)
                .map_err(|x| format!("rule.preview_scope: no rule is named '{scope}', and as a condition: {} (at character {})", x.message, x.position + 1))?;
            (format!("scope {scope}"), Some(expr))
        }
    };
    let (snap, found) = e.scope_matches(expr.as_ref()).map_err(|x| x.0)?;
    let b = &snap.board;
    hl.set_items(found.iter().filter_map(|id| ticad_rules::matches::uuid_of(b, *id)).map(str::to_owned));
    let mut by_kind: std::collections::BTreeMap<&str, usize> = Default::default();
    for id in &found {
        *by_kind.entry(id.kind.name()).or_default() += 1;
    }
    let kinds: Vec<String> = by_kind.iter().map(|(k, n)| format!("{n} {k}")).collect();
    Ok(match found.len() {
        0 => format!("{label} matches no object; highlight cleared"),
        n => format!("{label} matches {n} object{} ({}), highlighted", if n == 1 { "" } else { "s" }, kinds.join(", ")),
    })
}

/// `rule.unreachable`: the enabled rules whose scope matches nothing (REQ_RUL_018).
fn unreachable_rules(e: &mut Engine) -> Result<String, String> {
    let snap = e.snapshot().map_err(|x| x.0)?;
    let found = e.unreachable_rules_at(&snap).map_err(|x| x.0)?;
    if found.is_empty() {
        return Ok("every enabled rule matches at least one object".into());
    }
    let mut out = format!("{} {} no object:", found.len(), if found.len() == 1 { "rule matches" } else { "rules match" });
    for u in &found {
        out.push_str(&format!("\n{}: {}", u.name, u.condition));
    }
    Ok(out)
}

/// The text argument `k` of a command (empty when absent).
fn arg(p: &ticad_engine::command::Params, k: &str) -> String {
    p.str(k).unwrap_or_default().to_owned()
}

/// The rule, net class, pair and group commands (REQ_RUL_010 to REQ_RUL_039).
fn register_edits(reg: &mut Registry) -> Result<(), String> {
    let req = |name: &str| ParamSpec::required(name, ParamType::Text);
    let opt = |name: &str, d: &str| ParamSpec::optional(name, ParamType::Text, Value::Text(d.into()));

    let mut s = CommandSpec::new("rule.add", "Add a Rule");
    s.description = "Add the rule `name` of kind `kind` (clearance, track_width, diff_pair_gap and so on) with the scopes `scope_a` and `scope_b` (`-` for none; both must hold) and the values `values` (min=0.2 opt=0.3 max=0.5 in mm, or a bare number for the minimum), as one undoable edit of the rule file.".into();
    s.menu = Some("Edit/Rules/Add rule".into());
    s.keywords = ["rule", "add", "clearance", "constraint"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("kind"), opt("scope_a", "-"), opt("scope_b", "-"), req("values")];
    s.example = Some("rule.add fine_pitch clearance \"A.NetClass=='fine'\" - \"min=0.1\"".into());
    // Placement kinds: `rule.add top_only allowed_side Reference=='U1' - top` (or `- 0 90 180 270`).
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_add(e, &arg(p, "name"), &arg(p, "kind"), p.str("scope_a").unwrap_or("-"), p.str("scope_b").unwrap_or("-"), &arg(p, "values")))))?;

    let mut s = CommandSpec::new("rule.remove", "Remove a Rule");
    s.description = "Remove the rule `name` from the rule file as one undoable edit.".into();
    s.menu = Some("Edit/Rules/Remove rule".into());
    s.keywords = ["rule", "remove", "delete"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name")];
    s.example = Some("rule.remove fine_pitch".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_remove(e, &arg(p, "name")))))?;

    let mut s = CommandSpec::new("rule.enable", "Enable or Disable a Rule");
    s.description = "Set the rule `name` enabled (`on`) or disabled (`off`) in the rule file.".into();
    s.menu = Some("Edit/Rules/Enable rule".into());
    s.keywords = ["rule", "enable", "disable"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), opt("state", "on")];
    s.example = Some("rule.enable fine_pitch off".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_enable(e, &arg(p, "name"), p.str("state").unwrap_or("on")))))?;

    let mut s = CommandSpec::new("netclass.assign", "Assign Nets to a Net Class");
    s.description = "Add the net class `class` to every net whose name matches `pattern` (a wildcard or a whole-name regular expression), keeping the classes those nets are already in, and create the class when it is missing.".into();
    s.menu = Some("Edit/Net class/Assign pattern".into());
    s.keywords = ["netclass", "assign", "pattern", "class"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("pattern"), req("class")];
    s.example = Some("netclass.assign /DATA-* Bus".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(netclass_assign(e, &arg(p, "pattern"), &arg(p, "class")))))?;

    let mut s = CommandSpec::new("diffpair.define", "Define a Differential Pair");
    s.description = "Define the differential pair `name` from a positive net and a negative net (any two nets).".into();
    s.menu = Some("Edit/Differential pair".into());
    s.keywords = ["diff", "pair", "differential"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("positive"), req("negative")];
    s.example = Some("diffpair.define USB /USB_P /USB_N".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(diffpair_define(e, &arg(p, "name"), &arg(p, "positive"), &arg(p, "negative")))))?;

    let mut s = CommandSpec::new("pinpair.define", "Define a Pin Pair");
    s.description = "Define the pin pair `name` on net `net` between the pads `from` and `to`, each written REF.PAD (for example U1.7).".into();
    s.menu = Some("Edit/Pin pair".into());
    s.keywords = ["pin", "pair", "pinpair"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("net"), req("from"), req("to")];
    s.example = Some("pinpair.define clk_pads CLK U1.7 R3.1".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(pinpair_define(e, &arg(p, "name"), &arg(p, "net"), &arg(p, "from"), &arg(p, "to")))))?;

    let mut s = CommandSpec::new("ruleset.define", "Define a Rule Set");
    s.description = "Define the named rule set `name` from `values`, words like `clearance=0.2 track_width=0.3` (also via_diameter and via_drill, in mm), for nets and net classes to use once assigned with ruleset.assign.".into();
    s.menu = Some("Edit/Rules/Define rule set".into());
    s.keywords = ["rule", "set", "ruleset", "define"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("values")];
    s.example = Some("ruleset.define fine \"clearance=0.15 track_width=0.15\"".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(ruleset_define(e, &arg(p, "name"), &arg(p, "values")))))?;

    let mut s = CommandSpec::new("ruleset.assign", "Assign a Rule Set to a Net or Net Class");
    s.description = "Assign the rule set `set` to `target`, written net:NAME or class:NAME, replacing the set that target had (`-` as the set removes the assignment), by reference so that editing the set changes every assignee.".into();
    s.menu = Some("Edit/Rules/Assign rule set".into());
    s.keywords = ["rule", "set", "ruleset", "assign"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("set"), req("target")];
    s.example = Some("ruleset.assign fine class:Default".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(ruleset_assign(e, &arg(p, "set"), &arg(p, "target")))))?;

    let mut s = CommandSpec::new("netgroup.define", "Define a Net Group");
    s.description = "Define the net group `name` from the comma-separated members `members`, each a net name or a differential pair name.".into();
    s.menu = Some("Edit/Net group".into());
    s.keywords = ["net", "group", "match", "length"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("members")];
    s.example = Some("netgroup.define DDR_DQ /DQ0,/DQ1,/DQ2".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(netgroup_define(e, &arg(p, "name"), &arg(p, "members")))))?;

    let mut s = CommandSpec::new("clearance.set_pair", "Set a Clearance Between Object Types");
    s.description = "Set the clearance between the object types `a` and `b` (track, smd_pad, th_pad, via, zone, hole, text or board_outline) to `mm`, replacing the value that pair had; the order of `a` and `b` does not matter.".into();
    s.menu = Some("Edit/Rules/Clearance pairs".into());
    s.keywords = ["clearance", "pair", "matrix", "object", "type", "rule"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("a"), req("b"), ParamSpec::required("mm", ParamType::Length).unit("mm")];
    s.example = Some("clearance.set_pair via track 0.3mm".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let clearance = p.length("mm").unwrap_or_default();
            done(clearance_set_pair(e, &arg(p, "a"), &arg(p, "b"), clearance))
        }),
    )?;

    let mut s = CommandSpec::new("clearance.clear_pair", "Clear a Clearance Between Object Types");
    s.description = "Remove the clearance set between the object types `a` and `b`, so that the board default applies to that pair again.".into();
    s.menu = Some("Edit/Rules/Clearance pairs".into());
    s.keywords = ["clearance", "pair", "matrix", "clear", "remove", "rule"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("a"), req("b")];
    s.example = Some("clearance.clear_pair via track".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(clearance_clear_pair(e, &arg(p, "a"), &arg(p, "b")))))?;

    let mut s = CommandSpec::new("matched.set", "Set a Matched Group");
    s.description = "Define or change the matched group of the net group `group`: `measure` is length or delay, `reference` is longest or a value the members are held to, and `tolerance` is the allowed difference (mm for a length, ps for a delay).".into();
    s.menu = Some("Edit/Net group/Matched group".into());
    s.keywords = ["matched", "group", "length", "delay", "skew", "tolerance", "match"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("group"), req("measure"), req("reference"), req("tolerance")];
    s.example = Some("matched.set DDR_DQ length longest 0.5".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| done(matched_set(e, &arg(p, "group"), &arg(p, "measure"), &arg(p, "reference"), &arg(p, "tolerance")))),
    )?;

    let mut s = CommandSpec::new("matched.delete", "Delete a Matched Group");
    s.description = "Delete the matched group of the net group `group`; the net group itself is kept.".into();
    s.menu = Some("Edit/Net group/Matched group".into());
    s.keywords = ["matched", "group", "delete", "remove", "tolerance"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("group")];
    s.example = Some("matched.delete DDR_DQ".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(matched_delete(e, &arg(p, "group")))))?;

    let mut s = CommandSpec::new("matched.check", "Check Values Against a Matched Group");
    s.description = "Report, for each comma-separated value (mm for a length group, ps for a delay group), whether it lies within the tolerance of the matched group `group`.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["matched", "group", "check", "tolerance", "length", "skew"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.params = vec![req("group"), req("values")];
    s.example = Some("matched.check DDR_DQ 10.0,10.4,9.0".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(matched_check(e, &arg(p, "group"), &arg(p, "values")))))
}

/// Most rules listed per layer or per kind by the explain commands (`limit`, default 10).
fn limit_param() -> ParamSpec {
    ParamSpec::optional("limit", ParamType::Int, Value::Int(10)).doc("Most custom rules listed per layer or per rule kind (default 10); the rest are counted.")
}

fn limit_of(p: &Params) -> usize {
    p.int("limit").unwrap_or(10).max(0) as usize
}

/// The item a target names; the design settings are not an object a rule applies to.
fn item_ref(b: &Board, t: &str) -> Result<ItemRef, String> {
    match resolve(b, t)? {
        Target::Object(r) => Ok(r),
        Target::Design => Err("design: the design settings are not an object that rules apply to".into()),
        Target::Rule(_) => Err(format!("{t}: a rule object is not an item that rules apply to")),
        Target::Layer(_) => Err("stack: a stack layer is not an object that rules apply to".into()),
    }
}

/// The uuid of a copper entry's item, read through the geometry index's own references.
fn copper_uuid(b: &Board, it: GeomRef) -> Option<&str> {
    Some(match it {
        GeomRef::Track(i) => b.tracks.nth(i as usize)?.uuid.as_str(),
        GeomRef::Via(i) => b.vias.nth(i as usize)?.uuid.as_str(),
        GeomRef::Pad { fp, pad } => b.footprints.nth(fp as usize)?.pads.get(pad as usize)?.uuid.as_str(),
        GeomRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize)?.uuid.as_str(),
        GeomRef::Graphic(i) => b.graphics.nth(i as usize)?.uuid.as_str(),
        GeomRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?.uuid.as_str(),
        GeomRef::Text(t) => b.texts.nth(t as usize)?.uuid.as_str(),
        GeomRef::Barcode(i) => b.barcodes.nth(i as usize)?.uuid.as_str(),
        GeomRef::FpBarcode { fp, idx } => b.footprints.nth(fp as usize)?.barcodes.get(idx as usize)?.uuid.as_str(),
        GeomRef::Footprint(fp) => b.footprints.nth(fp as usize)?.uuid.as_str(),
    })
}

/// The copper entry of an item, `None` when the item has no copper.
fn copper<'a>(b: &Board, idx: &'a CopperIndex, r: &ItemRef) -> Option<&'a CopperItem> {
    idx.items.iter().find(|c| copper_uuid(b, c.item) == Some(r.uuid.as_str()))
}

/// A layer name given to an explain command; empty means no layer.
fn layer_arg(e: &Engine, s: &str) -> Result<Option<LayerId>, String> {
    if s.is_empty() {
        return Ok(None);
    }
    e.layer(s).map(Some).map_err(|x| x.0)
}

fn mm_text(v: Option<Nm>) -> String {
    v.map_or_else(|| "-".to_owned(), |n| format!("{} mm", to_mm(n)))
}

fn reject_text(r: Reject) -> &'static str {
    match r {
        Reject::Disabled => "rule disabled",
        Reject::Layer => "sets no value on this layer",
        Reject::NoValue => "sets no value for this kind",
        Reject::Scope => "scope does not match",
        Reject::LowerPriority => "a later rule in priority order wins",
    }
}

/// The precedence levels of one resolution, in order, each with its value and whether it was used.
fn step_lines(out: &mut String, steps: &[Step]) {
    for (i, s) in steps.iter().enumerate() {
        let value = s.value.map_or_else(|| "no value".to_owned(), |v| format!("{} mm", to_mm(v)));
        let used = if s.applied { "used" } else { "not used" };
        out.push_str(&format!("\n    {}. {}: {value}, {used}", i + 1, s.level.name()));
    }
}

/// The rules considered, one line each with its verdict, at most `limit` of them.
fn considered_lines(out: &mut String, considered: &[Considered], limit: usize) {
    out.push_str("\n  rules considered:");
    if considered.is_empty() {
        out.push_str(" none");
    }
    for c in considered.iter().take(limit) {
        let verdict = match &c.verdict {
            Verdict::Applied => "applied".to_owned(),
            Verdict::Rejected(r) => format!("rejected: {}", reject_text(*r)),
        };
        out.push_str(&format!("\n    {}: {verdict}", c.rule));
    }
    if considered.len() > limit {
        out.push_str(&format!("\n    ... {} more", considered.len() - limit));
    }
}

fn explain_clearance(e: &Engine, a: &str, c: &str, layer: &str, limit: usize) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let only = layer_arg(e, layer)?;
    let (ra, rc) = (item_ref(b, a)?, item_ref(b, c)?);
    let idx = CopperIndex::build(b);
    let ca = copper(b, &idx, &ra).ok_or_else(|| format!("{a} has no copper, so no clearance applies to it (use rules.explain_item)"))?;
    let cc = copper(b, &idx, &rc).ok_or_else(|| format!("{c} has no copper, so no clearance applies to it (use rules.explain_item)"))?;
    let trace = Resolver::new(b).explain_clearance(b, ca, cc);
    let shown: Vec<&LayerTrace> = trace.layers.iter().filter(|l| only.is_none_or(|x| x == l.layer)).collect();
    let head = format!("clearance {a} - {c}");
    if shown.is_empty() {
        return Ok(format!("{head}: no shared layer{}", if layer.is_empty() { "" } else { " on the given layer" }));
    }
    let mut out = head;
    for l in shown {
        out.push_str(&format!("\n{}: {} mm from {} ({})", b.layer_name(l.layer), to_mm(l.value), l.source, l.level.name()));
        out.push_str("\n  steps:");
        step_lines(&mut out, &l.steps);
        considered_lines(&mut out, &l.considered, limit);
    }
    Ok(out)
}

fn explain_item(e: &Engine, t: &str, kind: &str, layer: &str, limit: usize) -> Result<String, String> {
    let b = e.board().map_err(|x| x.0)?;
    let only = layer_arg(e, layer)?;
    let item = item_ref(b, t)?;
    // Rules apply to copper: the subject takes the net and primitives of the copper entry.
    let idx = CopperIndex::build(b);
    let c = copper(b, &idx, &item).ok_or_else(|| format!("{t} has no copper, so design rules are not resolved for it (use its pads, e.g. U3.1)"))?;
    let want = Some(kind).filter(|k| !k.is_empty());
    let shown: Vec<Resolved> = Resolver::new(b).explain_item(b, copper_subject(c), only).into_iter().filter(|r| want.is_none_or(|k| r.kind.as_str() == k)).collect();
    if shown.is_empty() {
        return Ok(match want {
            Some(k) => format!("rules for {t}: no {k} rule applies"),
            None => format!("rules for {t}: no design rule applies"),
        });
    }
    let mut out = format!("rules for {t}");
    for r in shown {
        out.push_str(&format!(
            "\n{}: min {} max {} from {}; preferred {} from {}",
            r.kind.as_str(),
            mm_text(r.value.min),
            mm_text(r.value.max),
            r.limit_source,
            mm_text(r.value.opt),
            r.opt_source
        ));
        considered_lines(&mut out, &r.considered, limit);
    }
    Ok(out)
}
