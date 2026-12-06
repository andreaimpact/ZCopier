// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chart;
mod finish;
mod observer;
mod settings;
mod shell;
#[cfg(windows)]
mod thumb;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use zcopier_core::i18n::{self, tr};
use zcopier_core::jobfile::{parse_args, JobRequest};
use zcopier_core::model::{ConflictAnswer, ConflictPolicy, JobAction, JobKind, JobSpec, Position, QueueView};
use zcopier_core::queue::{Executor, Queue};

use settings::Settings;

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

    /// What the observer follows: Settings → When the copy starts / finishes.
    fn choices(&self) -> observer::Choices {
        let d = Settings::default();
        let s = self.settings.lock();
        let s = s.as_deref().unwrap_or(&d);
        observer::Choices { on_start: s.on_start, on_finish: s.on_finish, on_finish_errors: s.on_finish_errors }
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
                add_spec(&state, JobSpec::from_request(req, dest, default_conflict), position);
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
                        let spec = JobSpec::from_request(req, PathBuf::new(), default_conflict);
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
fn job_action(state: tauri::State<AppState>, id: u64, action: JobAction) -> bool {
    state.queue.act(id, action)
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
    settings.apply(&state.queue);
    if let Ok(mut s) = state.settings.lock() {
        *s = settings.clone();
    }
    match &state.settings_path {
        Some(path) => settings.save(path),
        None => Ok(()),
    }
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

/// True when the Zcopier window is on screen and has the focus.
fn window_in_foreground(app: &tauri::AppHandle) -> bool {
    app.get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) && w.is_focused().unwrap_or(false))
        .unwrap_or(false)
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

/// Does what the observer asked for.
fn carry_out(
    app: &tauri::AppHandle,
    effect: observer::Effect,
    snap: &QueueView,
    open_i: &MenuItem<tauri::Wry>,
    pause_i: &MenuItem<tauri::Wry>,
    quit_i: &MenuItem<tauri::Wry>,
) {
    use observer::Effect;
    match effect {
        Effect::Emit => {
            let _ = app.emit("queue", snap);
        }
        Effect::Taskbar(progress) => {
            if let Some(w) = app.get_webview_window("main") {
                use tauri::window::{ProgressBarState, ProgressBarStatus};
                let state = match progress {
                    Some((pct, paused)) => ProgressBarState {
                        status: Some(if paused { ProgressBarStatus::Paused } else { ProgressBarStatus::Normal }),
                        progress: Some(pct),
                    },
                    None => ProgressBarState { status: Some(ProgressBarStatus::None), progress: None },
                };
                let _ = w.set_progress_bar(state);
            }
        }
        Effect::BringToFront => {
            let h = app.clone();
            let _ = app.run_on_main_thread(move || bring_to_front(&h));
        }
        Effect::Notify { title, text, warning } => {
            if !window_in_foreground(app) {
                show_notification(app, title, text, warning);
            }
        }
        Effect::TrayMenu { open, pause, quit } => {
            let _ = open_i.set_text(open);
            let _ = pause_i.set_text(pause);
            let _ = quit_i.set_text(quit);
        }
        Effect::Tooltip(tip) => {
            if let Some(t) = app.tray_by_id(TRAY_ID) {
                let _ = t.set_tooltip(Some(tip.as_str()));
            }
        }
        Effect::Chart(data) => publish_chart(app, data),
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
            let settings = Settings::load(settings_path.as_deref());
            let queue = Queue::new(make_executor());
            settings.apply(&queue);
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

            // Every 250 ms the observer looks at the queue and says what to
            // do outside the web page; this loop only carries it out.
            let handle = app.handle().clone();
            thread::spawn(move || {
                let mut observer = observer::Observer::default();
                loop {
                    thread::sleep(Duration::from_millis(250));
                    let snap = queue.snapshot();
                    let choices = handle.state::<AppState>().choices();
                    for effect in observer.observe(&snap, choices) {
                        carry_out(&handle, effect, &snap, &open_i, &pause_i, &quit_i);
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
