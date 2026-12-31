use std::path::Path;
use ticad_edit::Registry;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_model::{LayerId, Point, Rect};
use ticad_render::{LayerFilter, ViewRequest};

fn setup() -> (Engine, Registry) {
    let mut e = Engine::new();
    e.open(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb"),
    )
    .unwrap();
    (e, ticad_edit::commands::registry())
}

fn rev(e: &mut Engine) -> u64 {
    e.s_mut().unwrap().rev()
}

/// A stub analysis: `analysis.run` and `analysis.export` need one, and none ships yet.
struct StubAnalysis;

impl ticad_signal::analysis::Analysis for StubAnalysis {
    fn id(&self) -> &'static str {
        "stub"
    }
    fn params(&self) -> ticad_signal::analysis::Schema {
        Vec::new()
    }
    fn run(
        &self,
        s: &ticad_core::Snapshot,
        _: &ticad_signal::analysis::Params,
        _: &ticad_core::jobs::JobCtx,
    ) -> ticad_signal::analysis::AnalysisResult {
        use ticad_signal::analysis::{AnalysisResult, Cell, Column, Row};
        let rows = s.board.nets.iter().skip(1).map(|n| Row { cells: vec![Cell::Text(n.clone())], items: Vec::new() });
        AnalysisResult { columns: vec![Column::new("net")], rows: rows.collect(), ..AnalysisResult::default() }
    }
}

#[test]
fn commands_query_replies_match_engine_methods() {
    let (mut e, r) = setup();
    let want = e.footprints(Some("U"), 200).unwrap();
    assert_eq!(
        r.invoke(
            &mut e,
            "query.footprints",
            Params::new().text("filter", "U")
        )
        .text,
        want
    );
    let want = e.footprints(None, 3).unwrap();
    assert_eq!(
        r.invoke(&mut e, "footprints", Params::new().text("limit", "3"))
            .text,
        want
    );
    let want = e.footprint("U3").unwrap();
    assert_eq!(
        r.invoke(
            &mut e,
            "query.footprint",
            Params::new().text("reference", "U3")
        )
        .text,
        want
    );
    let net = e.board().unwrap().nets[1].clone();
    let want = e.net(&net).unwrap();
    assert_eq!(
        r.invoke(&mut e, "query.net", Params::new().text("net", &net))
            .text,
        want
    );
    let want = e.unrouted(50).unwrap();
    assert_eq!(r.invoke(&mut e, "query.unrouted", Params::new()).text, want);
    let want = e.placement_score(10).unwrap();
    assert_eq!(
        r.invoke(&mut e, "query.placement_score", Params::new())
            .text,
        want
    );
    let want = e.layer_report(None).unwrap();
    assert_eq!(r.invoke(&mut e, "query.layers", Params::new()).text, want);
    let want = e.layer_report(Some(LayerId::F_CU)).unwrap();
    assert_eq!(
        r.invoke(&mut e, "layers", Params::new().text("layer", "F.Cu"))
            .text,
        want
    );
    let want = e
        .probe(Point::mm(50.0, 50.0), Some(LayerId::F_CU), 0)
        .unwrap();
    let got = r.invoke(
        &mut e,
        "query.probe",
        Params::new()
            .text("x", "50")
            .text("y", "50")
            .text("layer", "F.Cu"),
    );
    assert_eq!(got.text, want);
    let want = e.footprint("U3").unwrap();
    assert_eq!(
        r.invoke(&mut e, "footprint", Params::new().text("reference", "U3"))
            .text,
        want
    );
    let want = e.net(&net).unwrap();
    assert_eq!(
        r.invoke(&mut e, "net", Params::new().text("net", &net))
            .text,
        want
    );
    let want = e.unrouted(5).unwrap();
    assert_eq!(
        r.invoke(&mut e, "unrouted", Params::new().text("limit", "5"))
            .text,
        want
    );
    let want = e.placement_score(3).unwrap();
    assert_eq!(
        r.invoke(&mut e, "placement_score", Params::new().text("limit", "3"))
            .text,
        want
    );
    let want = e.probe(Point::mm(50.0, 50.0), None, 0).unwrap();
    assert_eq!(
        r.invoke(
            &mut e,
            "probe",
            Params::new().text("x", "50").text("y", "50")
        )
        .text,
        want
    );
    // errors come through as errors
    assert!(
        r.invoke(
            &mut e,
            "query.footprint",
            Params::new().text("reference", "NOPE")
        )
        .is_error
    );
    // view.render returns the image through Reply, the same as the direct call
    let direct = e
        .view_simple(
            Some((50.0, 50.0)),
            Some((20.0, 20.0)),
            Some(64),
            ticad_render::LayerFilter::Default,
            None,
        )
        .unwrap();
    let got = r.invoke(
        &mut e,
        "view.render",
        Params::new()
            .text("x", "50")
            .text("y", "50")
            .text("width", "20")
            .text("tokens", "64"),
    );
    assert!(!got.is_error, "{}", got.text);
    assert!(got.png.is_some());
    assert_eq!(got.png, direct.png);
    assert_eq!(got.text, direct.text);
    view_options(&mut e, &r, &net);
}

fn same(e: &mut Engine, r: &Registry, p: Params, req: ViewRequest) {
    let want = e.view(&req, &[]).unwrap();
    let got = r.invoke(e, "view", p);
    assert!(!got.is_error, "{}", got.text);
    assert_eq!(got.png, want.png);
    assert_eq!(got.text, want.text);
}

fn view_options(e: &mut Engine, r: &Registry, net: &str) {
    let d = ViewRequest {
        tokens: Some(48),
        labels: true,
        grid: true,
        ..Default::default()
    };
    // whole-board default
    same(e, r, Params::new().text("tokens", "48"), d.clone());
    let id = e.board().unwrap().net(net).unwrap().0;
    same(
        e,
        r,
        Params::new()
            .text("tokens", "48")
            .text("highlight_net", net),
        ViewRequest {
            highlight_net: Some(id),
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new()
            .text("tokens", "48")
            .text("layers", "F.Cu,Edge.Cuts"),
        ViewRequest {
            layers: LayerFilter::Only(vec![
                e.layer("F.Cu").unwrap(),
                e.layer("Edge.Cuts").unwrap(),
            ]),
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("layers", "cu"),
        ViewRequest {
            layers: LayerFilter::Copper,
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("active", "B.Cu"),
        ViewRequest {
            active: Some(e.layer("B.Cu").unwrap()),
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("grid", "false"),
        ViewRequest {
            grid: false,
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("heat", "true"),
        ViewRequest {
            heat: true,
            ..d.clone()
        },
    );
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("labels", "false"),
        ViewRequest {
            labels: false,
            ..d.clone()
        },
    );
    // explicit centre and size in mm, height defaulting to width
    same(
        e,
        r,
        Params::new()
            .text("x", "50")
            .text("y", "50")
            .text("width", "20")
            .text("height", "10")
            .text("tokens", "48"),
        ViewRequest {
            center_mm: Some((50.0, 50.0)),
            size_mm: Some((20.0, 10.0)),
            ..d.clone()
        },
    );
    // fit: the fitted rectangle plus 1 mm, as the MCP and tl views do
    let rect = e
        .board()
        .unwrap()
        .footprint("U3")
        .unwrap()
        .pads
        .iter()
        .fold(Rect::EMPTY, |a, p| a.union(&ticad_model::geom::pad_bbox(p)));
    let rect = e
        .board()
        .unwrap()
        .footprint("U3")
        .unwrap()
        .graphics
        .iter()
        .fold(rect, |a, g| a.union(&ticad_model::geom::graphic_bbox(g)));
    let req = ViewRequest {
        center_mm: Some((
            ticad_model::to_mm(rect.center().x),
            ticad_model::to_mm(rect.center().y),
        )),
        size_mm: Some((
            ticad_model::to_mm(rect.width()) + 1.0,
            ticad_model::to_mm(rect.height()) + 1.0,
        )),
        ..d.clone()
    };
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("fit", "ref:U3"),
        req,
    );
    let board = e.board().unwrap().bbox();
    let bb = ViewRequest {
        center_mm: Some((
            ticad_model::to_mm(board.center().x),
            ticad_model::to_mm(board.center().y),
        )),
        size_mm: Some((
            ticad_model::to_mm(board.width()) + 1.0,
            ticad_model::to_mm(board.height()) + 1.0,
        )),
        ..d.clone()
    };
    same(
        e,
        r,
        Params::new().text("tokens", "48").text("fit", "board"),
        bb,
    );
    for bad in ["fit", "x"] {
        let v = if bad == "fit" { "nonsense" } else { "abc" };
        assert!(
            r.invoke(e, "view.render", Params::new().text(bad, v))
                .is_error
        );
    }
}

#[test]
fn commands_query_make_no_commit() {
    // The board is a temp copy with a project library table beside it, for lib.footprint_copy.
    let project = std::env::temp_dir().join(format!("ticad_cq_project_{}", std::process::id()));
    struct TempProject(std::path::PathBuf);
    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _ = std::fs::remove_dir_all(&project);
    std::fs::create_dir_all(project.join("cq.pretty")).unwrap();
    let _project_guard = TempProject(project.clone());
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
    for file in ["pic_programmer.kicad_pcb", "pic_programmer.kicad_pro"] {
        std::fs::write(project.join(file), std::fs::read(source.join(file)).unwrap()).unwrap();
    }
    std::fs::write(project.join("fp-lib-table"), "(fp_lib_table (lib (name cq) (type KiCad) (uri ${KIPRJMOD}/cq.pretty)))\n").unwrap();
    std::fs::write(project.join("cq.pretty/Part.kicad_mod"), "(footprint \"Part\" (layer \"F.Cu\"))\n").unwrap();
    std::fs::write(project.join("release.ticad_job"), "version = 1\n\n[[step]]\ngenerator = \"excellon\"\n").unwrap();
    let mut e = Engine::new();
    e.open(&project.join("pic_programmer.kicad_pcb")).unwrap();
    let r = ticad_edit::commands::registry();
    let (obj_a, obj_b) = {
        let b = e.board().unwrap();
        (b.footprints[0].uuid.clone(), b.tracks[0].uuid.clone())
    };
    r.prefs()
        .register_schema(|schema| {
            schema
                .register(ticad_edit::prefs::SettingDef::new(
                    "display.anti_alias",
                    "Display",
                    "Anti-aliasing",
                    "Smooth edges on the 2D board canvas.",
                    ticad_edit::prefs::PrefValue::Bool(true),
                ))
                .expect("register test preference");
        })
        .expect("register preference schema");
    struct TempFile(std::path::PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let net_path =
        std::env::temp_dir().join(format!("ticad_commands_query_{}.net", std::process::id()));
    let _net_guard = TempFile(net_path.clone());
    let preset_path = std::env::temp_dir().join(format!("ticad_commands_query_{}.layerset", std::process::id()));
    let _preset_guard = TempFile(preset_path.clone());
    let preset_str = preset_path.display().to_string();
    std::fs::write(
        &net_path,
        "(export (version \"E\")\n  (design (source \"query\") (date \"\") (tool \"query\"))\n  (components)\n  (nets (net (code \"1\") (name \"GND\"))))\n",
    )
    .expect("write temp netlist");
    let net_str = net_path.display().to_string();
    let net_export_path =
        std::env::temp_dir().join(format!("ticad_commands_query_export_{}.net", std::process::id()));
    let _net_export_guard = TempFile(net_export_path.clone());
    let net_export_str = net_export_path.display().to_string();
    let net = e.board().unwrap().nets[1].clone();
    // The matched group that matched.check reads is defined before the loop, so the check is not a
    // refusal; the definition is a commit made here, not by the check.
    let setup = [
        (
            "netgroup.define",
            Params::new().text("name", "wf_bus").text("members", &net),
        ),
        (
            "matched.set",
            Params::new()
                .text("group", "wf_bus")
                .text("measure", "length")
                .text("reference", "longest")
                .text("tolerance", "0.5"),
        ),
        // Read by stack.impedance_list and stack.impedance_solve.
        (
            "stack.impedance_add",
            Params::new()
                .text("name", "SE50")
                .text("target", "50")
                .text("layers", "F.Cu")
                .text("structure", "microstrip"),
        ),
    ];
    for (id, p) in setup {
        let reply = r.invoke(&mut e, id, p);
        assert!(!reply.is_error, "setup {id}: {}", reply.text);
    }
    let view_cfg_path =
        std::env::temp_dir().join(format!("ticad_commands_query_{}.toml", std::process::id()));
    let _view_cfg_guard = TempFile(view_cfg_path.clone());
    let view_cfg_str = view_cfg_path.display().to_string();
    let theme_export_path = std::env::temp_dir()
        .join(format!("ticad_commands_query_theme_{}.toml", std::process::id()));
    let _theme_export_guard = TempFile(theme_export_path.clone());
    let theme_export_str = theme_export_path.display().to_string();
    let stack_template_path = std::env::temp_dir()
        .join(format!("ticad_commands_query_stack_{}.toml", std::process::id()));
    let _stack_template_guard = TempFile(stack_template_path.clone());
    let stack_template_str = stack_template_path.display().to_string();
    let keys_export_path = std::env::temp_dir()
        .join(format!("ticad_commands_query_keys_{}.keymap", std::process::id()));
    let _keys_export_guard = TempFile(keys_export_path.clone());
    let keys_export_str = keys_export_path.display().to_string();
    let keys_list_html_path = std::env::temp_dir()
        .join(format!("ticad_commands_query_keys_list_{}.html", std::process::id()));
    let keys_list_txt_path = keys_list_html_path.with_extension("txt");
    let _keys_list_html_guard = TempFile(keys_list_html_path.clone());
    let _keys_list_txt_guard = TempFile(keys_list_txt_path);
    let keys_list_str = keys_list_html_path.display().to_string();
    let prefs_export_path = std::env::temp_dir()
        .join(format!("ticad_commands_query_prefs_{}.toml", std::process::id()));
    let _prefs_export_guard = TempFile(prefs_export_path.clone());
    let prefs_export_str = prefs_export_path.display().to_string();
    r.profiles()
        .define(ticad_edit::prefs_profiles::Profile {
            name: "query-profile".into(),
            layout: ticad_edit::prefs_profiles::LayoutProfile {
                preset: "default".into(),
                panels: Default::default(),
            },
            keymap_preset: "ticad".into(),
            bindings: Vec::new(),
            unbinds: Vec::new(),
            ui_theme: ticad_edit::theme::ThemePreference::Dark,
            canvas_theme: "standard-dark".into(),
        })
        .expect("define query-profile");
    let grp_reply = r.invoke(
        &mut e,
        "group.create",
        Params::new()
            .text("name", "query_group")
            .text("items", &format!("{obj_a} {obj_b}")),
    );
    assert!(!grp_reply.is_error, "group.create: {}", grp_reply.text);
    let findings_path = std::env::temp_dir().join(format!("ticad_cq_findings_{}.json", std::process::id()));
    let findings_str = findings_path.to_string_lossy().into_owned();
    let report_path = std::env::temp_dir().join(format!("ticad_cq_drc_report_{}.json", std::process::id()));
    let report_str = report_path.to_string_lossy().into_owned();
    let altium_out_path = std::env::temp_dir().join(format!("ticad_cq_altium_{}.PcbDoc", std::process::id()));
    let altium_out_str = altium_out_path.to_string_lossy().into_owned();
    let pcad_out_path = std::env::temp_dir().join(format!("ticad_cq_pcad_{}.pcb", std::process::id()));
    let pcad_out_str = pcad_out_path.to_string_lossy().into_owned();
    let dsn_out_path = std::env::temp_dir().join(format!("ticad_cq_dsn_{}.dsn", std::process::id()));
    let dsn_out_str = dsn_out_path.to_string_lossy().into_owned();
    let idf_out_path = std::env::temp_dir().join(format!("ticad_cq_idf_{}.emn", std::process::id()));
    let idf_out_str = idf_out_path.to_string_lossy().into_owned();
    let ipc_out_path = std::env::temp_dir().join(format!("ticad_cq_ipc2581_{}.xml", std::process::id()));
    let ipc_out_str = ipc_out_path.to_string_lossy().into_owned();
    let odb_out_path = std::env::temp_dir().join(format!("ticad_cq_odb_{}.tgz", std::process::id()));
    let odb_out_str = odb_out_path.to_string_lossy().into_owned();
    let d356_out_path = std::env::temp_dir().join(format!("ticad_cq_ipcd356_{}.d356", std::process::id()));
    let d356_out_str = d356_out_path.to_string_lossy().into_owned();
    let net_report_path = std::env::temp_dir().join(format!("ticad_cq_net_report_{}.csv", std::process::id()));
    let net_report_str = net_report_path.to_string_lossy().into_owned();
    let analysis_path = std::env::temp_dir().join(format!("ticad_cq_analysis_{}.csv", std::process::id()));
    let analysis_str = analysis_path.to_string_lossy().into_owned();
    r.analysis().register(std::sync::Arc::new(StubAnalysis)).expect("register the stub analysis");
    let calls: Vec<(&str, Params)> = vec![
        ("analysis.run", Params::new().text("id", "stub")),
        ("analysis.export", Params::new().text("id", "stub").text("file", &analysis_str)),
        ("view.analysis_overlay", Params::new().text("id", "stub")),
        ("query.footprints", Params::new()),
        ("query.footprint", Params::new().text("reference", "U3")),
        ("query.net", Params::new().text("net", &net)),
        ("query.unrouted", Params::new()),
        ("query.probe", Params::new().text("x", "50").text("y", "50")),
        ("query.placement_score", Params::new()),
        ("query.layers", Params::new()),
        ("view.render", Params::new().text("tokens", "32")),
        ("object.get", Params::new().text("target", "U3")),
        ("object.kinds", Params::new()),
        ("object.props", Params::new().text("kind", "track")),
        ("view.units", Params::new().text("unit", "mm")),
        ("view.toggle_units", Params::new()),
        ("view.zoom", Params::new().text("level", "200%")),
        ("view.zoom_in", Params::new()),
        ("view.zoom_out", Params::new()),
        ("view.zoom_preset_next", Params::new()),
        ("view.zoom_preset_prev", Params::new()),
        ("view.pan_left", Params::new()),
        ("view.pan_right", Params::new()),
        ("view.pan_up", Params::new()),
        ("view.pan_down", Params::new()),
        ("view.back", Params::new()),
        ("view.forward", Params::new()),
        ("view.save", Params::new().text("name", "query-view")),
        ("view.restore", Params::new().text("name", "query-view")),
        ("view.delete", Params::new().text("name", "query-view")),
        ("view.theme", Params::new().text("name", "standard-dark")),
        ("view.cursor_readout", Params::new().text("state", "on")),
        ("view.zoom_fit_all", Params::new()),
        ("view.zoom_fit_board", Params::new()),
        ("view.zoom_fit_selection", Params::new()),
        ("view.zoom_rect", Params::new()),
        (
            "view.show",
            Params::new().text("class", "track").text("visible", "off"),
        ),
        (
            "view.fill",
            Params::new().text("class", "track").text("mode", "outline"),
        ),
        (
            "view.zones",
            Params::new().text("mode", "outline").text("hatch", "edge"),
        ),
        ("view.ratsnest", Params::new().text("visible", "off")),
        ("view.ratsnest_toggle", Params::new()),
        (
            "view.ratsnest_style",
            Params::new().text("mode", "curved").text("thickness", "2.0"),
        ),
        (
            "view.ratsnest_net",
            Params::new().text("net", "GND").text("visible", "off"),
        ),
        (
            "view.ratsnest_class",
            Params::new().text("class", "Default").text("visible", "off"),
        ),
        (
            "view.ratsnest_layer_colours",
            Params::new().text("enabled", "on"),
        ),
        (
            "view.ratsnest_local",
            Params::new().text("enabled", "on"),
        ),
        ("view.flip", Params::new()),
        ("view.scrollbars", Params::new().text("state", "on")),
        ("view.rulers", Params::new().text("state", "on")),
        ("view.sheet", Params::new().text("state", "on")),
        ("view.grid", Params::new().text("state", "on")),
        ("view.density_map", Params::new().text("mode", "placement")),
        ("place.density_map", Params::new().text("mode", "congestion")),
        ("view.goto", Params::new().text("target", "0,0")),
        ("view.preset", Params::new().text("name", "copper")),
        ("view.preset_save", Params::new().text("name", "query_test_preset")),
        ("view.preset_list", Params::new()),
        ("view.preset_cycle", Params::new()),
        ("view.preset_export", Params::new().text("name", "copper").text("file", &preset_str)),
        ("view.preset_import", Params::new().text("file", &preset_str).text("name", "imported_copper")),
        (
            "view.config_save",
            Params::new().text("file", &view_cfg_str),
        ),
        (
            "view.config_load",
            Params::new().text("file", &view_cfg_str),
        ),
        ("board.info", Params::new()),
        ("board.close", Params::new()),
        ("board.switch", Params::new().text("board", "main")),
        ("plugin.list", Params::new()),
        ("plugin.reload", Params::new()),
        (
            "rules.explain_clearance",
            Params::new().text("a", "U3.1").text("b", "U3.2"),
        ),
        ("rules.explain_item", Params::new().text("target", "U3.1")),
        ("rules.precedence", Params::new()),
        (
            "matched.check",
            Params::new()
                .text("group", "wf_bus")
                .text("values", "10.0,10.4,9.0"),
        ),
        (
            "keys.bind",
            Params::new()
                .text("command", "view.toggle_units")
                .text("key", "Q"),
        ),
        ("keys.unbind", Params::new().text("key", "Q")),
        ("keys.export", Params::new().text("file", &keys_export_str)),
        ("keys.import", Params::new().text("file", &keys_export_str)),
        ("keys.list", Params::new().text("file", &keys_list_str)),
        ("keys.preset", Params::new().text("name", "ticad")),
        ("netlist.plan", Params::new().text("path", &net_str)),
        ("netlist.rule_diff", Params::new().text("path", &net_str)),
        ("netlist.export", Params::new().text("path", &net_export_str)),
        (
            "prefs.get",
            Params::new().text("path", "display.anti_alias"),
        ),
        (
            "prefs.set",
            Params::new()
                .text("path", "display.anti_alias")
                .text("value", "false"),
        ),
        (
            "prefs.reset",
            Params::new().text("path", "display.anti_alias"),
        ),
        ("prefs.export", Params::new().text("file", &prefs_export_str)),
        ("prefs.import", Params::new().text("file", &prefs_export_str)),
        ("prefs.undo", Params::new()),
        ("prefs.redo", Params::new()),
        ("profile.save", Params::new().text("name", "query-saved-profile")),
        ("profile.switch", Params::new().text("name", "query-profile")),
        ("setup.get", Params::new().text("name", "sheet.size")),
        ("ui.theme", Params::new().text("theme", "dark")),
        ("ui.language", Params::new().text("language", "en")),
        ("select.query", Params::new().text("expr", "Type == 'Track'")),
        ("filter.query", Params::new().text("expr", "Type == 'Via'")),
        ("filter.display_mode", Params::new().text("mode", "mask")),
        ("filter.intensity", Params::new().text("value", "75%")),
        ("filter.clear", Params::new()),
        ("panel.show", Params::new().text("id", "properties")),
        ("workspace.reset", Params::new()),
        ("workspace.save", Params::new().text("name", "query-ws")),
        ("workspace.switch", Params::new().text("name", "Layout")),
        ("window.tabs", Params::new()),
        ("window.tile", Params::new().text("orientation", "horizontal")),
        ("window.detach", Params::new()),
        ("view.new", Params::new()),
        ("board.setup", Params::new()),
        ("edit.rotation_step", Params::new().text("angle", "45")),
        ("snap.angle", Params::new().text("mode", "45")),
        ("snap.angle_cycle", Params::new()),
        ("theme.new", Params::new().text("name", "query-theme")),
        (
            "theme.set",
            Params::new()
                .text("name", "query-theme")
                .text("item", "background")
                .text("colour", "#101820"),
        ),
        (
            "theme.export",
            Params::new()
                .text("name", "query-theme")
                .text("file", &theme_export_str),
        ),
        (
            "theme.import",
            Params::new()
                .text("file", &theme_export_str)
                .text("name", "query-theme-copy"),
        ),
        ("theme.delete", Params::new().text("name", "query-theme")),
        ("select.all", Params::new()),
        ("select.connected", Params::new()),
        (
            "select.narrow",
            Params::new().text("types", "tracks"),
        ),
        (
            "select.exclude",
            Params::new().text("types", "tracks"),
        ),
        ("select.net", Params::new().text("net", &net)),
        ("select.net_copper", Params::new().text("net", &net)),
        ("select.net_remove", Params::new().text("net", &net)),
        (
            "select.similar",
            Params::new()
                .text("reference", "U1")
                .text("attributes", "Layer=same"),
        ),
        ("select.footprint_items", Params::new().text("footprint", "U1")),
        ("select.group", Params::new().text("group", "query_group")),
        ("select.block", Params::new().text("name", "/")),
        ("select.sheet", Params::new().text("name", "/")),
        ("select.component_class", Params::new().text("name", "Power")),
        ("select.set", Params::new()),
        ("select.all_on_layer", Params::new()),
        ("select.inside_outline", Params::new()),
        ("select.unconnected", Params::new()),
        ("select.store", Params::new().with("slot", ticad_engine::command::Value::Int(1))),
        ("select.recall", Params::new().with("slot", ticad_engine::command::Value::Int(1))),
        ("select.recall_add", Params::new().with("slot", ticad_engine::command::Value::Int(1))),
        ("select.filter_by", Params::new().with("slot", ticad_engine::command::Value::Int(1))),
        ("stack.check_symmetry", Params::new()),
        (
            "stack.save_template",
            Params::new().text("file", &stack_template_str),
        ),
        ("stack.thickness", Params::new()),
        ("stack.impedance_list", Params::new()),
        ("stack.impedance_solve", Params::new().text("name", "SE50")),
        ("drc.online_mode", Params::new().text("mode", "block")),
        ("drc.under_cursor", Params::new()),
        ("drc.next", Params::new()),
        ("drc.prev", Params::new()),
        ("macro.record", Params::new()),
        ("macro.stop", Params::new()),
        (
            "macro.save",
            Params::new().text(
                "file",
                &std::env::temp_dir()
                    .join(format!("ticad_cq_macro_{}.tl", std::process::id()))
                    .display()
                    .to_string(),
            ),
        ),
        (
            "inspect.distance",
            Params::new().text("a", &obj_a).text("b", &obj_b),
        ),
        ("inspect.report", Params::new().text("item", &obj_a)),
        ("inspect.report_copy", Params::new().text("item", &obj_a)),
        ("inspect.under_cursor", Params::new()),
        ("layer.set", Params::new().text("name", "F.Cu")),
        (
            "view.opacity",
            Params::new().text("target", "F.Cu").text("value", "50%"),
        ),
        ("view.emphasis", Params::new().text("mode", "dim")),
        ("view.emphasis_cycle", Params::new()),
        (
            "layer.show",
            Params::new().text("name", "F.Cu").text("visible", "off"),
        ),
        ("layer.next", Params::new()),
        ("layer.prev", Params::new()),
        ("layer.toggle_pair", Params::new()),
        ("select.filter", Params::new()),
        ("select.filter_reset", Params::new()),
        ("select.filter_type", Params::new().text("type", "tracks")),
        ("select.locked_selectable", Params::new()),
        (
            "origin.relative_set",
            Params::new()
                .with("x", ticad_engine::command::Value::Length(10_000_000))
                .with("y", ticad_engine::command::Value::Length(20_000_000)),
        ),
        ("find.text", Params::new().text("pattern", "R").text("in", "refs")),
        ("find.next", Params::new()),
        ("find.previous", Params::new()),
        ("outline.validate", Params::new()),
        ("netlist.log", Params::new()),
        ("netlist.back_annotate", Params::new()),
        ("route.width", Params::new().text("value", "rule")),
        ("route.via_size", Params::new().text("value", "rule")),
        ("route.via_type", Params::new().text("value", "auto")),
        ("route.mode", Params::new().text("mode", "ignore")),
        ("route.next_mode", Params::new()),
        ("route.toggle_posture", Params::new()),
        ("file.history_list", Params::new()),
        ("project.files", Params::new()),
        (
            "check.export_findings",
            Params::new().text("file", &findings_str),
        ),
        (
            "check.import_findings",
            Params::new().text("file", &findings_str),
        ),
        (
            "check.report",
            Params::new().text("file", &report_str).text("format", "json"),
        ),
        ("report.run", Params::new().text("kind", "statistics")),
        ("fab.exporters", Params::new()),
        ("fab.preset_list", Params::new()),
        ("plot.layers", Params::new()),
        ("git.status", Params::new()),
        ("git.log", Params::new()),
        ("lib.table_list", Params::new()),
        ("padstack.list", Params::new()),
        ("lib.search", Params::new().text("pattern", "resistor")),
        ("lib.generators", Params::new()),
        ("lib.compare", Params::new()),
        ("lib.check", Params::new().text("library", "cq")),
        ("lib.report", Params::new().text("library", "cq")),
        ("inspect.footprint_associations", Params::new()),
        ("lib.filter", Params::new().text("filter", "name ~ Part").text("library", "cq")),
        ("lib.footprint_copy", Params::new().text("footprint", "cq:Part")),
        ("job.explain", Params::new().text("job", "release").with("step", ticad_engine::command::Value::Int(1))),
        ("project.templates", Params::new()),
        ("guide.list", Params::new()),
        ("help.contents", Params::new()),
        ("help.open", Params::new().text("id", "route.begin")),
        ("cursor.left", Params::new()),
        ("cursor.right", Params::new()),
        ("cursor.up", Params::new()),
        ("cursor.down", Params::new()),
        ("cursor.click", Params::new()),
        ("cursor.double_click", Params::new()),
        ("export.altium", Params::new().text("file", &altium_out_str)),
        ("export.pcad", Params::new().text("file", &pcad_out_str)),
        ("export.dsn", Params::new().text("file", &dsn_out_str)),
        ("export.idf", Params::new().text("file", &idf_out_str)),
        ("export.ipc2581", Params::new().text("file", &ipc_out_str)),
        ("export.odb", Params::new().text("file", &odb_out_str)),
        ("export.ipcd356", Params::new().text("file", &d356_out_str)),
        ("select.lasso", Params::new().text("points", "100,100 130,100 130,130 100,130")),
        ("select.line", Params::new().text("points", "100,100 130,130")),
        ("select.outside", Params::new().text("points", "100,100 130,130")),
        ("query.save", Params::new().text("name", "cq_tracks").text("expr", "Type == 'Track'")),
        ("query.run", Params::new().text("name", "cq_tracks")),
        ("query.delete", Params::new().text("name", "cq_tracks")),
        ("place.unplaced", Params::new()),
        ("input.touchpad_defaults", Params::new()),
        ("ui.toolbar_add", Params::new().text("command", "view.toggle_units")),
        ("ui.toolbar_move", Params::new().text("command", "view.toggle_units").with("index", ticad_engine::command::Value::Int(0))),
        ("ui.toolbar_remove", Params::new().text("command", "view.toggle_units")),
        ("ui.toolbar_reset", Params::new()),
        ("ui.menu_add", Params::new().text("command", "view.toggle_units").text("path", "View")),
        ("ui.menu_move", Params::new().text("command", "view.toggle_units").text("path", "View").with("index", ticad_engine::command::Value::Int(0))),
        ("ui.menu_remove", Params::new().text("command", "view.toggle_units")),
        ("ui.menu_reset", Params::new()),
        ("samples.list", Params::new()),
        ("check.waivers", Params::new()),
        ("net.colour", Params::new().text("target", "GND").text("colour", "clear")),
        ("highlight.net", Params::new().text("names", "GND")),
        ("highlight.toggle", Params::new()),
        ("highlight.clear", Params::new()),
        ("highlight.dim", Params::new().with("intensity", ticad_engine::command::Value::Num(0.3))),
        ("net.report", Params::new().text("file", &net_report_str)),
        ("inspect.next_unrouted", Params::new()),
        ("inspect.prev_unrouted", Params::new()),
        ("markup.toggle", Params::new()),
        ("calc.delay_wavelength", Params::new().text("er", "4.5").text("length", "100mm")),
        ("calc.attenuator", Params::new().text("attenuation", "10")),
        ("calc.regulator", Params::new().text("vref", "0.8").text("vout", "3.3")),
        ("calc.e_series", Params::new().text("value", "5000")),
        ("calc.colour_code", Params::new().text("value", "4700")),
        ("calc.cable_size", Params::new().text("gauge", "14")),
        ("calc.galvanic", Params::new().text("metal", "copper").text("other", "tin")),
        ("help.version_info", Params::new()),
        ("help.report_bug", Params::new()),
        ("calc.track_current", Params::new().text("current", "1")),
        ("calc.fusing_current", Params::new().text("width", "1mm")),
        ("calc.tline", Params::new().text("width", "0.3mm").text("height", "0.2mm")),
        ("calc.via", Params::new().text("drill", "0.3mm").text("pad", "0.6mm").text("antipad", "1mm").text("length", "1.6mm")),
        ("usage.show", Params::new()),
        ("usage.reset_id", Params::new()),
        ("project.recent", Params::new()),
        ("project.clear_recent", Params::new()),
        ("help.tour", Params::new()),
        ("help.tour_skip", Params::new()),
        ("view3d.open", Params::new()),
        ("view3d.preset", Params::new().text("name", "top")),
        ("view3d.orbit", Params::new().text("azimuth", "30")),
        ("view3d.zoom", Params::new().text("factor", "2")),
        ("view3d.fit", Params::new()),
    ];
    // every read-only command and every query.* / view.* command is in the list above
    let listed: Vec<&str> = calls.iter().map(|(id, _)| *id).collect();
    for spec in r.iter() {
        let family = spec.id.starts_with("query.") || spec.id.starts_with("view.");
        if family || spec.read_only {
            assert!(
                spec.read_only && listed.contains(&spec.id.as_str()),
                "{} is not declared read-only or not covered",
                spec.id
            );
        }
    }
    r.cursor_click().set_handler(|_| true);
    // help.report_bug must not start a browser from a test.
    r.bug_report().set_opener(|_| Ok(()));
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let git_dir = TempDir(std::env::temp_dir().join(format!("ticad_cq_git_{}", std::process::id())));
    std::fs::create_dir_all(&git_dir.0).unwrap();
    let git_board = git_dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb"), &git_board).unwrap();
    let mut git_e = Engine::new();
    git_e.open(&git_board).unwrap();
    let init = r.invoke(&mut git_e, "git.init", Params::new());
    assert!(!init.is_error, "{}", init.text);
    for (id, p) in calls {
        assert!(
            r.get(id).unwrap().read_only,
            "{id} must be declared read-only"
        );
        // Git looks above the board for a repository: the corpus board would give it this checkout.
        let e = if id.starts_with("git.") { &mut git_e } else { &mut e };
        let before = rev(e);
        let hist = e.s_mut().unwrap().history().len();
        let reply = r.invoke(e, id, p);
        assert!(!reply.is_error, "{id}: {}", reply.text);
        assert_eq!(rev(e), before, "{id} changed the revision");
        assert_eq!(
            e.s_mut().unwrap().history().len(),
            hist,
            "{id} added history"
        );
    }
    let _ = std::fs::remove_file(
        std::env::temp_dir().join(format!("ticad_cq_macro_{}.tl", std::process::id())),
    );
    let _ = std::fs::remove_file(&findings_path);
    let _ = std::fs::remove_file(&idf_out_path);
    let _ = std::fs::remove_file(idf_out_path.with_extension("emp"));
    let _ = std::fs::remove_file(&report_path);
    let _ = std::fs::remove_file(&altium_out_path);
    let _ = std::fs::remove_file(&pcad_out_path);
    let _ = std::fs::remove_file(&dsn_out_path);
    let _ = std::fs::remove_file(&ipc_out_path);
    let _ = std::fs::remove_file(&odb_out_path);
    let _ = std::fs::remove_file(&d356_out_path);
    let _ = std::fs::remove_file(&net_report_path);
    let _ = std::fs::remove_file(&analysis_path);
}
