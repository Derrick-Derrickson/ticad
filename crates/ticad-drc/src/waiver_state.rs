//! DRC waiver review list, reversal, and invalidation state (T2.556, ARCH_DRC_008).
//!
//! Covers:
//! - `REQ_RUL_161`: listing waived violations separately from open ones with comment, author, time,
//!   and state, exposed as structured data for the violation browser.
//! - `REQ_RUL_162`: reversing a waiver (`check.unwaive`) so its violation is open again.
//! - `REQ_RUL_163`: invalidating a waiver when its waived geometry changes **materially**.
//!
//! ## What "materially" means
//! A waiver is bound to its involved items' [`crate::waiver::geometry_hash`], which captures:
//! - each item's shape and dimensions (width, size, drill, outline, angle),
//! - each item's layer(s),
//! - item existence (deleting an item changes the hash), and
//! - item positions: for waivers naming two or more items, all item positions **relative to each
//!   other**; for single-item waivers (such as `copper_edge_clearance`, `silk_edge_clearance`, or
//!   keepout/outline/footprint checks measured against external geometry), the item's absolute
//!   position.
//!
//! For multi-item waivers, a rigid translation of all involved items together by the same `(dx, dy)`
//! preserves their relative positions, shapes, and layers, so the waiver remains
//! [`WaiverStatus::Active`]. For single-item waivers, moving the item changes its absolute position
//! (and thus its relationship to the external geometry), marking the waiver
//! [`WaiverStatus::Invalidated`]. Moving one item relative to another, reshaping an item, changing
//! its layer, or deleting it also changes the hash and marks the waiver
//! [`WaiverStatus::Invalidated`]. Invalidated waivers are kept and shown in the review list (never
//! silently dropped), and their violations are reported as open again with the old waiver comment
//! shown.

use std::fmt::Write;

use ticad_model::{Board, LayerId, Point};

use crate::waiver::{parse_waivers, Waiver, WaiverStatus};
use crate::ViolationKey;

/// One entry in the waiver review list, exposed as data for the violation browser (REQ_RUL_161).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaiverReviewEntry {
    /// Check / violation type identifier (matches [`ViolationKey::check`]).
    pub check: String,
    /// Sorted UUIDs of the involved items.
    pub item_uuids: Vec<String>,
    /// Layer on which the violation occurred, if layer-specific.
    pub layer: Option<LayerId>,
    /// Representative violation position in nanometres.
    pub pos: Point,
    /// Design rule name that produced the violation.
    pub rule: String,
    /// User comment recorded on the waiver.
    pub comment: String,
    /// Author from the user's profile (may be empty).
    pub author: String,
    /// Creation timestamp (milliseconds since Unix epoch).
    pub timestamp_ms: u64,
    /// Current validity state against the board's geometry (`Active` or `Invalidated`).
    pub status: WaiverStatus,
    /// Stored geometry hash from when the waiver was created.
    pub geometry_hash: u64,
}

impl WaiverReviewEntry {
    /// Canonical `check|layer|uuid1,uuid2` key string matching [`ViolationKey::to_string`].
    pub fn key_string(&self) -> String {
        let layer = self.layer.map_or_else(|| "-".to_owned(), |l| l.to_string());
        format!("{}|{}|{}", self.check, layer, self.item_uuids.join(","))
    }

    /// Human-readable status label (`"active"` or `"invalidated"`).
    pub fn status_label(&self) -> &'static str {
        match self.status {
            WaiverStatus::Active => "active",
            WaiverStatus::Invalidated => "invalidated",
        }
    }
}

/// Complete waiver review list for `board`, separating active and invalidated waivers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaiverReviewList {
    pub active_count: usize,
    pub invalidated_count: usize,
    pub entries: Vec<WaiverReviewEntry>,
}

/// Build the waiver review list for `board` without dropping invalidated waivers (REQ_RUL_161, REQ_RUL_163).
pub fn review_waivers(board: &Board) -> WaiverReviewList {
    let mut waivers = parse_waivers(&board.waivers);
    waivers.sort_by(|a, b| {
        a.check
            .cmp(&b.check)
            .then_with(|| a.layer.cmp(&b.layer))
            .then_with(|| a.item_uuids.cmp(&b.item_uuids))
    });

    let mut active_count = 0usize;
    let mut invalidated_count = 0usize;
    let mut entries = Vec::with_capacity(waivers.len());

    for w in waivers {
        let status = w.status(board);
        match status {
            WaiverStatus::Active => active_count += 1,
            WaiverStatus::Invalidated => invalidated_count += 1,
        }
        entries.push(WaiverReviewEntry {
            check: w.check,
            item_uuids: w.item_uuids,
            layer: w.layer,
            pos: Point::new(w.pos[0], w.pos[1]),
            rule: w.rule,
            comment: w.comment,
            author: w.author,
            timestamp_ms: w.timestamp_ms,
            status,
            geometry_hash: w.geometry_hash,
        });
    }

    WaiverReviewList {
        active_count,
        invalidated_count,
        entries,
    }
}

/// Return the old comment for an invalidated waiver matching `key` on `board`, if any (REQ_RUL_163).
pub fn invalidated_comment_for<'a>(
    waivers: &'a [Waiver],
    board: &Board,
    key: &ViolationKey,
) -> Option<&'a str> {
    waivers
        .iter()
        .find(|w| w.matches_key(key) && w.status(board) == WaiverStatus::Invalidated)
        .map(|w| w.comment.as_str())
}

/// Canonical `check|layer|uuid1,uuid2` key string for a [`Waiver`].
pub fn waiver_key_string(w: &Waiver) -> String {
    let layer = w.layer.map_or_else(|| "-".to_owned(), |l| l.to_string());
    format!("{}|{}|{}", w.check, layer, w.item_uuids.join(","))
}

/// Remove one waiver matching `target` (either a `ViolationKey` string or `#N`/`N` index in the
/// sorted waiver review list), returning the removed [`Waiver`] (REQ_RUL_162).
pub fn remove_waiver_by_target(waivers: &mut Vec<Waiver>, target: &str) -> Result<Waiver, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("violation identifier must not be empty".into());
    }
    waivers.sort_by(|a, b| {
        a.check
            .cmp(&b.check)
            .then_with(|| a.layer.cmp(&b.layer))
            .then_with(|| a.item_uuids.cmp(&b.item_uuids))
    });
    let idx = if target.contains('|') {
        waivers
            .iter()
            .position(|w| waiver_key_string(w) == target)
            .ok_or_else(|| format!("no waiver matching '{target}'; check.waivers lists them"))?
    } else if let Ok(i) = target.strip_prefix('#').unwrap_or(target).parse::<usize>() {
        if i < waivers.len() {
            i
        } else {
            return Err(format!("no waiver matching '{target}'; check.waivers lists them"));
        }
    } else {
        return Err(format!("invalid waiver identifier '{target}'"));
    };
    Ok(waivers.remove(idx))
}

/// Format a [`WaiverReviewList`] for the `check.waivers` command reply (REQ_RUL_161).
pub fn format_waivers_list(list: &WaiverReviewList) -> String {
    if list.entries.is_empty() {
        return "0 waivers".into();
    }
    let mut out = format!(
        "{} waiver(s): {} active, {} invalidated\n",
        list.entries.len(),
        list.active_count,
        list.invalidated_count
    );
    for (i, e) in list.entries.iter().enumerate() {
        let rule_note = if e.rule.is_empty() || e.rule == e.check {
            String::new()
        } else {
            format!(" rule={}", e.rule)
        };
        let author = if e.author.is_empty() { "-" } else { &e.author };
        let _ = writeln!(
            out,
            "#{i} [{}] {} @{} :: comment={:?} author={:?} time_ms={}{} key={}",
            e.status_label(),
            e.check,
            e.pos,
            e.comment,
            author,
            e.timestamp_ms,
            rule_note,
            e.key_string(),
        );
    }
    out
}
