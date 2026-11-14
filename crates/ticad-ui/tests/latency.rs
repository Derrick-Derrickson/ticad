use std::time::Instant;
use ticad_ui::latency::{LatencyProbe, LatencyReport};

// req: none (infrastructure; UIG-106)
#[test]
fn latency_probe_records_max_not_percentile() {
    let mut p = LatencyProbe::new(1024);
    // 99 fast events and one slow one: the maximum must be the slow one.
    for id in 0..100u64 {
        let t = id * 10_000_000;
        p.input_at(id, t);
        p.presented_at(id, t + if id == 57 { 40_000_000 } else { 1_000_000 });
    }
    let r = p.report();
    assert_eq!(r.events, 100);
    assert_eq!(r.max_ns, 40_000_000);
    assert_eq!(r.histogram.iter().sum::<u64>(), 100);
    assert_eq!(p.latencies().len(), 100);
    // Unmatched or repeated presents are ignored.
    p.presented_at(57, 1);
    p.presented_at(9999, 1);
    assert_eq!(p.report().events, 100);
}

// req: none (infrastructure)
#[test]
fn latency_report_format_round_trips() {
    let mut p = LatencyProbe::new(16);
    for (id, ns) in [(1u64, 700u64), (2, 1_500_000), (3, 4_900_000)] {
        p.input_at(id, 100);
        p.presented_at(id, 100 + ns);
    }
    let r = p.report();
    let text = r.to_text();
    assert!(text.starts_with("ticad-report 1 latency\n"));
    let back = LatencyReport::parse(&text).expect("parse");
    assert_eq!(back, r);
    assert_eq!(back.to_text(), text);
    assert!(LatencyReport::parse("garbage").is_none());
}

// req: none (infrastructure)
#[test]
fn latency_probe_overhead_below_one_microsecond_per_event() {
    const N: u64 = 100_000;
    let mut p = LatencyProbe::new(N as usize);
    let t0 = Instant::now();
    for id in 0..N {
        p.input(id);
        p.presented(id);
    }
    let per_event = t0.elapsed().as_nanos() as u64 / N;
    assert!(per_event < 1000, "{per_event} ns per event");
    assert_eq!(p.report().events, N);
}
