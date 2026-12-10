//! The derived-data pipeline (ARCH_CORE_003, ARCH_CORE_004).
//!
//! After each commit the session calls [`Pipeline::on_commit`]. That call only starts jobs: every
//! stage whose dependencies have no result yet for the new revision is cancelled, and every
//! stage without dependencies is spawned as a job (defaulting to [`JobClass::Pipeline`]) keyed by
//! its stage key, which supersedes a still-running job of the same stage. A stage job reads the
//! newest snapshot when it starts (so it sees the results of its dependencies), runs, and hands its
//! result back. The result is attached to the newest snapshot only if it is still for the revision
//! the job ran on (see [`Latest::attach_if_current`]); a finished stage then starts its dependents.
//!
//! A stage restarts from the union of the changes since its last published result, and gets that
//! result back as `previous`, so it can keep what did not change.

use crate::changes::ChangeSet;
use crate::jobs::{JobClass, JobCtx, Jobs};
use crate::snapshot::{Latest, Part, Snapshot};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use ticad_model::{LayerId, Rect};

/// Name of a stage, unique within a pipeline.
pub type StageKey = &'static str;

/// One derived-data stage. The engine registers the real stages; tests register their own.
pub trait Stage: Send + Sync {
    /// Unique name; the result is stored in the snapshot under it.
    fn key(&self) -> StageKey;
    /// Stages whose results this stage reads (they are attached to the snapshot first).
    fn after(&self) -> &[StageKey];
    /// Optional dependencies: attached before this stage if present in the pipeline, ignored if
    /// not registered.
    fn after_if_present(&self) -> &[StageKey] {
        &[]
    }
    /// Job class used when scheduling this stage. Defaults to [`JobClass::Pipeline`], so stages
    /// that synchronous queries wait on (`index`, `conn`) run ahead of background work; heavy
    /// stages that nothing waits on synchronously (such as online DRC) override this to
    /// [`JobClass::Background`] so they neither delay nor block them.
    fn class(&self) -> JobClass {
        JobClass::Pipeline
    }
    /// Compute the part for `snap`. `dirty` is the union of the changes since this stage's last
    /// published result; `previous` is that result.
    fn run(
        &self,
        ctx: &JobCtx,
        snap: &Snapshot,
        dirty: &ChangeSet,
        previous: Option<&Part>,
    ) -> Part;
}

/// Why a pipeline cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineError(pub String);

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for PipelineError {}

static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The stages of one session, run after every commit.
pub struct Pipeline {
    shared: Arc<Shared>,
}

struct Shared {
    /// Distinguishes this pipeline's job keys from another's on a shared scheduler (a job
    /// supersedes a live job of the same class and key).
    id: usize,
    jobs: Arc<Jobs>,
    latest: Arc<Latest>,
    /// Stages in dependency order: every stage comes after the stages it depends on.
    stages: Vec<Arc<dyn Stage>>,
    /// Indices into `stages` of each stage's dependencies and of its dependents.
    deps: Vec<Vec<usize>>,
    dependents: Vec<Vec<usize>>,
    state: Mutex<State>,
    /// Signalled whenever a stage publishes a result (see `Pipeline::wait_stage`).
    published: Condvar,
}

#[derive(Default)]
struct State {
    /// Set when the owning `Pipeline` is dropped so in-flight jobs stop and no new ones start.
    closed: bool,
    /// Revision of the newest commit seen.
    rev: Option<u64>,
    /// Changes not yet covered by every stage's published result, in revision order.
    log: Vec<Arc<ChangeSet>>,
    /// Per stage: the revision of its published result, and the result.
    done: Vec<Option<(u64, Part)>>,
    /// Monotonic counter per stage to distinguish external cancels from supersession.
    run_id: Vec<u64>,
    /// Revision on which a stage was externally cancelled without a replacement run.
    cancelled_rev: Vec<Option<u64>>,
}

impl State {
    /// Stage `idx` has its result for revision `rev`.
    fn ready(&self, idx: usize, rev: u64) -> bool {
        matches!(&self.done[idx], Some((r, _)) if *r == rev)
    }

    /// Every stage has a result for the newest revision.
    fn current(&self) -> bool {
        match self.rev {
            Some(rev) => (0..self.done.len()).all(|i| self.ready(i, rev)),
            None => false,
        }
    }
}

impl Pipeline {
    /// A pipeline of `stages`, which run on `jobs` and publish into the snapshots of `latest`.
    /// Fails if two stages share a key, a dependency is unknown, or the dependencies form a cycle.
    pub fn new(
        jobs: Arc<Jobs>,
        latest: Arc<Latest>,
        stages: Vec<Arc<dyn Stage>>,
    ) -> Result<Pipeline, PipelineError> {
        let mut by_key = BTreeMap::new();
        for (i, s) in stages.iter().enumerate() {
            if by_key.insert(s.key(), i).is_some() {
                return Err(PipelineError(format!(
                    "stage '{}' is registered twice",
                    s.key()
                )));
            }
        }
        let mut raw_deps = Vec::with_capacity(stages.len());
        for s in &stages {
            let mut d = Vec::new();
            for a in s.after() {
                match by_key.get(a) {
                    Some(&j) => d.push(j),
                    None => {
                        return Err(PipelineError(format!(
                            "stage '{}' depends on unknown stage '{a}'",
                            s.key()
                        )));
                    }
                }
            }
            for a in s.after_if_present() {
                if let Some(&j) = by_key.get(a)
                    && !d.contains(&j)
                {
                    d.push(j);
                }
            }
            raw_deps.push(d);
        }
        // Kahn's algorithm: the order puts every stage after its dependencies.
        let n = stages.len();
        let mut raw_dependents = vec![Vec::new(); n];
        for (i, d) in raw_deps.iter().enumerate() {
            for &j in d {
                raw_dependents[j].push(i);
            }
        }
        let mut waiting: Vec<usize> = raw_deps.iter().map(Vec::len).collect();
        let mut queue: VecDeque<usize> = (0..n).filter(|&i| waiting[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = queue.pop_front() {
            order.push(i);
            for &d in &raw_dependents[i] {
                waiting[d] -= 1;
                if waiting[d] == 0 {
                    queue.push_back(d);
                }
            }
        }
        if order.len() != n {
            return Err(PipelineError("stage dependencies form a cycle".to_owned()));
        }
        let mut pos = vec![0; n];
        for (new, &old) in order.iter().enumerate() {
            pos[old] = new;
        }
        let mut slots: Vec<Option<Arc<dyn Stage>>> = stages.into_iter().map(Some).collect();
        let sorted: Vec<Arc<dyn Stage>> = order
            .iter()
            .map(|&i| slots[i].take().expect("once"))
            .collect();
        let deps: Vec<Vec<usize>> = order
            .iter()
            .map(|&i| raw_deps[i].iter().map(|&j| pos[j]).collect())
            .collect();
        let mut dependents = vec![Vec::new(); n];
        for (i, d) in deps.iter().enumerate() {
            for &j in d {
                dependents[j].push(i);
            }
        }
        Ok(Pipeline {
            shared: Arc::new(Shared {
                id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                jobs,
                latest,
                stages: sorted,
                deps,
                dependents,
                state: Mutex::new(State {
                    done: vec![None; n],
                    run_id: vec![0; n],
                    cancelled_rev: vec![None; n],
                    ..State::default()
                }),
                published: Condvar::new(),
            }),
        })
    }

    /// Tell the pipeline about a commit (or, for a fresh pipeline, the current board as one whole
    /// change). Starts the stages that can run on `changes.rev` now; never computes anything.
    pub fn on_commit(&self, changes: Arc<ChangeSet>) {
        let sh = &self.shared;
        let mut st = sh.lock();
        let rev = changes.rev;
        st.rev = Some(rev);
        st.log.push(changes);
        st.cancelled_rev.fill(None);
        for idx in 0..sh.stages.len() {
            if sh.deps[idx].iter().all(|&d| st.ready(d, rev)) {
                sh.start(&mut st, idx, rev);
            } else {
                // A result for an older revision is no longer wanted.
                sh.jobs.cancel(&sh.job_key(idx));
            }
        }
    }

    /// Block until stage `key` has a result for the newest commit, or `timeout` passes. Returns
    /// whether it has. A reader calls this only when the part it needs is not current yet; it
    /// never computes a stage itself. Returns false at once for an unknown key.
    ///
    /// If `key` or any of its dependencies was cancelled on the current revision, reruns the
    /// cancelled stages so readers do not stall waiting on a cancelled stage.
    pub fn wait_stage(&self, key: &str, timeout: Duration) -> bool {
        let Some(idx) = self.shared.stages.iter().position(|s| s.key() == key) else {
            return false;
        };
        let t0 = Instant::now();
        let mut st = self.shared.lock();
        loop {
            if let Some(rev) = st.rev {
                if st.ready(idx, rev) {
                    return true;
                }
                let mut need_rerun = st.cancelled_rev[idx] == Some(rev);
                if !need_rerun {
                    let mut stack = self.shared.deps[idx].clone();
                    let mut seen = vec![false; self.shared.stages.len()];
                    while let Some(d) = stack.pop() {
                        if seen[d] {
                            continue;
                        }
                        seen[d] = true;
                        if st.cancelled_rev[d] == Some(rev) {
                            need_rerun = true;
                            break;
                        }
                        stack.extend_from_slice(&self.shared.deps[d]);
                    }
                }
                if need_rerun {
                    for j in 0..=idx {
                        if st.cancelled_rev[j] == Some(rev)
                            && self.shared.deps[j].iter().all(|&p| st.ready(p, rev))
                        {
                            self.shared.start(&mut st, j, rev);
                        }
                    }
                }
            }
            let Some(left) = timeout.checked_sub(t0.elapsed()).filter(|d| !d.is_zero()) else {
                return false;
            };
            st = self.shared.published.wait_timeout(st, left).unwrap().0;
        }
    }

    /// Run stage `key` again on the newest commit, superseding a run still in progress. For a stage
    /// whose result depends on something other than the board (the DRC rules): the caller changes
    /// that input, then calls this, so the result is recomputed even though no commit came.
    /// Does nothing before the first commit, or while the stage's dependencies are not current.
    pub fn rerun(&self, key: &str) {
        let sh = &self.shared;
        let mut st = sh.lock();
        let Some(rev) = st.rev else { return };
        let Some(idx) = sh.stages.iter().position(|s| s.key() == key) else { return };
        if sh.deps[idx].iter().all(|&d| st.ready(d, rev)) {
            sh.start(&mut st, idx, rev);
        }
    }

    /// True when every stage has a result for the newest commit (the pipeline is idle).
    pub fn is_current(&self) -> bool {
        self.shared.lock().current()
    }

    /// Block until the pipeline is idle for the newest commit, or `timeout` passes. Returns false
    /// on timeout. A caller reads the results from the newest snapshot once this returns true.
    pub fn wait_current(&self, timeout: Duration) -> bool {
        let guard = self.shared.lock();
        let (_guard, res) = self.shared.published.wait_timeout_while(guard, timeout, |st| !st.current()).unwrap();
        !res.timed_out()
    }
}

impl Drop for Pipeline {
    /// Mark the pipeline closed and cancel all of its stage jobs on the shared scheduler so a
    /// dropped session does not leave work queued or running behind newer sessions.
    fn drop(&mut self) {
        let sh = &self.shared;
        {
            let mut st = sh.lock();
            st.closed = true;
        }
        for idx in 0..sh.stages.len() {
            sh.jobs.cancel(&sh.job_key(idx));
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn job_key(&self, idx: usize) -> String {
        format!("pipeline:{}:{}", self.id, self.stages[idx].key())
    }

    /// Queue stage `idx` for revision `rev`. Called with the state lock held.
    fn start(self: &Arc<Self>, st: &mut State, idx: usize, rev: u64) {
        if st.closed {
            return;
        }
        st.cancelled_rev[idx] = None;
        st.run_id[idx] = st.run_id[idx].wrapping_add(1);
        let run_id = st.run_id[idx];
        let key = self.job_key(idx);
        // Cancel any older run of this stage (even for non-Pipeline classes that `Registry` does
        // not auto-supersede, e.g. `rerun()` on a `Background` stage).
        self.jobs.cancel(&key);
        let me = self.clone();
        let _handle = self.jobs.spawn_titled(
            self.stages[idx].class(),
            key,
            self.stages[idx].key(),
            move |ctx| me.run_stage(ctx, idx, rev, run_id),
        );
    }

    /// Record that stage `idx` on `rev` was externally cancelled without a superseding run.
    fn note_cancelled(&self, idx: usize, rev: u64, run_id: u64) {
        let mut st = self.lock();
        if !st.closed && st.rev == Some(rev) && st.run_id[idx] == run_id && !st.ready(idx, rev) {
            st.cancelled_rev[idx] = Some(rev);
            self.published.notify_all();
        }
    }

    /// The body of a stage job, on a worker thread.
    fn run_stage(self: &Arc<Self>, ctx: &JobCtx, idx: usize, rev: u64, run_id: u64) {
        // Only the Arcs are copied under the lock; the union (which can be large for a whole-board
        // change) is built after it is released, so `on_commit` never waits for it.
        let (changes, previous) = {
            let st = self.lock();
            if st.closed || st.rev != Some(rev) {
                return;
            }
            if ctx.cancelled() {
                drop(st);
                self.note_cancelled(idx, rev, run_id);
                return;
            }
            let base = st.done[idx].as_ref().map(|d| d.0);
            let changes: Vec<Arc<ChangeSet>> = st
                .log
                .iter()
                .filter(|c| base.is_none_or(|b| c.rev > b))
                .cloned()
                .collect();
            (changes, st.done[idx].as_ref().map(|d| d.1.clone()))
        };
        let dirty = union(changes.iter().map(|c| c.as_ref()), rev);
        // Dependencies were attached before this job was started, so the newest snapshot has them.
        let snap = self.latest.load();
        if snap.rev != rev {
            return;
        }
        let part = self.stages[idx].run(ctx, &snap, &dirty, previous.as_ref());
        // A superseded or cancelled run's result is never published: if it was cancelled on the
        // current revision without a replacement, mark it stale so `wait_stage` can rerun it.
        if ctx.cancelled() {
            self.note_cancelled(idx, rev, run_id);
            return;
        }
        self.finish(idx, rev, part);
    }

    /// Publish the result of stage `idx` for `rev`, then start the dependents that are now ready.
    fn finish(self: &Arc<Self>, idx: usize, rev: u64, part: Part) {
        let mut st = self.lock();
        if st.closed || st.rev != Some(rev) || !self.latest.attach_if_current(rev, part.clone()) {
            return;
        }
        st.done[idx] = Some((rev, part));
        st.cancelled_rev[idx] = None;
        trim(&mut st);
        self.published.notify_all();
        for &d in &self.dependents[idx] {
            if self.deps[d].iter().all(|&p| st.ready(p, rev)) {
                self.start(&mut st, d, rev);
            }
        }
    }
}

/// Drop the changes every stage has already published a result for.
fn trim(st: &mut State) {
    let mut oldest = u64::MAX;
    for d in &st.done {
        match d {
            Some((r, _)) => oldest = oldest.min(*r),
            None => return,
        }
    }
    st.log.retain(|c| c.rev > oldest);
}

/// The union of several change sets, as one change set for revision `rev`.
fn union<'a>(changes: impl Iterator<Item = &'a ChangeSet>, rev: u64) -> ChangeSet {
    let mut out = ChangeSet::new(rev);
    let mut whole = false;
    let mut area = Rect::EMPTY;
    let mut layers: BTreeMap<LayerId, Rect> = BTreeMap::new();
    for c in changes {
        out.added.extend(c.added.iter().cloned());
        out.removed.extend(c.removed.iter().cloned());
        out.modified.extend(c.modified.iter().cloned());
        out.nets.extend(c.nets.iter().cloned());
        out.events.extend(c.events.iter().cloned());
        out.settings.extend(c.settings.iter().cloned());
        match (&c.area, &c.layer_areas) {
            (Some(a), Some(per_layer)) => {
                area = area.union(a);
                for (layer, r) in per_layer {
                    let e = layers.entry(*layer).or_insert(Rect::EMPTY);
                    *e = e.union(r);
                }
            }
            _ => whole = true,
        }
    }
    if whole {
        out.area = None;
        out.layer_areas = None;
    } else {
        out.area = Some(area);
        out.layer_areas = Some(layers);
    }
    out
}
