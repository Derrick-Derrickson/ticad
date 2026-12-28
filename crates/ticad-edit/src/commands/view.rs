//! View commands: `view.theme`, `view.zoom_fit_board`, `view.zoom_fit_all`,
//! `view.zoom_fit_selection`, and `view.zoom_rect`. Changes editor state only and makes no commit.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefType, PrefValue, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::view::{ViewState, ViewportSize};
use crate::view_config::ViewConfig;
use crate::view_fit::{
    fit_margin_from_prefs, register_view_fit_prefs, zoom_fit_all_with_sheet, zoom_fit_board,
    zoom_fit_selection, zoom_to_rect, FitOutcome,
};
use crate::view_zoom::ViewHandle;
use std::path::Path;
use ticad_engine::{Engine, Reply};
use ticad_model::units::{Point, Rect};
use ticad_render::{Antialiasing, PREF_ANTIALIASING};

fn apply_fit<F>(view: &ViewHandle, f: F) -> Reply
where
    F: FnOnce(&ViewState, ViewportSize) -> FitOutcome,
{
    let mut status = String::new();
    view.update(|state, viewport, _| {
        let outcome = f(state, viewport);
        status = outcome.status;
        if outcome.changed {
            outcome.view
        } else {
            state.clone()
        }
    });
    view.set_status_message(status.clone());
    Reply::text(status)
}

/// Preference path controlling whether the cursor heads-up readout overlay is shown (REQ_UI_075).
pub const PREF_CURSOR_READOUT: &str = "display.cursor_readout";

/// Register display view settings (`display.antialiasing`, `display.cursor_readout`) into a preference [`PrefSchema`].
pub fn register_view_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ANTIALIASING).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ANTIALIASING,
                "Display",
                "Canvas antialiasing",
                "Choose the canvas antialiasing level: off (fastest, binary edges), fast (1x shader SDF), or high (4x MSAA + smoothstep).",
                PrefValue::String(Antialiasing::default().as_str().into()),
            )
            .with_type(PrefType::Enum(
                Antialiasing::ALL.iter().map(|a| a.as_str().into()).collect(),
            )),
        );
    }
    if schema.get(PREF_CURSOR_READOUT).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_CURSOR_READOUT,
            "Display",
            "Cursor readout overlay",
            "Show a heads-up readout near the cursor with position, delta, layer, grid, and hovered object details.",
            PrefValue::Bool(false),
        ));
    }
}

/// Register `view.theme`, display view preferences, and zoom-to-fit / zoom-rectangle commands.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_view_prefs);
    let _ = r.prefs().register_schema(crate::view_autopan::register_autopan_prefs);
    let appearance = r.appearance();
    let view = r.view();
    let selection = r.selection();
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_view_fit_prefs);
    let theme_store = r.theme_store();
    let store_save = theme_store.clone();

    let mut theme = CommandSpec::new("view.theme", "Set Canvas Colour Theme");
    theme.description = "Set the canvas colour theme by name.".into();
    theme.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "dark".into(),
        "light".into(),
        "canvas".into(),
    ];
    theme.menu = Some("View/Theme".into());
    theme.example = Some("view.theme name=standard-light".into());
    theme.read_only = true;
    let mut name_param = ParamSpec::required("name", ParamType::Text);
    name_param.doc =
        "Theme name (built-in: standard-dark, standard-light, colour-blind-dark, colour-blind-light, or a user theme)."
            .into();
    theme.params = vec![name_param];

    r.register(
        theme,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            if theme_store.resolve(name).is_some() {
                appearance.set_theme_name(name);
                Reply::text(format!("canvas theme {name}"))
            } else {
                Reply::error(format!(
                    "view.theme: unknown theme '{name}' (expected one of: {})",
                    theme_store.names().join(", ")
                ))
            }
        }),
    )?;

    // view.zoom_fit_board
    let mut fit_board = CommandSpec::new("view.zoom_fit_board", "Zoom to Fit Board");
    fit_board.description = "Zoom the canvas to fit the board outline within the configured margin.".into();
    fit_board.keywords = vec!["zoom".into(), "fit".into(), "board".into(), "outline".into()];
    fit_board.menu = Some("View/Zoom to Fit Board".into());
    fit_board.bindings = vec!["Home".into()];
    fit_board.example = Some("view.zoom_fit_board".into());
    fit_board.read_only = true;
    let v = view.clone();
    let pr = prefs.clone();
    r.register(
        fit_board,
        Box::new(move |e: &mut Engine, _| {
            let Ok(snap) = e.snapshot() else {
                return Reply::error("view.zoom_fit_board: no board is open");
            };
            let margin = fit_margin_from_prefs(&pr);
            apply_fit(&v, |state, viewport| zoom_fit_board(state, &snap, viewport, margin))
        }),
    )?;

    // view.zoom_fit_all
    let mut fit_all = CommandSpec::new("view.zoom_fit_all", "Zoom to Fit All Objects");
    fit_all.description = "Zoom the canvas to fit all objects on the board within the configured margin.".into();
    fit_all.keywords = vec!["zoom".into(), "fit".into(), "all".into(), "objects".into()];
    fit_all.menu = Some("View/Zoom to Fit All".into());
    fit_all.example = Some("view.zoom_fit_all".into());
    fit_all.read_only = true;
    let v = view.clone();
    let pr = prefs.clone();
    r.register(
        fit_all,
        Box::new(move |e: &mut Engine, _| {
            let Ok(snap) = e.snapshot() else {
                return Reply::error("view.zoom_fit_all: no board is open");
            };
            let margin = fit_margin_from_prefs(&pr);
            let include_sheet = v.sheet();
            apply_fit(&v, |state, viewport| {
                zoom_fit_all_with_sheet(state, &snap, viewport, margin, include_sheet)
            })
        }),
    )?;

    // view.zoom_fit_selection
    let mut fit_sel = CommandSpec::new("view.zoom_fit_selection", "Zoom to Fit Selection");
    fit_sel.description = "Zoom the canvas to fit the currently selected objects within the configured margin.".into();
    fit_sel.keywords = vec!["zoom".into(), "fit".into(), "selection".into()];
    fit_sel.menu = Some("View/Zoom to Fit Selection".into());
    fit_sel.example = Some("view.zoom_fit_selection".into());
    fit_sel.read_only = true;
    let v = view.clone();
    let sel_h = selection.clone();
    let pr = prefs.clone();
    r.register(
        fit_sel,
        Box::new(move |e: &mut Engine, _| {
            let Ok(snap) = e.snapshot() else {
                return Reply::error("view.zoom_fit_selection: no board is open");
            };
            let margin = fit_margin_from_prefs(&pr);
            sel_h.with(|sel| {
                apply_fit(&v, |state, viewport| zoom_fit_selection(state, &snap, sel, viewport, margin))
            })
        }),
    )?;

    // view.zoom_rect
    let mut zoom_rect = CommandSpec::new("view.zoom_rect", "Zoom to Rectangle");
    zoom_rect.description = "Activate the zoom-rectangle tool, or zoom directly to the given rectangle.".into();
    zoom_rect.keywords = vec!["zoom".into(), "rectangle".into(), "area".into(), "window".into()];
    zoom_rect.menu = Some("View/Zoom to Rectangle".into());
    zoom_rect.example = Some("view.zoom_rect".into());
    zoom_rect.read_only = true;
    zoom_rect.params = vec![
        ParamSpec::optional_keep("x1", ParamType::Length).unit("mm"),
        ParamSpec::optional_keep("y1", ParamType::Length).unit("mm"),
        ParamSpec::optional_keep("x2", ParamType::Length).unit("mm"),
        ParamSpec::optional_keep("y2", ParamType::Length).unit("mm"),
    ];
    let v = view.clone();
    r.register(
        zoom_rect,
        Box::new(move |_: &mut Engine, p| {
            let coords = (p.length("x1"), p.length("y1"), p.length("x2"), p.length("y2"));
            match coords {
                (None, None, None, None) => {
                    v.set_zoom_rect_active(true);
                    let msg = "zoom rectangle tool active".to_string();
                    v.set_status_message(msg.clone());
                    Reply::text(msg)
                }
                (Some(x1), Some(y1), Some(x2), Some(y2)) => {
                    let rect = Rect::from_points(Point::new(x1, y1), Point::new(x2, y2));
                    apply_fit(&v, |state, viewport| zoom_to_rect(state, rect, viewport))
                }
                _ => Reply::error(
                    "view.zoom_rect: provide all four of x1, y1, x2, y2 or none to activate the tool",
                ),
            }
        }),
    )?;

    let app_save = r.appearance();
    let mut config_save = CommandSpec::new("view.config_save", "Save View Configuration");
    config_save.description =
        "Save the current layer colours, visibilities, opacities and display modes to a view configuration file."
            .into();
    config_save.keywords = vec![
        "view".into(),
        "config".into(),
        "save".into(),
        "export".into(),
        "layers".into(),
        "colour".into(),
        "color".into(),
        "visibility".into(),
    ];
    config_save.menu = Some("View/Save Configuration…".into());
    config_save.example = Some("view.config_save view.toml".into());
    config_save.read_only = true;
    let mut save_file = ParamSpec::required("file", ParamType::Text);
    save_file.doc = "Path to the view configuration file to write.".into();
    config_save.params = vec![save_file];

    r.register(
        config_save,
        Box::new(move |e: &mut Engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("view.config_save: file path must not be empty");
            }
            let path = Path::new(file);
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned);
            let board = e.board().ok();
            let app = app_save.get();
            let theme = store_save
                .resolve(app.theme_name())
                .unwrap_or_else(crate::canvas_theme::CanvasTheme::standard_dark);
            let cfg = ViewConfig::from_appearance_with_theme(&app, &theme, board, name);
            match cfg.save_to_file(path) {
                Ok(()) => Reply::text(format!(
                    "saved view config to {file} ({} layers)",
                    cfg.layers.len()
                )),
                Err(err) => Reply::error(format!("view.config_save: {err}")),
            }
        }),
    )?;

    let app_load = r.appearance();
    let mut config_load = CommandSpec::new("view.config_load", "Load View Configuration");
    config_load.description =
        "Load layer colours, visibilities, opacities and display modes from a view configuration file."
            .into();
    config_load.keywords = vec![
        "view".into(),
        "config".into(),
        "load".into(),
        "import".into(),
        "layers".into(),
        "colour".into(),
        "color".into(),
        "visibility".into(),
    ];
    config_load.menu = Some("View/Load Configuration…".into());
    config_load.example = Some("view.config_load view.toml".into());
    config_load.read_only = true;
    let mut load_file = ParamSpec::required("file", ParamType::Text);
    load_file.doc = "Path to the view configuration file to read.".into();
    config_load.params = vec![load_file];

    r.register(
        config_load,
        Box::new(move |e: &mut Engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("view.config_load: file path must not be empty");
            }
            let cfg = match ViewConfig::load_from_file(Path::new(file)) {
                Ok(c) => c,
                Err(err) => return Reply::error(format!("view.config_load: {err}")),
            };
            let board = e.board().ok();
            let mut app = app_load.get();
            match cfg.apply_to_appearance(&mut app, board) {
                Ok(report) => {
                    app_load.set(app);
                    Reply::text(report.format_message(file))
                }
                Err(err) => Reply::error(format!("view.config_load: {err}")),
            }
        }),
    )?;

    // view.goto
    let mut goto_cmd = CommandSpec::new("view.goto", "Go to Coordinate, Ref, Net, Pad or Marker");
    goto_cmd.description =
        "Frame a coordinate, reference designator, net, pad or marker ID and place the cursor on it."
            .into();
    goto_cmd.keywords = vec![
        "goto".into(),
        "jump".into(),
        "find".into(),
        "coordinate".into(),
        "reference".into(),
        "net".into(),
        "pad".into(),
        "marker".into(),
    ];
    goto_cmd.menu = Some("View/Go To…".into());
    goto_cmd.example = Some("view.goto 10,20".into());
    goto_cmd.read_only = true;
    let mut target_param = ParamSpec::required("target", ParamType::Text);
    target_param.doc = "Coordinate (X,Y), reference designator, net name, pad (REF.PAD), or marker ID.".into();
    goto_cmd.params = vec![target_param];

    let v_goto = r.view();
    let u_goto = r.units();
    let pr_goto = r.prefs();
    r.register(
        goto_cmd,
        Box::new(move |e: &mut Engine, p| {
            let target_str = p.str("target").unwrap_or_default().trim();
            let Ok(snap) = e.snapshot() else {
                let msg = "view.goto: no board is open".to_string();
                v_goto.set_status_message(&msg);
                return Reply::error(msg);
            };
            let units = u_goto.get();
            match crate::goto::resolve_goto_target(&snap, target_str, units) {
                Ok(target) => {
                    let margin = fit_margin_from_prefs(&pr_goto);
                    v_goto.update(|state, viewport, _| {
                        crate::goto::frame_goto_target(state, &target, viewport, margin)
                    });
                    v_goto.set_board_cursor(Some(target.pos));
                    let msg = format!(
                        "Went to {} ({})",
                        target.label,
                        units.format_xy(target.pos.x, target.pos.y)
                    );
                    v_goto.set_status_message(&msg);
                    Reply::text(msg)
                }
                Err(err) => {
                    v_goto.set_status_message(&err);
                    Reply::error(err)
                }
            }
        }),
    )?;

    // view.cursor_readout
    let mut readout_cmd = CommandSpec::new("view.cursor_readout", "Cursor Readout Overlay");
    readout_cmd.description =
        "Switch the cursor heads-up readout overlay on or off.".into();
    readout_cmd.keywords = vec![
        "cursor".into(),
        "readout".into(),
        "hud".into(),
        "heads-up".into(),
        "overlay".into(),
        "hover".into(),
    ];
    readout_cmd.menu = Some("View/Cursor Readout".into());
    readout_cmd.example = Some("view.cursor_readout on".into());
    readout_cmd.read_only = true;
    readout_cmd.params = vec![
        ParamSpec::optional_keep("state", ParamType::Bool)
            .doc("Show or hide the cursor readout overlay (on/off, true/false; omit to toggle)."),
    ];
    let pr_readout = prefs.clone();
    let v_readout = view.clone();
    r.register(
        readout_cmd,
        Box::new(move |_: &mut Engine, p| {
            let current = pr_readout
                .get(PREF_CURSOR_READOUT)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let next = p.bool("state").unwrap_or(!current);
            if let Err(err) = pr_readout.set(PREF_CURSOR_READOUT, PrefValue::Bool(next)) {
                return Reply::error(format!("view.cursor_readout: {err}"));
            }
            let msg = format!("cursor readout {}", if next { "on" } else { "off" });
            v_readout.set_status_message(&msg);
            Reply::text(msg)
        }),
    )?;

    // view.scrollbars
    let mut scrollbars_cmd = CommandSpec::new("view.scrollbars", "Toggle Canvas Scrollbars");
    scrollbars_cmd.description =
        "Show or hide the optional horizontal and vertical canvas scrollbars.".into();
    scrollbars_cmd.keywords = vec![
        "scrollbars".into(),
        "scroll".into(),
        "pan".into(),
        "canvas".into(),
        "view".into(),
    ];
    scrollbars_cmd.menu = Some("View/Scrollbars".into());
    scrollbars_cmd.example = Some("view.scrollbars on".into());
    scrollbars_cmd.read_only = true;
    scrollbars_cmd.params = vec![
        ParamSpec::optional_keep("state", ParamType::Text)
            .doc("Scrollbars state: on or off (omit to toggle)."),
    ];

    let v_scrollbars = r.view();
    r.register(
        scrollbars_cmd,
        Box::new(move |_: &mut Engine, p| {
            let arg = p.str("state").map(str::trim).filter(|s| !s.is_empty());
            let on = match arg {
                Some(s) if s.eq_ignore_ascii_case("on") => v_scrollbars.set_scrollbars(true),
                Some(s) if s.eq_ignore_ascii_case("off") => v_scrollbars.set_scrollbars(false),
                Some(other) => {
                    return Reply::error(format!(
                        "view.scrollbars: state must be on or off, got '{other}'"
                    ));
                }
                None => v_scrollbars.toggle_scrollbars(),
            };
            let msg = if on {
                "view scrollbars on"
            } else {
                "view scrollbars off"
            };
            v_scrollbars.set_status_message(msg);
            Reply::text(msg)
        }),
    )?;

    // view.rulers
    let mut rulers_cmd = CommandSpec::new("view.rulers", "Toggle Canvas Rulers");
    rulers_cmd.description =
        "Show or hide the graduated rulers along the top and leading canvas edges.".into();
    rulers_cmd.keywords = vec![
        "rulers".into(),
        "ruler".into(),
        "scale".into(),
        "ticks".into(),
        "canvas".into(),
        "view".into(),
    ];
    rulers_cmd.menu = Some("View/Rulers".into());
    rulers_cmd.example = Some("view.rulers on".into());
    rulers_cmd.read_only = true;
    rulers_cmd.params = vec![
        ParamSpec::optional_keep("state", ParamType::Text)
            .doc("Rulers state: on or off (omit to toggle)."),
    ];

    let v_rulers = r.view();
    r.register(
        rulers_cmd,
        Box::new(move |_: &mut Engine, p| {
            let arg = p.str("state").map(str::trim).filter(|s| !s.is_empty());
            let on = match arg {
                Some(s) if s.eq_ignore_ascii_case("on") => v_rulers.set_rulers(true),
                Some(s) if s.eq_ignore_ascii_case("off") => v_rulers.set_rulers(false),
                Some(other) => {
                    return Reply::error(format!(
                        "view.rulers: state must be on or off, got '{other}'"
                    ));
                }
                None => v_rulers.toggle_rulers(),
            };
            let msg = if on {
                "view rulers on"
            } else {
                "view rulers off"
            };
            v_rulers.set_status_message(msg);
            Reply::text(msg)
        }),
    )?;

    // view.sheet
    let mut sheet_cmd = CommandSpec::new("view.sheet", "Toggle Drawing Sheet");
    sheet_cmd.description =
        "Show or hide the drawing-sheet border and title block overlay on the canvas.".into();
    sheet_cmd.keywords = vec![
        "sheet".into(),
        "border".into(),
        "title".into(),
        "page".into(),
        "view".into(),
    ];
    sheet_cmd.menu = Some("View/Drawing Sheet".into());
    sheet_cmd.example = Some("view.sheet on".into());
    sheet_cmd.read_only = true;
    sheet_cmd.params = vec![
        ParamSpec::optional_keep("state", ParamType::Text)
            .doc("Drawing sheet state: on or off (omit to toggle)."),
    ];

    let v_sheet = r.view();
    r.register(
        sheet_cmd,
        Box::new(move |_: &mut Engine, p| {
            let arg = p.str("state").map(str::trim).filter(|s| !s.is_empty());
            let on = match arg {
                Some(s) if s.eq_ignore_ascii_case("on") => v_sheet.set_sheet(true),
                Some(s) if s.eq_ignore_ascii_case("off") => v_sheet.set_sheet(false),
                Some(other) => {
                    return Reply::error(format!(
                        "view.sheet: state must be on or off, got '{other}'"
                    ));
                }
                None => v_sheet.toggle_sheet(),
            };
            let msg = if on {
                "view sheet on"
            } else {
                "view sheet off"
            };
            v_sheet.set_status_message(msg);
            Reply::text(msg)
        }),
    )?;

    // view.grid
    let mut grid_cmd = CommandSpec::new("view.grid", "Toggle Grid");
    grid_cmd.description = "Show or hide the canvas grid overlay.".into();
    grid_cmd.keywords = vec![
        "grid".into(),
        "dots".into(),
        "lines".into(),
        "crosses".into(),
        "view".into(),
    ];
    grid_cmd.menu = Some("View/Grid".into());
    grid_cmd.example = Some("view.grid on".into());
    grid_cmd.read_only = true;
    grid_cmd.params = vec![
        ParamSpec::optional_keep("state", ParamType::Text)
            .doc("Grid state: on or off (omit to toggle)."),
    ];

    let v_grid = r.view();
    r.register(
        grid_cmd,
        Box::new(move |_: &mut Engine, p| {
            let arg = p.str("state").map(str::trim).filter(|s| !s.is_empty());
            let on = match arg {
                Some(s) if s.eq_ignore_ascii_case("on") => v_grid.set_grid(true),
                Some(s) if s.eq_ignore_ascii_case("off") => v_grid.set_grid(false),
                Some(other) => {
                    return Reply::error(format!(
                        "view.grid: state must be on or off, got '{other}'"
                    ));
                }
                None => v_grid.toggle_grid(),
            };
            let msg = if on { "view grid on" } else { "view grid off" };
            v_grid.set_status_message(msg);
            Reply::text(msg)
        }),
    )?;

    // view.density_map
    let mut density_cmd = CommandSpec::new("view.density_map", "Density Map Overlay");
    density_cmd.description =
        "Show placement density or connection congestion overlay, or turn it off.".into();
    density_cmd.keywords = vec![
        "density".into(),
        "congestion".into(),
        "heatmap".into(),
        "placement".into(),
        "view".into(),
    ];
    density_cmd.menu = Some("View/Density Map".into());
    density_cmd.example = Some("view.density_map placement".into());
    density_cmd.read_only = true;
    density_cmd.params = vec![
        ParamSpec::optional_keep("mode", ParamType::Text)
            .doc("Density map mode: off, placement, or congestion (omit to cycle)."),
    ];

    let v_density = r.view();
    r.register(
        density_cmd,
        Box::new(move |_: &mut Engine, p| {
            use ticad_engine::place_auto::density::DensityMode;
            let arg = p.str("mode").map(str::trim).filter(|s| !s.is_empty());
            let mode = match arg {
                Some(raw) => match DensityMode::parse(raw) {
                    Some(m) => v_density.set_density_map(m),
                    None => {
                        return Reply::error(format!(
                            "view.density_map: mode must be off, placement, or congestion, got '{raw}'"
                        ));
                    }
                },
                None => v_density.cycle_density_map(),
            };
            let msg = format!("view density_map {}", mode.as_str());
            v_density.set_status_message(&msg);
            Reply::text(msg)
        }),
    )?;

    Ok(())
}
