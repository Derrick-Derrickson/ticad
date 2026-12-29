//! Keeping frames free on a device that renders and computes (REQ_UI_298, ARCH_REND_006).
//!
//! With one adapter, compute shares the render device. The window raises the [`FrameGate`] while
//! it draws, and the [`ComputeQueue`](crate::ComputeQueue) of a shared device submits one pass at
//! a time and only while the gate is down. A kernel that can be cut up asks its queue for a
//! [`SLICE_BUDGET`] and submits pieces of about that much GPU time
//! ([`ComputeQueue::submit_slices`](crate::ComputeQueue::submit_slices)), so a heavy stage never
//! holds a frame back.
//!
//! The UI thread only raises and lowers the gate, which never waits for a compute device. A gate
//! holds compute back for at most [`MAX_HOLD`]: a "frame" longer than that is not being drawn,
//! and may well be the UI thread waiting for the very result that is held back.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Longest GPU time one submission should take on a device shared with the render device.
pub const SLICE_BUDGET: Duration = Duration::from_millis(1);

/// Longest time a frame holds compute back.
pub const MAX_HOLD: Duration = Duration::from_millis(250);

/// Marks the frames being drawn.
pub struct FrameGate {
    active: AtomicUsize,
    /// When the outermost frame in progress (or the last one) began, in nanoseconds after `base`,
    /// plus one; zero before the first frame.
    began: AtomicU64,
    base: Instant,
    max_hold: Duration,
}

/// A frame is in progress while this lives.
pub struct FrameGuard<'a>(&'a FrameGate);

impl Drop for FrameGuard<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Default for FrameGate {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameGate {
    pub fn new() -> Self {
        Self::with_max_hold(MAX_HOLD)
    }

    pub fn with_max_hold(max_hold: Duration) -> Self {
        FrameGate { active: AtomicUsize::new(0), began: AtomicU64::new(0), base: Instant::now(), max_hold }
    }

    /// The process's gate, shared by the window and every shared-device queue.
    pub fn global() -> &'static FrameGate {
        static GATE: OnceLock<FrameGate> = OnceLock::new();
        GATE.get_or_init(FrameGate::new)
    }

    /// A frame starts. Never waits.
    pub fn begin_frame(&self) -> FrameGuard<'_> {
        if self.active.load(Ordering::Acquire) == 0 {
            // Stored before the count rises, so a reader never sees a new frame as an old one.
            self.began.store(self.now(), Ordering::Release);
        }
        self.active.fetch_add(1, Ordering::AcqRel);
        FrameGuard(self)
    }

    pub fn frame_active(&self) -> bool {
        self.active.load(Ordering::Acquire) > 0
    }

    /// Whether any frame was ever drawn through this gate; without a window there is none, and
    /// compute need not be cut into pieces.
    pub fn has_drawn(&self) -> bool {
        self.began.load(Ordering::Acquire) != 0
    }

    /// Whether compute must wait now: a frame is being drawn and began less than the longest
    /// hold ago.
    pub fn holds(&self) -> bool {
        self.frame_active() && Duration::from_nanos(self.now().saturating_sub(self.began.load(Ordering::Acquire))) < self.max_hold
    }

    /// The longest this gate holds compute back.
    pub fn max_hold(&self) -> Duration {
        self.max_hold
    }

    fn now(&self) -> u64 {
        self.base.elapsed().as_nanos() as u64 + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_only_while_a_frame_is_drawn() {
        let gate = FrameGate::with_max_hold(Duration::from_secs(60));
        assert!(!gate.holds() && !gate.has_drawn());
        let outer = gate.begin_frame();
        let inner = gate.begin_frame();
        drop(inner);
        assert!(gate.holds(), "the outer frame is still being drawn");
        drop(outer);
        assert!(!gate.holds() && !gate.frame_active() && gate.has_drawn());
    }

    #[test]
    fn an_overlong_frame_stops_holding() {
        let gate = FrameGate::with_max_hold(Duration::from_millis(5));
        let _frame = gate.begin_frame();
        std::thread::sleep(Duration::from_millis(10));
        assert!(gate.frame_active() && !gate.holds());
    }
}
