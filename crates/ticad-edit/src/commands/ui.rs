//! UI chrome commands: `ui.theme` sets the application theme preference to `system`, `light`, or
//! `dark` without modifying the board; `ui.language` switches the UI language at run time.

use crate::language::parse_language;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::theme::ThemePreference;
use ticad_engine::command::Value;
use ticad_engine::Reply;

/// Register `ui.theme`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let theme = r.theme();
    let mut spec = CommandSpec::new("ui.theme", "Set UI theme");
    spec.description = "Set the application chrome theme to system, light or dark.".into();
    spec.keywords = vec![
        "theme".into(),
        "dark".into(),
        "light".into(),
        "system".into(),
        "appearance".into(),
    ];
    spec.menu = Some("View/Theme".into());
    spec.example = Some("ui.theme dark".into());
    spec.read_only = true;
    let mut param = ParamSpec::required("theme", ParamType::Text);
    param.doc = "Theme preference: system, light or dark.".into();
    spec.params = vec![param];

    r.register(
        spec,
        Box::new(move |_, p| match p.str("theme").and_then(ThemePreference::parse) {
            Some(pref) => {
                theme.set(pref);
                Reply::text(format!("ui theme {}", pref.as_str()))
            }
            None => Reply::error(format!(
                "ui.theme: theme must be system, light or dark, got '{}'",
                p.str("theme").unwrap_or_default()
            )),
        }),
    )?;

    let language = r.language();
    let mut lang_spec = CommandSpec::new("ui.language", "Set UI language");
    lang_spec.description = "Switch the application UI language without restarting.".into();
    lang_spec.keywords = vec![
        "language".into(),
        "locale".into(),
        "translation".into(),
        "i18n".into(),
    ];
    lang_spec.menu = Some("View/Language".into());
    lang_spec.example = Some("ui.language qps".into());
    lang_spec.read_only = true;
    let mut lang_param = ParamSpec::required("language", ParamType::Text);
    lang_param.doc = "Language code: en or qps.".into();
    lang_spec.params = vec![lang_param];

    r.register(
        lang_spec,
        Box::new(move |_, p| match p.str("language").and_then(parse_language) {
            Some(code) => {
                language.set(code);
                Reply::text(format!("ui language {code}"))
            }
            None => Reply::error(format!(
                "ui.language: language must be en or qps, got '{}'",
                p.str("language").unwrap_or_default()
            )),
        }),
    )?;

    let workspace_show = r.workspace();
    let mut show_spec = CommandSpec::new("panel.show", "Show panel");
    show_spec.description = "Show and focus a dockable panel by its identifier.".into();
    show_spec.keywords = vec![
        "panel".into(),
        "show".into(),
        "dock".into(),
        "focus".into(),
    ];
    show_spec.menu = Some("View/Panels".into());
    show_spec.example = Some("panel.show properties".into());
    show_spec.read_only = true;
    let mut id_param = ParamSpec::required("id", ParamType::Text);
    id_param.doc = "Stable panel identifier.".into();
    show_spec.params = vec![id_param];

    r.register(
        show_spec,
        Box::new(move |_, p| {
            let id = p.str("id").unwrap_or_default().trim();
            match workspace_show.request_show(id) {
                Ok(true) => Reply::text(format!("panel show {id}")),
                Ok(false) => Reply::text(format!("panel show {id}: no workspace attached")),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let workspace_reset = r.workspace();
    let mut reset_spec = CommandSpec::new("workspace.reset", "Reset workspace layout");
    reset_spec.description = "Restore the default panel docking layout.".into();
    reset_spec.keywords = vec![
        "workspace".into(),
        "layout".into(),
        "reset".into(),
        "panels".into(),
    ];
    reset_spec.menu = Some("View/Panels".into());
    reset_spec.example = Some("workspace.reset".into());
    reset_spec.read_only = true;

    r.register(
        reset_spec,
        Box::new(move |_, _| {
            if workspace_reset.request_reset() {
                Reply::text("workspace reset")
            } else {
                Reply::text("workspace reset: no workspace attached")
            }
        }),
    )?;

    let workspace_save = r.workspace();
    let mut save_spec = CommandSpec::new("workspace.save", "Save workspace layout");
    save_spec.description = "Save the current panel layout as a named workspace.".into();
    save_spec.keywords = vec![
        "workspace".into(),
        "layout".into(),
        "save".into(),
        "preset".into(),
    ];
    save_spec.menu = Some("View/Workspaces".into());
    save_spec.example = Some("workspace.save my-layout".into());
    save_spec.read_only = true;
    let mut save_name = ParamSpec::required("name", ParamType::Text);
    save_name.doc = "Name for the saved workspace.".into();
    save_spec.params = vec![save_name];

    r.register(
        save_spec,
        Box::new(move |_, p| {
            let name = p.str("name").unwrap_or_default().trim();
            match workspace_save.request_save(name) {
                Ok(true) => Reply::text(format!("workspace save {name}")),
                Ok(false) => Reply::text(format!("workspace save {name}: no workspace attached")),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let workspace_switch = r.workspace();
    let mut switch_spec = CommandSpec::new("workspace.switch", "Switch workspace");
    switch_spec.description =
        "Switch to a workspace preset or saved workspace without changing board, selection, tool or view.".into();
    switch_spec.keywords = vec![
        "workspace".into(),
        "layout".into(),
        "switch".into(),
        "preset".into(),
    ];
    switch_spec.menu = Some("View/Workspaces".into());
    switch_spec.example = Some("workspace.switch Routing".into());
    switch_spec.read_only = true;
    let mut switch_name = ParamSpec::required("name", ParamType::Text);
    switch_name.doc = "Workspace name or preset (Layout, Placement, Routing, Review, Agent).".into();
    switch_spec.params = vec![switch_name];

    r.register(
        switch_spec,
        Box::new(move |_, p| {
            let name = p.str("name").unwrap_or_default().trim();
            match workspace_switch.request_switch(name) {
                Ok(true) => Reply::text(format!("workspace switch {name}")),
                Ok(false) => Reply::text(format!("workspace switch {name}: no workspace attached")),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let workspace_board_setup = r.workspace();
    let mut setup_spec = CommandSpec::new("board.setup", "Configure Board Setup");
    setup_spec.description =
        "Open the Board Setup dialog, optionally jumping to a named page.".into();
    setup_spec.keywords = vec![
        "board".into(),
        "setup".into(),
        "stackup".into(),
        "layers".into(),
        "rules".into(),
        "netclass".into(),
        "defaults".into(),
    ];
    setup_spec.menu = Some("File/Configure Board Setup…".into());
    setup_spec.example = Some("board.setup design_rules".into());
    setup_spec.read_only = true;
    let mut page_param = ParamSpec::optional_keep("page", ParamType::Text);
    page_param.doc = "Optional page identifier or title to open.".into();
    setup_spec.params = vec![page_param];

    r.register(
        setup_spec,
        Box::new(move |_, p| {
            let page = p.str("page").map(str::trim).filter(|s| !s.is_empty());
            if workspace_board_setup.request_board_setup(page) {
                match page {
                    Some(name) => Reply::text(format!("board setup {name}")),
                    None => Reply::text("board setup"),
                }
            } else {
                Reply::text("board setup: no workspace attached")
            }
        }),
    )?;

    let docs_tabs = r.documents();
    let mut tabs_spec = CommandSpec::new("window.tabs", "Arrange views as tabs");
    tabs_spec.description =
        "Arrange open board views as tabs in the main window and return any detached views."
            .into();
    tabs_spec.keywords = vec![
        "window".into(),
        "tabs".into(),
        "views".into(),
        "arrange".into(),
        "reattach".into(),
    ];
    tabs_spec.menu = Some("View/Windows".into());
    tabs_spec.example = Some("window.tabs".into());
    tabs_spec.read_only = true;
    r.register(
        tabs_spec,
        Box::new(move |_, _| {
            if docs_tabs.request_tabs() {
                Reply::text("window tabs")
            } else {
                Reply::text("window tabs: no document manager attached")
            }
        }),
    )?;

    let docs_tile = r.documents();
    let mut tile_spec = CommandSpec::new("window.tile", "Tile board views");
    tile_spec.description =
        "Arrange open board views side by side (horizontal) or stacked (vertical) in the canvas area."
            .into();
    tile_spec.keywords = vec![
        "window".into(),
        "tile".into(),
        "split".into(),
        "views".into(),
        "side".into(),
        "stack".into(),
    ];
    tile_spec.menu = Some("View/Windows".into());
    tile_spec.example = Some("window.tile horizontal".into());
    tile_spec.read_only = true;
    let mut orient_param = ParamSpec::optional(
        "orientation",
        ParamType::Text,
        Value::Text("horizontal".into()),
    );
    orient_param.doc =
        "Tiling orientation: horizontal (side by side) or vertical (stacked).".into();
    tile_spec.params = vec![orient_param];
    r.register(
        tile_spec,
        Box::new(move |_, p| {
            let raw = p.str("orientation").unwrap_or("horizontal").trim();
            let horizontal = match raw.to_ascii_lowercase().as_str() {
                "" | "horizontal" | "side_by_side" | "h" => true,
                "vertical" | "stacked" | "v" => false,
                other => {
                    return Reply::error(format!(
                        "window.tile: orientation must be horizontal or vertical, got '{other}'"
                    ));
                }
            };
            if docs_tile.request_tile(horizontal) {
                Reply::text(if horizontal {
                    "window tile horizontal"
                } else {
                    "window tile vertical"
                })
            } else {
                Reply::text("window tile: no document manager attached")
            }
        }),
    )?;

    let docs_detach = r.documents();
    let mut detach_spec = CommandSpec::new("window.detach", "Detach board view to window");
    detach_spec.description =
        "Move the active or named board view to a separate top-level window.".into();
    detach_spec.keywords = vec![
        "window".into(),
        "detach".into(),
        "float".into(),
        "viewport".into(),
        "monitor".into(),
    ];
    detach_spec.menu = Some("View/Windows".into());
    detach_spec.example = Some("window.detach".into());
    detach_spec.read_only = true;
    let mut board_param = ParamSpec::optional_keep("board", ParamType::Text);
    board_param.doc = "Board name or path to detach; omit for the active board.".into();
    detach_spec.params = vec![board_param];
    r.register(
        detach_spec,
        Box::new(move |_, p| {
            let target = p.str("board").filter(|s| !s.trim().is_empty());
            match docs_detach.request_detach(target) {
                Ok(true) => Reply::text("window detach"),
                Ok(false) => Reply::text("window detach: no document manager attached"),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let docs_new_view = r.documents();
    let mut new_view_spec = CommandSpec::new("view.new", "New board view");
    new_view_spec.description =
        "Open a second synchronised view of the active or named board with its own zoom and layer settings."
            .into();
    new_view_spec.keywords = vec![
        "view".into(),
        "new".into(),
        "window".into(),
        "split".into(),
        "sync".into(),
    ];
    new_view_spec.menu = Some("View/Windows".into());
    new_view_spec.example = Some("view.new".into());
    new_view_spec.read_only = true;
    let mut view_board_param = ParamSpec::optional_keep("board", ParamType::Text);
    view_board_param.doc = "Board name or path for the new view; omit for the active board.".into();
    new_view_spec.params = vec![view_board_param];
    r.register(
        new_view_spec,
        Box::new(move |_, p| {
            let target = p.str("board").filter(|s| !s.trim().is_empty());
            match docs_new_view.request_new_view(target) {
                Ok(true) => Reply::text("view new"),
                Ok(false) => Reply::text("view new: no document manager attached"),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    Ok(())
}
