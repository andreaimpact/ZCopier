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

    pub fn reset(&self) {
        self.set_phase(Phase::Waiting);
        self.total_files.store(0, Ordering::SeqCst);
        self.total_bytes.store(0, Ordering::SeqCst);
        self.files_done.store(0, Ordering::SeqCst);
        self.bytes_done.store(0, Ordering::SeqCst);
        self.files_skipped.store(0, Ordering::SeqCst);
        self.set_current_file("", 0);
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
