//! Input-to-present latency probe. No egui or winit dependency, so any shell can reuse it.
//!
//! `input(id)` is called on receipt of an event and `presented(id)` after the present call that
//! first shows its response. The probe keeps every latency (up to a capacity fixed at
//! construction), a power-of-two histogram and the maximum; the maximum is what is reported as
//! the headline figure (UIG-106), never a percentile. Nothing allocates after `new`.

use std::time::Instant;

const SLOTS: usize = 256;
const BUCKETS: usize = 64;

pub struct LatencyProbe {
    epoch: Instant,
    /// Pending inputs: (event id, receipt time ns); id u64::MAX marks a free slot.
    pending: [(u64, u64); SLOTS],
    latencies: Vec<u64>,
    histogram: [u64; BUCKETS],
    events: u64,
    max_ns: u64,
    dropped: u64,
    /// Oldest receipt time among events evicted from `pending` before being presented.
    lost_oldest: Option<u64>,
}

/// Summary written to, and read back from, a report file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatencyReport {
    pub events: u64,
    pub max_ns: u64,
    /// Events evicted from the pending table before presentation (more than SLOTS in flight).
    /// Their latency still counts towards `max_ns` (as a lower bound) but not `events`.
    pub dropped: u64,
    /// `histogram[i]` counts latencies with `i` significant bits (bucket 0 is exactly 0 ns).
    pub histogram: [u64; BUCKETS],
}

impl LatencyProbe {
    /// `capacity` bounds how many per-event latencies are kept; the histogram and maximum
    /// cover every event regardless.
    pub fn new(capacity: usize) -> LatencyProbe {
        LatencyProbe { epoch: Instant::now(), pending: [(u64::MAX, 0); SLOTS], latencies: Vec::with_capacity(capacity), histogram: [0; BUCKETS], events: 0, max_ns: 0, dropped: 0, lost_oldest: None }
    }

    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    pub fn input(&mut self, event_id: u64) {
        let t = self.now_ns();
        self.input_at(event_id, t);
    }

    pub fn presented(&mut self, event_id: u64) {
        let t = self.now_ns();
        self.presented_at(event_id, t);
    }

    /// As [`input`](Self::input) with an explicit time (ns on the probe's one monotonic clock).
    pub fn input_at(&mut self, event_id: u64, ns: u64) {
        if event_id != u64::MAX {
            let slot = &mut self.pending[event_id as usize % SLOTS];
            if slot.0 != u64::MAX {
                // Never lose the oldest (largest-latency) event: fold its age so far into the
                // maximum now, and remember its receipt time for the next present.
                self.dropped += 1;
                self.max_ns = self.max_ns.max(ns.saturating_sub(slot.1));
                self.lost_oldest = Some(self.lost_oldest.map_or(slot.1, |t| t.min(slot.1)));
            }
            *slot = (event_id, ns);
        }
    }

    pub fn presented_at(&mut self, event_id: u64, ns: u64) {
        if event_id == u64::MAX {
            return;
        }
        let slot = &mut self.pending[event_id as usize % SLOTS];
        if slot.0 != event_id {
            return;
        }
        if let Some(t) = self.lost_oldest.take() {
            self.max_ns = self.max_ns.max(ns.saturating_sub(t));
        }
        let lat = ns.saturating_sub(slot.1);
        slot.0 = u64::MAX;
        self.events += 1;
        self.max_ns = self.max_ns.max(lat);
        self.histogram[(64 - lat.leading_zeros() as usize).min(BUCKETS - 1)] += 1;
        if self.latencies.len() < self.latencies.capacity() {
            self.latencies.push(lat);
        }
    }

    /// Per-event latencies in ns, in presentation order.
    pub fn latencies(&self) -> &[u64] {
        &self.latencies
    }

    pub fn report(&self) -> LatencyReport {
        LatencyReport { events: self.events, max_ns: self.max_ns, dropped: self.dropped, histogram: self.histogram }
    }

    pub fn write_report(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, self.report().to_text())
    }
}

impl LatencyReport {
    /// The `ticad-report 1 <kind>` text format shared with `ticad bench scale`: a header line
    /// then one `key value...` line per field.
    pub fn to_text(&self) -> String {
        let mut s = format!("ticad-report 1 latency\nevents {}\nmax_ns {}\ndropped {}\nhistogram", self.events, self.max_ns, self.dropped);
        for c in &self.histogram {
            s.push_str(&format!(" {c}"));
        }
        s.push('\n');
        s
    }

    pub fn parse(text: &str) -> Option<LatencyReport> {
        let mut lines = text.lines();
        if lines.next()? != "ticad-report 1 latency" {
            return None;
        }
        let events = lines.next()?.strip_prefix("events ")?.parse().ok()?;
        let max_ns = lines.next()?.strip_prefix("max_ns ")?.parse().ok()?;
        let dropped = lines.next()?.strip_prefix("dropped ")?.parse().ok()?;
        let mut histogram = [0u64; BUCKETS];
        let mut it = lines.next()?.strip_prefix("histogram")?.split_whitespace();
        for h in histogram.iter_mut() {
            *h = it.next()?.parse().ok()?;
        }
        if it.next().is_some() {
            return None;
        }
        Some(LatencyReport { events, max_ns, dropped, histogram })
    }
}
