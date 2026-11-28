// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod shell;

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use zcopier_core::jobfile::{parse_args, JobRequest};
use zcopier_core::model::{ConflictPolicy, JobKind, JobSpec, QueueView};
use zcopier_core::queue::{Executor, Queue};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    default_conflict: ConflictPolicy,
    max_parallel: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_conflict: ConflictPolicy::Rename, max_parallel: 1 }
    }
}

struct AppState {
    queue: Queue,
    settings: Mutex<Settings>,
    settings_path: Option<PathBuf>,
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
                failures: vec![(spec.dest.clone(), "il motore di copia funziona solo su Windows".into())],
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

fn handle_requests(app: &tauri::AppHandle, requests: Vec<JobRequest>) {
    let state = app.state::<AppState>();
    let default_conflict = state.settings().default_conflict;
    for req in requests {
        match req.dest.clone() {
            Some(dest) => {
                state.queue.add(req.into_spec(dest, default_conflict));
            }
            None => {
                // "Copy to..." from Explorer: ask where, off the main thread.
                let app = app.clone();
                thread::spawn(move || {
                    let title = match req.kind {
                        JobKind::Copy => "Copia in... (Zcopier)",
                        JobKind::Move => "Sposta in... (Zcopier)",
                    };
                    let mut dialog = app.dialog().file().set_title(title);
                    if let Some(w) = app.get_webview_window("main") {
                        dialog = dialog.set_parent(&w);
                    }
                    if let Some(dest) = dialog.blocking_pick_folder().and_then(|p| p.into_path().ok()) {
                        let state = app.state::<AppState>();
                        state.queue.add(req.into_spec(dest, default_conflict));
                    }
                });
            }
        }
    }
    bring_to_front(app);
}

fn handle_args(app: &tauri::AppHandle, args: &[String]) {
    match parse_args(args.iter().skip(1)) {
        Ok(reqs) => handle_requests(app, reqs),
        Err(e) => {
            bring_to_front(app);
            let _ = app.emit("error", e);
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
fn add_job(state: tauri::State<AppState>, kind: JobKind, sources: Vec<String>, dest: String, conflict: Option<ConflictPolicy>) -> CmdResult<u64> {
    if sources.is_empty() {
        return Err("Scegli almeno un file o una cartella da copiare.".into());
    }
    if dest.trim().is_empty() {
        return Err("Scegli la cartella di destinazione.".into());
    }
    let spec = JobSpec {
        kind,
        sources: sources.into_iter().map(PathBuf::from).collect(),
        dest: PathBuf::from(dest),
        conflict: conflict.unwrap_or(state.settings().default_conflict),
        clear_clipboard: false,
    };
    Ok(state.queue.add(spec))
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
fn move_job(state: tauri::State<AppState>, id: u64, index: usize) -> bool {
    state.queue.move_to(id, index)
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

#[tauri::command]
fn set_settings(state: tauri::State<AppState>, settings: Settings) -> CmdResult<()> {
    state.queue.set_max_parallel(settings.max_parallel);
    if let Ok(mut s) = state.settings.lock() {
        *s = settings.clone();
    }
    if let Some(path) = &state.settings_path {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let json = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("impossibile salvare le impostazioni: {e}"))?;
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
fn quit(app: tauri::AppHandle) {
    app.state::<AppState>().queue.shutdown();
    app.exit(0);
}

// ---------------------------------------------------------------- main

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            handle_args(app, &argv);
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
            app.manage(AppState { queue: queue.clone(), settings: Mutex::new(settings), settings_path });

            // Push queue snapshots to the UI and the taskbar button.
            let handle = app.handle().clone();
            thread::spawn(move || {
                let mut last_version = u64::MAX;
                let mut last_overall: Option<f64> = None;
                loop {
                    thread::sleep(Duration::from_millis(250));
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
                }
            });

            let args: Vec<String> = std::env::args().collect();
            handle_args(app.handle(), &args);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let state = window.state::<AppState>();
                if state.queue.has_pending_work() {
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
            set_job_conflict,
            queue_action,
            get_settings,
            set_settings,
            pick_folder,
            pick_folders,
            pick_files,
            open_folder,
            shell_status,
            shell_install,
            quit,
        ])
        .run(tauri::generate_context!())
        .expect("errore all'avvio di Zcopier");
}
