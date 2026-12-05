//! Job requests coming from outside the app: command-line arguments and job files.
//!
//! The shell extension writes a small UTF-8 text file and starts
//! `zcopier.exe --job <file>`, so that thousands of selected files never hit
//! the 32K command-line limit. Format, one `key=value` per line:
//!
//! ```text
//! zcopier-job 1
//! op=copy            (copy | move)
//! dest=D:\Backup     (omit together with ask-dest=1 to let the app ask)
//! ask-dest=1         (optional)
//! conflict=rename    (optional: rename | skip | overwrite | overwrite-if-newer)
//! clear-clipboard=1  (optional: empty the clipboard after a clean move)
//! position=top       (optional: end (default) | top = run next | now = start right away)
//! name=Photos to NAS (optional: the job's name in the queue, e.g. a preset's)
//! src=C:\a.txt       (one line per source)
//! ```

use std::path::{Path, PathBuf};

use crate::model::{ConflictPolicy, JobKind, JobSpec, Position};

pub const HEADER: &str = "zcopier-job 1";

/// A job request before the destination is known for sure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRequest {
    pub kind: JobKind,
    pub sources: Vec<PathBuf>,
    /// `None` means: ask the user for a destination folder.
    pub dest: Option<PathBuf>,
    pub conflict: Option<ConflictPolicy>,
    pub clear_clipboard: bool,
    /// Where the job goes in the queue.
    pub position: Position,
    /// The job's name (a preset's); empty: named after its sources.
    pub name: String,
}

impl JobRequest {
    pub fn into_spec(self, dest: PathBuf, default_conflict: ConflictPolicy) -> JobSpec {
        JobSpec {
            kind: self.kind,
            sources: self.sources,
            dest,
            conflict: self.conflict.unwrap_or(default_conflict),
            clear_clipboard: self.clear_clipboard,
            name: self.name,
        }
    }
}

pub fn parse_job_text(text: &str) -> Result<JobRequest, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    match lines.next() {
        Some(h) if h.trim() == HEADER => {}
        _ => return Err("file di job non valido (intestazione mancante)".into()),
    }
    let mut kind = None;
    let mut dest = None;
    let mut ask_dest = false;
    let mut conflict = None;
    let mut clear_clipboard = false;
    let mut position = Position::End;
    let mut name = String::new();
    let mut sources = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("invalid line: {line}"));
        };
        match key.trim() {
            "op" => kind = Some(JobKind::parse(value).ok_or_else(|| format!("operazione sconosciuta: {value}"))?),
            "dest" => dest = Some(PathBuf::from(value)),
            "ask-dest" => ask_dest = value.trim() == "1",
            "conflict" => {
                conflict = Some(ConflictPolicy::parse(value).ok_or_else(|| format!("regola conflitti sconosciuta: {value}"))?)
            }
            "clear-clipboard" => clear_clipboard = value.trim() == "1",
            "position" => position = Position::parse(value).unwrap_or(Position::End),
            "name" => name = crate::model::clean_name(value),
            "src" => sources.push(PathBuf::from(value)),
            _ => {} // unknown keys are ignored so newer shell extensions keep working
        }
    }
    let kind = kind.ok_or("operazione mancante (op=)")?;
    if sources.is_empty() {
        return Err("no source files".into());
    }
    if ask_dest {
        dest = None;
    } else if dest.is_none() {
        return Err("destinazione mancante (dest=)".into());
    }
    Ok(JobRequest { kind, sources, dest, conflict, clear_clipboard, position, name })
}

pub fn write_job_text(req: &JobRequest) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    out.push_str(&format!("op={}\n", req.kind.as_str()));
    match &req.dest {
        Some(d) => out.push_str(&format!("dest={}\n", d.display())),
        None => out.push_str("ask-dest=1\n"),
    }
    if let Some(c) = req.conflict {
        out.push_str(&format!("conflict={}\n", c.as_str()));
    }
    if req.clear_clipboard {
        out.push_str("clear-clipboard=1\n");
    }
    if req.position != Position::End {
        out.push_str(&format!("position={}\n", req.position.as_str()));
    }
    if !req.name.is_empty() {
        out.push_str(&format!("name={}\n", crate::model::clean_name(&req.name)));
    }
    for s in &req.sources {
        out.push_str(&format!("src={}\n", s.display()));
    }
    out
}

/// Reads a job file and deletes it (job files are one-shot).
pub fn read_job_file(path: &Path) -> Result<JobRequest, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let _ = std::fs::remove_file(path);
    parse_job_text(&text)
}

/// Parses the app's command line (without the program name).
///
/// Accepted forms:
/// * `--job <file>`
/// * `copy|move [--conflict X] [--ask-dest] [--top|--now] <sources...> [<dest>]`
/// * `--minimized` (start hidden; handled by the app, ignored here)
///
/// Unknown flags (for example ones Tauri or Windows add) are ignored.
/// Returns an empty list when the app is just being opened.
pub fn parse_args<I, S>(args: I) -> Result<Vec<JobRequest>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args.into_iter().map(|a| a.as_ref().to_string()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--job" {
            let f = args.get(i + 1).ok_or("--job needs a file")?;
            out.push(read_job_file(Path::new(f))?);
            i += 2;
            continue;
        }
        if let Some(kind) = JobKind::parse(a) {
            let mut conflict = None;
            let mut ask_dest = false;
            let mut position = Position::End;
            let mut paths = Vec::new();
            i += 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--conflict" => {
                        let v = args.get(i + 1).ok_or("--conflict needs a value")?;
                        conflict = Some(ConflictPolicy::parse(v).ok_or_else(|| format!("regola conflitti sconosciuta: {v}"))?);
                        i += 2;
                    }
                    "--ask-dest" => {
                        ask_dest = true;
                        i += 1;
                    }
                    "--top" => {
                        position = Position::Top;
                        i += 1;
                    }
                    "--now" => {
                        position = Position::Now;
                        i += 1;
                    }
                    s if s.starts_with("--") => i += 1,
                    s => {
                        paths.push(PathBuf::from(s));
                        i += 1;
                    }
                }
            }
            let dest = if ask_dest { None } else { paths.pop() };
            if paths.is_empty() {
                return Err(format!("uso: zcopier {} <sorgenti...> <destinazione>", kind.as_str()));
            }
            out.push(JobRequest { kind, sources: paths, dest, conflict, clear_clipboard: false, position, name: String::new() });
            continue;
        }
        i += 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_text_roundtrip() {
        let req = JobRequest {
            kind: JobKind::Move,
            sources: vec![PathBuf::from(r"C:\a b\x.txt"), PathBuf::from(r"C:\dir=strano")],
            dest: Some(PathBuf::from(r"D:\dest")),
            conflict: Some(ConflictPolicy::Skip),
            clear_clipboard: true,
            position: Position::Now,
            name: "Photos to NAS".into(),
        };
        assert_eq!(parse_job_text(&write_job_text(&req)).unwrap(), req);
    }

    #[test]
    fn job_text_ask_dest_and_crlf() {
        let t = "zcopier-job 1\r\nop=copy\r\nask-dest=1\r\nsrc=C:\\x\r\n";
        let r = parse_job_text(t).unwrap();
        assert_eq!(r.dest, None);
        assert_eq!(r.sources, vec![PathBuf::from(r"C:\x")]);
    }

    #[test]
    fn job_text_errors() {
        assert!(parse_job_text("ciao").is_err());
        assert!(parse_job_text("zcopier-job 1\nop=copy\ndest=D:\\\n").is_err());
        assert!(parse_job_text("zcopier-job 1\nop=copy\nsrc=a\n").is_err());
    }

    #[test]
    fn args_forms() {
        assert!(parse_args(Vec::<String>::new()).unwrap().is_empty());
        let r = parse_args(["copy", "a", "b", "D:\\d"]).unwrap();
        assert_eq!(r[0].sources.len(), 2);
        assert_eq!(r[0].dest, Some(PathBuf::from("D:\\d")));
        let r = parse_args(["move", "--ask-dest", "--top", "--conflict", "skip", "a"]).unwrap();
        assert_eq!(r[0].kind, JobKind::Move);
        assert_eq!(r[0].position, Position::Top);
        assert!(parse_args(["--minimized"]).unwrap().is_empty());
        assert_eq!(r[0].dest, None);
        assert_eq!(r[0].conflict, Some(ConflictPolicy::Skip));
        assert!(parse_args(["copy", "solo"]).is_err());
    }

    #[test]
    fn args_job_file_is_consumed() {
        let dir = std::env::temp_dir().join(format!("zcj-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("j.zcj");
        std::fs::write(&f, "zcopier-job 1\nop=copy\ndest=/tmp/d\nsrc=/tmp/s\n").unwrap();
        let r = parse_args(["--job", f.to_str().unwrap()]).unwrap();
        assert_eq!(r.len(), 1);
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
