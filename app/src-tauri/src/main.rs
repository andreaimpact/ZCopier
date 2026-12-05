// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chart;
mod finish;
mod shell;
#[cfg(windows)]
mod thumb;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use zcopier_core::i18n::{self, tr};
use zcopier_core::jobfile::{parse_args, JobRequest};
use zcopier_core::presets::Preset;
use zcopier_core::model::{ConflictAnswer, ConflictPolicy, JobKind, JobSpec, JobStatus, Position, QueueView};
use zcopier_core::queue::{Executor, Queue};

use finish::FinishAction;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    default_conflict: ConflictPolicy,
    max_parallel: usize,
    /// Closing the window hides it in the notification area instead of quitting.
    close_to_tray: bool,
    /// Jobs on disks no running job uses start right away, in parallel.
    parallel_by_disk: bool,
    /// The small window: whole-queue bar, current job, collapsible queue.
    compact: bool,
    /// Always open in the compact view, whatever view was used last.
    start_compact: bool,
    /// Look for a new Zcopier release when the app starts.
    check_updates: bool,
    /// Interface language: "auto" (Windows display language), "en" or "it".
    language: String,
    /// Colors: "auto" (follows Windows), "light" or "dark".
    theme: String,
    /// Draw the transfer speed as a graph behind the progress bars.
    speed_graph: bool,
    /// How the whole-queue bar looks: "graph" (speed graph, when `speed_graph`
    /// is on) or "bar" (a plain, thick bar).
    queue_bar: String,
    /// What to do when a copy starts (a job runs while the queue was idle).
    on_start: FinishAction,
    /// What to do when the queue has finished its work.
    on_finish: FinishAction,
    /// The same when some files could not be transferred ("nothing" counts as "notify").
    on_finish_errors: FinishAction,
    /// Saved jobs shown in the File Explorer menu (Settings → Presets).
    presets: Vec<Preset>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_conflict: ConflictPolicy::Ask, max_parallel: 1, close_to_tray: true, parallel_by_disk: false, compact: false, start_compact: false, check_updates: true, language: "auto".into(), theme: "auto".into(), speed_graph: true, queue_bar: "graph".into(), on_start: FinishAction::Notify, on_finish: FinishAction::Notify, on_finish_errors: FinishAction::Open, presets: Vec::new() }
    }
}

const TRAY_ID: &str = "zcopier-tray";

struct AppState {
    queue: Queue,
    settings: Mutex<Settings>,
    settings_path: Option<PathBuf>,
    /// Window size before switching to the compact view, to restore it.
    normal_size: Mutex<Option<tauri::LogicalSize<f64>>>,
    /// "Manage presets..." from File Explorer: open Settings at the presets
    /// as soon as the page asks (it may still be loading).
    open_presets: AtomicBool,
}

impl AppState {
    fn settings(&self) -> Settings {
        self.settings.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[cfg(windows)]
fn make_executor() -> impl Executor {
    zcopier_core::engine::WindowsEngine
}

/// Non-Windows builds exist only so the UI can be developed anywhere.
#[cfg(not(windows))]
fn make_executor() -> impl Executor {
    struct Unsupported;
    impl Executor for Unsupported {
        fn run(
            &self,
            spec: &JobSpec,
            _c: &zcopier_core::model::JobControl,
            _p: &zcopier_core::model::LiveProgress,
        ) -> zcopier_core::model::JobOutcome {
            zcopier_core::model::JobOutcome {
                failures: vec![(spec.dest.clone(), "the copy engine works only on Windows".into())],
                cancelled: false,
            }
        }
    }
    Unsupported
}

// ---------------------------------------------------------------- incoming jobs

fn bring_to_front(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn window_visible(app: &tauri::AppHandle) -> bool {
    app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// Quits, asking first if something is still running or waiting.
fn request_quit(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state.queue.has_pending_work() {
        bring_to_front(app);
        let _ = app.emit("confirm-close", ());
    } else {
        state.queue.shutdown();
        app.exit(0);
    }
}

fn add_spec(state: &AppState, spec: JobSpec, position: Position) {
    state.queue.add_at(spec, position);
}

fn handle_requests(app: &tauri::AppHandle, requests: Vec<JobRequest>) {
    let state = app.state::<AppState>();
    let default_conflict = state.settings().default_conflict;
    // Jobs coming in don't bring the window up by themselves: when the copy
    // starts, Settings → When the copy starts decides (see `on_copy_started`).
    if requests.is_empty() {
        bring_to_front(app);
    }
    for req in requests {
        let position = req.position;
        match req.dest.clone() {
            Some(dest) => {
                add_spec(&state, req.into_spec(dest, default_conflict), position);
            }
            None => {
                // "Copy to..." from Explorer: ask where, off the main thread.
                let app = app.clone();
                thread::spawn(move || {
                    let title = match req.kind {
                        JobKind::Copy => tr("Copy to... (Zcopier, you can pick several folders)", "Copia in... (Zcopier, puoi scegliere più cartelle)"),
                        JobKind::Move => tr("Move to... (Zcopier)", "Sposta in... (Zcopier)"),
                    };
                    let mut dialog = app.dialog().file().set_title(title);
                    if window_visible(&app) {
                        if let Some(w) = app.get_webview_window("main") {
                            dialog = dialog.set_parent(&w);
                        }
                    }
                    // A copy can go to several folders at once: one parallel job each.
                    let dests: Vec<PathBuf> = match req.kind {
                        JobKind::Copy => dialog.blocking_pick_folders().unwrap_or_default(),
                        JobKind::Move => dialog.blocking_pick_folder().into_iter().collect(),
                    }
                    .into_iter()
                    .filter_map(|p| p.into_path().ok())
                    .collect();
                    if !dests.is_empty() {
                        let state = app.state::<AppState>();
                        let spec = req.into_spec(PathBuf::new(), default_conflict);
                        state.queue.add_to_each(spec, &dests, position);
                    }
                });
            }
        }
    }
}

/// Handles a command line. Returns true when it brought jobs.
fn handle_args(app: &tauri::AppHandle, args: &[String]) -> bool {
    if args.iter().any(|a| a == "--presets") {
        app.state::<AppState>().open_presets.store(true, Ordering::SeqCst);
        bring_to_front(app);
        let _ = app.emit("open-presets", ());
        return false;
    }
    if args.iter().any(|a| a == "--minimized") && args.len() == 2 {
        return false; // started with Windows while already running: nothing to do
    }
    match parse_args(args.iter().skip(1)) {
        Ok(reqs) => {
            let jobs = !reqs.is_empty();
            handle_requests(app, reqs);
            jobs
        }
        Err(e) => {
            bring_to_front(app);
            let _ = app.emit("error", e);
            false
        }
    }
}

// ---------------------------------------------------------------- commands

type CmdResult<T> = Result<T, String>;

#[tauri::command]
fn get_queue(state: tauri::State<AppState>) -> QueueView {
    state.queue.snapshot()
}

#[tauri::command]
fn add_job(
    state: tauri::State<AppState>,
    kind: JobKind,
    sources: Vec<String>,
    dests: Vec<String>,
    conflict: Option<ConflictPolicy>,
    position: Option<Position>,
) -> CmdResult<Vec<u64>> {
    if sources.is_empty() {
        return Err(tr("Pick at least one file or folder to copy.", "Scegli almeno un file o una cartella da copiare.").into());
    }
    let mut targets: Vec<PathBuf> = Vec::new();
    for d in dests.iter().map(|d| d.trim()).filter(|d| !d.is_empty()) {
        let p = PathBuf::from(d);
        if !targets.contains(&p) {
            targets.push(p);
        }
    }
    if targets.is_empty() {
        return Err(tr("Pick the destination folder.", "Scegli la cartella di destinazione.").into());
    }
    if kind == JobKind::Move && targets.len() > 1 {
        return Err(tr("A move goes to one destination only. Use Copy for several destinations.", "Uno spostamento va in una sola destinazione. Per più destinazioni usa Copia.").into());
    }
    let spec = JobSpec {
        kind,
        sources: sources.into_iter().map(PathBuf::from).collect(),
        dest: PathBuf::new(),
        conflict: conflict.unwrap_or(state.settings().default_conflict),
        clear_clipboard: false,
        name: String::new(),
    };
    Ok(state.queue.add_to_each(spec, &targets, position.unwrap_or_default()))
}

#[tauri::command]
fn job_action(state: tauri::State<AppState>, id: u64, action: String) -> bool {
    let q = &state.queue;
    match action.as_str() {
        "pause" => q.pause(id),
        "resume" => q.resume(id),
        "cancel" => q.cancel(id),
        "remove" => q.remove(id),
        "retry" => q.retry(id),
        _ => false,
    }
}

#[tauri::command]
fn answer_conflict(state: tauri::State<AppState>, id: u64, choice: ConflictPolicy, apply_to_all: bool) -> bool {
    state.queue.answer(id, ConflictAnswer { choice, apply_to_all })
}

#[tauri::command]
fn get_default_handler() -> bool {
    shell::default_handler_enabled()
}

#[tauri::command]
fn set_default_handler(enabled: bool) -> CmdResult<bool> {
    shell::set_default_handler(enabled)?;
    Ok(shell::default_handler_enabled())
}

#[tauri::command]
fn move_job(state: tauri::State<AppState>, id: u64, index: usize) -> bool {
    state.queue.move_to(id, index)
}

#[tauri::command]
fn move_file(state: tauri::State<AppState>, id: u64, file: usize, delta: isize) -> bool {
    state.queue.move_file(id, file, delta)
}

#[tauri::command]
fn rename_job(state: tauri::State<AppState>, id: u64, name: String) -> bool {
    state.queue.rename(id, &name)
}

#[tauri::command]
fn set_job_conflict(state: tauri::State<AppState>, id: u64, conflict: ConflictPolicy) -> bool {
    state.queue.set_conflict(id, conflict)
}

#[tauri::command]
fn queue_action(state: tauri::State<AppState>, action: String) {
    match action.as_str() {
        "pause-all" => state.queue.pause_all(),
        "resume-all" => state.queue.resume_all(),
        "clear-finished" => state.queue.clear_finished(),
        _ => {}
    }
}

#[tauri::command]
fn get_settings(state: tauri::State<AppState>) -> Settings {
    state.settings()
}

/// Shrinks the window for the compact view (`height` = what the page needs)
/// or, with no height, puts back the size it had before.
#[tauri::command]
fn set_compact_window(window: tauri::WebviewWindow, state: tauri::State<AppState>, height: Option<f64>) -> CmdResult<()> {
    use tauri::{LogicalSize, Size};
    let scale = window.scale_factor().unwrap_or(1.0);
    let current = window.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(scale);
    let mut saved = state.normal_size.lock().map_err(|e| e.to_string())?;
    match height {
        Some(h) => {
            let width = if saved.is_some() { current.width } else { 440.0 };
            if saved.is_none() {
                *saved = Some(current);
            }
            window.set_min_size(Some(Size::Logical(LogicalSize::new(340.0, 100.0)))).map_err(|e| e.to_string())?;
            window.set_size(Size::Logical(LogicalSize::new(width, h.clamp(100.0, 900.0)))).map_err(|e| e.to_string())?;
        }
        None => {
            window.set_min_size(Some(Size::Logical(LogicalSize::new(520.0, 320.0)))).map_err(|e| e.to_string())?;
            if let Some(size) = saved.take() {
                window.set_size(Size::Logical(size)).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn set_settings(state: tauri::State<AppState>, settings: Settings) -> CmdResult<()> {
    state.queue.set_max_parallel(settings.max_parallel);
    state.queue.set_parallel_by_disk(settings.parallel_by_disk);
    i18n::set(i18n::resolve(&settings.language));
    shell::set_language(&settings.language);
    shell::set_presets(&settings.presets);
    if let Ok(mut s) = state.settings.lock() {
        *s = settings.clone();
    }
    if let Some(path) = &state.settings_path {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let json = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("{}: {e}", tr("could not save the settings", "impossibile salvare le impostazioni")))?;
    }
    Ok(())
}

#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Option<String> {
    app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.display().to_string())
}

#[tauri::command]
async fn pick_folders(app: tauri::AppHandle) -> Vec<String> {
    app.dialog()
        .file()
        .blocking_pick_folders()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
        .collect()
}

#[tauri::command]
async fn pick_files(app: tauri::AppHandle) -> Vec<String> {
    app.dialog()
        .file()
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
        .collect()
}

/// Whether each folder exists (presets warn about a missing destination).
#[tauri::command]
fn folders_exist(paths: Vec<String>) -> Vec<bool> {
    paths.iter().map(|p| !p.trim().is_empty() && std::path::Path::new(p.trim()).is_dir()).collect()
}

/// True once after "Manage presets..." in File Explorer.
#[tauri::command]
fn take_open_presets(state: tauri::State<AppState>) -> bool {
    state.open_presets.swap(false, Ordering::SeqCst)
}

#[tauri::command]
fn open_folder(path: String) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

#[tauri::command]
fn shell_status() -> shell::ShellStatus {
    shell::status()
}

#[tauri::command]
fn shell_install(install: bool) -> CmdResult<shell::ShellStatus> {
    shell::set_installed(install)?;
    Ok(shell::status())
}

#[tauri::command]
fn get_autostart() -> bool {
    shell::autostart_enabled()
}

#[tauri::command]
fn set_autostart(enabled: bool) -> CmdResult<bool> {
    shell::set_autostart(enabled)?;
    Ok(shell::autostart_enabled())
}

/// The interface language actually in use ("en" or "it").
#[tauri::command]
fn get_language() -> &'static str {
    i18n::code(i18n::get())
}

#[tauri::command]
fn app_version() -> &'static str {
    update::current_version()
}

#[tauri::command]
async fn check_update() -> CmdResult<update::UpdateInfo> {
    tauri::async_runtime::spawn_blocking(update::check).await.map_err(|e| e.to_string())?
}

/// Downloads and starts the installer of the new version, then quits.
/// With transfers in progress it answers "busy" unless `force` is set.
#[tauri::command]
async fn install_update(app: tauri::AppHandle, url: String, name: String, force: bool) -> CmdResult<()> {
    if !force && app.state::<AppState>().queue.has_pending_work() {
        return Err("busy".into());
    }
    tauri::async_runtime::spawn_blocking(move || update::download_and_start(&url, &name))
        .await
        .map_err(|e| e.to_string())??;
    app.state::<AppState>().queue.shutdown();
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.state::<AppState>().queue.shutdown();
    app.exit(0);
}

// ---------------------------------------------------------------- tray / thumbnail text

/// What the tray tooltip and the taskbar thumbnail say about active work.
struct Summary {
    title: String,
    subtitle: String,
    progress: f64,
    speed: f64,
}

fn human_bytes(n: f64) -> String {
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
    fn of(snap: &QueueView) -> Option<Summary> {
        let progress = snap.overall?;
        let active: Vec<_> = snap.jobs.iter().filter(|j| j.status.is_active()).collect();
        let first = active.first()?;
        let verb = match first.kind {
            JobKind::Copy => tr("Copying", "Copia di"),
            JobKind::Move => tr("Moving", "Spostamento di"),
        };
        let mut title = format!("{verb} {}", first.title());
        if active.len() > 1 {
            title.push_str(&format!(" (+{} job)", active.len() - 1));
        }
        let waiting = snap.jobs.iter().filter(|j| j.status == JobStatus::Queued).count();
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

/// True when the Zcopier window is on screen and has the focus.
fn window_in_foreground(app: &tauri::AppHandle) -> bool {
    app.get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) && w.is_focused().unwrap_or(false))
        .unwrap_or(false)
}

/// Title and text of the notification shown when a copy starts.
fn start_message(r: &finish::StartReport) -> (String, String) {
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

/// Opens the window or shows a notification, as chosen in Settings → When
/// the copy starts.
fn on_copy_started(app: &tauri::AppHandle, report: &finish::StartReport) {
    match app.state::<AppState>().settings().on_start {
        FinishAction::Open => {
            let h = app.clone();
            let _ = app.run_on_main_thread(move || bring_to_front(&h));
        }
        FinishAction::Notify if !window_in_foreground(app) => {
            let (title, text) = start_message(report);
            show_notification(app, title, text, false);
        }
        _ => {}
    }
}

/// A notification from the notification area icon.
fn show_notification(app: &tauri::AppHandle, title: String, text: String, warning: bool) {
    #[cfg(windows)]
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.with_inner_tray_icon(move |t| finish::notify(t.window_handle() as isize, &title, &text, warning));
    }
    #[cfg(not(windows))]
    let _ = (app, title, text, warning);
}

/// Title and text of the notification shown when a copy finishes.
fn finish_message(r: &finish::Report) -> (String, String) {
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

/// Opens the window or shows a notification, as chosen in Settings.
fn on_copy_finished(app: &tauri::AppHandle, report: &finish::Report) {
    let settings = app.state::<AppState>().settings();
    match FinishAction::effective(settings.on_finish, settings.on_finish_errors, report) {
        FinishAction::Open => {
            let h = app.clone();
            let _ = app.run_on_main_thread(move || bring_to_front(&h));
        }
        FinishAction::Notify if !window_in_foreground(app) => {
            let (title, text) = finish_message(report);
            show_notification(app, title, text, report.failed_jobs > 0);
        }
        _ => {}
    }
}

fn publish_chart(app: &tauri::AppHandle, data: Option<chart::ChartData>) {
    #[cfg(windows)]
    {
        let _ = app.run_on_main_thread(move || thumb::update(data));
    }
    #[cfg(not(windows))]
    let _ = (app, data);
}

// ---------------------------------------------------------------- main

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let _ = handle_args(app, &argv);
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let settings_path = app.path().app_config_dir().ok().map(|d| d.join("settings.json"));
            let settings: Settings = settings_path
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            let queue = Queue::new(make_executor());
            queue.set_max_parallel(settings.max_parallel);
            queue.set_parallel_by_disk(settings.parallel_by_disk);
            i18n::set(i18n::resolve(&settings.language));
            shell::set_language(&settings.language);
            shell::set_presets(&settings.presets);
            app.manage(AppState {
                queue: queue.clone(),
                settings: Mutex::new(settings),
                settings_path,
                normal_size: Mutex::new(None),
                open_presets: AtomicBool::new(false),
            });

            // Notification-area icon: click to open, menu to pause or quit.
            let open_i = MenuItem::with_id(app, "open", tr("Open Zcopier", "Apri Zcopier"), true, None::<&str>)?;
            let pause_i = MenuItem::with_id(app, "pause", tr("Pause queue", "Pausa coda"), true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", tr("Exit", "Esci"), true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&open_i, &pause_i, &sep, &quit_i])?;
            let tray_queue = queue.clone();
            let mut tray = TrayIconBuilder::with_id(TRAY_ID)
                .tooltip("Zcopier")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => bring_to_front(app),
                    "pause" => {
                        if tray_queue.snapshot().paused {
                            tray_queue.resume_all();
                        } else {
                            tray_queue.pause_all();
                        }
                    }
                    "quit" => request_quit(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        bring_to_front(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            #[cfg(windows)]
            if let Some(w) = app.get_webview_window("main") {
                if let Ok(h) = w.hwnd() {
                    thumb::install(h.0 as isize);
                }
            }

            // Push queue snapshots to the UI, the taskbar button and the tray.
            let handle = app.handle().clone();
            thread::spawn(move || {
                let mut last_version = u64::MAX;
                let mut last_overall: Option<f64> = None;
                let mut last_tip = String::new();
                let mut last_paused = None;
                let mut last_lang = i18n::get();
                let mut samples: Vec<chart::Sample> = Vec::new();
                let mut tick = 0u64;
                let mut asked = false;
                let mut finished = finish::Tracker::default();
                let mut starts = finish::StartTracker::default();
                loop {
                    thread::sleep(Duration::from_millis(250));
                    tick += 1;
                    let snap = queue.snapshot();
                    let active = snap.overall.is_some();
                    if snap.version != last_version || active {
                        last_version = snap.version;
                        let _ = handle.emit("queue", &snap);
                    }
                    if snap.overall != last_overall {
                        last_overall = snap.overall;
                        if let Some(w) = handle.get_webview_window("main") {
                            use tauri::window::{ProgressBarState, ProgressBarStatus};
                            let state = match snap.overall {
                                Some(p) => ProgressBarState {
                                    status: Some(if snap.paused { ProgressBarStatus::Paused } else { ProgressBarStatus::Normal }),
                                    progress: Some((p * 100.0).round() as u64),
                                },
                                None => ProgressBarState { status: Some(ProgressBarStatus::None), progress: None },
                            };
                            let _ = w.set_progress_bar(state);
                        }
                    }

                    // A conflict needs an answer: come out of the tray.
                    let asking = snap.jobs.iter().any(|j| j.question.is_some());
                    if asking && !asked {
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || bring_to_front(&h));
                    }
                    asked = asking;

                    if let Some(report) = starts.observe(&snap) {
                        on_copy_started(&handle, &report);
                    }
                    if let Some(report) = finished.observe(&snap) {
                        on_copy_finished(&handle, &report);
                    }

                    let summary = Summary::of(&snap);
                    let lang = i18n::get();
                    if last_paused != Some(snap.paused) || last_lang != lang {
                        if last_lang != lang {
                            let _ = open_i.set_text(tr("Open Zcopier", "Apri Zcopier"));
                            let _ = quit_i.set_text(tr("Exit", "Esci"));
                        }
                        last_paused = Some(snap.paused);
                        last_lang = lang;
                        let _ = pause_i.set_text(if snap.paused { tr("Resume queue", "Riprendi coda") } else { tr("Pause queue", "Pausa coda") });
                    }
                    let tip = match &summary {
                        Some(s) => format!("Zcopier\n{}\n{}", s.title, s.subtitle),
                        None => "Zcopier".to_string(),
                    };
                    if tip != last_tip {
                        if let Some(t) = handle.tray_by_id(TRAY_ID) {
                            let _ = t.set_tooltip(Some(tip.as_str()));
                        }
                        last_tip = tip;
                    }

                    // Mini chart for the taskbar thumbnail, refreshed once a second.
                    match summary {
                        Some(s) => {
                            if !snap.paused {
                                chart::push_sample(&mut samples, (s.progress, s.speed), 240);
                            }
                            if tick.is_multiple_of(4) {
                                let data = chart::ChartData {
                                    title: s.title,
                                    subtitle: s.subtitle,
                                    progress: s.progress,
                                    paused: snap.paused,
                                    samples: samples.clone(),
                                };
                                publish_chart(&handle, Some(data));
                            }
                        }
                        None => {
                            if !samples.is_empty() {
                                samples.clear();
                                publish_chart(&handle, None);
                            }
                        }
                    }
                }
            });

            let args: Vec<String> = std::env::args().collect();
            let minimized = args.iter().any(|a| a == "--minimized");
            let close_to_tray = app.state::<AppState>().settings().close_to_tray;
            if minimized {
                // Started with Windows: stay out of the way.
                if !close_to_tray {
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.minimize();
                    }
                }
                let _ = handle_args(app.handle(), &args);
            } else if !handle_args(app.handle(), &args) {
                // Opened by hand. Started with jobs (from File Explorer),
                // the window shows only if "When the copy starts" says so.
                bring_to_front(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let state = window.state::<AppState>();
                if state.settings().close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else if state.queue.has_pending_work() {
                    api.prevent_close();
                    let _ = window.emit("confirm-close", ());
                } else {
                    state.queue.shutdown();
                }
            }
            WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                let paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                let _ = window.emit("files-dropped", paths);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_queue,
            add_job,
            job_action,
            move_job,
            move_file,
            set_job_conflict,
            rename_job,
            queue_action,
            get_settings,
            set_settings,
            pick_folder,
            pick_folders,
            pick_files,
            open_folder,
            folders_exist,
            take_open_presets,
            shell_status,
            shell_install,
            get_autostart,
            set_autostart,
            answer_conflict,
            set_compact_window,
            get_default_handler,
            set_default_handler,
            app_version,
            get_language,
            check_update,
            install_update,
            quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while starting Zcopier");
}
