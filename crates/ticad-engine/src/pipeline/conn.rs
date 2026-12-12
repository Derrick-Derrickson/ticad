//! The connectivity stage (ARCH_CONN_001, ARCH_CORE_003): clusters, ratsnest and dangling items.
//!
//! It runs after the index stage and reads the copper index from the same snapshot. A commit
//! recomputes only the nets it names ([`Connectivity::update`]); a whole-board change, or a net
//! name that does not resolve on the board, is computed in full.

use super::{current, index, value, Changed};
use std::sync::Arc;
use ticad_conn::Connectivity;
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_geom::{CopperIndex, ItemIndex};
use ticad_model::{Board, NetId};

/// The stage key; the result is stored in the snapshot under it.
pub const KEY: StageKey = "conn";

const AFTER: &[StageKey] = &[index::KEY];

pub type ConnHook = Arc<dyn Fn(&JobCtx) + Send + Sync>;

#[derive(Default)]
pub struct ConnStage {
    hook: Option<ConnHook>,
}

impl ConnStage {
    pub fn with_hook(hook: Option<ConnHook>) -> Self {
        Self { hook }
    }
}

impl Stage for ConnStage {
    fn key(&self) -> StageKey {
        KEY
    }

    fn after(&self) -> &[StageKey] {
        AFTER
    }

    fn run(&self, ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        if let Some(hook) = &self.hook {
            hook(ctx);
        }
        // The index stage is attached before this one starts (see `after`).
        let idx = current::<ItemIndex>(snap, index::KEY).expect("index stage attached before connectivity");
        let copper = idx.copper();
        let b: &Board = &snap.board;
        let auto_toggled = dirty.settings.iter().any(|s| s == "zones.auto_refill");
        let conn = match previous.and_then(value::<Connectivity>) {
            Some(prev) if !dirty.is_whole_board() && !auto_toggled => match touched_nets(b, snap, dirty, copper) {
                Some(nets) => prev.update(b, copper, &nets),
                None => ticad_conn::compute(b, copper),
            },
            _ => ticad_conn::compute(b, copper),
        };
        Part::Stage(KEY, Arc::new(conn))
    }
}

/// The nets an update must recompute: the commit's named nets, and the nets of the copper it added
/// or modified (in the new numbering). `None` when a named net does not resolve on the board or a
/// changed item is not mapped (the caller then computes in full).
pub(crate) fn touched_nets(b: &Board, snap: &Snapshot, dirty: &ChangeSet, copper: &CopperIndex) -> Option<Vec<NetId>> {
    let mut out = Vec::with_capacity(dirty.nets.len());
    for name in &dirty.nets {
        out.push(b.net(name)?);
    }
    if let Some(refilled) = super::zones::last_refilled_in(snap) {
        for z in b.zones.iter().filter(|z| refilled.contains(&z.uuid)) {
            out.push(z.net);
        }
    }
    let changed = Changed::of(b, dirty)?;
    out.extend(copper.items.iter().filter(|it| changed.copper(it.item)).map(|it| it.net));
    out.sort_unstable();
    out.dedup();
    Some(out)
}
