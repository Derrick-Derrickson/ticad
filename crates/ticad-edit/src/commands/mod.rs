//! The command families. `registry()` is the single place the full command set is built; the
//! binary, `tl`, the MCP server and the registry lint all take their registry from here, and each
//! family registers itself below as it lands.

use crate::Registry;
use std::path::Path;
use std::sync::Arc;
use ticad_engine::{EngineError, Reply};

pub mod align;
pub mod analysis;
pub mod area;
pub mod array;
pub mod array_polar;
pub mod annot;
pub mod board;
pub mod body;
mod bulk_edit;
pub mod calc;
pub mod calc_aux;
pub mod check;
pub mod check_config;
pub mod check_report;
pub mod clipboard;
pub mod component;
pub mod component_text;
pub mod convert;
pub mod corner;
pub mod cutout;
pub mod defaults;
pub mod draw;
pub mod duplicate;
pub mod edit;
pub mod export;
pub mod fab_preset;
pub mod fence;
pub mod file_history;
pub mod find_text;
pub mod findings;
pub mod flip;
pub mod git;
mod global_edit;
pub mod group;
pub mod import;
pub mod job;
pub mod layer_content;
pub mod layers;
pub mod lib_assoc;
pub mod lib_check;
pub mod lib_compare;
pub mod lib_update;
pub mod lib_filter;
pub mod lib_gen;
pub mod lib_ops;
pub mod lib_package;
pub mod lib_recent;
pub mod lib_search;
pub mod lib_table;
pub mod lib_upgrade;
pub mod lock;
mod mech;
pub mod markers;
mod model_paths;
pub mod menus_part_b;
pub mod paste;
pub mod pattern;
pub mod place_arrange;
pub mod place_fiducial;
pub mod place_pick;
pub mod place_reannotate;
pub mod place_region;
pub mod place_rooms;
pub mod place_testpoint;
pub mod project_templates;
pub mod plane;
pub mod plot;
pub mod project;
pub mod project_archive;
pub mod project_files;
pub mod recent;
pub mod reuse;
pub mod history;
pub mod netlist;
pub mod object;
pub mod outline;
pub mod padstack;
pub mod panel;
pub mod room;
pub mod rules;
pub mod samples;
pub mod route;
pub mod route_bundle;
pub mod route_bus;
pub mod route_cleanup;
pub mod route_pair;
pub mod route_drag;
pub mod route_fillet;
pub mod route_job;
pub mod route_layers;
pub mod route_mode;
pub mod route_optimise;
pub mod route_scope;
pub mod route_sketch;
pub mod route_sizes;
pub mod route_teardrop;
pub mod route_unroute;
pub mod script;
pub mod setup;
pub mod setup_import;
pub mod shape;
pub mod silk;
pub mod sim;
pub mod stack;
pub mod stack_impedance;
pub mod stack_symmetry;
pub mod stack_template;
pub mod stack_thickness;
pub mod stitch;
pub mod swap;
pub mod swap_optimise;
pub mod transform;
pub mod ui;
pub mod ui_customise;
pub mod units;
pub mod unused_pads;
pub mod variant;
pub mod vertex;
pub mod via;
pub mod via_array;
pub mod via_structure;
pub mod view;
pub mod view3d;
pub mod waiver;
pub mod waiver_review;
pub mod wire_bond;
pub mod zone;
pub mod zone_cutout;
pub mod zone_edit;
pub mod zone_fill;
pub mod zone_order;

pub mod query;
pub mod report;

/// The registry of the core commands, with the plugin commands (`plugin.list`, `plugin.reload`,
/// `script.run`) and no plugins. It reads nothing from the environment, so it is the same on every
/// machine and in every test. A front end that runs the user's plugins uses
/// [`registry_with`] with [`script::PluginState::from_environment`].
pub fn registry() -> Registry {
    registry_with(script::PluginState::new(Vec::new()))
}

/// The registry of the core commands and the plugins found on `plugins`'s path.
pub fn registry_with(plugins: Arc<script::PluginState>) -> Registry {
    build_registry(&plugins, None)
}

/// The registry for an interactive front end, loading user plugins and user colour themes from
/// the platform configuration directory.
pub fn registry_from_environment() -> Registry {
    let reg = registry_with(script::PluginState::from_environment());
    reg.help().set_opener(|page| ticad_platform::open_path(page).map_err(|e| e.to_string()));
    if let Some(dir) = crate::canvas_theme_edit::ThemeStore::default_themes_dir() {
        let _ = reg.theme_store().attach(dir);
    }
    if let Some(dir) = crate::query_store::QueryStore::default_user_dir() {
        let _ = reg.query_store().attach_user_dir(dir);
    }
    if let Some(dir) = crate::tour::TourHandle::default_state_dir() {
        reg.tour().attach(&dir);
    }
    if let Some(file) = ticad_lib::UserLibraries::default_path() {
        reg.user_libraries().attach(file);
    }
    if let Some(path) = crate::usage::UsageHandle::default_path() {
        reg.usage().attach(path);
    }
    reg
}

/// The registry for `plugins`, with the plugins of its path and, when given, the `plugins`
/// directory of `project` (the directory of the open board).
pub(crate) fn build_registry(plugins: &Arc<script::PluginState>, project: Option<&Path>) -> Registry {
    build_registry_with_macro(plugins, project, None, None, None)
}

/// Like [`build_registry`], but preserves an existing [`crate::macro_rec::MacroHandle`] and
/// [`crate::tour::TourHandle`] across `plugin.reload`, so that active macro recordings and the
/// first-run tour are not dropped.
pub(crate) fn build_registry_with_macro(
    plugins: &Arc<script::PluginState>,
    project: Option<&Path>,
    macro_rec: Option<crate::macro_rec::MacroHandle>,
    tour: Option<crate::tour::TourHandle>,
    bug_report: Option<crate::bug_report::BugReportHandle>,
) -> Registry {
    let mut reg = Registry::new();
    if let Some(handle) = bug_report {
        reg.set_bug_report(handle);
    }
    if let Some(handle) = macro_rec {
        reg.set_macro_rec(handle);
    }
    if let Some(handle) = tour {
        reg.set_tour(handle);
    }
    analysis::register(&mut reg).expect("analysis command family");
    board::register(&mut reg).expect("board command family");
    crate::tour::register(&mut reg).expect("tour command family");
    project_templates::register(&mut reg).expect("project template commands");
    file_history::register(&mut reg).expect("file history command family");
    project_files::register(&mut reg).expect("project file command family");
    project_archive::register(&mut reg).expect("project archive command family");
    recent::register(&mut reg).expect("recent projects command family");
    lib_table::register(&mut reg).expect("library table command family");
    lib_filter::register(&mut reg).expect("library filter command");
    lib_compare::register(&mut reg).expect("library comparison command");
    lib_assoc::register(&mut reg).expect("footprint association report command");
    lib_update::register(&mut reg).expect("footprint update command");
    lib_search::register(&mut reg).expect("library search command family");
    model_paths::register(&mut reg).expect("model path command family");
    lib_ops::register(&mut reg).expect("library editing command family");
    lib_upgrade::register(&mut reg).expect("library upgrade command");
    lib_check::register(&mut reg).expect("library check and report commands");
    lib_package::register(&mut reg).expect("library package import command");
    lib_gen::register(&mut reg).expect("footprint generator command family");
    lib_recent::register(&mut reg).expect("library favourites command family");
    padstack::register(&mut reg).expect("padstack library command family");
    git::register(&mut reg).expect("git command family");
    panel::register(&mut reg).expect("panel command family");
    samples::register(&mut reg).expect("sample design command family");
    corner::register(&mut reg).expect("outline corner command family");
    project::register(&mut reg).expect("project command family");
    cutout::register(&mut reg).expect("cutout command family");
    outline::register(&mut reg).expect("outline command family");
    draw::register(&mut reg).expect("draw command family");
    crate::markup::register(&mut reg).expect("review markup command family");
    netlist::register(&mut reg).expect("netlist ECO command family");
    swap::register(&mut reg).expect("pin and gate swap command family");
    swap_optimise::register(&mut reg).expect("automatic swap optimisation command");
    annot::register(&mut reg).expect("annotation command family");
    edit::register(&mut reg).expect("edit command family");
    duplicate::register(&mut reg).expect("duplicate command family");
    array::register(&mut reg).expect("array command family");
    array_polar::register(&mut reg).expect("polar array command family");
    via::register(&mut reg).expect("via command family");
    via_array::register(&mut reg).expect("via array command family");
    via_structure::register(&mut reg).expect("via structure command");
    transform::register(&mut reg).expect("transform command family");
    bulk_edit::register(&mut reg).expect("bulk edit command family");
    find_text::register(&mut reg).expect("find text command family");
    global_edit::register(&mut reg).expect("global edit command family");
    flip::register(&mut reg).expect("flip command family");
    align::register(&mut reg).expect("align command family");
    clipboard::register(&mut reg).expect("clipboard command family");
    paste::register(&mut reg).expect("paste command family");
    component::register(&mut reg).expect("component command family");
    place_pick::register(&mut reg).expect("place_pick command family");
    place_arrange::register(&mut reg).expect("place_arrange command");
    place_fiducial::register(&mut reg).expect("place_fiducial command");
    place_reannotate::register(&mut reg).expect("place_reannotate command");
    place_region::register(&mut reg).expect("place_region command family");
    place_rooms::register(&mut reg).expect("place_rooms command");
    place_testpoint::register(&mut reg).expect("place_testpoint command");
    component_text::register(&mut reg).expect("component text command family");
    history::register(&mut reg).expect("history command family");
    object::register(&mut reg).expect("object command family");
    zone::register(&mut reg).expect("zone command family");
    zone_cutout::register(&mut reg).expect("zone cutout command");
    zone_edit::register(&mut reg).expect("zone edit command family");
    zone_fill::register(&mut reg).expect("zone fill command family");
    zone_order::register(&mut reg).expect("zone order command family");
    plane::register(&mut reg).expect("plane command family");
    pattern::register(&mut reg).expect("pattern command family");
    area::register(&mut reg).expect("area command family");
    room::register(&mut reg).expect("room command family");
    reuse::register(&mut reg).expect("layout reuse command family");
    convert::register(&mut reg).expect("convert command family");
    variant::register(&mut reg).expect("variant command family");
    vertex::register(&mut reg).expect("vertex command family");
    check::register_with_plugins(&mut reg, Arc::clone(plugins)).expect("check command family");
    fab_preset::register_with_plugins(&mut reg, Arc::clone(plugins))
        .expect("fab preset command family");
    job::register(&mut reg, Arc::clone(plugins)).expect("output job command family");
    check_config::register(&mut reg).expect("check config command family");
    check_report::register(&mut reg).expect("check report command family");
    report::register(&mut reg).expect("report command");
    waiver::register(&mut reg).expect("waiver command family");
    waiver_review::register(&mut reg).expect("waiver_review command family");
    wire_bond::register(&mut reg).expect("wire bond command family");
    body::register(&mut reg).expect("3D body command family");
    markers::register(&mut reg).expect("markers command family");
    findings::register(&mut reg).expect("findings command family");
    route::register(&mut reg).expect("route command family");
    route_bundle::register(&mut reg).expect("route bundle commands");
    route_sketch::register(&mut reg).expect("route sketch command");
    route_bus::register(&mut reg).expect("route bus command");
    route_pair::register(&mut reg).expect("route pair command");
    route_drag::register(&mut reg).expect("route drag command");
    route_cleanup::register(&mut reg).expect("route cleanup command");
    route_optimise::register(&mut reg).expect("route optimise command");
    route_scope::register(&mut reg).expect("route scope commands");
    route_job::register(&mut reg).expect("route job commands");
    route_fillet::register(&mut reg).expect("route fillet commands");
    route_teardrop::register(&mut reg).expect("route teardrop commands");
    route_unroute::register(&mut reg).expect("route unroute command");
    route_sizes::register(&mut reg).expect("route sizes commands");
    route_layers::register(&mut reg).expect("route layers commands");
    route_mode::register(&mut reg).expect("route mode commands");
    fence::register(&mut reg).expect("via fence command");
    stitch::register(&mut reg).expect("via stitch commands");
    query::register(&mut reg).expect("query family registers");
    group::register(&mut reg).expect("group command family");
    silk::register(&mut reg).expect("silk command family");
    units::register(&mut reg).expect("units command family");
    view::register(&mut reg).expect("view command family");
    view3d::register(&mut reg).expect("view3d command family");
    crate::view_flip::register(&mut reg).expect("view flip command family");
    crate::canvas_theme_edit::register(&mut reg).expect("canvas theme edit command family");
    crate::view_zoom::register(&mut reg).expect("view zoom command family");
    crate::view_pan::register(&mut reg).expect("view pan command family");
    crate::kbd_cursor::register(&mut reg).expect("kbd cursor command family");
    crate::view_history::register(&mut reg).expect("view history command family");
    crate::appearance_cmds::register(&mut reg).expect("appearance command family");
    crate::appearance_opacity::register(&mut reg).expect("appearance opacity command");
    crate::emphasis::register(&mut reg).expect("emphasis command family");
    crate::filter_display::register(&mut reg).expect("filter display command family");
    crate::ratsnest_view::register(&mut reg).expect("ratsnest view command family");
    crate::net_colours::register(&mut reg).expect("net colours command family");
    crate::highlight::register(&mut reg).expect("highlight command family");
    crate::net_rows::register_report(&mut reg).expect("net report command");
    crate::vis_presets::register(&mut reg).expect("visibility presets command family");
    ui::register(&mut reg).expect("ui command family");
    ui_customise::register(&mut reg).expect("ui customise command family");
    stack::register(&mut reg).expect("stack command family");
    stack_symmetry::register(&mut reg).expect("stack symmetry command family");
    stack_template::register(&mut reg).expect("stack template command family");
    stack_thickness::register(&mut reg).expect("stack thickness command family");
    stack_impedance::register(&mut reg).expect("stack impedance command family");
    layers::register(&mut reg).expect("layer and origin command family");
    layer_content::register(&mut reg).expect("layer content command family");
    calc::register(&mut reg).expect("calculator command family");
    calc_aux::register(&mut reg).expect("auxiliary calculator command family");
    crate::layer_cmds::register(&mut reg).expect("active layer command family");
    setup::register(&mut reg).expect("setup command family");
    setup_import::register(&mut reg).expect("setup import command");
    import::register(&mut reg).expect("import command family");
    export::register(&mut reg).expect("export command family");
    plot::register(&mut reg).expect("plot command family");
    defaults::register(&mut reg).expect("defaults command family");
    shape::register(&mut reg).expect("shape boolean command family");
    lock::register(&mut reg).expect("lock command family");
    mech::register(&mut reg).expect("mechanical ownership command family");
    unused_pads::register(&mut reg).expect("unused_pads command family");
    rules::register(&mut reg).expect("rules exchange command family");
    sim::register(&mut reg).expect("simulation setup command family");
    crate::keymap::register(&mut reg).expect("keymap command family");
    crate::keymap_io::register(&mut reg).expect("keymap io command family");
    crate::keymap_preset::register(&mut reg).expect("keymap preset command");
    crate::grid::register(&mut reg).expect("grid command family");
    crate::guides::register(&mut reg).expect("guide command family");
    crate::help::register(&mut reg).expect("help command family");
    crate::origin::register(&mut reg).expect("origin command family");
    crate::grid_switch::register(&mut reg).expect("grid switch command family");
    crate::grid_types::register(&mut reg).expect("grid types command family");
    crate::prefs::register(&mut reg).expect("prefs command family");
    let _ = reg.prefs().register_schema(crate::prefs_network::register);
    crate::prefs_profiles::register(&mut reg).expect("prefs profiles command family");
    crate::gesture::register(&mut reg).expect("gesture preferences");
    crate::touchpad::register(&mut reg).expect("touchpad command family");
    crate::query::register(&mut reg).expect("query selection command family");
    crate::query_store::register(&mut reg).expect("query store command family");
    crate::rotation::register(&mut reg).expect("rotation command family");
    crate::select_slots::register(&mut reg).expect("selection slots command family");
    crate::select_filter::register(&mut reg).expect("select filter command family");
    crate::select_narrow::register(&mut reg).expect("select narrow command family");
    crate::select_all::register(&mut reg).expect("bulk selection command family");
    crate::tools::select_shapes::register(&mut reg).expect("shape selection command family");
    crate::select_connected::register(&mut reg).expect("select connected command");
    crate::select_net::register(&mut reg).expect("select net command family");
    crate::select_similar::register(&mut reg).expect("select similar command");
    crate::select_structure::register(&mut reg).expect("select structure command family");
    crate::angle::register(&mut reg).expect("angle command family");
    crate::online_drc::register(&mut reg).expect("online DRC command family");
    crate::measure_objects::register(&mut reg).expect("measure objects command");
    crate::inspect_report::register(&mut reg).expect("inspect report command family");
    crate::next_unrouted::register(&mut reg).expect("next unrouted command family");
    crate::tools::steps::register(&mut reg).expect("tool steps command family");
    crate::macro_rec::register(&mut reg).expect("macro command family");
    crate::usage::register(&mut reg).expect("usage data command family");
    script::register(&mut reg, plugins.clone()).expect("script command family");
    crate::bug_report::register(&mut reg, plugins.clone()).expect("help command family");
    menus_part_b::apply(&mut reg);
    script::register_plugins(plugins, &mut reg, project);
    reg
}

/// An engine result as a command reply.
pub(crate) fn reply(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
