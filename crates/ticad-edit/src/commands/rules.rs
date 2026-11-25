//! Rule exchange family: `rules.export` writes the rule set or a chosen subset to a rules file,
//! `rules.import` reads such a file into the open board as one commit (REQ_RUL_021). Import never
//! overwrites silently: clashes and references the board cannot satisfy are in the reply.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::Op;
use ticad_engine::command::Value;
use ticad_engine::structure::NetclassSettings;
use ticad_engine::{Engine, Reply};
use ticad_model::diffpair::define_pair;
use ticad_model::netgroup::{Member, NetGroup};
use ticad_model::reflect::Value as Reflect;
use ticad_rules::exchange::{
    comp_class_names, export_text, group_names, plan_import, select, Mode,
};
use ticad_rules::pinpair::define as define_pin_pair;
use ticad_rules::{
    write_rules, Expr, LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity,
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

/// The condition of a rule: the two scopes joined with `&&`, each checked by the scope parser so
/// that a bad expression is refused here rather than dropped when the file is read back. `-`
/// stands for an empty scope.
fn condition_of(scope_a: &str, scope_b: &str) -> Result<Option<Expr>, String> {
    let parts: Vec<&str> = [scope_a, scope_b].into_iter().filter(|s| !s.is_empty() && *s != "-").collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let text = parts.iter().map(|p| format!("({p})")).collect::<Vec<_>>().join(" && ");
    Expr::parse(&text).map(Some).map_err(|m| format!("rule.add: scope: {m}"))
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
    let values = values_of(values)?;
    let mut rs = rules_of(e)?;
    if rs.iter().any(|r| r.name == name) {
        return Err(format!("rule.add: a rule named {name} exists"));
    }
    let priority = rs.len();
    rs.0.push(Rule {
        name: name.to_owned(),
        kind,
        condition,
        values: LayerValues(vec![(LayerSel::Any, values)]),
        choices: Vec::new(),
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

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("rules.export", "Export rules");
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

    let mut s = CommandSpec::new("rules.import", "Import rules");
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
    register_edits(reg)
}

/// The text argument `k` of a command (empty when absent).
fn arg(p: &ticad_engine::command::Params, k: &str) -> String {
    p.str(k).unwrap_or_default().to_owned()
}

/// The rule, net class, pair and group commands (REQ_RUL_010 to REQ_RUL_039).
fn register_edits(reg: &mut Registry) -> Result<(), String> {
    let req = |name: &str| ParamSpec::required(name, ParamType::Text);
    let opt = |name: &str, d: &str| ParamSpec::optional(name, ParamType::Text, Value::Text(d.into()));

    let mut s = CommandSpec::new("rule.add", "Add a rule");
    s.description = "Add the rule `name` of kind `kind` (clearance, track_width, diff_pair_gap and so on) with the scopes `scope_a` and `scope_b` (`-` for none; both must hold) and the values `values` (min=0.2 opt=0.3 max=0.5 in mm, or a bare number for the minimum), as one undoable edit of the rule file.".into();
    s.menu = Some("Edit/Rules/Add rule".into());
    s.keywords = ["rule", "add", "clearance", "constraint"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("kind"), opt("scope_a", "-"), opt("scope_b", "-"), req("values")];
    s.example = Some("rule.add fine_pitch clearance A.NetClass=='fine' - min=0.1".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_add(e, &arg(p, "name"), &arg(p, "kind"), p.str("scope_a").unwrap_or("-"), p.str("scope_b").unwrap_or("-"), &arg(p, "values")))))?;

    let mut s = CommandSpec::new("rule.remove", "Remove a rule");
    s.description = "Remove the rule `name` from the rule file as one undoable edit.".into();
    s.menu = Some("Edit/Rules/Remove rule".into());
    s.keywords = ["rule", "remove", "delete"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name")];
    s.example = Some("rule.remove fine_pitch".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_remove(e, &arg(p, "name")))))?;

    let mut s = CommandSpec::new("rule.enable", "Enable or disable a rule");
    s.description = "Set the rule `name` enabled (`on`) or disabled (`off`) in the rule file.".into();
    s.menu = Some("Edit/Rules/Enable rule".into());
    s.keywords = ["rule", "enable", "disable"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), opt("state", "on")];
    s.example = Some("rule.enable fine_pitch off".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(rule_enable(e, &arg(p, "name"), p.str("state").unwrap_or("on")))))?;

    let mut s = CommandSpec::new("netclass.assign", "Assign nets to a net class");
    s.description = "Add the net class `class` to every net whose name matches `pattern` (a wildcard or a whole-name regular expression), keeping the classes those nets are already in, and create the class when it is missing.".into();
    s.menu = Some("Edit/Net class/Assign pattern".into());
    s.keywords = ["netclass", "assign", "pattern", "class"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("pattern"), req("class")];
    s.example = Some("netclass.assign /DATA-* Bus".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(netclass_assign(e, &arg(p, "pattern"), &arg(p, "class")))))?;

    let mut s = CommandSpec::new("diffpair.define", "Define a differential pair");
    s.description = "Define the differential pair `name` from a positive net and a negative net (any two nets).".into();
    s.menu = Some("Edit/Differential pair".into());
    s.keywords = ["diff", "pair", "differential"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("positive"), req("negative")];
    s.example = Some("diffpair.define USB /USB_P /USB_N".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(diffpair_define(e, &arg(p, "name"), &arg(p, "positive"), &arg(p, "negative")))))?;

    let mut s = CommandSpec::new("pinpair.define", "Define a pin pair");
    s.description = "Define the pin pair `name` on net `net` between the pads `from` and `to`, each written REF.PAD (for example U1.7).".into();
    s.menu = Some("Edit/Pin pair".into());
    s.keywords = ["pin", "pair", "pinpair"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("net"), req("from"), req("to")];
    s.example = Some("pinpair.define clk_pads CLK U1.7 R3.1".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(pinpair_define(e, &arg(p, "name"), &arg(p, "net"), &arg(p, "from"), &arg(p, "to")))))?;

    let mut s = CommandSpec::new("netgroup.define", "Define a net group");
    s.description = "Define the net group `name` from the comma-separated members `members`, each a net name or a differential pair name.".into();
    s.menu = Some("Edit/Net group".into());
    s.keywords = ["net", "group", "match", "length"].iter().map(|k| k.to_string()).collect();
    s.params = vec![req("name"), req("members")];
    s.example = Some("netgroup.define DDR_DQ /DQ0,/DQ1,/DQ2".into());
    reg.register(s, Box::new(|e: &mut Engine, p| done(netgroup_define(e, &arg(p, "name"), &arg(p, "members")))))
}
