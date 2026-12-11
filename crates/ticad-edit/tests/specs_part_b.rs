//! Command specifications, menus, and tool options for Part B (T2.578, ARCH_UI_003).

use std::collections::BTreeSet;
use ticad_edit::commands::{menus_part_b, registry};
use ticad_edit::keymap::{Context, Keymap};
use ticad_edit::lint::{lint, missing};
use ticad_edit::tools::{DRAW_TOOL_ID, DRAG_TOOL_ID, MOVE_TOOL_ID};
use ticad_edit::{DragTool, DrawTool, MoveTool, Schema, Tool};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_testkit::{corpus, parity_reply_run, parity_run};

const FIXED_MENUS: &[&str] = &[
    "File", "Edit", "View", "Place", "Route", "Inspect", "Tools", "Settings", "Help",
];

fn parse_released_ids(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

#[test]
fn every_part_b_command_passes_registry_lint() {
    let reg = registry();
    let problems = lint(&reg);
    assert!(problems.is_empty(), "registry lint problems:\n{}", problems.join("\n"));

    let released = parse_released_ids(include_str!("../../../docs/commands/released_ids.txt"));
    let released_set: BTreeSet<&str> = released.iter().map(String::as_str).collect();
    let gone = missing(&reg, &released);
    assert!(gone.is_empty(), "released IDs missing from registry: {gone:?}");

    let mut unrecorded = Vec::new();
    for spec in reg.iter() {
        if !released_set.contains(spec.id.as_str()) {
            unrecorded.push(spec.id.clone());
        }
        assert!(
            !spec.title.contains("..."),
            "{}: title '{}' uses '...' instead of U+2026 '…'",
            spec.id,
            spec.title
        );
        let first = spec.title.chars().next().expect("non-empty title");
        assert!(
            first.is_uppercase() || first.is_ascii_digit(),
            "{}: title '{}' must start with uppercase (UIG-118)",
            spec.id,
            spec.title
        );
    }
    assert!(
        unrecorded.is_empty(),
        "commands missing from docs/commands/released_ids.txt: {unrecorded:?}"
    );
}

#[test]
fn every_part_b_command_has_menu_location_and_description() {
    let reg = registry();
    let empty_engine = Engine::new();
    let mut errors = Vec::new();

    for spec in reg.iter() {
        let Some(menu) = spec.menu.as_deref() else {
            errors.push(format!("{}: missing menu", spec.id));
            continue;
        };
        let top = menu.split('/').next().unwrap_or("");
        if !FIXED_MENUS.contains(&top) && top != "Setup" {
            errors.push(format!(
                "{}: menu '{menu}' top-level '{top}' is not in fixed menus {FIXED_MENUS:?}",
                spec.id
            ));
        }
        let desc = spec.description.trim();
        if desc.is_empty() || !desc.ends_with('.') {
            errors.push(format!(
                "{}: description '{desc}' must be a non-empty sentence ending with '.'",
                spec.id
            ));
        }
    }

    // Every bare command ID bound in the ticad keymap preset must carry that default binding.
    let preset_text = include_str!("../assets/keymaps/ticad.keymap");
    let km = Keymap::from_text(preset_text).expect("valid ticad.keymap");
    for (ctx, seq, cmd) in km.effective_bindings() {
        if ctx == Context::Canvas
            && !cmd.contains(' ')
            && let Some(spec) = reg.get(cmd)
        {
            let seq = seq.to_string();
            if !spec.bindings.iter().any(|b| b == &seq) {
                errors.push(format!(
                    "{}: missing default binding '{}' from ticad.keymap (has {:?})",
                    spec.id, seq, spec.bindings
                ));
            }
        }
    }

    // Board-requiring Part B commands report a disabled reason when no board is open.
    for id in menus_part_b::PART_B_BOARD_COMMANDS {
        let res = reg.enabled(id, &empty_engine);
        if !matches!(res, Err(ref msg) if !msg.trim().is_empty()) {
            errors.push(format!(
                "{id}: expected disabled reason when no board is open, got {res:?}"
            ));
        }
    }

    assert!(errors.is_empty(), "spec audit failures:\n{}", errors.join("\n"));
}

#[test]
fn every_part_b_command_runs_through_tl_and_mcp() {
    let reg = registry();
    let board = corpus("pic_programmer");
    for case in menus_part_b::PART_B_PARITY_CASES {
        let mut params = Params::new();
        for (k, v) in case.params {
            params = params.text(k, v);
        }
        let read_only = reg.get(case.id).expect("registered command").read_only;
        if read_only {
            parity_reply_run(&registry, &board, case.pre, case.id, params);
        } else {
            let out = parity_run(&registry, &board, case.pre, case.id, params, |_, _| {
                case.tl_line.to_string()
            });
            assert_eq!(out.steps, case.expect_steps, "{}: unexpected undo steps", case.id);
        }
    }
}

fn option_names(schema: &Schema) -> Vec<&str> {
    schema.options.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn route_tool_options_listed_for_options_bar() {
    let route_opts = menus_part_b::route_tool_options();
    let names: BTreeSet<&str> = route_opts.options.iter().map(|p| p.name.as_str()).collect();
    for required in ["width", "via_size", "layer_pair", "mode", "corner", "posture"] {
        assert!(
            names.contains(required),
            "route tool options missing '{required}' (UIG-012); got {names:?}"
        );
    }
    assert_eq!(
        option_names(&menus_part_b::tool_options("route").unwrap()),
        option_names(&route_opts)
    );

    let drag_opts = menus_part_b::drag_tool_options();
    assert!(!drag_opts.is_empty());
    assert_eq!(option_names(&drag_opts), option_names(&DragTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(DRAG_TOOL_ID).unwrap()),
        option_names(&drag_opts)
    );

    let move_opts = menus_part_b::move_tool_options();
    assert!(!move_opts.is_empty());
    assert_eq!(option_names(&move_opts), option_names(&MoveTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(MOVE_TOOL_ID).unwrap()),
        option_names(&move_opts)
    );

    let draw_opts = menus_part_b::draw_tool_options();
    assert!(!draw_opts.is_empty());
    assert_eq!(option_names(&draw_opts), option_names(&DrawTool::default().options()));
    assert_eq!(
        option_names(&menus_part_b::tool_options(DRAW_TOOL_ID).unwrap()),
        option_names(&draw_opts)
    );
}
