//! What Zcopier does when a copy starts and when the queue has finished its
//! work: bring the window to the front, show a notification from the
//! notification area icon, or nothing. When some files could not be
//! transferred, "nothing" is not allowed, so a failure is never silent.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use zcopier_core::model::{JobKind, JobStatus, QueueView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FinishAction {
    /// Bring the Zcopier window to the front.
    Open,
    /// Show a notification from the notification area icon.
    Notify,
    /// Do nothing.
    Nothing,
}

impl FinishAction {
    /// The action to take for a copy that ended this way. With errors
    /// "nothing" counts as "notify".
    pub fn effective(on_finish: FinishAction, on_errors: FinishAction, report: &Report) -> FinishAction {
        if report.failed_jobs > 0 {
            match on_errors {
                FinishAction::Nothing => FinishAction::Notify,
                other => other,
            }
        } else {
            on_finish
        }
    }
}

/// A copy that has just ended: the jobs that finished since the queue last
/// had nothing to do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub jobs: usize,
    /// The job's name, when the copy was a single job.
    pub name: Option<String>,
    /// Jobs with at least one file that could not be transferred.
    pub failed_jobs: usize,
    /// Files that could not be transferred.
    pub failed_files: usize,
    pub files: usize,
    pub bytes: u64,
}

/// Watches queue snapshots and tells when the queue has finished its work.
#[derive(Default)]
pub struct Tracker {
    started: bool,
    /// Finished jobs already reported (or already finished at startup).
    reported: HashSet<u64>,
}

impl Tracker {
    /// Feeds a snapshot. Returns a report the first time the queue has no
    /// running, paused or waiting job left after some job finished. Held jobs
    /// don't keep the copy open; a copy whose jobs were all cancelled gives
    /// no report.
    pub fn observe(&mut self, snap: &QueueView) -> Option<Report> {
        // Forget jobs that went away (cleared) or run again (retry).
        self.reported.retain(|id| snap.jobs.iter().any(|j| j.id == *id && j.status.is_finished()));
        if !self.started {
            self.started = true;
            self.reported.extend(snap.jobs.iter().filter(|j| j.status.is_finished()).map(|j| j.id));
            return None;
        }
        if snap.jobs.iter().any(|j| j.status.is_busy()) {
            return None;
        }
        let mut report = Report::default();
        let mut all_cancelled = true;
        for j in snap.jobs.iter().filter(|j| j.status.is_finished()) {
            if !self.reported.insert(j.id) {
                continue;
            }
            report.jobs += 1;
            report.name = (report.jobs == 1).then(|| j.title.clone());
            report.files += j.files_done;
            report.bytes += j.bytes_done;
            if j.status == JobStatus::Failed {
                report.failed_jobs += 1;
                report.failed_files += j.failure_count.max(j.failures.len()).max(1);
            }
            if j.status != JobStatus::Cancelled {
                all_cancelled = false;
            }
        }
        (report.jobs > 0 && !all_cancelled).then_some(report)
    }
}

/// A copy that has just started: the jobs the queue is about to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartReport {
    pub jobs: usize,
    /// The job's name, when the copy is a single job.
    pub name: Option<String>,
    /// Files and folders picked, summed over the jobs.
    pub items: usize,
    /// Destination folders, each once, in queue order.
    pub dests: Vec<String>,
    /// Every job is a move.
    pub all_moves: bool,
}

/// Watches queue snapshots and tells when a copy starts: a job begins
/// running while nothing was running or paused. Jobs that start together
/// (or wait behind them) count as one copy; a job added to a queue that is
/// already busy tells nothing.
#[derive(Default)]
pub struct StartTracker {
    busy: bool,
}

impl StartTracker {
    pub fn observe(&mut self, snap: &QueueView) -> Option<StartReport> {
        let busy = snap.jobs.iter().any(|j| j.status.is_active());
        let started = busy && !self.busy;
        self.busy = busy;
        if !started {
            return None;
        }
        let mut r = StartReport { all_moves: true, ..Default::default() };
        for j in snap.jobs.iter().filter(|j| j.status.is_busy()) {
            r.jobs += 1;
            r.name = (r.jobs == 1).then(|| j.title.clone());
            r.items += j.sources.len();
            if !r.dests.contains(&j.dest) {
                r.dests.push(j.dest.clone());
            }
            r.all_moves &= j.kind == JobKind::Move;
        }
        Some(r)
    }
}

/// Shows a notification from the tray icon (its window is `hwnd`). Windows
/// shows it as a regular notification, also for the portable build, which has
/// no Start menu shortcut.
#[cfg(windows)]
pub fn notify(hwnd: isize, title: &str, text: &str, warning: bool) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIIF_LARGE_ICON, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_MODIFY,
        NOTIFYICONDATAW,
    };

    fn copy(dst: &mut [u16], s: &str) {
        let n = dst.len() - 1;
        for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n)) {
            *d = c;
        }
    }

    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(hwnd as *mut _),
        uFlags: NIF_INFO,
        dwInfoFlags: (if warning { NIIF_WARNING } else { NIIF_INFO }) | NIIF_LARGE_ICON | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    copy(&mut nid.szInfoTitle, title);
    copy(&mut nid.szInfo, text);
    // The icon's id is private to the tray library; its window holds only
    // our icon, so the first id Windows accepts is ours.
    (1..=16).any(|id| {
        nid.uID = id;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use zcopier_core::model::{current_job, ConflictPolicy, FailureView, JobView, Phase, QueueCounts};

    pub(crate) fn job(id: u64, status: JobStatus) -> JobView {
        JobView {
            id,
            name: String::new(),
            default_name: String::new(),
            title: format!("job{id}"),
            default_title: format!("job{id}"),
            kind: JobKind::Copy,
            sources: vec![format!("C:\\src\\job{id}")],
            dest: format!("D:\\dest{}", id % 2),
            conflict: ConflictPolicy::Ask,
            status,
            finished: status.is_finished(),
            actions: status.actions(2),
            phase: Phase::Waiting,
            total_files: 0,
            total_bytes: 0,
            files_done: 2,
            bytes_done: 100,
            files_skipped: 0,
            current: String::new(),
            current_bytes: 0,
            current_size: 0,
            bytes_per_sec: 0.0,
            eta_secs: None,
            elapsed_secs: None,
            failures: if status == JobStatus::Failed {
                vec![FailureView { path: "x".into(), error: "e".into() }]
            } else {
                vec![]
            },
            failure_count: if status == JobStatus::Failed { 1 } else { 0 },
            question: None,
            pending_files: vec![],
            files_waiting: 0,
        }
    }

    pub(crate) fn snap(jobs: Vec<JobView>) -> QueueView {
        QueueView {
            version: 0,
            paused: false,
            max_parallel: 1,
            counts: QueueCounts::of(&jobs),
            current: current_job(&jobs),
            jobs,
            overall: None,
            total_bytes: 0,
            bytes_done: 0,
            bytes_per_sec: 0.0,
            eta_secs: None,
            eta_partial: false,
            elapsed_secs: None,
        }
    }

    #[test]
    fn reports_once_when_the_queue_empties() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(&snap(vec![])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Running), job(2, JobStatus::Queued)])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Running)])), None);
        let r = t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Done)])).unwrap();
        assert_eq!((r.jobs, r.failed_jobs, r.files, r.bytes), (2, 0, 4, 200));
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Done)])), None);
        // A new copy reports only its own jobs.
        let r = t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Done), job(3, JobStatus::Failed)])).unwrap();
        assert_eq!((r.jobs, r.failed_jobs, r.failed_files), (1, 1, 1));
    }

    #[test]
    fn ignores_jobs_finished_before_startup_and_cancelled_copies() {
        let mut t = Tracker::default();
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done)])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done)])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Cancelled)])), None);
        assert!(t.observe(&snap(vec![job(1, JobStatus::Done), job(3, JobStatus::Done), job(4, JobStatus::Held)])).is_some());
    }

    #[test]
    fn a_retried_job_is_reported_again() {
        let mut t = Tracker::default();
        t.observe(&snap(vec![]));
        assert!(t.observe(&snap(vec![job(1, JobStatus::Failed)])).is_some());
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Queued)])), None);
        let r = t.observe(&snap(vec![job(1, JobStatus::Done)])).unwrap();
        assert_eq!(r.failed_jobs, 0);
    }

    #[test]
    fn names_the_job_of_a_single_job_copy() {
        let mut t = Tracker::default();
        t.observe(&snap(vec![]));
        let mut j = job(1, JobStatus::Done);
        j.name = "Holiday photos".into();
        j.title = j.name.clone(); // as the snapshot names it
        assert_eq!(t.observe(&snap(vec![j.clone()])).unwrap().name.as_deref(), Some("Holiday photos"));
        let r = t.observe(&snap(vec![j, job(2, JobStatus::Done), job(3, JobStatus::Done)])).unwrap();
        assert_eq!((r.jobs, r.name), (2, None));
    }

    #[test]
    fn start_is_told_once_per_copy() {
        let mut t = StartTracker::default();
        assert_eq!(t.observe(&snap(vec![])), None);
        // Jobs added together: one report, with the ones waiting behind.
        let r = t.observe(&snap(vec![job(1, JobStatus::Running), job(2, JobStatus::Queued), job(3, JobStatus::Held)])).unwrap();
        assert_eq!((r.jobs, r.items, r.name.as_deref()), (2, 2, None));
        assert_eq!(r.dests, vec!["D:\\dest1".to_string(), "D:\\dest0".to_string()]);
        assert!(!r.all_moves);
        // More jobs while busy, or a pause: nothing.
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Paused), job(2, JobStatus::Queued), job(4, JobStatus::Queued)])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Running), job(4, JobStatus::Queued)])), None);
        assert_eq!(t.observe(&snap(vec![job(1, JobStatus::Done), job(2, JobStatus::Done), job(4, JobStatus::Done)])), None);
        // Held jobs do not start a copy; a new job does, named.
        assert_eq!(t.observe(&snap(vec![job(3, JobStatus::Held), job(5, JobStatus::Queued)])), None);
        let r = t.observe(&snap(vec![job(3, JobStatus::Held), job(5, JobStatus::Running)])).unwrap();
        assert_eq!((r.jobs, r.name.as_deref()), (1, Some("job5")));
    }

    #[test]
    fn errors_never_do_nothing() {
        let ok = Report { jobs: 1, ..Default::default() };
        let failed = Report { jobs: 1, failed_jobs: 1, failed_files: 3, ..Default::default() };
        use FinishAction::*;
        assert_eq!(FinishAction::effective(Nothing, Open, &ok), Nothing);
        assert_eq!(FinishAction::effective(Nothing, Open, &failed), Open);
        assert_eq!(FinishAction::effective(Open, Nothing, &failed), Notify);
        assert_eq!(FinishAction::effective(Open, Notify, &failed), Notify);
    }
}
