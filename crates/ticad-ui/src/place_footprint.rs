//! Starting the footprint placement tool (T3.140, REQ_BRD_085, ARCH_PLACE_001): from
//! `place.footprint` run without a position (menu, palette, command line) and from the Libraries
//! panel, and turning the carried footprint with the rotate and flip commands.

use ticad_edit::commands::place_footprint::{parse_side, COMMAND_ID};
use ticad_edit::params::bind;
use ticad_edit::registry::Registry;
use ticad_edit::rotation::{rotation_step_deg, RotationContext};
use ticad_edit::tool::Input;
use ticad_edit::tools::{PlaceFootprintTool, PLACE_FOOTPRINT_TOOL_ID};
use ticad_engine::command::{Params, Value};

use crate::app::ShellState;

fn tool_name() -> String {
    crate::tr!("tool-place-footprint", context: "Footprint placement tool name")
}

impl ShellState {
    /// Attach the footprint of a `place.footprint` call without a position to the cursor, or,
    /// when the call names none (the menu entry), show the Libraries panel to choose one. False
    /// when the call is one for the command itself: it has a position, or it is one the command
    /// refuses.
    pub(crate) fn start_footprint_placement(&mut self, params: &Params) -> bool {
        if params.str("at").is_some_and(|at| !at.trim().is_empty()) {
            return false;
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return false;
        };
        let Some(dispatcher) = self.handle.dispatcher() else {
            return false;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return false;
        };
        if params.0.is_empty() {
            return reg.workspace().request_show(crate::panels::library::PANEL_ID).unwrap_or(false);
        }
        let Some(spec) = reg.get(COMMAND_ID) else {
            return false;
        };
        let Ok(bound) = bind(COMMAND_ID, &spec.params, params, &reg.units().get()) else {
            return false;
        };
        let Some(footprint) = bound.str("footprint").filter(|f| !f.trim().is_empty()) else {
            return false;
        };
        let Ok(side) = bound.str("side").map(str::trim).filter(|s| !s.is_empty()).map(parse_side).transpose() else {
            return false;
        };
        let appearance = reg.appearance();
        let cursor = self.editor.cursor().map_or(self.editor.view.center, |c| c.snapped);
        let tool = PlaceFootprintTool::new(footprint, appearance.clone(), reg.units())
            .with_board_path(self.board_path.clone())
            .with_reference(bound.str("ref").map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned))
            .with_angle(bound.num("rot").unwrap_or(0.0))
            .with_side(side)
            .with_rotation_step(rotation_step_deg(&reg.prefs(), RotationContext::Placement))
            .with_snapper(self.tool_snapper(&appearance, false))
            .with_cursor(cursor);
        let step = self.editor.activate_tool(Box::new(tool), &snapshot);
        self.sync_tool_back_handler();
        self.active_tool = tool_name();
        for cmd in step.commands {
            self.send_command(&cmd.id, cmd.params);
        }
        true
    }

    /// Carry the footprint `id` being dragged from a panel; releasing over the board places it.
    pub(crate) fn drag_footprint(&mut self, id: &str) {
        self.send_command(COMMAND_ID, Params::new().text("footprint", id));
        self.input_to_placement("drag", Value::Bool(true));
    }

    /// Give `edit.rotate` and `edit.flip` to the placement tool while it carries a footprint:
    /// they turn that footprint, not the selection. False when the command is to run as usual.
    pub(crate) fn turn_carried_footprint(&mut self, id: &str, params: &Params) -> bool {
        if self.editor.active_tool_id() != Some(PLACE_FOOTPRINT_TOOL_ID)
            || params.str("items").is_some_and(|items| !items.trim().is_empty())
        {
            return false;
        }
        match id {
            "edit.rotate" => {
                let direction = params.str("direction").unwrap_or("ccw").to_owned();
                self.input_to_placement("rotate", Value::Text(direction));
                true
            }
            "edit.flip" => {
                self.input_to_placement("flip", Value::Bool(true));
                true
            }
            _ => false,
        }
    }

    /// The placement tool leaves by itself, on the click or on Escape: Select is then the tool
    /// named again. True when the name changed.
    pub(crate) fn sync_placement_tool_name(&mut self) -> bool {
        if self.active_tool != tool_name() || self.editor.active_tool_id() == Some(PLACE_FOOTPRINT_TOOL_ID) {
            return false;
        }
        self.active_tool = crate::tr!("tool-select", context: "Default active tool name");
        true
    }

    fn input_to_placement(&mut self, name: &str, value: Value) {
        if self.editor.active_tool_id() == Some(PLACE_FOOTPRINT_TOOL_ID)
            && let Some(snapshot) = self.snapshot.clone()
        {
            let _ = self.editor.on_input(&Input::Value { name: name.to_owned(), value }, &snapshot);
        }
    }
}
