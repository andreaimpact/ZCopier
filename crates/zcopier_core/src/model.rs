//! Platform-neutral data types shared by the queue, the app and the job files.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Copy or move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Copy,
    Move,
}

impl JobKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobKind::Copy => "copy",
            JobKind::Move => "move",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "copy" | "copia" => Some(JobKind::Copy),
            "move" | "sposta" => Some(JobKind::Move),
            _ => None,
        }
    }
}

/// Where a new job goes in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    /// After every other job.
    #[default]
    End,
    /// Ahead of the waiting jobs: starts when a slot frees up.
    Top,
    /// Starts right away, even if other jobs are running.
    Now,
}

impl Position {
    pub fn as_str(&self) -> &'static str {
        match self {
            Position::End => "end",
            Position::Top => "top",
            Position::Now => "now",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "end" => Some(Position::End),
            "top" => Some(Position::Top),
            "now" => Some(Position::Now),
            _ => None,
        }
    }
}

/// What to do when a destination file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictPolicy {
    /// Ask the user, file by file (with "apply to all").
    #[default]
    Ask,
    /// Keep both: the new file gets a " (2)" style suffix.
    Rename,
    /// Leave the existing file alone.
    Skip,
    /// Always replace the existing file.
    Overwrite,
    /// Replace only when the source is newer than the existing file.
    OverwriteIfNewer,
}

impl ConflictPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            ConflictPolicy::Ask => "ask",
            ConflictPolicy::Rename => "rename",
            ConflictPolicy::Skip => "skip",
            ConflictPolicy::Overwrite => "overwrite",
            ConflictPolicy::OverwriteIfNewer => "overwrite-if-newer",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(ConflictPolicy::Ask),
            "rename" => Some(ConflictPolicy::Rename),
            "skip" => Some(ConflictPolicy::Skip),
            "overwrite" => Some(ConflictPolicy::Overwrite),
            "overwrite-if-newer" | "newer" => Some(ConflictPolicy::OverwriteIfNewer),
            _ => None,
        }
    }
}

/// Everything needed to run one transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSpec {
    pub kind: JobKind,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    #[serde(default)]
    pub conflict: ConflictPolicy,
    /// Empty the clipboard when a move finishes cleanly (used for "paste" after Ctrl+X).
    #[serde(default)]
    pub clear_clipboard: bool,
    /// The job's name before the user renames it (a preset's name); empty
    /// means the name comes from the sources.
    #[serde(default)]
    pub name: String,
}

/// At most this many characters in a job's name.
pub const NAME_MAX: usize = 120;

/// A job name as it is kept: one line, no control characters, spaces
/// trimmed, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> String {
    let one_line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one_line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect()
}

/// Lifecycle of a job inside the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobStatus {
    /// Waiting for its turn.
    Queued,
    /// Waiting, but held back by the user: the scheduler skips it.
    Held,
    Running,
    /// Started, then paused by the user.
    Paused,
    Done,
    /// Finished with at least one file that could not be transferred.
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, JobStatus::Running | JobStatus::Paused)
    }

    pub fn is_finished(&self) -> bool {
        matches!(self, JobStatus::Done | JobStatus::Failed | JobStatus::Cancelled)
    }
}

/// Phase of a running job, reported by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Waiting = 0,
    Scanning = 1,
    Copying = 2,
    Cleaning = 3,
    Finished = 4,
}

impl Phase {
    fn from_u8(v: u8) -> Phase {
        match v {
            1 => Phase::Scanning,
            2 => Phase::Copying,
            3 => Phase::Cleaning,
            4 => Phase::Finished,
            _ => Phase::Waiting,
        }
    }
}

/// A file that already exists at the destination, as shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictQuestion {
    pub src: String,
    pub dest: String,
    pub src_size: u64,
    pub dest_size: u64,
    /// Last modification, seconds since 1970.
    pub src_modified: Option<i64>,
    pub dest_modified: Option<i64>,
}

/// The user's answer to a [`ConflictQuestion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictAnswer {
    /// Any policy except `Ask`.
    pub choice: ConflictPolicy,
    /// Use the same choice for the rest of this job.
    pub apply_to_all: bool,
}

/// Asks the user about one conflict; `None` means no answer (cancelled).
pub type ConflictResolver = Arc<dyn Fn(&ConflictQuestion) -> Option<ConflictAnswer> + Send + Sync>;

/// Pause / cancel switches the user flips while a job runs, plus the way to
/// ask about conflicts.
#[derive(Default)]
pub struct JobControl {
    cancel: Arc<AtomicBool>,
    pause: AtomicBool,
    resolver: Mutex<Option<ConflictResolver>>,
    /// Answer given with "apply to all".
    sticky: Mutex<Option<ConflictPolicy>>,
    /// One question at a time per job, even with many worker threads.
    asking: Mutex<()>,
}

impl std::fmt::Debug for JobControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobControl")
            .field("cancelled", &self.is_cancelled())
            .field("paused", &self.is_paused())
            .finish()
    }
}

impl JobControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_resolver(&self, resolver: Option<ConflictResolver>) {
        if let Ok(mut r) = self.resolver.lock() {
            *r = resolver;
        }
    }

    /// Decides a conflict under the `Ask` rule. Never returns `Ask`:
    /// without a resolver, or if the job is cancelled while asking, it skips.
    pub fn resolve(&self, question: &ConflictQuestion) -> ConflictPolicy {
        let _turn = self.asking.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = *self.sticky.lock().unwrap_or_else(|e| e.into_inner()) {
            return p;
        }
        let resolver = self.resolver.lock().ok().and_then(|r| r.clone());
        let answer = resolver.and_then(|r| r(question));
        match answer {
            Some(a) if a.choice != ConflictPolicy::Ask && !self.is_cancelled() => {
                if a.apply_to_all {
                    *self.sticky.lock().unwrap_or_else(|e| e.into_inner()) = Some(a.choice);
                }
                a.choice
            }
            _ => ConflictPolicy::Skip,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// The raw cancel flag, for code that takes an `Arc<AtomicBool>`.
    pub fn cancel_flag(&self) -> &Arc<AtomicBool> {
        &self.cancel
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.pause.store(paused, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.pause.load(Ordering::Relaxed)
    }

    /// Blocks while the job is paused. Returns `false` if the job was cancelled.
    pub fn wait_if_paused(&self) -> bool {
        while self.is_paused() && !self.is_cancelled() {
            thread::sleep(Duration::from_millis(100));
        }
        !self.is_cancelled()
    }
}

/// Live counters the engine updates and the UI reads.
#[derive(Debug, Default)]
pub struct LiveProgress {
    phase: AtomicU8,
    pub total_files: AtomicUsize,
    pub total_bytes: AtomicU64,
    pub files_done: AtomicUsize,
    pub bytes_done: AtomicU64,
    pub files_skipped: AtomicUsize,
    current: Mutex<String>,
    /// Bytes written of the file shown in `current`, and its size.
    pub current_bytes: AtomicU64,
    pub current_size: AtomicU64,
    /// The files of the job in the order the engine takes them, once scanned.
    plan: Mutex<Option<Arc<FilePlan>>>,
}

/// A file a running job has not started yet, as shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingFileView {
    /// The file's number in the job, to move it with [`FilePlan::move_file`].
    pub index: usize,
    pub path: String,
    pub size: u64,
}

/// The files a job will transfer and the order it takes them in. The engine
/// asks for the next file with [`FilePlan::take`]; the user can move a waiting
/// file up or down, which changes what is copied next.
#[derive(Debug, Default)]
pub struct FilePlan {
    files: Vec<(PathBuf, u64)>,
    started: Vec<AtomicBool>,
    /// File numbers in the order they are taken.
    order: Mutex<Vec<usize>>,
    /// No file before this place in `order` is still waiting.
    first: AtomicUsize,
    waiting: AtomicUsize,
}

impl FilePlan {
    pub fn new(files: Vec<(PathBuf, u64)>) -> Self {
        let n = files.len();
        FilePlan {
            started: (0..n).map(|_| AtomicBool::new(false)).collect(),
            files,
            order: Mutex::new((0..n).collect()),
            first: AtomicUsize::new(0),
            waiting: AtomicUsize::new(n),
        }
    }

    fn order(&self) -> std::sync::MutexGuard<'_, Vec<usize>> {
        self.order.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the first waiting file, in queue order, that `fits` accepts, and
    /// marks it started. `None` when no waiting file fits.
    pub fn take(&self, mut fits: impl FnMut(usize) -> bool) -> Option<usize> {
        let order = self.order();
        let from = self.first.load(Ordering::Relaxed).min(order.len());
        let pos = (from..order.len()).find(|&p| !self.started[order[p]].load(Ordering::Relaxed) && fits(order[p]))?;
        let i = order[pos];
        self.started[i].store(true, Ordering::Relaxed);
        self.waiting.fetch_sub(1, Ordering::Relaxed);
        let mut f = from;
        while f < order.len() && self.started[order[f]].load(Ordering::Relaxed) {
            f += 1;
        }
        self.first.store(f, Ordering::Relaxed);
        Some(i)
    }

    /// Marks file `i` started without taking it from the order (it is already
    /// being handled elsewhere).
    pub fn start(&self, i: usize) {
        let _ = self.take(|j| j == i);
    }

    /// Moves waiting file `i` one place up (`delta` < 0) or down among the
    /// waiting files. False if it isn't waiting or is already at that end.
    pub fn move_file(&self, i: usize, delta: isize) -> bool {
        let mut order = self.order();
        if delta == 0 || self.started.get(i).map_or(true, |s| s.load(Ordering::Relaxed)) {
            return false;
        }
        let Some(pos) = order.iter().position(|&j| j == i) else { return false };
        let waiting = |p: &usize| !self.started[order[*p]].load(Ordering::Relaxed);
        let other = if delta < 0 {
            (0..pos).rev().find(waiting)
        } else {
            (pos + 1..order.len()).find(waiting)
        };
        match other {
            Some(o) => {
                order.swap(pos, o);
                true
            }
            None => false,
        }
    }

    /// How many files have not started yet.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Relaxed)
    }

    /// The next `limit` files that have not started, in queue order.
    pub fn next(&self, limit: usize) -> Vec<PendingFileView> {
        let order = self.order();
        let from = self.first.load(Ordering::Relaxed).min(order.len());
        order[from..]
            .iter()
            .filter(|&&i| !self.started[i].load(Ordering::Relaxed))
            .take(limit)
            .map(|&i| PendingFileView { index: i, path: display_path(&self.files[i].0), size: self.files[i].1 })
            .collect()
    }
}

impl LiveProgress {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::SeqCst);
    }

    pub fn phase(&self) -> Phase {
        Phase::from_u8(self.phase.load(Ordering::Relaxed))
    }

    pub fn set_current(&self, name: impl Into<String>) {
        if let Ok(mut c) = self.current.lock() {
            *c = name.into();
        }
    }

    /// Starts showing a new file: name, size, nothing written yet.
    pub fn set_current_file(&self, name: impl Into<String>, size: u64) {
        self.current_size.store(size, Ordering::Relaxed);
        self.current_bytes.store(0, Ordering::Relaxed);
        self.set_current(name);
    }

    pub fn current(&self) -> String {
        self.current.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Sets the list of files the job is about to transfer (after the scan).
    pub fn set_plan(&self, plan: Option<FilePlan>) {
        if let Ok(mut p) = self.plan.lock() {
            *p = plan.map(Arc::new);
        }
    }

    /// The engine took file `i` of the plan.
    pub fn start_file(&self, i: usize) {
        if let Some(p) = self.plan() {
            p.start(i);
        }
    }

    pub fn plan(&self) -> Option<Arc<FilePlan>> {
        self.plan.lock().ok().and_then(|p| p.clone())
    }

    pub fn reset(&self) {
        self.set_phase(Phase::Waiting);
        self.total_files.store(0, Ordering::SeqCst);
        self.total_bytes.store(0, Ordering::SeqCst);
        self.files_done.store(0, Ordering::SeqCst);
        self.bytes_done.store(0, Ordering::SeqCst);
        self.files_skipped.store(0, Ordering::SeqCst);
        self.set_current_file("", 0);
        self.set_plan(None);
    }
}

/// Result of running a job.
#[derive(Debug, Clone, Default)]
pub struct JobOutcome {
    pub failures: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

/// A failure as shown to the user.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FailureView {
    pub path: String,
    pub error: String,
}

/// Snapshot of one job, sent to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: u64,
    /// The name the user gave the job in the queue; empty when not renamed.
    pub name: String,
    /// The name it has otherwise (a preset's name); empty means it comes from the sources.
    pub default_name: String,
    pub kind: JobKind,
    pub sources: Vec<String>,
    pub dest: String,
    pub conflict: ConflictPolicy,
    pub status: JobStatus,
    pub phase: Phase,
    pub total_files: usize,
    pub total_bytes: u64,
    pub files_done: usize,
    pub bytes_done: u64,
    pub files_skipped: usize,
    pub current: String,
    /// Progress of the file in `current`.
    pub current_bytes: u64,
    pub current_size: u64,
    pub bytes_per_sec: f64,
    pub eta_secs: Option<u64>,
    /// Time since the job started (frozen once it ends).
    pub elapsed_secs: Option<u64>,
    pub failures: Vec<FailureView>,
    pub failure_count: usize,
    /// A file conflict waiting for the user's answer.
    pub question: Option<ConflictQuestion>,
    /// The next files the job has not started yet (at most a few dozen).
    pub pending_files: Vec<PendingFileView>,
    /// How many files the job has not started yet (all of them, not just `pending_files`).
    pub files_waiting: usize,
}

impl JobView {
    /// The name shown for the job: the one the user gave it, else the
    /// preset's, else `None` (the caller names it after its sources).
    pub fn label(&self) -> Option<&str> {
        [self.name.as_str(), self.default_name.as_str()].into_iter().find(|n| !n.is_empty())
    }

    /// The name shown for the job, as the queue shows it: its own name, or
    /// "first source and N more".
    pub fn title(&self) -> String {
        if let Some(name) = self.label() {
            return name.to_string();
        }
        let first = self
            .sources
            .first()
            .map(|p| p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p).to_string())
            .unwrap_or_default();
        match self.sources.len().saturating_sub(1) {
            0 => first,
            more => format!("{first} {} {more}", crate::i18n::tr("and", "e altri")),
        }
    }
}

/// Snapshot of the whole queue, sent to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub version: u64,
    pub paused: bool,
    pub max_parallel: usize,
    pub jobs: Vec<JobView>,
    /// Overall progress of running, paused and queued jobs, 0.0 to 1.0, if there are any.
    pub overall: Option<f64>,
    /// Bytes of the unfinished jobs, summed.
    pub total_bytes: u64,
    pub bytes_done: u64,
    /// Speed of all running jobs together.
    pub bytes_per_sec: f64,
    /// Time left for every unfinished job.
    pub eta_secs: Option<u64>,
    /// True while some job has not been measured yet, so the real time left is longer.
    pub eta_partial: bool,
    /// Time since the queue got busy (or how long the last busy stretch took).
    pub elapsed_secs: Option<u64>,
}

/// Turns a long-path (`\\?\C:\x`, `\\?\UNC\srv\x`) back into the form users know.
pub fn display_path(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_strips_long_prefix() {
        assert_eq!(display_path(std::path::Path::new(r"\\?\C:\a\b")), r"C:\a\b");
        assert_eq!(display_path(std::path::Path::new(r"\\?\UNC\srv\share\x")), r"\\srv\share\x");
        assert_eq!(display_path(std::path::Path::new(r"D:\x")), r"D:\x");
    }

    #[test]
    fn file_plan_lists_the_files_not_started() {
        let plan = FilePlan::new((0..5).map(|i| (PathBuf::from(format!("f{i}")), i as u64)).collect());
        assert_eq!(plan.waiting(), 5);
        plan.start(0);
        plan.start(2);
        plan.start(2); // twice: counted once
        plan.start(99); // out of range: ignored
        assert_eq!(plan.waiting(), 3);
        let next: Vec<String> = plan.next(10).into_iter().map(|f| f.path).collect();
        assert_eq!(next, ["f1", "f3", "f4"]);
        assert_eq!(plan.next(1)[0].size, 1);
        assert_eq!(plan.next(1)[0].index, 1);
        assert_eq!(plan.take(|_| true), Some(1));
        assert_eq!(plan.take(|i| i == 4), Some(4));
        assert_eq!(plan.take(|i| i == 4), None);
        assert_eq!(plan.take(|_| true), Some(3));
        assert_eq!(plan.waiting(), 0);
        assert!(plan.next(10).is_empty());
        assert_eq!(plan.take(|_| true), None);

        let live = LiveProgress::new();
        live.set_plan(Some(FilePlan::new(vec![(PathBuf::from("a"), 1)])));
        live.start_file(0);
        assert_eq!(live.plan().unwrap().waiting(), 0);
        live.reset();
        assert!(live.plan().is_none());
    }

    #[test]
    fn moving_a_file_changes_what_is_taken_next() {
        let plan = FilePlan::new((0..5).map(|i| (PathBuf::from(format!("f{i}")), 0)).collect());
        assert_eq!(plan.take(|_| true), Some(0));
        assert!(!plan.move_file(0, 1), "a started file stays put");
        assert!(!plan.move_file(1, -1), "already first of the waiting ones");
        assert!(plan.move_file(3, -1));
        assert!(plan.move_file(3, -1));
        assert!(!plan.move_file(3, -1));
        assert!(plan.move_file(1, 1));
        let next: Vec<usize> = plan.next(10).into_iter().map(|f| f.index).collect();
        assert_eq!(next, [3, 2, 1, 4]);
        assert!(!plan.move_file(4, 1));
        assert_eq!(plan.take(|_| true), Some(3));
        assert_eq!(plan.take(|i| i != 2), Some(1));
        assert_eq!(plan.take(|_| true), Some(2));
    }

    #[test]
    fn parse_roundtrip() {
        for p in [
            ConflictPolicy::Ask,
            ConflictPolicy::Rename,
            ConflictPolicy::Skip,
            ConflictPolicy::Overwrite,
            ConflictPolicy::OverwriteIfNewer,
        ] {
            assert_eq!(ConflictPolicy::parse(p.as_str()), Some(p));
        }
        assert_eq!(JobKind::parse("MOVE"), Some(JobKind::Move));
        assert_eq!(JobKind::parse("x"), None);
    }
}
