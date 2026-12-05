//! Parallel copy / move engine.
//!
//! Derived from the BetterCopy engine (MIT, see LICENSE-BetterCopy):
//! auto-tuned concurrency per storage device, separate pools for small and
//! large files, small files sharded by destination folder. Zcopier adds
//! pause/resume, conflict rules, live per-file progress and instant
//! same-volume moves of whole folders.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::thread;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CopyFileExW, CreateFileW, MoveFileExW, SetFileAttributesW, SetFileTime, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE, LPPROGRESS_ROUTINE_CALLBACK_REASON,
    MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, OPEN_EXISTING,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};

use crate::i18n::tr;
use crate::model::*;
use crate::profiler::{get_volume_path, profile_device};
use crate::queue::Executor;
use crate::walker::{build_work_list, ensure_long_path, is_self_copy, CopyItem};

const COPY_FILE_NO_BUFFERING: u32 = 0x0000_1000;
const COPY_FILE_FAIL_IF_EXISTS: u32 = 0x0000_0001;
const PROGRESS_CONTINUE: u32 = 0;
const PROGRESS_CANCEL: u32 = 1;

/// The real executor used by the app.
pub struct WindowsEngine;

impl Executor for WindowsEngine {
    fn run(&self, spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome {
        run_job(spec, control, progress)
    }
}

struct Ctx<'a> {
    control: &'a JobControl,
    progress: &'a LiveProgress,
    failures: Mutex<Vec<(PathBuf, String)>>,
    conflict: ConflictPolicy,
}

impl Ctx<'_> {
    fn fail(&self, path: &Path, err: impl Into<String>) {
        self.failures.lock().unwrap_or_else(|e| e.into_inner()).push((path.to_path_buf(), err.into()));
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect()
}

struct CallbackState<'a> {
    ctx: &'a Ctx<'a>,
    last_bytes: Cell<u64>,
}

unsafe extern "system" fn copy_progress_routine(
    _total_file_size: i64,
    total_bytes_transferred: i64,
    _stream_size: i64,
    _stream_bytes_transferred: i64,
    _dw_stream_number: u32,
    _dw_callback_reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _h_source_file: HANDLE,
    _h_destination_file: HANDLE,
    lp_data: *const std::ffi::c_void,
) -> u32 {
    let state = unsafe { &*(lp_data as *const CallbackState) };
    let ctx = state.ctx;
    // Pausing inside the callback freezes the transfer mid-file without
    // losing what was already written.
    if !ctx.control.wait_if_paused() {
        return PROGRESS_CANCEL; // also deletes the partial destination file
    }
    let current = total_bytes_transferred as u64;
    let delta = current.saturating_sub(state.last_bytes.get());
    state.last_bytes.set(current);
    ctx.progress.bytes_done.fetch_add(delta, Ordering::Relaxed);
    ctx.progress.current_bytes.store(current, Ordering::Relaxed);
    PROGRESS_CONTINUE
}

/// What to do with one file given the conflict rule.
enum Plan {
    Copy { dest: PathBuf, replace: bool },
    Skip,
}

/// FILETIME (100 ns since 1601) to seconds since 1970.
fn filetime_to_unix(ft: u64) -> Option<i64> {
    (ft > 0).then(|| (ft / 10_000_000) as i64 - 11_644_473_600)
}

fn plan_file(item: &CopyItem, ctx: &Ctx) -> Plan {
    let existing = match fs::metadata(&item.dest_path) {
        Ok(m) => m,
        Err(_) => return Plan::Copy { dest: item.dest_path.clone(), replace: false },
    };
    let mut policy = ctx.conflict;
    if policy == ConflictPolicy::Ask {
        let question = ConflictQuestion {
            src: display_path(&item.src_path),
            dest: display_path(&item.dest_path),
            src_size: item.size,
            dest_size: existing.len(),
            src_modified: filetime_to_unix(item.last_write_time),
            dest_modified: filetime_to_unix(existing.last_write_time()),
        };
        policy = ctx.control.resolve(&question);
    }
    match policy {
        ConflictPolicy::Skip | ConflictPolicy::Ask => Plan::Skip,
        ConflictPolicy::Overwrite => Plan::Copy { dest: item.dest_path.clone(), replace: true },
        ConflictPolicy::OverwriteIfNewer => {
            if item.last_write_time > existing.last_write_time() {
                Plan::Copy { dest: item.dest_path.clone(), replace: true }
            } else {
                Plan::Skip
            }
        }
        ConflictPolicy::Rename => Plan::Copy { dest: free_name(&item.dest_path), replace: false },
    }
}

/// `report.pdf` -> `report (2).pdf`, `report (3).pdf`, ... first one that does not exist.
fn free_name(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(Path::new(""));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2.. {
        let candidate = parent.join(format!("{stem} ({n}){ext}"));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    unreachable!()
}

fn clear_readonly(path: &Path) {
    let w = wide(path);
    unsafe {
        let _ = SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_ATTRIBUTE_NORMAL);
    }
}

/// Copies one file. Returns the destination actually written, or `None` if skipped.
fn copy_one(item: &CopyItem, ctx: &Ctx) -> Option<PathBuf> {
    if !ctx.control.wait_if_paused() {
        return None;
    }
    ctx.progress.set_current_file(display_path(&item.src_path), item.size);
    let (dest, replace) = match plan_file(item, ctx) {
        Plan::Skip => {
            ctx.progress.files_skipped.fetch_add(1, Ordering::Relaxed);
            ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
            ctx.progress.bytes_done.fetch_add(item.size, Ordering::Relaxed);
            return None;
        }
        Plan::Copy { dest, replace } => (dest, replace),
    };
    if replace {
        clear_readonly(&dest);
    }
    let mut flags = if replace { 0 } else { COPY_FILE_FAIL_IF_EXISTS };
    if item.size >= 256 * 1024 * 1024 {
        flags |= COPY_FILE_NO_BUFFERING;
    }
    let src_w = wide(&item.src_path);
    let dest_w = wide(&dest);
    let state = CallbackState { ctx, last_bytes: Cell::new(0) };
    let res = unsafe {
        CopyFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dest_w.as_ptr()),
            Some(copy_progress_routine),
            Some(&state as *const _ as *const std::ffi::c_void),
            None,
            flags,
        )
    };
    match res {
        Ok(()) => {
            // Top up in case the callback missed the tail (zero-length files).
            let reported = state.last_bytes.get();
            if item.size > reported {
                ctx.progress.bytes_done.fetch_add(item.size - reported, Ordering::Relaxed);
            }
            ctx.progress.current_bytes.store(item.size, Ordering::Relaxed);
            ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
            Some(dest)
        }
        Err(e) => {
            if !ctx.control.is_cancelled() {
                ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
                ctx.fail(&item.src_path, e.message().to_string());
            }
            None
        }
    }
}

/// Renames one file on the same volume (instant move).
fn rename_one(item: &CopyItem, ctx: &Ctx) {
    if !ctx.control.wait_if_paused() {
        return;
    }
    ctx.progress.set_current_file(display_path(&item.src_path), item.size);
    let (dest, replace) = match plan_file(item, ctx) {
        Plan::Skip => {
            ctx.progress.files_skipped.fetch_add(1, Ordering::Relaxed);
            ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
            ctx.progress.bytes_done.fetch_add(item.size, Ordering::Relaxed);
            return;
        }
        Plan::Copy { dest, replace } => (dest, replace),
    };
    if replace {
        clear_readonly(&dest);
    }
    let mut flags = MOVEFILE_WRITE_THROUGH | MOVEFILE_COPY_ALLOWED;
    if replace {
        flags |= MOVEFILE_REPLACE_EXISTING;
    }
    let (s, d) = (wide(&item.src_path), wide(&dest));
    let res = unsafe { MoveFileExW(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), flags) };
    ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
    ctx.progress.bytes_done.fetch_add(item.size, Ordering::Relaxed);
    if let Err(e) = res {
        ctx.fail(&item.src_path, e.message().to_string());
    }
}

fn apply_directory_timestamps(dirs: &[CopyItem]) {
    for dir in dirs {
        let dest_wide = wide(&dir.dest_path);
        unsafe {
            if let Ok(h) = CreateFileW(
                PCWSTR(dest_wide.as_ptr()),
                0x0000_0100, // FILE_WRITE_ATTRIBUTES
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            ) {
                if h != INVALID_HANDLE_VALUE {
                    let ft = |t: u64| FILETIME { dwLowDateTime: (t & 0xFFFF_FFFF) as u32, dwHighDateTime: (t >> 32) as u32 };
                    let _ = SetFileTime(
                        h,
                        Some(&ft(dir.creation_time)),
                        Some(&ft(dir.last_access_time)),
                        Some(&ft(dir.last_write_time)),
                    );
                    let _ = CloseHandle(h);
                }
            }
        }
    }
}

pub fn clear_clipboard() -> bool {
    unsafe {
        if OpenClipboard(None).is_ok() {
            let res = EmptyClipboard();
            let _ = CloseClipboard();
            res.is_ok()
        } else {
            false
        }
    }
}

fn same_volume(a: &Path, b: &Path) -> bool {
    match (get_volume_path(a), get_volume_path(b)) {
        (Some(x), Some(y)) => String::from_utf16_lossy(&x).eq_ignore_ascii_case(&String::from_utf16_lossy(&y)),
        _ => false,
    }
}

/// For moves inside one volume, whole top-level items whose destination
/// does not exist yet are renamed in one call. Returns the sources left to walk.
fn fast_move_roots(sources: &[PathBuf], dest: &Path, ctx: &Ctx) -> Vec<PathBuf> {
    let mut rest = Vec::new();
    let dest_long = ensure_long_path(dest);
    for src in sources {
        if ctx.control.is_cancelled() {
            break;
        }
        let src_long = ensure_long_path(src);
        let Some(name) = src.file_name() else {
            rest.push(src.clone());
            continue;
        };
        let target = dest_long.join(name);
        if is_self_copy(&src_long, &target) {
            continue; // moving something onto itself: nothing to do
        }
        if !same_volume(&src_long, &dest_long) || fs::symlink_metadata(&target).is_ok() {
            rest.push(src.clone());
            continue;
        }
        // Moving a folder into itself must fail, as Explorer does.
        if target.starts_with(&src_long) {
            ctx.fail(src, tr("cannot move a folder into itself", "impossibile spostare una cartella dentro se stessa"));
            continue;
        }
        ctx.progress.set_current(display_path(&src_long));
        let (s, d) = (wide(&src_long), wide(&target));
        match unsafe { MoveFileExW(PCWSTR(s.as_ptr()), PCWSTR(d.as_ptr()), MOVEFILE_WRITE_THROUGH) } {
            Ok(()) => {
                ctx.progress.files_done.fetch_add(1, Ordering::Relaxed);
                ctx.progress.total_files.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => rest.push(src.clone()),
        }
    }
    rest
}

struct SleepGuard;

impl SleepGuard {
    fn new() -> Self {
        unsafe {
            let _ = SetThreadExecutionState(ES_SYSTEM_REQUIRED | ES_CONTINUOUS);
        }
        SleepGuard
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// Runs one copy or move job to completion (or until cancelled).
pub fn run_job(spec: &JobSpec, control: &JobControl, progress: &LiveProgress) -> JobOutcome {
    let _awake = SleepGuard::new();
    let is_move = spec.kind == JobKind::Move;
    let ctx = Ctx { control, progress, failures: Mutex::new(Vec::new()), conflict: spec.conflict };
    let finish = |ctx: Ctx| {
        let failures = ctx.failures.into_inner().unwrap_or_else(|e| e.into_inner());
        JobOutcome { failures, cancelled: control.is_cancelled() }
    };

    if let Err(e) = fs::create_dir_all(&spec.dest) {
        ctx.fail(&spec.dest, format!("{}: {e}", tr("cannot create the destination", "impossibile creare la destinazione")));
        return finish(ctx);
    }

    // 1. Scan
    progress.set_phase(Phase::Scanning);
    let sources = if is_move { fast_move_roots(&spec.sources, &spec.dest, &ctx) } else { spec.sources.clone() };
    if sources.is_empty() {
        if is_move && spec.clear_clipboard && !control.is_cancelled() && ctx.failures.lock().map(|f| f.is_empty()).unwrap_or(false) {
            clear_clipboard();
        }
        return finish(ctx);
    }
    let scan_cb = |n: usize| {
        progress.total_files.store(n, Ordering::Relaxed);
    };
    let work = match build_work_list(&sources, &spec.dest, Some(control.cancel_flag()), Some(&scan_cb)) {
        Ok(w) => w,
        Err(e) => {
            if !control.is_cancelled() {
                ctx.fail(&spec.dest, format!("{}: {e}", tr("error while scanning", "errore durante la scansione")));
            }
            return finish(ctx);
        }
    };
    let already = progress.files_done.load(Ordering::Relaxed);
    progress.total_files.store(work.total_files + already, Ordering::Relaxed);
    progress.total_bytes.store(work.total_bytes, Ordering::Relaxed);
    for (path, err) in &work.skipped_links {
        ctx.fail(path, err.clone());
    }

    // 2. Folders
    progress.set_phase(Phase::Copying);
    for dir in &work.dirs {
        if control.is_cancelled() {
            break;
        }
        if let Err(e) = fs::create_dir_all(&dir.dest_path) {
            ctx.fail(&dir.src_path, format!("{} {}: {e}", tr("cannot create the folder", "impossibile creare la cartella"), display_path(&dir.dest_path)));
        }
    }

    let profile = profile_device(&spec.dest);
    let concurrency = profile.concurrency.max(1);
    let rename_mode = is_move && sources.iter().all(|s| same_volume(&ensure_long_path(s), &ensure_long_path(&spec.dest)));

    // Small files grouped by destination folder to avoid NTFS index contention.
    let mut groups: HashMap<PathBuf, Vec<CopyItem>> = HashMap::new();
    for item in work.small_files {
        let key = item.dest_path.parent().map(Path::to_path_buf).unwrap_or_default();
        groups.entry(key).or_default().push(item);
    }
    let small: Vec<Vec<CopyItem>> = groups.into_values().collect();
    let large = work.large_files;

    // Every file in one list, in the order they are taken: large files first,
    // then the small ones folder by folder. The queue shows the ones still
    // waiting and the user can move them; workers always take the first
    // waiting file that suits them, so a moved file is copied when its turn comes.
    let items: Vec<&CopyItem> = large.iter().chain(small.iter().flatten()).collect();
    let n_large = large.len();
    // Destination folder of each small file (its group); large files have none.
    let group_of: Vec<usize> = std::iter::repeat(usize::MAX)
        .take(n_large)
        .chain(small.iter().enumerate().flat_map(|(g, v)| std::iter::repeat(g).take(v.len())))
        .collect();
    progress.set_plan(Some(FilePlan::new(items.iter().map(|i| (i.src_path.clone(), i.size)).collect())));
    let plan = progress.plan().expect("plan just set");
    let next_any = || if control.is_cancelled() { None } else { plan.take(|_| true) };

    // Files that reached their destination and may be deleted at the source (moves).
    let copied: Mutex<Vec<(PathBuf, PathBuf, u64)>> = Mutex::new(Vec::new());
    let record = |item: &CopyItem, dest: PathBuf| {
        if is_move {
            copied.lock().unwrap_or_else(|e| e.into_inner()).push((item.src_path.clone(), dest, item.size));
        }
    };

    if rename_mode {
        while let Some(i) = next_any() {
            rename_one(items[i], &ctx);
        }
    } else if concurrency == 1 {
        // HDD: strictly sequential to avoid head thrashing.
        while let Some(i) = next_any() {
            if let Some(d) = copy_one(items[i], &ctx) {
                record(items[i], d);
            }
        }
    } else {
        // Folders a small-file worker is in: one worker per folder, to avoid
        // NTFS index contention. Locked before the plan, never after.
        let busy: Mutex<HashSet<usize>> = Mutex::new(HashSet::new());
        thread::scope(|s| {
            for _ in 0..concurrency.min(2) {
                s.spawn(|| loop {
                    if control.is_cancelled() {
                        break;
                    }
                    let Some(i) = plan.take(|i| i < n_large) else { break };
                    if let Some(d) = copy_one(items[i], &ctx) {
                        record(items[i], d);
                    }
                });
            }
            for _ in 0..concurrency {
                s.spawn(|| {
                    let mut mine: Option<usize> = None;
                    loop {
                        if control.is_cancelled() {
                            break;
                        }
                        // The first waiting small file in its own folder or in a free one.
                        let i = {
                            let mut b = busy.lock().unwrap_or_else(|e| e.into_inner());
                            let Some(i) = plan.take(|i| i >= n_large && (Some(group_of[i]) == mine || !b.contains(&group_of[i]))) else { break };
                            let g = group_of[i];
                            if mine != Some(g) {
                                if let Some(old) = mine {
                                    b.remove(&old);
                                }
                                b.insert(g);
                                mine = Some(g);
                            }
                            i
                        };
                        if let Some(d) = copy_one(items[i], &ctx) {
                            record(items[i], d);
                        }
                    }
                    if let Some(old) = mine {
                        busy.lock().unwrap_or_else(|e| e.into_inner()).remove(&old);
                    }
                });
            }
        });
    }

    apply_directory_timestamps(&work.dirs);

    // 3. Moves: delete sources only for files verified at the destination.
    if is_move && !control.is_cancelled() {
        progress.set_phase(Phase::Cleaning);
        for (src, dest, size) in copied.into_inner().unwrap_or_else(|e| e.into_inner()) {
            match fs::metadata(&dest) {
                Ok(m) if m.len() == size => {
                    if let Err(e) = fs::remove_file(&src) {
                        clear_readonly(&src);
                        if fs::remove_file(&src).is_err() {
                            ctx.fail(&src, format!("{}: {e}", tr("copied but not deleted from the source", "copiato ma non eliminato dall'origine")));
                        }
                    }
                }
                _ => ctx.fail(&src, tr("check failed: the destination file is missing or has a different size", "verifica fallita: il file di destinazione manca o ha dimensione diversa")),
            }
        }
        // Deepest folders first; folders that still hold skipped files stay.
        let mut dirs: Vec<&CopyItem> = work.dirs.iter().collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.src_path.as_os_str().len()));
        for d in dirs {
            let _ = fs::remove_dir(&d.src_path);
        }
        let ok = ctx.failures.lock().map(|f| f.is_empty()).unwrap_or(false);
        if ok && spec.clear_clipboard {
            clear_clipboard();
        }
    }

    progress.set_current("");
    finish(ctx)
}
