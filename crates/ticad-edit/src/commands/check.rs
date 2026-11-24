//! Design checks and fabrication outputs, over the engine's DRC and export methods.

use crate::commands::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::Reply;
use ticad_model::{Point, Rect};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.drc", "Run DRC");
    s.description = "Run DRC (clearance, shorts, edge clearance, sizes, hole-to-hole, unconnected), optionally on a `region` X0,Y0,X1,Y1 in mm, listing at most `limit` violations.".into();
    s.keywords = vec!["design rules".into(), "check".into()];
    s.menu = Some("Tools/Run DRC".into());
    // The default limit is MCP's 30; the retired tl short form `drc` listed 20, so tl output grows
    // by up to ten violations (`drc 90,90,120,120` still takes the region positionally).
    s.aliases = vec!["drc".into()];
    s.tl_short = Some("drc".into());
    s.mcp_name = Some("drc".into());
    s.long = true;
    s.params = vec![ParamSpec::optional("region", ParamType::Text, Value::Text(String::new())), ParamSpec::optional("limit", ParamType::Int, Value::Int(30))];
    s.example = Some("drc".into());
    r.register(
        s,
        Box::new(|e, p| {
            let region = match p.str("region").unwrap_or("").trim() {
                "" => None,
                s => {
                    let v: Option<Vec<f64>> = s.split(',').map(|x| x.trim().parse().ok()).collect();
                    let Some(v) = v.filter(|v| v.len() == 4) else {
                        return Reply::error("region: expected X0,Y0,X1,Y1 in mm");
                    };
                    Some(Rect::from_points(Point::mm(v[0], v[1]), Point::mm(v[2], v[3])))
                }
            };
            reply(e.drc(region, p.int("limit").unwrap_or(30).max(0) as usize))
        }),
    )?;

    let mut s = CommandSpec::new("fab.export", "Export fabrication outputs");
    s.description = "Export fabrication outputs into a directory: Gerber X2 per layer, Excellon drill files, the position file, and any BOM or placement outputs defined by [[output]] templates in ticad.toml next to the board.".into();
    s.keywords = vec!["gerber".into(), "drill".into(), "manufacturing".into()];
    s.menu = Some("File/Export fabrication outputs".into());
    s.aliases = vec!["fab_export".into()];
    s.mcp_name = Some("fab_export".into());
    s.long = true;
    s.params = vec![ParamSpec::required("path", ParamType::Text)];
    s.example = Some("fab.export out".into());
    r.register(s, Box::new(|e, p| reply(e.fab_export(std::path::Path::new(p.str("path").unwrap_or(""))))))
}
