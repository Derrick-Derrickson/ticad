//! Non-modal notification bars for stale zone fills and external file changes
//! (T2.119, REQ_UI_212, ARCH_UI_013, UIG-113, UIG-114, UIG-116).

use ticad_core::snapshot::Snapshot;
use ticad_engine::command::Params;
use ticad_engine::pipeline::zones::stale_in;

use crate::app::ShellState;
use crate::status::{Message, MessageBarEvent};

/// Deduplication key for the stale zone fills notification bar.
pub const KEY_STALE_ZONES: &str = "zones.stale";

/// Action ID for refilling out-of-date zones from the notification bar.
pub const ACTION_ZONE_REFILL: &str = "notifications.zone_refill";

/// Number of out-of-date copper zones reported on `snapshot`.
pub fn stale_zone_count(snapshot: &Snapshot) -> usize {
    stale_in(snapshot).map_or(0, |zones| zones.len())
}

/// Synchronize the non-modal stale-zone notification bar with `state.snapshot`.
/// Returns `true` if the message bar list changed.
pub fn sync_stale_zones(state: &mut ShellState) -> bool {
    let count = state.snapshot.as_deref().map_or(0, stale_zone_count);
    if count == 0 {
        state.stale_zones_dismissed = false;
        state.stale_zones_count = 0;
        let had_id = state.stale_zones_msg_id.take().is_some();
        return state.messages.dismiss_key(KEY_STALE_ZONES) || had_id;
    }

    if state.stale_zones_dismissed {
        return false;
    }
    if state.stale_zones_count == count && state.stale_zones_msg_id.is_some() {
        return false;
    }

    let text = crate::tr!(
        "notif-zones-stale",
        context: "Message bar warning when copper zone fills are out of date",
        count = count
    );
    let refill_label = crate::tr!(
        "notif-action-refill",
        context: "Action button on stale zone fills message bar to refill out-of-date zones"
    );
    let msg = Message::warning(text)
        .with_key(KEY_STALE_ZONES)
        .with_action(ACTION_ZONE_REFILL, refill_label)
        .dismissible(true);
    state.stale_zones_msg_id = Some(state.notify(msg));
    state.stale_zones_count = count;
    true
}

/// Handle a [`MessageBarEvent`] if it belongs to the stale-zone notification bar.
pub fn handle_message_event(state: &mut ShellState, event: &MessageBarEvent) -> bool {
    match event {
        MessageBarEvent::Action { action_id, .. } if action_id == ACTION_ZONE_REFILL => {
            state.send_command("zone.fill_stale", Params::new());
            true
        }
        MessageBarEvent::Dismissed { id } if state.stale_zones_msg_id == Some(*id) => {
            state.stale_zones_msg_id = None;
            state.stale_zones_dismissed = true;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use ticad_core::snapshot::Part;
    use ticad_engine::pipeline::zones::{Stale, KEY as ZONES_KEY};
    use ticad_model::Board;

    #[test]
    fn stale_zone_count_reads_snapshot_stage() {
        let snap = Snapshot::new(1, Arc::new(Board::default()));
        assert_eq!(stale_zone_count(&snap), 0);

        let mut zones = BTreeSet::new();
        zones.insert("z1".to_owned());
        zones.insert("z2".to_owned());
        let mut stale = Stale::default();
        stale.zones = zones;
        let snap_stale = snap.with_part(1, Part::Stage(ZONES_KEY, Arc::new(stale)));
        assert_eq!(stale_zone_count(&snap_stale), 2);
    }
}
