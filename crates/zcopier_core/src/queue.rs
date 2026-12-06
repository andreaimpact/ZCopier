//! The editable job queue: add, reorder, hold, pause, resume, cancel, remove, retry.
//!
//! A scheduler thread starts the first `Queued` job whenever fewer than
//! `max_parallel` jobs are actually running. A paused job does not take a
//! slot, so pausing one job lets the next one start.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::model::*;

/// Runs a single job. The real implementation is the Windows copy engine;
/// tests use a fake.
/// How many of a job's waiting files the queue snapshot lists.
pub const PENDING_SHOWN: usize = 100;

pub trait Executor: Send + Sync + 'static {
    fn run(&self, spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome;
}

struct Job {
    id: u64,
    spec: JobSpec,
    /// The name the user gave the job in the queue (empty: not renamed).
    name: String,
    status: JobStatus,
    control: Arc<JobControl>,
    progress: Arc<LiveProgress>,
    failures: Vec<(std::path::PathBuf, String)>,
    /// Removed by the user while still running: drop it when the engine returns.
    removed: bool,
    /// Start even when every slot is busy ("copy here" from Explorer).
    force: bool,
    question: Option<ConflictQuestion>,
    answer: Option<ConflictAnswer>,
    speed: SpeedMeter,
    started: Option<Instant>,
    ended: Option<Instant>,
}

impl Job {
    fn elapsed(&self) -> Option<u64> {
        let start = self.started?;
        Some(self.ended.unwrap_or_else(Instant::now).duration_since(start).as_secs())
    }
}

#[derive(Default)]
struct SpeedMeter {
    last: Option<(Instant, u64)>,
    ema: f64,
}

impl SpeedMeter {
    fn sample(&mut self, bytes: u64, running: bool) -> f64 {
        let now = Instant::now();
        if !running {
            self.last = None;
            self.ema = 0.0;
            return 0.0;
        }
        match self.last {
            Some((t, b)) => {
                let dt = now.duration_since(t).as_secs_f64();
                if dt >= 0.2 {
                    let inst = bytes.saturating_sub(b) as f64 / dt;
                    self.ema = if self.ema == 0.0 { inst } else { self.ema * 0.7 + inst * 0.3 };
                    self.last = Some((now, bytes));
                }
            }
            None => self.last = Some((now, bytes)),
        }
        self.ema
    }
}

/// The volume a path lives on: `c:` or `\\server\share` on Windows,
/// the first directory elsewhere (good enough for tests).
fn disk_of(p: &std::path::Path) -> String {
    use std::path::Component;
    for c in p.components() {
        match c {
            Component::Prefix(pre) => {
                let s = pre.as_os_str().to_string_lossy().to_lowercase();
                // \\?\C: and C: are the same disk.
                return s.trim_start_matches(r"\\?\").trim_start_matches(r"unc\").trim_start_matches('\\').to_string();
            }
            Component::Normal(n) => return n.to_string_lossy().to_lowercase(),
            _ => {}
        }
    }
    String::new()
}

fn disks_of(spec: &JobSpec) -> Vec<String> {
    let mut v: Vec<String> = spec.sources.iter().map(|s| disk_of(s)).collect();
    v.push(disk_of(&spec.dest));
    v.sort();
    v.dedup();
    v
}

struct State {
    jobs: Vec<Job>,
    next_id: u64,
    paused: bool,
    max_parallel: usize,
    /// Start a job beyond `max_parallel` when none of its disks is busy.
    parallel_by_disk: bool,
    version: u64,
    shutdown: bool,
    /// When the queue last went from idle to busy, and how long the last busy stretch took.
    busy_since: Option<Instant>,
    last_busy: Option<Duration>,
}

impl State {
    fn bump(&mut self) {
        self.version += 1;
    }

    fn find(&mut self, id: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    fn running_count(&self) -> usize {
        self.jobs.iter().filter(|j| j.status == JobStatus::Running).count()
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// Cheap to clone handle to the queue.
#[derive(Clone)]
pub struct Queue {
    shared: Arc<Shared>,
}

impl Queue {
    /// Creates the queue and starts its scheduler thread.
    pub fn new<E: Executor>(executor: E) -> Queue {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                jobs: Vec::new(),
                next_id: 1,
                paused: false,
                max_parallel: 1,
                parallel_by_disk: false,
                version: 0,
                shutdown: false,
                busy_since: None,
                last_busy: None,
            }),
            wake: Condvar::new(),
        });
        let q = Queue { shared };
        let sched = q.clone();
        let executor = Arc::new(executor);
        thread::Builder::new()
            .name("zcopier-scheduler".into())
            .spawn(move || sched.scheduler_loop(executor))
            .expect("failed to start scheduler");
        q
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self, mut st: MutexGuard<'_, State>) {
        st.bump();
        drop(st);
        self.shared.wake.notify_all();
    }

    fn scheduler_loop(&self, executor: Arc<dyn ExecutorDyn>) {
        loop {
            let (id, spec, control, progress) = {
                let mut st = self.lock();
                loop {
                    if st.shutdown {
                        return;
                    }
                    let free = !st.paused && st.running_count() < st.max_parallel;
                    // Disks the running jobs read from or write to.
                    let busy: Vec<String> = if st.parallel_by_disk && !st.paused {
                        st.jobs.iter().filter(|j| j.status == JobStatus::Running).flat_map(|j| disks_of(&j.spec)).collect()
                    } else {
                        Vec::new()
                    };
                    let by_disk = st.parallel_by_disk && !st.paused;
                    if let Some(job) = st.jobs.iter_mut().find(|j| {
                        j.status == JobStatus::Queued
                            && (free || j.force || (by_disk && disks_of(&j.spec).iter().all(|d| !busy.contains(d))))
                    }) {
                        {
                            job.status = JobStatus::Running;
                            job.force = false;
                            job.started = Some(Instant::now());
                            job.ended = None;
                            job.control.set_paused(false);
                            job.control.set_resolver(Some(self.resolver_for(job.id)));
                            let picked = (job.id, job.spec.clone(), job.control.clone(), job.progress.clone());
                            if st.busy_since.is_none() {
                                st.busy_since = Some(Instant::now());
                            }
                            st.bump();
                            break picked;
                        }
                    }
                    st = self.shared.wake.wait_timeout(st, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                }
            };
            let q = self.clone();
            let exec = executor.clone();
            thread::Builder::new()
                .name(format!("zcopier-job-{id}"))
                .spawn(move || {
                    let outcome = exec.run_dyn(&spec, &control, &progress);
                    progress.set_phase(Phase::Finished);
                    let mut st = q.lock();
                    if let Some(pos) = st.jobs.iter().position(|j| j.id == id) {
                        if st.jobs[pos].removed {
                            st.jobs.remove(pos);
                        } else {
                            let job = &mut st.jobs[pos];
                            job.status = if outcome.cancelled {
                                JobStatus::Cancelled
                            } else if outcome.failures.is_empty() {
                                JobStatus::Done
                            } else {
                                JobStatus::Failed
                            };
                            job.failures = outcome.failures;
                            job.ended = Some(Instant::now());
                        }
                    }
                    q.changed(st);
                })
                .expect("failed to start job thread");
        }
    }

    /// Builds the callback the engine uses to ask about a conflict: it
    /// publishes the question on the job and waits for [`Queue::answer`].
    fn resolver_for(&self, id: u64) -> ConflictResolver {
        let q = self.clone();
        Arc::new(move |question: &ConflictQuestion| {
            let mut st = q.lock();
            let job = st.find(id)?;
            job.answer = None;
            job.question = Some(question.clone());
            let control = job.control.clone();
            st.bump();
            q.shared.wake.notify_all();
            loop {
                if control.is_cancelled() {
                    if let Some(job) = st.find(id) {
                        job.question = None;
                    }
                    return None;
                }
                let job = st.find(id)?;
                if let Some(a) = job.answer.take() {
                    job.question = None;
                    st.bump();
                    return Some(a);
                }
                st = q.shared.wake.wait_timeout(st, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            }
        })
    }

    /// Answers the conflict question a job is waiting on.
    pub fn answer(&self, id: u64, answer: ConflictAnswer) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        if job.question.is_none() || answer.choice == ConflictPolicy::Ask {
            return false;
        }
        job.answer = Some(answer);
        self.changed(st);
        true
    }

    /// True when some job waits for an answer about a conflict.
    pub fn has_question(&self) -> bool {
        self.lock().jobs.iter().any(|j| j.question.is_some())
    }

    /// Adds a job at the end of the queue and returns its id.
    pub fn add(&self, spec: JobSpec) -> u64 {
        self.insert(spec, Position::End)
    }

    /// Adds a job ahead of every waiting job, so it is the next to start.
    pub fn add_top(&self, spec: JobSpec) -> u64 {
        self.insert(spec, Position::Top)
    }

    /// Adds a job wherever `position` says.
    pub fn add_at(&self, spec: JobSpec, position: Position) -> u64 {
        self.insert(spec, position)
    }

    /// One job per destination. With more than one destination the jobs
    /// start together, in parallel, whatever the parallel-jobs setting says.
    pub fn add_to_each(&self, spec: JobSpec, dests: &[std::path::PathBuf], position: Position) -> Vec<u64> {
        let position = if dests.len() > 1 { Position::Now } else { position };
        // Top and Now insert ahead of the others, so go backwards to keep the order.
        let mut ids: Vec<u64> = if position == Position::End {
            dests.iter().map(|d| self.insert(JobSpec { dest: d.clone(), ..spec.clone() }, position)).collect()
        } else {
            dests.iter().rev().map(|d| self.insert(JobSpec { dest: d.clone(), ..spec.clone() }, position)).collect()
        };
        if position != Position::End {
            ids.reverse();
        }
        ids
    }

    fn insert(&self, spec: JobSpec, position: Position) -> u64 {
        let mut st = self.lock();
        let id = st.next_id;
        st.next_id += 1;
        let index = if position != Position::End {
            st.jobs
                .iter()
                .position(|j| matches!(j.status, JobStatus::Queued | JobStatus::Held))
                .unwrap_or(st.jobs.len())
        } else {
            st.jobs.len()
        };
        st.jobs.insert(index, Job {
            id,
            spec,
            name: String::new(),
            status: JobStatus::Queued,
            control: Arc::new(JobControl::new()),
            progress: Arc::new(LiveProgress::new()),
            failures: Vec::new(),
            removed: false,
            force: position == Position::Now,
            question: None,
            answer: None,
            speed: SpeedMeter::default(),
            started: None,
            ended: None,
        });
        self.changed(st);
        id
    }

    /// Moves a job to `index` in the visible order (clamped).
    pub fn move_to(&self, id: u64, index: usize) -> bool {
        let mut st = self.lock();
        let Some(pos) = st.jobs.iter().position(|j| j.id == id && !j.removed) else {
            return false;
        };
        if !st.jobs[pos].status.actions(0).contains(&JobAction::Move) {
            return false;
        }
        let job = st.jobs.remove(pos);
        let index = index.min(st.jobs.len());
        st.jobs.insert(index, job);
        self.changed(st);
        true
    }

    /// Does what the user asked to a job, if [`JobStatus::actions`] allows it
    /// in the job's state; otherwise does nothing and returns false. Actions
    /// that need more than an id ([`JobAction::Move`], [`JobAction::MoveFile`],
    /// [`JobAction::Conflict`], [`JobAction::Rename`]) have their own methods,
    /// and [`JobAction::Open`] is the UI's: here they return false.
    pub fn act(&self, id: u64, action: JobAction) -> bool {
        let allowed = {
            let mut st = self.lock();
            let Some(job) = st.find(id) else { return false };
            job.status.actions(job.progress.files_done.load(std::sync::atomic::Ordering::Relaxed)).contains(&action)
        };
        if !allowed {
            return false;
        }
        match action {
            JobAction::Pause | JobAction::Hold => self.pause(id),
            JobAction::Resume => self.resume(id),
            JobAction::Cancel => self.cancel(id),
            JobAction::Remove => self.remove(id),
            JobAction::Retry => self.retry(id),
            JobAction::Move | JobAction::MoveFile | JobAction::Conflict | JobAction::Rename | JobAction::Open => false,
        }
    }

    /// Pauses a running job, or holds a queued one.
    pub fn pause(&self, id: u64) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        match job.status {
            JobStatus::Running => {
                job.control.set_paused(true);
                job.status = JobStatus::Paused;
            }
            JobStatus::Queued => job.status = JobStatus::Held,
            _ => return false,
        }
        self.changed(st);
        true
    }

    /// Resumes a paused job, or releases a held one.
    pub fn resume(&self, id: u64) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        match job.status {
            JobStatus::Paused => {
                job.control.set_paused(false);
                job.status = JobStatus::Running;
            }
            JobStatus::Held => job.status = JobStatus::Queued,
            _ => return false,
        }
        self.changed(st);
        true
    }

    /// Stops a job. A running job stops at the next file boundary or sooner.
    pub fn cancel(&self, id: u64) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        match job.status {
            JobStatus::Running | JobStatus::Paused => {
                job.control.cancel();
                // Status becomes Cancelled when the engine returns.
            }
            JobStatus::Queued | JobStatus::Held => job.status = JobStatus::Cancelled,
            _ => return false,
        }
        self.changed(st);
        true
    }

    /// Removes a job from the list, cancelling it first if it is active.
    pub fn remove(&self, id: u64) -> bool {
        let mut st = self.lock();
        let Some(pos) = st.jobs.iter().position(|j| j.id == id) else {
            return false;
        };
        if st.jobs[pos].status.is_active() {
            let job = &mut st.jobs[pos];
            job.removed = true;
            job.control.cancel();
        } else {
            st.jobs.remove(pos);
        }
        self.changed(st);
        true
    }

    /// Puts a finished (failed or cancelled) job back in the queue.
    pub fn retry(&self, id: u64) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        if !matches!(job.status, JobStatus::Failed | JobStatus::Cancelled) {
            return false;
        }
        job.status = JobStatus::Queued;
        job.control = Arc::new(JobControl::new());
        job.progress.reset();
        job.failures.clear();
        job.started = None;
        job.ended = None;
        self.changed(st);
        true
    }

    /// Gives a job a name of the user's own, in any state. An empty (or
    /// blank) name puts back the default one. The name is only shown: it
    /// changes nothing in what the job does.
    pub fn rename(&self, id: u64, name: &str) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        let name = crate::model::clean_name(name);
        if job.name == name {
            return true;
        }
        job.name = name;
        self.changed(st);
        true
    }

    /// Changes the conflict rule of a job that has not started yet.
    pub fn set_conflict(&self, id: u64, conflict: ConflictPolicy) -> bool {
        let mut st = self.lock();
        let Some(job) = st.find(id) else { return false };
        if !matches!(job.status, JobStatus::Queued | JobStatus::Held) {
            return false;
        }
        job.spec.conflict = conflict;
        self.changed(st);
        true
    }

    /// Moves a waiting file of a running or paused job one place up
    /// (`delta` < 0) or down, so it is copied sooner or later.
    pub fn move_file(&self, id: u64, file: usize, delta: isize) -> bool {
        let st = self.lock();
        let Some(job) = st.jobs.iter().find(|j| j.id == id && !j.removed) else { return false };
        if !job.status.is_active() {
            return false;
        }
        let moved = job.progress.plan().is_some_and(|p| p.move_file(file, delta));
        if moved {
            self.changed(st);
        }
        moved
    }

    /// Pauses everything: running jobs pause and no new job starts.
    pub fn pause_all(&self) {
        let mut st = self.lock();
        st.paused = true;
        for job in st.jobs.iter_mut().filter(|j| j.status == JobStatus::Running) {
            job.control.set_paused(true);
            job.status = JobStatus::Paused;
        }
        self.changed(st);
    }

    /// Resumes the queue and every paused job.
    pub fn resume_all(&self) {
        let mut st = self.lock();
        st.paused = false;
        for job in st.jobs.iter_mut().filter(|j| j.status == JobStatus::Paused) {
            job.control.set_paused(false);
            job.status = JobStatus::Running;
        }
        self.changed(st);
    }

    pub fn clear_finished(&self) {
        let mut st = self.lock();
        st.jobs.retain(|j| !j.status.is_finished());
        self.changed(st);
    }

    /// Jobs on disks no running job uses start right away, in parallel.
    pub fn set_parallel_by_disk(&self, on: bool) {
        let mut st = self.lock();
        st.parallel_by_disk = on;
        self.changed(st);
    }

    pub fn set_max_parallel(&self, n: usize) {
        let mut st = self.lock();
        st.max_parallel = n.clamp(1, 8);
        self.changed(st);
    }

    /// True when some job is running, paused or waiting.
    pub fn has_pending_work(&self) -> bool {
        self.lock()
            .jobs
            .iter()
            .any(|j| !j.removed && !j.status.is_finished())
    }

    pub fn snapshot(&self) -> QueueView {
        let mut st = self.lock();
        let mut total = 0u64;
        let mut done = 0u64;
        let mut any_active = false;
        let mut unmeasured = false;
        let mut speed = 0.0;
        let paused = st.paused;
        let jobs: Vec<JobView> = st
            .jobs
            .iter_mut()
            .filter(|j| !j.removed)
            .map(|j| {
                let p = &j.progress;
                let total_bytes = p.total_bytes.load(std::sync::atomic::Ordering::Relaxed);
                let bytes_done = p.bytes_done.load(std::sync::atomic::Ordering::Relaxed).min(total_bytes.max(1));
                let running = j.status == JobStatus::Running;
                let bps = j.speed.sample(bytes_done, running);
                // Jobs waiting their turn count too: the bar covers the whole queue.
                if j.status.is_active() || j.status == JobStatus::Queued {
                    any_active = true;
                    total += total_bytes;
                    done += bytes_done;
                    speed += bps;
                    if matches!(p.phase(), Phase::Waiting | Phase::Scanning) {
                        unmeasured = true;
                    }
                }
                // Only a started job has files waiting; a cancelled one has none left.
                let plan = if j.status.is_active() { p.plan() } else { None };
                let eta = if running && bps > 1.0 && total_bytes > bytes_done {
                    Some(((total_bytes - bytes_done) as f64 / bps).ceil() as u64)
                } else {
                    None
                };
                let sources: Vec<String> = j.spec.sources.iter().map(|s| display_path(s)).collect();
                let default_title =
                    if j.spec.name.is_empty() { sources_title(&sources) } else { j.spec.name.clone() };
                let title = if j.name.is_empty() { default_title.clone() } else { j.name.clone() };
                let files_done = p.files_done.load(std::sync::atomic::Ordering::Relaxed);
                JobView {
                    id: j.id,
                    name: j.name.clone(),
                    default_name: j.spec.name.clone(),
                    title,
                    default_title,
                    kind: j.spec.kind,
                    sources,
                    dest: display_path(&j.spec.dest),
                    conflict: j.spec.conflict,
                    status: j.status,
                    finished: j.status.is_finished(),
                    actions: j.status.actions(files_done),
                    phase: p.phase(),
                    total_files: p.total_files.load(std::sync::atomic::Ordering::Relaxed),
                    total_bytes,
                    files_done,
                    bytes_done,
                    files_skipped: p.files_skipped.load(std::sync::atomic::Ordering::Relaxed),
                    current: p.current(),
                    current_bytes: p.current_bytes.load(std::sync::atomic::Ordering::Relaxed),
                    current_size: p.current_size.load(std::sync::atomic::Ordering::Relaxed),
                    bytes_per_sec: bps,
                    eta_secs: eta,
                    elapsed_secs: j.elapsed(),
                    failures: j
                        .failures
                        .iter()
                        .take(200)
                        .map(|(path, e)| FailureView { path: display_path(path), error: e.clone() })
                        .collect(),
                    failure_count: j.failures.len(),
                    question: j.question.clone(),
                    pending_files: plan.as_ref().map(|p| p.next(PENDING_SHOWN)).unwrap_or_default(),
                    files_waiting: plan.as_ref().map(|p| p.waiting()).unwrap_or(0),
                }
            })
            .collect();
        let now = Instant::now();
        if any_active {
            st.busy_since.get_or_insert(now);
        } else if let Some(since) = st.busy_since.take() {
            st.last_busy = Some(now.duration_since(since));
        }
        let elapsed = st.busy_since.map(|s| now.duration_since(s)).or(st.last_busy).map(|d| d.as_secs());
        let eta = if any_active && speed > 1.0 && total > done { Some(((total - done) as f64 / speed).ceil() as u64) } else { None };
        QueueView {
            total_bytes: total,
            bytes_done: done,
            bytes_per_sec: speed,
            eta_secs: eta,
            eta_partial: unmeasured,
            elapsed_secs: elapsed,
            version: st.version,
            paused,
            max_parallel: st.max_parallel,
            counts: QueueCounts::of(&jobs),
            current: current_job(&jobs),
            jobs,
            overall: if any_active && total > 0 { Some(done as f64 / total as f64) } else if any_active { Some(0.0) } else { None },
        }
    }

    /// Cancels everything and stops the scheduler.
    pub fn shutdown(&self) {
        let mut st = self.lock();
        st.shutdown = true;
        for job in st.jobs.iter() {
            job.control.cancel();
        }
        self.changed(st);
    }
}

/// Object-safe form of [`Executor`].
trait ExecutorDyn: Send + Sync {
    fn run_dyn(&self, spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome;
}

impl<E: Executor> ExecutorDyn for E {
    fn run_dyn(&self, spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome {
        self.run(spec, control, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    /// Fake engine: "copies" `steps` chunks of 10 bytes, 20 ms each, honouring pause/cancel.
    struct Fake {
        steps: u64,
        fail_on: Option<&'static str>,
    }

    impl Executor for Fake {
        fn run(&self, spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome {
            progress.set_phase(Phase::Copying);
            progress.total_bytes.store(self.steps * 10, Ordering::SeqCst);
            progress.total_files.store(self.steps as usize, Ordering::SeqCst);
            progress.set_plan(Some(FilePlan::new((0..self.steps).map(|i| (PathBuf::from(format!("f{i}")), 10)).collect())));
            let plan = progress.plan().unwrap();
            for _ in 0..self.steps {
                plan.take(|_| true);
                if !control.wait_if_paused() {
                    return JobOutcome { failures: vec![], cancelled: true };
                }
                thread::sleep(Duration::from_millis(20));
                progress.bytes_done.fetch_add(10, Ordering::SeqCst);
                progress.files_done.fetch_add(1, Ordering::SeqCst);
            }
            let failures = match self.fail_on {
                Some(name) if spec.dest.to_string_lossy() == name => vec![(PathBuf::from("x"), "boom".into())],
                _ => vec![],
            };
            JobOutcome { failures, cancelled: false }
        }
    }

    fn spec(dest: &str) -> JobSpec {
        JobSpec {
            kind: JobKind::Copy,
            sources: vec![PathBuf::from("src")],
            dest: PathBuf::from(dest),
            conflict: ConflictPolicy::Rename,
            clear_clipboard: false,
            name: String::new(),
        }
    }

    fn status(q: &Queue, id: u64) -> Option<JobStatus> {
        q.snapshot().jobs.iter().find(|j| j.id == id).map(|j| j.status)
    }

    fn wait_for(q: &Queue, id: u64, want: JobStatus) {
        for _ in 0..300 {
            if status(q, id) == Some(want) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("job {id} never reached {want:?}, is {:?}", status(q, id));
    }

    #[test]
    fn runs_jobs_in_order_one_at_a_time() {
        let q = Queue::new(Fake { steps: 5, fail_on: Some("bad") });
        let a = q.add(spec("a"));
        let b = q.add(spec("bad"));
        wait_for(&q, a, JobStatus::Running);
        assert_eq!(status(&q, b), Some(JobStatus::Queued));
        wait_for(&q, a, JobStatus::Done);
        wait_for(&q, b, JobStatus::Failed);
        let snap = q.snapshot();
        assert_eq!(snap.jobs[1].failure_count, 1);
        assert_eq!(snap.jobs[0].bytes_done, 50);
    }

    #[test]
    fn running_job_lists_its_waiting_files() {
        let q = Queue::new(Fake { steps: 200, fail_on: None });
        let a = q.add(spec("a"));
        let b = q.add(spec("b"));
        let c = q.add(spec("c"));
        wait_for(&q, a, JobStatus::Running);
        thread::sleep(Duration::from_millis(50));
        // Paused, the job holds still, so the snapshot is stable.
        assert!(q.pause(a));
        wait_for(&q, b, JobStatus::Running);
        thread::sleep(Duration::from_millis(60));
        let snap = q.snapshot();
        let ja = snap.jobs.iter().find(|j| j.id == a).unwrap();
        assert!(ja.files_waiting > 0 && ja.files_waiting < 200, "{}", ja.files_waiting);
        assert_eq!(ja.pending_files.len(), PENDING_SHOWN.min(ja.files_waiting));
        // The first file listed is the one after the file being copied.
        let first: usize = ja.pending_files[0].path[1..].parse().unwrap();
        assert_eq!(first, 200 - ja.files_waiting);
        // A job that has not started has no file list yet.
        let jc = snap.jobs.iter().find(|j| j.id == c).unwrap();
        assert_eq!(jc.status, JobStatus::Queued);
        assert!(jc.pending_files.is_empty());
        assert_eq!(jc.files_waiting, 0);
        q.cancel(a);
        wait_for(&q, a, JobStatus::Cancelled);
        let snap = q.snapshot();
        assert!(snap.jobs.iter().find(|j| j.id == a).unwrap().pending_files.is_empty());
    }

    #[test]
    fn moving_a_waiting_file_reorders_the_list() {
        let q = Queue::new(Fake { steps: 200, fail_on: None });
        let a = q.add(spec("a"));
        wait_for(&q, a, JobStatus::Running);
        assert!(q.pause(a));
        thread::sleep(Duration::from_millis(60));
        let before: Vec<usize> = q.snapshot().jobs[0].pending_files.iter().map(|f| f.index).collect();
        assert!(q.move_file(a, before[2], -1));
        let after: Vec<usize> = q.snapshot().jobs[0].pending_files.iter().map(|f| f.index).collect();
        assert_eq!(after[1], before[2]);
        assert_eq!(after[2], before[1]);
        assert!(!q.move_file(a, before[0], -1), "first waiting file can't go higher");
        assert!(!q.move_file(999, 0, 1));
    }

    #[test]
    fn reorder_changes_what_runs_next() {
        let q = Queue::new(Fake { steps: 5, fail_on: None });
        q.pause_all();
        let a = q.add(spec("a"));
        let b = q.add(spec("b"));
        assert!(q.move_to(b, 0));
        assert_eq!(q.snapshot().jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![b, a]);
        q.resume_all();
        wait_for(&q, b, JobStatus::Running);
        assert_eq!(status(&q, a), Some(JobStatus::Queued));
    }

    #[test]
    fn pause_frees_the_slot_and_resume_continues() {
        let q = Queue::new(Fake { steps: 20, fail_on: None });
        let a = q.add(spec("a"));
        let b = q.add(spec("b"));
        wait_for(&q, a, JobStatus::Running);
        assert!(q.pause(a));
        wait_for(&q, b, JobStatus::Running);
        thread::sleep(Duration::from_millis(60)); // let the in-flight step land
        let before = q.snapshot().jobs[0].bytes_done;
        thread::sleep(Duration::from_millis(100));
        assert_eq!(q.snapshot().jobs[0].bytes_done, before, "paused job must not progress");
        assert!(q.resume(a));
        wait_for(&q, a, JobStatus::Done);
        wait_for(&q, b, JobStatus::Done);
    }

    #[test]
    fn hold_cancel_remove_retry() {
        let q = Queue::new(Fake { steps: 10, fail_on: None });
        let a = q.add(spec("a"));
        let b = q.add(spec("b"));
        let c = q.add(spec("c"));
        assert!(q.pause(b) || status(&q, b) == Some(JobStatus::Running));
        wait_for(&q, a, JobStatus::Running);
        assert!(q.cancel(a));
        wait_for(&q, a, JobStatus::Cancelled);
        // b is held, so c runs next
        wait_for(&q, c, JobStatus::Running);
        assert_eq!(status(&q, b), Some(JobStatus::Held));
        assert!(q.remove(c));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(status(&q, c), None);
        assert!(q.retry(a));
        wait_for(&q, a, JobStatus::Done);
        assert!(q.resume(b));
        wait_for(&q, b, JobStatus::Done);
        q.clear_finished();
        assert!(q.snapshot().jobs.is_empty());
        assert!(!q.has_pending_work());
    }

    /// A queue holding one job in the given state, and the job's id. The job
    /// copies slowly, so a running one stays running for the test.
    fn job_in(want: JobStatus) -> (Queue, u64) {
        let slow = Fake { steps: 500, fail_on: None };
        match want {
            JobStatus::Running | JobStatus::Paused => {
                let q = Queue::new(slow);
                let a = q.add(spec("a"));
                wait_for(&q, a, JobStatus::Running);
                if want == JobStatus::Paused {
                    assert!(q.pause(a));
                }
                (q, a)
            }
            JobStatus::Queued | JobStatus::Held | JobStatus::Cancelled => {
                let q = Queue::new(slow);
                let a = q.add(spec("a"));
                wait_for(&q, a, JobStatus::Running);
                let b = q.add(spec("b"));
                match want {
                    JobStatus::Held => assert!(q.pause(b)),
                    JobStatus::Cancelled => assert!(q.cancel(b)),
                    _ => {}
                }
                (q, b)
            }
            JobStatus::Done | JobStatus::Failed => {
                let q = Queue::new(Fake { steps: 1, fail_on: Some("failed") });
                let a = q.add(spec(if want == JobStatus::Failed { "failed" } else { "a" }));
                wait_for(&q, a, want);
                (q, a)
            }
        }
    }

    #[test]
    fn act_does_exactly_what_the_snapshot_offers() {
        use JobAction::*;
        let statuses = [
            JobStatus::Queued,
            JobStatus::Held,
            JobStatus::Running,
            JobStatus::Paused,
            JobStatus::Done,
            JobStatus::Failed,
            JobStatus::Cancelled,
        ];
        for status in statuses {
            for action in [Pause, Hold, Resume, Retry, Cancel, Remove] {
                let (q, id) = job_in(status);
                let offered = q.snapshot().jobs.iter().find(|j| j.id == id).unwrap().actions.contains(&action);
                assert_eq!(q.act(id, action), offered, "{action:?} on a {status:?} job");
                q.shutdown();
            }
        }
        let (q, id) = job_in(JobStatus::Queued);
        assert!(!q.act(id, Open), "opening the folder is the UI's job");
        assert!(!q.act(999, Remove), "no such job");
        q.shutdown();
        let (q, id) = job_in(JobStatus::Done);
        assert!(!q.move_to(id, 0), "a finished job keeps its place");
        q.shutdown();
    }

    #[test]
    fn snapshot_counts_jobs_and_names_the_current_one() {
        let (q, a) = job_in(JobStatus::Queued); // a running job, then `a` queued
        let c = q.add(spec("c"));
        assert!(q.pause(c));
        let snap = q.snapshot();
        let running = snap.jobs[0].id;
        assert_eq!(snap.current, Some(running));
        assert_eq!(
            snap.counts,
            QueueCounts { unfinished: 3, waiting: 2, running: 1, ..Default::default() }
        );
        // Cancel `a` while it waits, before pausing frees the slot it would take.
        assert!(q.cancel(a));
        assert!(q.pause(running));
        assert_eq!(q.snapshot().current, Some(running), "a paused job is still the current one");
        let counts = q.snapshot().counts;
        assert_eq!((counts.unfinished, counts.waiting, counts.paused, counts.cancelled), (2, 1, 1, 1));
        assert_eq!(counts.finished, 1);
        q.shutdown();
    }

    #[test]
    fn snapshot_titles_follow_name_then_preset_then_sources() {
        let q = Queue::new(Fake { steps: 1, fail_on: None });
        q.pause_all();
        let two = JobSpec { sources: vec![PathBuf::from(r"C:\x\Photos"), PathBuf::from(r"C:\y.txt")], ..spec("a") };
        let a = q.add(two.clone());
        let b = q.add(JobSpec { name: "To the NAS".into(), ..two });
        assert!(q.rename(b, "Holiday"));
        let title = |id| q.snapshot().jobs.into_iter().find(|j| j.id == id).unwrap().title;
        // Either language: another test may switch it meanwhile.
        assert!(["Photos and 1 more", "Photos e altri 1"].contains(&title(a).as_str()), "{}", title(a));
        assert_eq!(title(b), "Holiday");
        assert_eq!(q.snapshot().jobs[1].default_title, "To the NAS", "what clearing the name gives back");
        assert!(q.rename(b, ""));
        assert_eq!(title(b), "To the NAS");
        q.shutdown();
    }

    #[test]
    fn rename_in_any_state_and_back_to_the_default() {
        let q = Queue::new(Fake { steps: 10, fail_on: None });
        let a = q.add(JobSpec { name: "Photos to NAS".into(), ..spec("a") });
        let job = |id| q.snapshot().jobs.into_iter().find(|j| j.id == id).unwrap();
        assert_eq!(job(a).title.as_str(), "Photos to NAS");
        wait_for(&q, a, JobStatus::Running);
        assert!(q.rename(a, "  Holiday\n photos  "));
        assert_eq!((job(a).name.as_str(), job(a).title.as_str()), ("Holiday photos", "Holiday photos"));
        wait_for(&q, a, JobStatus::Done);
        assert!(q.rename(a, "Holiday 2026"));
        assert_eq!(job(a).title.as_str(), "Holiday 2026");
        // Clearing the name puts back the preset's.
        assert!(q.rename(a, "   "));
        assert_eq!((job(a).name.as_str(), job(a).title.as_str()), ("", "Photos to NAS"));
        let b = q.add(spec("b"));
        assert_eq!(job(b).title, "src", "no name: named after its sources");
        assert!(!q.rename(999, "x"));
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), NAME_MAX);
    }

    #[test]
    fn add_top_runs_next() {
        let q = Queue::new(Fake { steps: 10, fail_on: None });
        let a = q.add(spec("a"));
        wait_for(&q, a, JobStatus::Running);
        let b = q.add(spec("b"));
        let c = q.add_top(spec("c"));
        let order: Vec<u64> = q.snapshot().jobs.iter().map(|j| j.id).collect();
        assert_eq!(order, vec![a, c, b]);
        wait_for(&q, c, JobStatus::Running);
        assert_eq!(status(&q, b), Some(JobStatus::Queued));
    }

    #[test]
    fn add_now_starts_even_with_busy_slot() {
        let q = Queue::new(Fake { steps: 20, fail_on: None });
        let a = q.add(spec("a"));
        wait_for(&q, a, JobStatus::Running);
        let b = q.add(spec("b"));
        let c = q.add_at(spec("c"), Position::Now);
        wait_for(&q, c, JobStatus::Running);
        assert_eq!(status(&q, a), Some(JobStatus::Running));
        assert_eq!(status(&q, b), Some(JobStatus::Queued));
    }

    /// Fake engine that asks about one conflict and reports the answer as a failure text.
    struct Asker;
    impl Executor for Asker {
        fn run(&self, _spec: &JobSpec, control: &JobControl, _p: &LiveProgress) -> JobOutcome {
            let q = ConflictQuestion {
                src: "a".into(),
                dest: "b".into(),
                src_size: 1,
                dest_size: 2,
                src_modified: None,
                dest_modified: None,
            };
            let first = control.resolve(&q);
            let second = control.resolve(&q);
            JobOutcome {
                failures: vec![(PathBuf::from(first.as_str()), second.as_str().to_string())],
                cancelled: control.is_cancelled(),
            }
        }
    }

    #[test]
    fn ask_waits_for_answer_and_apply_to_all_sticks() {
        let q = Queue::new(Asker);
        let a = q.add(spec("a"));
        for _ in 0..300 {
            if q.snapshot().jobs[0].question.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(q.has_question());
        assert!(q.answer(a, ConflictAnswer { choice: ConflictPolicy::Overwrite, apply_to_all: true }));
        wait_for(&q, a, JobStatus::Failed);
        let f = &q.snapshot().jobs[0].failures[0];
        assert_eq!((f.path.as_str(), f.error.as_str()), ("overwrite", "overwrite"));
        assert!(!q.has_question());
    }

    #[test]
    fn cancel_while_asking_skips() {
        let q = Queue::new(Asker);
        let a = q.add(spec("a"));
        for _ in 0..300 {
            if q.has_question() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(q.cancel(a));
        wait_for(&q, a, JobStatus::Cancelled);
    }

    #[test]
    fn conflict_editable_only_before_start() {
        let q = Queue::new(Fake { steps: 10, fail_on: None });
        q.pause_all();
        let a = q.add(spec("a"));
        assert!(q.set_conflict(a, ConflictPolicy::Skip));
        assert_eq!(q.snapshot().jobs[0].conflict, ConflictPolicy::Skip);
        q.resume_all();
        wait_for(&q, a, JobStatus::Running);
        assert!(!q.set_conflict(a, ConflictPolicy::Overwrite));
    }

    #[test]
    fn several_destinations_run_in_parallel() {
        let q = Queue::new(Fake { steps: 20, fail_on: None });
        let ids = q.add_to_each(spec("a"), &[PathBuf::from("d1"), PathBuf::from("d2")], Position::End);
        assert_eq!(ids.len(), 2);
        wait_for(&q, ids[0], JobStatus::Running);
        wait_for(&q, ids[1], JobStatus::Running);
        let snap = q.snapshot();
        assert_eq!(snap.jobs.iter().map(|j| j.dest.as_str()).collect::<Vec<_>>(), vec!["d1", "d2"]);
        wait_for(&q, ids[0], JobStatus::Done);
        wait_for(&q, ids[1], JobStatus::Done);
    }

    #[test]
    fn times_and_queue_totals() {
        let q = Queue::new(Fake { steps: 10, fail_on: None });
        let a = q.add(spec("a"));
        let b = q.add(spec("b"));
        wait_for(&q, a, JobStatus::Running);
        thread::sleep(Duration::from_millis(80));
        let snap = q.snapshot();
        assert!(snap.elapsed_secs.is_some(), "the queue is busy");
        assert!(snap.jobs[0].elapsed_secs.is_some());
        assert!(snap.jobs[1].elapsed_secs.is_none(), "b has not started");
        assert!(snap.eta_partial, "b has not been measured yet");
        assert!(snap.total_bytes >= 100);
        wait_for(&q, b, JobStatus::Done);
        let snap = q.snapshot();
        assert_eq!(snap.overall, None);
        assert!(snap.elapsed_secs.is_some(), "keeps the last busy time");
        assert!(snap.jobs.iter().all(|j| j.elapsed_secs.is_some()));
    }

    fn on_disks(src: &str, dest: &str) -> JobSpec {
        JobSpec {
            kind: JobKind::Copy,
            sources: vec![PathBuf::from(src)],
            dest: PathBuf::from(dest),
            conflict: ConflictPolicy::Rename,
            clear_clipboard: false,
            name: String::new(),
        }
    }

    #[test]
    fn different_disks_run_in_parallel_when_asked() {
        let q = Queue::new(Fake { steps: 30, fail_on: None });
        q.set_parallel_by_disk(true);
        let a = q.add(on_disks("/c/foto", "/e/backup"));
        let b = q.add(on_disks("/d/video", "/f/archivio"));
        let c = q.add(on_disks("/c/altro", "/g/x")); // shares disk c with a
        wait_for(&q, a, JobStatus::Running);
        wait_for(&q, b, JobStatus::Running);
        assert_eq!(status(&q, c), Some(JobStatus::Queued), "same disk as a running job: waits");
        wait_for(&q, a, JobStatus::Done);
        wait_for(&q, c, JobStatus::Done);
    }

    #[test]
    fn same_disks_wait_without_the_option() {
        let q = Queue::new(Fake { steps: 20, fail_on: None });
        let a = q.add(on_disks("/c/foto", "/e/backup"));
        let b = q.add(on_disks("/d/video", "/f/archivio"));
        wait_for(&q, a, JobStatus::Running);
        thread::sleep(Duration::from_millis(60));
        assert_eq!(status(&q, b), Some(JobStatus::Queued));
        wait_for(&q, b, JobStatus::Done);
    }

    #[test]
    fn disk_names() {
        assert_eq!(disk_of(std::path::Path::new("/c/foto")), "c");
        assert_eq!(disks_of(&on_disks("/c/a", "/c/b")), vec!["c".to_string()]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_disk_names() {
        use std::path::Path;
        assert_eq!(disk_of(Path::new(r"C:\Foto")), "c:");
        assert_eq!(disk_of(Path::new(r"\\?\c:\Foto")), "c:");
        assert_eq!(disk_of(Path::new(r"\\nas\foto\2026")), r"nas\foto");
        assert_eq!(disk_of(Path::new(r"\\?\UNC\nas\foto\2026")), r"nas\foto");
    }
}
