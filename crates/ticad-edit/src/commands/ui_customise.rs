//! Toolbar and menu customisation commands (T2.163, REQ_UI_196, REQ_UI_197, ARCH_UI_003,
//! ARCH_UI_012).
//!
//! Registers `ui.toolbar_add|remove|move|reset` and `ui.menu_add|remove|move|reset` over
//! [`ToolbarModel`] and [`MenuModel`], persisting customisations in user preferences.

use crate::menu::{MenuModel, ToolbarModel};
use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};
use crate::registry::{CommandCatalogHandle, CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::Reply;

/// Preference key storing the serialised toolbar customisation (`ToolbarModel::to_text`).
pub const PREF_TOOLBAR_LAYOUT: &str = "ui.toolbar_layout";

/// Preference key storing the serialised menu customisation (`MenuModel::to_text`).
pub const PREF_MENU_LAYOUT: &str = "ui.menu_layout";

/// Register the toolbar and menu customisation preference keys in `schema`.
pub fn register_ui_customise_prefs(schema: &mut Schema) {
    let _ = schema.register(SettingDef::new(
        PREF_TOOLBAR_LAYOUT,
        "Interface",
        "Toolbar layout",
        "Customised main toolbar layout.",
        PrefValue::String(String::new()),
    ));
    let _ = schema.register(SettingDef::new(
        PREF_MENU_LAYOUT,
        "Interface",
        "Menu layout",
        "Customised menubar layout.",
        PrefValue::String(String::new()),
    ));
}

fn ensure_pref_schema(prefs: &PrefsHandle, key: &str) {
    if prefs.get(key).is_none() {
        let _ = prefs.register_schema(register_ui_customise_prefs);
    }
}

fn load_toolbar(prefs: &PrefsHandle, catalog: &CommandCatalogHandle) -> ToolbarModel {
    let specs = catalog.specs();
    let text = prefs
        .get(PREF_TOOLBAR_LAYOUT)
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    if text.trim().is_empty() {
        ToolbarModel::from_specs(&specs)
    } else {
        ToolbarModel::from_text_with_specs(&specs, &text)
            .unwrap_or_else(|_| ToolbarModel::from_specs(&specs))
    }
}

fn save_toolbar(prefs: &PrefsHandle, model: &ToolbarModel) -> Result<(), String> {
    ensure_pref_schema(prefs, PREF_TOOLBAR_LAYOUT);
    let text = if model.is_customised() {
        model.to_text()
    } else {
        String::new()
    };
    prefs
        .set(PREF_TOOLBAR_LAYOUT, PrefValue::String(text))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn load_menu(prefs: &PrefsHandle, catalog: &CommandCatalogHandle) -> MenuModel {
    let specs = catalog.specs();
    let text = prefs
        .get(PREF_MENU_LAYOUT)
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    if text.trim().is_empty() {
        MenuModel::from_specs(&specs)
    } else {
        MenuModel::from_text_with_specs(&specs, &text)
            .unwrap_or_else(|_| MenuModel::from_specs(&specs))
    }
}

fn save_menu(prefs: &PrefsHandle, model: &MenuModel) -> Result<(), String> {
    ensure_pref_schema(prefs, PREF_MENU_LAYOUT);
    let text = if model.is_customised() {
        model.to_text()
    } else {
        String::new()
    };
    prefs
        .set(PREF_MENU_LAYOUT, PrefValue::String(text))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn resolve_id(catalog: &CommandCatalogHandle, raw: &str) -> String {
    let trimmed = raw.trim();
    catalog
        .get(trimmed)
        .map(|s| s.id)
        .unwrap_or_else(|| trimmed.to_string())
}

fn parse_optional_index(p: &Params, default: usize) -> Result<usize, String> {
    match p.int("index") {
        Some(i) if i < 0 => Err(format!("index must be non-negative, got {i}")),
        Some(i) => Ok(i as usize),
        None => Ok(default),
    }
}

fn parse_required_index(p: &Params) -> Result<usize, String> {
    let i = p.int("index").ok_or_else(|| "missing index".to_string())?;
    if i < 0 {
        return Err(format!("index must be non-negative, got {i}"));
    }
    Ok(i as usize)
}

fn cmd_spec(
    id: &str,
    title: &str,
    description: &str,
    keywords: &[&str],
    menu: &str,
    example: &str,
    params: Vec<ParamSpec>,
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = keywords.iter().map(|k| (*k).into()).collect();
    s.menu = Some(menu.into());
    s.example = Some(example.into());
    s.read_only = true;
    s.params = params;
    s
}

/// Register `ui.toolbar_add|remove|move|reset` and `ui.menu_add|remove|move|reset`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_ui_customise_prefs);

    register_toolbar_commands(r)?;
    register_menu_commands(r)?;
    Ok(())
}

fn register_toolbar_commands(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.toolbar_add",
            "Add toolbar button",
            "Add a command button to the main toolbar.",
            &["toolbar", "add", "button", "customise", "ui"],
            "Settings/Toolbars",
            "ui.toolbar_add view.toggle_units",
            vec![
                ParamSpec::required("command", ParamType::Text)
                    .doc("Command ID to add to the toolbar."),
                ParamSpec::optional_keep("index", ParamType::Int)
                    .doc("Zero-based position in the toolbar (appends if omitted)."),
            ],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let index = match parse_optional_index(p, usize::MAX) {
                Ok(i) => i,
                Err(e) => return Reply::error(format!("ui.toolbar_add: {e}")),
            };
            let mut model = load_toolbar(&prefs, &catalog);
            if let Err(e) = model.add(&id, "", index) {
                return Reply::error(format!("ui.toolbar_add: {e}"));
            }
            if let Err(e) = save_toolbar(&prefs, &model) {
                return Reply::error(format!("ui.toolbar_add: {e}"));
            }
            Reply::text(format!("ui toolbar add {id}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.toolbar_remove",
            "Remove toolbar button",
            "Remove a command button from the main toolbar.",
            &["toolbar", "remove", "button", "customise", "ui"],
            "Settings/Toolbars",
            "ui.toolbar_remove view.toggle_units",
            vec![ParamSpec::required("command", ParamType::Text)
                .doc("Command ID to remove from the toolbar.")],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let mut model = load_toolbar(&prefs, &catalog);
            if let Err(e) = model.remove(&id) {
                return Reply::error(format!("ui.toolbar_remove: {e}"));
            }
            if let Err(e) = save_toolbar(&prefs, &model) {
                return Reply::error(format!("ui.toolbar_remove: {e}"));
            }
            Reply::text(format!("ui toolbar remove {id}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.toolbar_move",
            "Move toolbar button",
            "Move a command button to a new position on the main toolbar.",
            &["toolbar", "move", "reorder", "button", "customise", "ui"],
            "Settings/Toolbars",
            "ui.toolbar_move view.toggle_units 0",
            vec![
                ParamSpec::required("command", ParamType::Text)
                    .doc("Command ID to move on the toolbar."),
                ParamSpec::required("index", ParamType::Int)
                    .doc("Zero-based target position on the toolbar."),
            ],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let index = match parse_required_index(p) {
                Ok(i) => i,
                Err(e) => return Reply::error(format!("ui.toolbar_move: {e}")),
            };
            let mut model = load_toolbar(&prefs, &catalog);
            if let Err(e) = model.move_to(&id, "", index) {
                return Reply::error(format!("ui.toolbar_move: {e}"));
            }
            if let Err(e) = save_toolbar(&prefs, &model) {
                return Reply::error(format!("ui.toolbar_move: {e}"));
            }
            Reply::text(format!("ui toolbar move {id} {index}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.toolbar_reset",
            "Reset toolbars",
            "Restore the main toolbar to its default layout.",
            &["toolbar", "reset", "default", "customise", "ui"],
            "Settings/Toolbars",
            "ui.toolbar_reset",
            vec![],
        ),
        Box::new(move |_, _| {
            let specs = catalog.specs();
            let model = ToolbarModel::from_specs(&specs);
            if let Err(e) = save_toolbar(&prefs, &model) {
                return Reply::error(format!("ui.toolbar_reset: {e}"));
            }
            Reply::text("ui toolbar reset")
        }),
    )?;

    Ok(())
}

fn register_menu_commands(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.menu_add",
            "Add menu entry",
            "Add a command entry to a menu.",
            &["menu", "add", "entry", "customise", "ui"],
            "Settings/Menus",
            "ui.menu_add view.toggle_units View 0",
            vec![
                ParamSpec::required("command", ParamType::Text)
                    .doc("Command ID to add to the menu."),
                ParamSpec::required("path", ParamType::Text)
                    .doc("Menu path such as View or Edit/Align."),
                ParamSpec::optional_keep("index", ParamType::Int)
                    .doc("Zero-based position in the menu (appends if omitted)."),
            ],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let path = p.str("path").unwrap_or_default().trim();
            let index = match parse_optional_index(p, usize::MAX) {
                Ok(i) => i,
                Err(e) => return Reply::error(format!("ui.menu_add: {e}")),
            };
            let mut model = load_menu(&prefs, &catalog);
            if let Err(e) = model.add(&id, path, index) {
                return Reply::error(format!("ui.menu_add: {e}"));
            }
            if let Err(e) = save_menu(&prefs, &model) {
                return Reply::error(format!("ui.menu_add: {e}"));
            }
            Reply::text(format!("ui menu add {id} {path}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.menu_remove",
            "Remove menu entry",
            "Remove a command entry from the menus.",
            &["menu", "remove", "entry", "customise", "ui"],
            "Settings/Menus",
            "ui.menu_remove view.toggle_units",
            vec![ParamSpec::required("command", ParamType::Text)
                .doc("Command ID to remove from the menus.")],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let mut model = load_menu(&prefs, &catalog);
            if let Err(e) = model.remove(&id) {
                return Reply::error(format!("ui.menu_remove: {e}"));
            }
            if let Err(e) = save_menu(&prefs, &model) {
                return Reply::error(format!("ui.menu_remove: {e}"));
            }
            Reply::text(format!("ui menu remove {id}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.menu_move",
            "Move menu entry",
            "Move a command entry to a menu path and position.",
            &["menu", "move", "reorder", "entry", "customise", "ui"],
            "Settings/Menus",
            "ui.menu_move view.toggle_units View 0",
            vec![
                ParamSpec::required("command", ParamType::Text).doc("Command ID to move."),
                ParamSpec::required("path", ParamType::Text)
                    .doc("Target menu path such as View or Edit/Align."),
                ParamSpec::required("index", ParamType::Int)
                    .doc("Zero-based target position in the menu."),
            ],
        ),
        Box::new(move |_, p| {
            let id = resolve_id(&catalog, p.str("command").unwrap_or_default());
            let path = p.str("path").unwrap_or_default().trim();
            let index = match parse_required_index(p) {
                Ok(i) => i,
                Err(e) => return Reply::error(format!("ui.menu_move: {e}")),
            };
            let mut model = load_menu(&prefs, &catalog);
            if let Err(e) = model.move_to(&id, path, index) {
                return Reply::error(format!("ui.menu_move: {e}"));
            }
            if let Err(e) = save_menu(&prefs, &model) {
                return Reply::error(format!("ui.menu_move: {e}"));
            }
            Reply::text(format!("ui menu move {id} {path} {index}"))
        }),
    )?;

    let prefs = r.prefs();
    let catalog = r.catalog();
    r.register(
        cmd_spec(
            "ui.menu_reset",
            "Reset menus",
            "Restore all menus to their default layout.",
            &["menu", "reset", "default", "customise", "ui"],
            "Settings/Menus",
            "ui.menu_reset",
            vec![],
        ),
        Box::new(move |_, _| {
            let specs = catalog.specs();
            let model = MenuModel::from_specs(&specs);
            if let Err(e) = save_menu(&prefs, &model) {
                return Reply::error(format!("ui.menu_reset: {e}"));
            }
            Reply::text("ui menu reset")
        }),
    )?;

    Ok(())
}
