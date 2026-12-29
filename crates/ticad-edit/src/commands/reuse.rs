//! Layout reuse command family: `reuse.replicate_placement` (T3.081, REQ_BRD_167),
//! `reuse.replicate_routing` (T3.082, REQ_BRD_168, REQ_RTE_094), `reuse.copy_pattern`
//! (T3.084, REQ_BRD_177), `reuse.append` (T3.085, REQ_BRD_175), `block.save` (T3.100,
//! REQ_BRD_171, REQ_LIB_187) and `reuse.status` and `reuse.update` (T3.138, REQ_BRD_170).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::path::Path;
use ticad_engine::command::{Params, Value};
use ticad_engine::reuse::block_save::{save_block, BlockRequest};
use ticad_engine::reuse::append::{append, NetOption};
use ticad_engine::reuse::pattern::{copy_pattern, PatternRequest};
use ticad_engine::reuse::replicate::{replicate_placement, ReplicationRequest, ReplicationSource};
use ticad_engine::reuse::replicate_routing::RoutingRequest;
use ticad_engine::reuse::update::{status, update, UpdateRequest};
use ticad_engine::EngineError;
use ticad_model::numeric::LengthUnit;

/// The parameters that name the reference channel and its targets, which both replications take.
fn channel_params() -> Vec<ParamSpec> {
    vec![
        ParamSpec::required("source", ParamType::Text)
            .doc("The reference channel: a sheet name such as /CH1/, or 'selection' for the selected components."),
        ParamSpec::required("anchor", ParamType::Text)
            .doc("Component of the source whose position in each target channel fixes where the copy goes."),
        ParamSpec::optional("targets", ParamType::Text, Value::Text(String::new())).doc(
            "Target channels separated by ';', each a sheet name or a component list; default every other instance of the source's sheet.",
        ),
        ParamSpec::optional("map", ParamType::Text, Value::Text(String::new()))
            .doc("Pairs chosen by hand, R1:R101,..., one group per target channel with ';' between groups."),
    ]
}

/// The request those parameters make; `selected` holds the selected items.
fn channel_request<'a>(p: &'a Params, selected: &'a [String]) -> ReplicationRequest<'a> {
    let source = p.str("source").unwrap_or("").trim();
    ReplicationRequest {
        source: if source.eq_ignore_ascii_case("selection") {
            ReplicationSource::Items(selected)
        } else {
            ReplicationSource::Sheet(source)
        },
        anchor: p.str("anchor").unwrap_or(""),
        targets: p.str("targets"),
        map: p.str("map").unwrap_or(""),
    }
}

/// The components of a list parameter.
fn names(p: &Params, name: &str) -> Vec<String> {
    let list = p.str(name).unwrap_or("");
    list.split(|c: char| c.is_whitespace() || c == ',').filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

fn register_copy_pattern(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("reuse.copy_pattern", "Copy Placement Pattern");
    s.description = "Give a set of components the relative positions, rotations and sides of a source set with the same footprints, about an anchor component, in one undo step.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "pattern".into(), "placement".into(), "arrange".into()];
    s.menu = Some("Place/Copy Placement Pattern".into());
    s.mcp_name = Some("reuse_copy_pattern".into());
    s.example = Some("reuse.copy_pattern U1,R1 U2,R2 U1".into());
    s.params = vec![
        ParamSpec::required("source", ParamType::TextList).doc("Components whose placement is the pattern, e.g. U1,R1,C1."),
        ParamSpec::required("target", ParamType::TextList)
            .doc("Components that take it: the same footprints, paired by footprint and connectivity."),
        ParamSpec::required("anchor", ParamType::Text)
            .doc("Component of the source; its partner in the target stays where it is."),
        ParamSpec::optional("map", ParamType::Text, Value::Text(String::new()))
            .doc("Pairs chosen by hand, R1:R101,..., for parts that footprint and connectivity do not tell apart."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let (source, target) = (names(p, "source"), names(p, "target"));
                let request = PatternRequest {
                    source: &source,
                    target: &target,
                    anchor: p.str("anchor").unwrap_or(""),
                    map: p.str("map").unwrap_or(""),
                };
                let outcome = copy_pattern(&*e.snapshot()?, &request)?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(outcome.text)
            })();
            reply(res)
        }),
    )
}

fn register_block_save(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("block.save", "Save as Design Block");
    s.description = "Write the selected components, tracks, vias, zones, graphics and rule areas to a design block library as a new block, or as the next revision of the block of that name; the board is not changed and the library write cannot be undone.".into();
    s.keywords = vec!["design".into(), "block".into(), "reuse".into(), "snippet".into(), "module".into(), "library".into(), "save".into()];
    s.menu = Some("Place/Save as Design Block".into());
    s.mcp_name = Some("block_save".into());
    s.example = Some("block.save Reuse:Block U1".into());
    s.context = Some(ContextSpec { selection: SelectionState::NonEmpty, ..Default::default() });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("target", ParamType::Text).doc(
            "The block, as library:name. A library no design-block-lib-table lists is the directory <library>.kicad_blocks beside the board.",
        ),
        ParamSpec::optional_keep("items", ParamType::Text).doc("UUIDs or references, separated by commas; default the selection."),
        ParamSpec::optional_keep("anchor", ParamType::Text)
            .doc("Component placed at the block's origin; default the block's present anchor, else the first by reference."),
        ParamSpec::optional_keep("description", ParamType::Text).doc("What the block is; default the block's present description."),
        ParamSpec::optional_keep("keywords", ParamType::Text).doc("Words to find it by, separated by spaces."),
    ];
    let selection = r.selection();
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let items = resolve_uuids(e, &selection, p.str("items").unwrap_or(""))?;
                let request = BlockRequest {
                    target: p.str("target").unwrap_or(""),
                    items: &items,
                    anchor: p.str("anchor").unwrap_or("").trim(),
                    description: p.str("description"),
                    keywords: p.str("keywords"),
                };
                save_block(e, &request)
            })();
            reply(res)
        }),
    )
}

fn register_append(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("reuse.append", "Append Board");
    s.description = "Add the layout of another board file as a group, on the layers of this board and with its nets remapped, in one undo step; the file is only read.".into();
    s.keywords = vec!["reuse".into(), "append".into(), "merge".into(), "board".into(), "import".into()];
    s.menu = Some("File/Import".into());
    s.mcp_name = Some("reuse_append".into());
    s.example = Some("reuse.append module.kicad_pcb 120,80 prefix:PSU_".into());
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the board file to append (.kicad_pcb)."),
        ParamSpec::optional_keep("at", ParamType::Text).doc(
            "Target position 'X,Y' in mm for the centre of the appended layout; default its own coordinates.",
        ),
        ParamSpec::optional("nets", ParamType::Text, Value::Text("keep".into())).doc(
            "Net handling: 'keep' (the net of the same name, else that of a matching component, else a new one), 'prefix:P' (every net new, with this prefix), 'map:SRC=DST,...' (pairs chosen by hand, the rest as keep; '*=prefix:P' or '*=none' for the nets not found) or 'reset' (no nets).",
        ),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let at = p
                    .str("at")
                    .map(|raw| crate::guides::parse_typed_point(e.board()?, raw, LengthUnit::Mm).map_err(EngineError))
                    .transpose()?;
                let nets = NetOption::parse(p.str("nets").unwrap_or("keep"))?;
                append(e, Path::new(p.str("file").unwrap_or_default()), at, &nets).map(|done| done.text)
            })();
            reply(res)
        }),
    )
}

fn register_update(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("reuse.status", "Replication Status");
    s.description = "List the replicated instances whose source has changed since they were last brought up to date.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "instance".into(), "outdated".into(), "channel".into()];
    s.menu = Some("Place/Replication Status".into());
    s.mcp_name = Some("reuse_status".into());
    s.example = Some("reuse.status".into());
    s.read_only = true;
    r.register(s, Box::new(|e, _| reply(e.snapshot().map(|snapshot| status(&snapshot).text))))?;

    let mut s = CommandSpec::new("reuse.update", "Update Replicated Instances");
    s.description = "Apply the changed placement and routing of a source to each of its replicated instances, on the instance's own nets, in one undo step; local edits are listed and replaced only with force.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "instance".into(), "update".into(), "channel".into()];
    s.menu = Some("Place/Update Replicated Instances".into());
    s.mcp_name = Some("reuse_update".into());
    s.example = Some("reuse.update /CH1/".into());
    s.params = vec![
        ParamSpec::optional("source", ParamType::Text, Value::Text(String::new()))
            .doc("The source whose instances are updated: its sheet or its anchor component; default every source."),
        ParamSpec::optional("force", ParamType::Bool, Value::Bool(false))
            .doc("Also replace the local edits of the instances; without it they are listed and nothing changes."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let request = UpdateRequest { source: p.str("source").unwrap_or(""), force: p.bool("force").unwrap_or(false) };
                let outcome = update(&*e.snapshot()?, &request)?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(outcome.text)
            })();
            reply(res)
        }),
    )
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    register_update(r)?;
    register_block_save(r)?;
    register_append(r)?;
    register_copy_pattern(r)?;
    let selection = r.selection();
    let mut s = CommandSpec::new("reuse.replicate_placement", "Replicate Placement");
    s.description = "Copy the component placement of a reference channel to each matching channel about an anchor component in one undo step.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "multichannel".into(), "channel".into(), "room".into()];
    s.menu = Some("Place/Replicate Placement".into());
    s.mcp_name = Some("reuse_replicate_placement".into());
    s.example = Some("reuse.replicate_placement /CH1/ U1".into());
    s.params = channel_params();
    let selected = selection.clone();
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let selected = selected.items();
                let outcome = replicate_placement(&*e.snapshot()?, &channel_request(p, &selected))?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(outcome.text)
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("reuse.replicate_routing", "Replicate Routing");
    s.description = "Copy the tracks, vias and zones of a reference channel to each matching channel, on that channel's nets, in one undo step; a region DRC reports copper that breaks rules.".into();
    s.keywords = vec!["reuse".into(), "replicate".into(), "multichannel".into(), "channel".into(), "routing".into()];
    s.menu = Some("Route/Replicate Routing".into());
    s.mcp_name = Some("reuse_replicate_routing".into());
    s.example = Some("reuse.replicate_routing /CH1/ U1".into());
    s.params = channel_params();
    s.params.push(
        ParamSpec::optional("replace", ParamType::Bool, Value::Bool(false))
            .doc("Also remove the other routing that the target channels have on their nets; locked items stay."),
    );
    r.register(
        s,
        Box::new(move |e, p| {
            let selected = selection.items();
            let request =
                RoutingRequest { channels: channel_request(p, &selected), replace: p.bool("replace").unwrap_or(false) };
            reply(e.replicate_routing(&request).map(|outcome| outcome.text))
        }),
    )?;

    Ok(())
}
