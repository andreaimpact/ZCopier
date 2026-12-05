//! End-to-end tests of the copy engine on a real Windows file system.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use zcopier_core::engine::{run_job, WindowsEngine};
use zcopier_core::model::*;
use zcopier_core::queue::Queue;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("zcopier-test-{name}-{stamp}"));
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(p: &Path, content: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn spec(kind: JobKind, sources: Vec<PathBuf>, dest: &Path, conflict: ConflictPolicy) -> JobSpec {
    JobSpec { kind, sources, dest: dest.to_path_buf(), conflict, clear_clipboard: false, name: String::new() }
}

fn run(spec: &JobSpec) -> (JobOutcome, LiveProgress) {
    let control = JobControl::new();
    let progress = LiveProgress::new();
    let out = run_job(spec, &control, &progress);
    (out, progress)
}

#[test]
fn copies_a_tree_with_progress() {
    let t = TempDir::new("copy");
    let src = t.path().join("src");
    write(&src.join("a.txt"), b"hello");
    write(&src.join("sub/b.bin"), &vec![7u8; 2_000_000]);
    write(&src.join("sub/deeper/c.txt"), b"");
    let dest = t.path().join("dest");

    let (out, p) = run(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Rename));
    assert!(out.failures.is_empty(), "{:?}", out.failures);
    assert_eq!(fs::read(dest.join("src/a.txt")).unwrap(), b"hello");
    assert_eq!(fs::metadata(dest.join("src/sub/b.bin")).unwrap().len(), 2_000_000);
    assert!(dest.join("src/sub/deeper/c.txt").exists());
    assert!(src.join("a.txt").exists(), "copy must keep the source");
    assert_eq!(p.files_done.load(Ordering::SeqCst), 3);
    assert_eq!(p.bytes_done.load(Ordering::SeqCst), 2_000_005);
}

#[test]
fn conflict_rules() {
    let t = TempDir::new("conflict");
    let src = t.path().join("f.txt");
    write(&src, b"new");
    let dest = t.path().join("d");
    write(&dest.join("f.txt"), b"old");

    let (out, p) = run(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Skip));
    assert!(out.failures.is_empty());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"old");
    assert_eq!(p.files_skipped.load(Ordering::SeqCst), 1);

    let (out, _) = run(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Rename));
    assert!(out.failures.is_empty());
    assert_eq!(fs::read(dest.join("f (2).txt")).unwrap(), b"new");

    let (out, _) = run(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Overwrite));
    assert!(out.failures.is_empty());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"new");

    // Destination now newer than the source: "if newer" must skip.
    thread::sleep(Duration::from_millis(50));
    write(&dest.join("f.txt"), b"newest");
    let (out, p) = run(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::OverwriteIfNewer));
    assert!(out.failures.is_empty());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"newest");
    assert_eq!(p.files_skipped.load(Ordering::SeqCst), 1);
}

#[test]
fn ask_uses_the_answer_and_apply_to_all() {
    let t = TempDir::new("ask");
    let src = t.path().join("s");
    write(&src.join("a.txt"), b"new-a");
    write(&src.join("b.txt"), b"new-b");
    let dest = t.path().join("d");
    write(&dest.join("s/a.txt"), b"old-a");
    write(&dest.join("s/b.txt"), b"old-b");

    let control = JobControl::new();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = asked.clone();
    control.set_resolver(Some(std::sync::Arc::new(move |q: &ConflictQuestion| {
        counter.fetch_add(1, Ordering::SeqCst);
        assert!(q.dest.ends_with("a.txt") || q.dest.ends_with("b.txt"));
        assert_eq!(q.dest_size, 5);
        Some(ConflictAnswer { choice: ConflictPolicy::Overwrite, apply_to_all: true })
    })));
    let progress = LiveProgress::new();
    let out = run_job(&spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Ask), &control, &progress);
    assert!(out.failures.is_empty(), "{:?}", out.failures);
    assert_eq!(asked.load(Ordering::SeqCst), 1, "apply to all: asked only once");
    assert_eq!(fs::read(dest.join("s/a.txt")).unwrap(), b"new-a");
    assert_eq!(fs::read(dest.join("s/b.txt")).unwrap(), b"new-b");
}

#[test]
fn move_same_volume_renames_whole_folder() {
    let t = TempDir::new("move");
    let src = t.path().join("folder");
    write(&src.join("x/y.txt"), b"y");
    let dest = t.path().join("target");

    let (out, _) = run(&spec(JobKind::Move, vec![src.clone()], &dest, ConflictPolicy::Rename));
    assert!(out.failures.is_empty(), "{:?}", out.failures);
    assert!(!src.exists());
    assert_eq!(fs::read(dest.join("folder/x/y.txt")).unwrap(), b"y");
}

#[test]
fn move_merges_into_existing_folder_and_keeps_skipped() {
    let t = TempDir::new("merge");
    let src = t.path().join("m");
    write(&src.join("keep.txt"), b"src");
    write(&src.join("go.txt"), b"go");
    let dest = t.path().join("d");
    write(&dest.join("m/keep.txt"), b"dest");

    let (out, _) = run(&spec(JobKind::Move, vec![src.clone()], &dest, ConflictPolicy::Skip));
    assert!(out.failures.is_empty(), "{:?}", out.failures);
    assert_eq!(fs::read(dest.join("m/go.txt")).unwrap(), b"go");
    assert_eq!(fs::read(dest.join("m/keep.txt")).unwrap(), b"dest");
    assert!(!src.join("go.txt").exists());
    assert!(src.join("keep.txt").exists(), "a skipped file must stay at the source");
}

#[test]
fn move_onto_itself_is_a_no_op() {
    let t = TempDir::new("self");
    let f = t.path().join("same.txt");
    write(&f, b"1");
    let (out, _) = run(&spec(JobKind::Move, vec![f.clone()], t.path(), ConflictPolicy::Rename));
    assert!(out.failures.is_empty(), "{:?}", out.failures);
    assert_eq!(fs::read(&f).unwrap(), b"1");
    assert_eq!(fs::read_dir(t.path()).unwrap().count(), 1);
}

#[test]
fn pause_and_cancel_through_the_queue() {
    let t = TempDir::new("queue");
    let src = t.path().join("big");
    for i in 0..100 {
        write(&src.join(format!("f{i}.bin")), &vec![1u8; 4_000_000]);
    }
    let dest = t.path().join("out");
    let q = Queue::new(WindowsEngine);
    let id = q.add(spec(JobKind::Copy, vec![src.clone()], &dest, ConflictPolicy::Rename));

    let status = |q: &Queue| q.snapshot().jobs.iter().find(|j| j.id == id).map(|j| (j.status, j.bytes_done));
    for _ in 0..500 {
        if matches!(status(&q), Some((JobStatus::Running, b)) if b > 0) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(q.pause(id));
    thread::sleep(Duration::from_millis(300));
    let (_, frozen) = status(&q).unwrap();
    thread::sleep(Duration::from_millis(300));
    let (st, later) = status(&q).unwrap();
    assert_eq!(st, JobStatus::Paused);
    assert_eq!(frozen, later, "no bytes may move while paused");

    assert!(q.cancel(id));
    for _ in 0..500 {
        if status(&q).map(|s| s.0) == Some(JobStatus::Cancelled) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(status(&q).map(|s| s.0), Some(JobStatus::Cancelled));
}
