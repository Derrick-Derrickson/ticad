//! Rule exchange family: `rules.export` writes the rule set or a chosen subset to a rules file,
//! `rules.import` reads such a file into the open board as one commit (REQ_RUL_021). Import never
//! overwrites silently: clashes and references the board cannot satisfy are in the reply.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::Op;
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::reflect::Value as Reflect;
use ticad_rules::exchange::{
    comp_class_names, export_text, group_names, plan_import, select, Mode,
};
use ticad_rules::RuleSet;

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
    )
}
