//! Rule exchange family: `rules.export` writes the rule set or a chosen subset to a rules file,
//! `rules.import` reads such a file into the open board as one commit (REQ_RUL_021). Import never
//! overwrites silently: clashes and references the board cannot satisfy are in the reply.

use super::object::{resolve, Target};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::{ItemRef, Op};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_geom::{CopperIndex, CopperItem, ItemRef as GeomRef};
use ticad_model::board::Board;
use ticad_model::reflect::Value as Reflect;
use ticad_model::units::Nm;
use ticad_model::{to_mm, LayerId};
use ticad_rules::exchange::{
    comp_class_names, export_text, group_names, plan_import, select, Mode,
};
use ticad_rules::precedence;
use ticad_rules::resolver::copper_subject;
use ticad_rules::trace::{Considered, LayerTrace, Reject, Resolved, Step, Verdict};
use ticad_rules::{Resolver, RuleSet};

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

    let mut s = CommandSpec::new("rules.explain_clearance", "Explain clearance");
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

    let mut s = CommandSpec::new("rules.explain_item", "Explain rules of an item");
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

    let mut s = CommandSpec::new("rules.precedence", "Show rule precedence");
    s.description = "Print the order in which clearance rules take precedence, highest first, from the object override down to the board minimum.".into();
    s.menu = Some("Tools/Inspect".into());
    s.keywords = ["precedence", "order", "priority", "rules", "explain"].iter().map(|k| k.to_string()).collect();
    s.read_only = true;
    s.example = Some("rules.precedence".into());
    reg.register(s, Box::new(|_: &mut Engine, _: &Params| Reply::text(precedence::describe())))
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
