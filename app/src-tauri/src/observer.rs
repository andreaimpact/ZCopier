//! Watches the queue for the parts of the app outside the web page. Every
//! 250 ms the app gives it a snapshot, and it answers with what to do:
//! - push the snapshot to the window;
//! - set the taskbar progress;
//! - bring the window up for a conflict;
//! - notify when a copy starts or finishes;
//! - refresh the tray's tooltip and menu;
//! - feed the taskbar thumbnail's chart.
//!
//! It touches nothing itself, so a sequence of snapshots can be tested for the
//! effects it gives. The app's loop carries them out (see `main.rs`).

use zcopier_core::i18n::{self, tr, Lang};
use zcopier_core::model::{JobKind, JobStatus, QueueView};

use crate::chart::{self, ChartData, Sample};
use crate::finish::{self, FinishAction};

/// What the app should do after a snapshot.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Send the snapshot to the window.
    Emit,
    /// The taskbar button's progress: percent, and whether it shows as
    /// paused; `None` clears it.
    Taskbar(Option<(u64, bool)>),
    /// Bring the window to the front.
    BringToFront,
    /// A notification from the notification area icon. The app shows it only
    /// when the window is not already in the foreground.
    Notify { title: String, text: String, warning: bool },
    /// The tray menu's texts (after a language change or a pause).
    TrayMenu { open: String, pause: String, quit: String },
    /// The tray icon's tooltip.
    Tooltip(String),
    /// The taskbar thumbnail's chart; `None` clears it.
    Chart(Option<ChartData>),
}

/// The settings the observer follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    pub on_start: FinishAction,
    pub on_finish: FinishAction,
    pub on_finish_errors: FinishAction,
}

/// Remembers what the last snapshots showed, so each effect comes once per change.
#[derive(Default)]
pub struct Observer {
    last_version: Option<u64>,
    last_overall: Option<Option<f64>>,
    last_tip: Option<String>,
    last_paused: Option<bool>,
    last_lang: Option<Lang>,
    asked: bool,
    samples: Vec<Sample>,
    tick: u64,
    finished: finish::Tracker,
    starts: finish::StartTracker,
}

/// The thumbnail chart is redrawn every this many snapshots (once a second).
const CHART_EVERY: u64 = 4;
/// Samples kept for the chart.
const CHART_SAMPLES: usize = 240;

impl Observer {
    pub fn observe(&mut self, snap: &QueueView, choices: Choices) -> Vec<Effect> {
        let mut out = Vec::new();
        self.tick += 1;

        // The window: on every change, and continuously while copying.
        let active = snap.overall.is_some();
        if self.last_version != Some(snap.version) || active {
            self.last_version = Some(snap.version);
            out.push(Effect::Emit);
        }
        if self.last_overall != Some(snap.overall) {
            self.last_overall = Some(snap.overall);
            out.push(Effect::Taskbar(snap.overall.map(|p| ((p * 100.0).round() as u64, snap.paused))));
        }

        // A conflict needs an answer: come out of the tray, once per question.
        let asking = snap.jobs.iter().any(|j| j.question.is_some());
        if asking && !self.asked {
            out.push(Effect::BringToFront);
        }
        self.asked = asking;

        if let Some(report) = self.starts.observe(snap) {
            out.extend(act(choices.on_start, || start_message(&report), false));
        }
        if let Some(report) = self.finished.observe(snap) {
            let action = FinishAction::effective(choices.on_finish, choices.on_finish_errors, &report);
            out.extend(act(action, || finish_message(&report), report.failed_jobs > 0));
        }

        // The tray.
        let lang = i18n::get();
        if self.last_paused != Some(snap.paused) || self.last_lang != Some(lang) {
            self.last_paused = Some(snap.paused);
            self.last_lang = Some(lang);
            out.push(Effect::TrayMenu {
                open: tr("Open Zcopier", "Apri Zcopier").into(),
                pause: if snap.paused { tr("Resume queue", "Riprendi coda") } else { tr("Pause queue", "Pausa coda") }.into(),
                quit: tr("Exit", "Esci").into(),
            });
        }
        let summary = Summary::of(snap);
        let tip = match &summary {
            Some(s) => format!("Zcopier\n{}\n{}", s.title, s.subtitle),
            None => "Zcopier".to_string(),
        };
        if self.last_tip.as_ref() != Some(&tip) {
            out.push(Effect::Tooltip(tip.clone()));
            self.last_tip = Some(tip);
        }

        // The taskbar thumbnail's chart.
        match summary {
            Some(s) => {
                if !snap.paused {
                    chart::push_sample(&mut self.samples, (s.progress, s.speed), CHART_SAMPLES);
                }
                if self.tick.is_multiple_of(CHART_EVERY) {
                    out.push(Effect::Chart(Some(ChartData {
                        title: s.title,
                        subtitle: s.subtitle,
                        progress: s.progress,
                        paused: snap.paused,
                        samples: self.samples.clone(),
                    })));
                }
            }
            None if !self.samples.is_empty() => {
                self.samples.clear();
                out.push(Effect::Chart(None));
            }
            None => {}
        }
        out
    }
}

/// The effect of a start or finish action.
fn act(action: FinishAction, message: impl FnOnce() -> (String, String), warning: bool) -> Option<Effect> {
    match action {
        FinishAction::Open => Some(Effect::BringToFront),
        FinishAction::Notify => {
            let (title, text) = message();
            Some(Effect::Notify { title, text, warning })
        }
        FinishAction::Nothing => None,
    }
}

/// What the tray tooltip and the taskbar thumbnail say about active work.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub title: String,
    pub subtitle: String,
    pub progress: f64,
    pub speed: f64,
}

pub fn human_bytes(n: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let s = if v < 10.0 && i > 0 { format!("{v:.1}") } else { format!("{v:.0}") };
    let s = if i18n::get() == i18n::Lang::It { s.replace('.', ",") } else { s };
    format!("{s} {}", units[i])
}

fn human_time(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min", secs.div_ceil(60)),
        _ => format!("{} h {:02} min", secs / 3600, (secs % 3600) / 60),
    }
}

impl Summary {
    pub fn of(snap: &QueueView) -> Option<Summary> {
        let progress = snap.overall?;
        let active: Vec<_> = snap.jobs.iter().filter(|j| j.status.is_active()).collect();
        let first = active.first()?;
        let verb = match first.kind {
            JobKind::Copy => tr("Copying", "Copia di"),
            JobKind::Move => tr("Moving", "Spostamento di"),
        };
        let mut title = format!("{verb} {}", first.title);
        if active.len() > 1 {
            title.push_str(&format!(" (+{} job)", active.len() - 1));
        }
        let waiting = snap.counts.waiting;
        let speed: f64 = active.iter().map(|j| j.bytes_per_sec).sum();
        let pct = (progress * 100.0).floor() as u64;
        let mut subtitle = if snap.paused || active.iter().all(|j| j.status == JobStatus::Paused) {
            format!("{} · {pct}%", tr("Paused", "In pausa"))
        } else {
            let mut s = format!("{pct}% · {}/s", human_bytes(speed));
            if let Some(eta) = first.eta_secs {
                s.push_str(&format!(" · {} {}", human_time(eta), tr("left", "rimanenti")));
            }
            s
        };
        if waiting > 0 {
            subtitle.push_str(&format!(" · {waiting} {}", tr("queued", "in coda")));
        }
        Some(Summary { title, subtitle, progress, speed })
    }
}

/// Title and text of the notification shown when a copy starts.
pub fn start_message(r: &finish::StartReport) -> (String, String) {
    let title = if r.all_moves { tr("Move started", "Spostamento avviato") } else { tr("Copy started", "Copia avviata") };
    let items = if r.items == 1 { tr("1 item", "1 elemento").to_string() } else { format!("{} {}", r.items, tr("items", "elementi")) };
    let dest = match r.dests.as_slice() {
        [one] => one.clone(),
        many => format!("{} {}", many.len(), tr("destinations", "destinazioni")),
    };
    let text = match &r.name {
        Some(name) => format!("{name}\n{items} → {dest}"),
        None => format!("{} job · {items} → {dest}", r.jobs),
    };
    (title.to_string(), text)
}

/// Title and text of the notification shown when a copy finishes.
pub fn finish_message(r: &finish::Report) -> (String, String) {
    let mut done = format!(
        "{} job · {} {} · {}",
        r.jobs,
        r.files,
        tr("files transferred", "file trasferiti"),
        human_bytes(r.bytes as f64)
    );
    if let Some(name) = &r.name {
        done = format!("{name}\n{done}");
    }
    if r.failed_jobs > 0 {
        let failed = format!("{} {}", r.failed_files, tr("files could not be transferred", "file non trasferiti"));
        (tr("Copy finished with errors", "Copia terminata con errori").to_string(), format!("{failed}\n{done}"))
    } else {
        (tr("Copy finished", "Copia terminata").to_string(), done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finish::tests::{job, snap};
    use zcopier_core::model::ConflictQuestion;

    const NOTIFY: Choices = Choices { on_start: FinishAction::Notify, on_finish: FinishAction::Notify, on_finish_errors: FinishAction::Open };

    fn notifications(effects: &[Effect]) -> usize {
        effects.iter().filter(|e| matches!(e, Effect::Notify { .. })).count()
    }

    fn running(id: u64) -> zcopier_core::model::JobView {
        zcopier_core::model::JobView { bytes_per_sec: 100.0, ..job(id, JobStatus::Running) }
    }

    fn busy(mut s: QueueView) -> QueueView {
        s.overall = Some(0.5);
        s
    }

    #[test]
    fn a_conflict_brings_the_window_up_once() {
        let mut o = Observer::default();
        let mut asking = running(1);
        asking.question = Some(ConflictQuestion { src: "a".into(), dest: "b".into(), src_size: 1, dest_size: 1, src_modified: None, dest_modified: None });
        let front = |e: &Vec<Effect>| e.iter().filter(|e| **e == Effect::BringToFront).count();
        o.observe(&busy(snap(vec![running(1)])), NOTIFY);
        assert_eq!(front(&o.observe(&busy(snap(vec![asking.clone()])), NOTIFY)), 1);
        assert_eq!(front(&o.observe(&busy(snap(vec![asking.clone()])), NOTIFY)), 0, "still the same question");
        o.observe(&busy(snap(vec![running(1)])), NOTIFY);
        assert_eq!(front(&o.observe(&busy(snap(vec![asking])), NOTIFY)), 1, "a new question");
    }

    #[test]
    fn start_and_finish_follow_the_settings() {
        let copy = [snap(vec![]), busy(snap(vec![running(1)])), snap(vec![job(1, JobStatus::Done)])];
        let run = |choices: Choices| -> Vec<Vec<Effect>> {
            let mut o = Observer::default();
            copy.iter().map(|s| o.observe(s, choices)).collect()
        };
        let all = run(NOTIFY);
        assert_eq!((notifications(&all[1]), notifications(&all[2])), (1, 1));

        let quiet = Choices { on_start: FinishAction::Nothing, on_finish: FinishAction::Nothing, ..NOTIFY };
        let all = run(quiet);
        assert_eq!(all.iter().map(|e| notifications(e)).sum::<usize>(), 0);
        assert!(!all.iter().flatten().any(|e| *e == Effect::BringToFront));

        let open = Choices { on_start: FinishAction::Open, ..quiet };
        assert!(run(open)[1].contains(&Effect::BringToFront));
    }

    #[test]
    fn errors_are_never_silent() {
        let quiet = Choices { on_start: FinishAction::Nothing, on_finish: FinishAction::Nothing, on_finish_errors: FinishAction::Nothing };
        let mut o = Observer::default();
        o.observe(&snap(vec![]), quiet);
        o.observe(&busy(snap(vec![running(1)])), quiet);
        let end = o.observe(&snap(vec![job(1, JobStatus::Failed)]), quiet);
        assert!(end.iter().any(|e| matches!(e, Effect::Notify { warning: true, .. })), "{end:?}");
    }

    #[test]
    fn the_window_hears_of_changes_and_of_progress() {
        let mut o = Observer::default();
        let idle = snap(vec![]);
        assert!(o.observe(&idle, NOTIFY).contains(&Effect::Emit));
        assert!(!o.observe(&idle, NOTIFY).contains(&Effect::Emit), "nothing changed");
        let copying = busy(snap(vec![running(1)]));
        let first = o.observe(&copying, NOTIFY);
        assert!(first.contains(&Effect::Emit) && first.contains(&Effect::Taskbar(Some((50, false)))));
        let again = o.observe(&copying, NOTIFY);
        assert!(again.contains(&Effect::Emit), "progress moves on while copying");
        assert!(!again.iter().any(|e| matches!(e, Effect::Taskbar(_))), "same progress, same taskbar");
        assert!(o.observe(&idle, NOTIFY).contains(&Effect::Taskbar(None)));
    }

    #[test]
    fn tray_and_chart_follow_the_copy() {
        let mut o = Observer::default();
        let first = o.observe(&snap(vec![]), NOTIFY);
        assert!(first.iter().any(|e| matches!(e, Effect::TrayMenu { .. })));
        assert!(first.contains(&Effect::Tooltip("Zcopier".into())));
        let copying = busy(snap(vec![running(1)]));
        let ticks: Vec<_> = (0..CHART_EVERY).map(|_| o.observe(&copying, NOTIFY)).collect();
        assert!(ticks.iter().flatten().any(|e| matches!(e, Effect::Tooltip(t) if t.starts_with("Zcopier\n"))));
        assert_eq!(ticks.iter().flatten().filter(|e| matches!(e, Effect::Chart(Some(_)))).count(), 1, "once a second");
        assert!(!ticks[1].iter().any(|e| matches!(e, Effect::Tooltip(_) | Effect::TrayMenu { .. })), "no change, no update");
        let mut paused = copying.clone();
        paused.paused = true;
        assert!(o.observe(&paused, NOTIFY).iter().any(|e| matches!(e, Effect::TrayMenu { .. })));
        assert!(o.observe(&snap(vec![]), NOTIFY).contains(&Effect::Chart(None)));
    }
}
