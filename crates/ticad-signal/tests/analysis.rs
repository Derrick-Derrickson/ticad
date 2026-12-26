//! The screening-analysis framework (T3.048, ARCH_SIG_003), driven by a stub analysis.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ticad_core::jobs::{JobClass, JobCtx, Jobs};
use ticad_core::Snapshot;
use ticad_geom::ItemRef;
use ticad_model::{Board, NetId};
use ticad_signal::analysis::{
    per_net, spawn, Analyses, Analysis, AnalysisResult, Cell, Column, Overlay, Param, ParamValue,
    Params, Row, Schema, JOB_KEY,
};

const WAIT: Duration = Duration::from_secs(20);

/// A task for net `at` reports on `reached` and waits for `release`.
struct Gate {
    at: u32,
    reached: Mutex<Sender<()>>,
    release: Mutex<Receiver<()>>,
}

/// One row per net: its name and `net * scale / 3`.
#[derive(Default)]
struct Stub {
    gate: Option<Gate>,
    ran: AtomicUsize,
}

impl Analysis for Stub {
    fn id(&self) -> &'static str {
        "stub"
    }

    fn params(&self) -> Schema {
        vec![Param { name: "scale", unit: "", default: ParamValue::Num(1.0), doc: "Factor." }]
    }

    fn run(&self, s: &Snapshot, p: &Params, ctx: &JobCtx) -> AnalysisResult {
        let nets: Vec<NetId> = (1..s.board.nets.len() as u32).map(NetId).collect();
        let scale = p.num("scale").unwrap_or(1.0);
        let done = per_net(ctx, &nets, |net| {
            self.ran.fetch_add(1, Ordering::SeqCst);
            if let Some(g) = self.gate.as_ref().filter(|g| g.at == net.0) {
                g.reached.lock().unwrap().send(()).unwrap();
                g.release.lock().unwrap().recv_timeout(WAIT).unwrap();
            }
            // Later nets finish first, so completion order differs from net order.
            std::thread::sleep(Duration::from_millis(u64::from(nets.len() as u32 - net.0)));
            (s.board.nets[net.0 as usize].clone(), f64::from(net.0) * scale / 3.0, net.0)
        });
        let Ok(done) = done else { return AnalysisResult::default() };
        let values = done.iter().map(|(_, v, n)| (ItemRef::Track(*n), *v)).collect();
        AnalysisResult {
            columns: vec![Column::new("net"), Column::with_unit("figure", "mm")],
            rows: done
                .into_iter()
                .map(|(name, v, n)| Row { cells: vec![Cell::Text(name), Cell::Num(v)], items: vec![ItemRef::Track(n)] })
                .collect(),
            overlay: Some(Overlay::new("mm", values)),
            ..AnalysisResult::default()
        }
    }
}

fn snapshot(names: &[&str]) -> Arc<Snapshot> {
    let mut board = Board::default();
    let nets = std::iter::once("").chain(names.iter().copied()).map(str::to_owned).collect();
    board.nets = Arc::new(nets);
    Arc::new(Snapshot::new(7, Arc::new(board)))
}

fn ten_nets() -> Arc<Snapshot> {
    snapshot(&["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"])
}

fn run_on(threads: usize, snap: Arc<Snapshot>) -> AnalysisResult {
    let jobs = Jobs::new(threads);
    let stub: Arc<dyn Analysis> = Arc::new(Stub::default());
    let params = Params::defaults(&stub.params());
    spawn(&jobs, stub, snap, params).recv().expect("delivered").expect("no panic").expect("not cancelled")
}

#[test]
fn analysis_runs_as_job_with_progress_and_cancel() {
    let (reached_tx, reached) = channel();
    let (release, release_rx) = channel();
    let gate = Gate { at: 3, reached: Mutex::new(reached_tx), release: Mutex::new(release_rx) };
    let stub = Arc::new(Stub { gate: Some(gate), ran: AtomicUsize::new(0) });
    let mut all = Analyses::default();
    all.register(stub.clone()).unwrap();
    assert!(all.register(stub.clone()).is_err(), "a duplicate ID is refused");
    assert_eq!(all.ids(), ["stub"]);

    let jobs = Jobs::new(1);
    let handle = spawn(&jobs, all.get("stub").unwrap(), ten_nets(), Params::default());
    reached.recv_timeout(WAIT).expect("third net started");
    let listed = jobs.list();
    let job = listed.iter().find(|j| j.key == JOB_KEY).expect("job listed");
    assert_eq!(job.class, JobClass::Foreground);
    assert_eq!(job.progress, Some((2, 10)), "two of ten nets done");
    assert!(jobs.cancel(JOB_KEY));
    release.send(()).unwrap();
    let out = handle.recv().expect("delivered").expect("no panic");
    assert!(out.is_none(), "a cancelled run gives no result");
    assert_eq!(stub.ran.load(Ordering::SeqCst), 3, "no net starts after the cancel");
}

#[test]
fn analysis_result_table_exports_csv_and_json() {
    let r = run_on(2, snapshot(&["GND", "a,\"b\""]));
    assert_eq!((r.analysis.as_str(), r.revision), ("stub", 7));
    assert_eq!(r.to_csv(), "net,figure (mm)\nGND,0.3333333333333333\n\"a,\"\"b\"\"\",0.6666666666666666\n");
    let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(
        v,
        serde_json::json!({
            "analysis": "stub",
            "revision": 7,
            "columns": [{"name": "net", "unit": null}, {"name": "figure", "unit": "mm"}],
            "rows": [["GND", 1.0 / 3.0], ["a,\"b\"", 2.0 / 3.0]],
        })
    );
}

#[test]
fn analysis_results_identical_at_1_and_8_threads() {
    let one = run_on(1, ten_nets());
    let eight = run_on(8, ten_nets());
    assert_eq!(one, eight);
    assert_eq!(one.to_csv(), eight.to_csv());
    assert_eq!(one.to_json(), eight.to_json());
    assert_eq!(one.rows.len(), 10);
    assert_eq!(one.rows[0].cells[0], Cell::Text("A".into()));
    let overlay = one.overlay.expect("overlay");
    assert_eq!((overlay.min, overlay.max), (1.0 / 3.0, 10.0 / 3.0));
}
