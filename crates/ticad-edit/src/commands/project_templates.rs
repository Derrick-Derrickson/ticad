//! Project templates (REQ_UI_269): `project.templates` lists the bundled and the user's
//! templates; `project.new` creates a project folder from one and opens its board.

use std::fmt::Write as _;
use std::path::Path;

use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, EngineError, Reply};
use ticad_project::template_catalogue::{Template, TemplateCatalogue, TemplateSource};

fn line(t: &Template) -> String {
    let layers = t.layers.map_or("?".into(), |n| n.to_string());
    let source = match t.source {
        TemplateSource::Bundled => "bundled",
        TemplateSource::User if t.replaces_bundled => "user, replaces bundled",
        TemplateSource::User => "user",
    };
    let mut s = format!("{} ({layers} layers, {source})", t.name);
    if !t.description.is_empty() {
        let _ = write!(s, ": {}", t.description);
    }
    if let Some(p) = &t.preview {
        let _ = write!(s, " [preview: {}]", p.display());
    }
    if let Some(p) = &t.problem {
        let _ = write!(s, " [problem: {p}]");
    }
    s
}

fn templates() -> Result<String, EngineError> {
    let list = TemplateCatalogue::installed().list().map_err(|e| EngineError(e.to_string()))?;
    if list.is_empty() {
        return Ok("no project templates".into());
    }
    Ok(list.iter().map(line).collect::<Vec<_>>().join("\n"))
}

fn new_project(e: &mut Engine, dir: &str, template: &str) -> Result<String, EngineError> {
    let err = |x: ticad_project::TemplateError| EngineError(x.to_string());
    if dir.is_empty() {
        return Err(EngineError("give the project folder".into()));
    }
    let catalogue = TemplateCatalogue::installed();
    let t = catalogue.find(template).map_err(err)?;
    let board = catalogue.project_board(Path::new(dir)).map_err(err)?;
    e.new_board_from(&board, Some(&t.dir), None, 2, &[], None)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("project.templates", "List Project Templates");
    s.description = "List the bundled and user project templates with their layer count, description and preview image.".into();
    s.keywords = ["project", "template", "list", "new"].iter().map(|k| k.to_string()).collect();
    s.example = Some("project.templates".into());
    s.menu = Some("File/Project templates".into());
    s.read_only = true;
    reg.register(s, Box::new(|_: &mut Engine, _| reply(templates())))?;

    let mut s = CommandSpec::new("project.new", "New Project");
    s.description = "Create a project in a folder from a project template and open its board.".into();
    s.keywords = ["project", "new", "create", "template"].iter().map(|k| k.to_string()).collect();
    s.params = vec![
        ParamSpec::required("dir", ParamType::Text).doc("Project folder; its name becomes the project name."),
        ParamSpec::required("template", ParamType::Text).doc("Template name, as project.templates lists it."),
    ];
    s.example = Some("project.new dir=myboard template=two-layer".into());
    s.menu = Some("File/New project".into());
    let net_colours = reg.net_colours();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let res = new_project(e, p.str("dir").unwrap_or_default(), p.str("template").unwrap_or_default());
            if res.is_ok()
                && let Some(bp) = e.board_path()
            {
                let _ = net_colours.load_from_project(&bp);
            }
            match res {
                Ok(s) => Reply::text(s),
                Err(x) => Reply::error(x.0),
            }
        }),
    )
}
