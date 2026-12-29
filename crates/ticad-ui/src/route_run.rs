//! An auto-routing run on screen (T3.071, REQ_RTE_156, REQ_RTE_157, UIG-023): while it goes, and
//! while a stopped one waits, the canvas draws its branch and a message bar above the canvas says
//! so and offers keeping or discarding the routes. The status bar shows the run's job, with its
//! progress and Cancel, like any other.

use ticad_engine::command::Params;

use crate::app::ShellState;
use crate::status::{Message, MessageBarEvent};

const KEY: &str = "route-run";
const ACTION_KEEP: &str = "route-run-keep";
const ACTION_DISCARD: &str = "route-run-discard";

/// The bar for a run that has `done` of `total` connections and `unrouted` left, `stopped` or not.
fn bar(done: usize, total: usize, unrouted: usize, stopped: bool) -> Message {
    let (text, keep, discard) = if stopped {
        (
            crate::tr!(
                "notif-autoroute-stopped",
                context: "Message bar above the canvas when a cancelled auto-routing run waits for a decision",
                unrouted = unrouted
            ),
            crate::tr!("notif-action-route-keep", context: "Action button that adds the auto-routed tracks to the board"),
            crate::tr!("notif-action-route-discard", context: "Action button that drops the auto-routed tracks"),
        )
    } else {
        (
            crate::tr!(
                "notif-autoroute-running",
                context: "Message bar above the canvas while auto-routing runs",
                done = done,
                total = total,
                unrouted = unrouted
            ),
            crate::tr!("notif-action-route-stop-keep", context: "Action button that stops auto-routing and adds its tracks to the board"),
            crate::tr!("notif-action-route-stop-discard", context: "Action button that stops auto-routing and drops its tracks"),
        )
    };
    Message::info(text).with_key(KEY).with_action(ACTION_KEEP, keep).with_action(ACTION_DISCARD, discard).dismissible(false)
}

/// Bring the branch the canvas draws and the message bar up to date with the engine's run.
/// Returns `true` if either changed.
pub fn sync_route_run(state: &mut ShellState) -> bool {
    let rev = state.snapshot.as_ref().map(|s| s.rev);
    // A run whose board has moved on can never land, so it is not shown.
    let run = state.handle.route_run().filter(|r| Some(r.base_rev()) == rev);
    let view = run.map(|r| r.view()).filter(|v| v.total > 0);
    let branch = view.as_ref().map(|v| v.board.clone());
    let message = view.map(|v| bar(v.done, v.total, v.unrouted, v.stopped));
    let mut changed = match (&state.route_branch, &branch) {
        (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
        (a, b) => a.is_some() != b.is_some(),
    };
    state.route_branch = branch;
    let text = message.as_ref().map(|m| m.text.clone());
    if state.route_bar != text {
        state.route_bar = text;
        match message {
            Some(m) => {
                state.notify(m);
            }
            None => {
                state.messages.dismiss_key(KEY);
            }
        }
        changed = true;
    }
    changed
}

/// Handle a [`MessageBarEvent`] if it belongs to the auto-routing bar.
pub fn handle_message_event(state: &mut ShellState, event: &MessageBarEvent) -> bool {
    let command = match event {
        MessageBarEvent::Action { action_id, .. } if action_id == ACTION_KEEP => "route.auto_keep",
        MessageBarEvent::Action { action_id, .. } if action_id == ACTION_DISCARD => "route.auto_discard",
        _ => return false,
    };
    state.send_command(command, Params::new());
    true
}
