//! Job requests coming from outside the app: command-line arguments and job
//! files. The job file's format belongs to `zcopier_protocol::jobfile`,
//! shared with the shell extension that writes it.

use std::path::{Path, PathBuf};

use crate::i18n::tr;
use crate::model::{ConflictPolicy, JobKind, JobSpec, Position};
use zcopier_protocol::jobfile::{JobFile, JobFileError};

pub use zcopier_protocol::jobfile::HEADER;

/// A job request before the destination is known for sure.
pub type JobRequest = JobFile;

impl JobSpec {
    /// The job a request asks for, going to `dest`, with the default rule for
    /// existing files when the request names none.
    pub fn from_request(req: JobRequest, dest: PathBuf, default_conflict: ConflictPolicy) -> JobSpec {
        JobSpec {
            kind: req.kind,
            sources: req.sources,
            dest,
            conflict: req.conflict.unwrap_or(default_conflict),
            clear_clipboard: req.clear_clipboard,
            name: req.name,
        }
    }
}

/// What went wrong with a job file, in the interface language.
pub fn describe(e: &JobFileError) -> String {
    match e {
        JobFileError::NotAJobFile => tr("This is not a Zcopier job file.", "Questo non è un file di job di Zcopier.").into(),
        JobFileError::BadLine(l) => format!("{} {l}", tr("Invalid line in the job file:", "Riga non valida nel file di job:")),
        JobFileError::NoOperation => tr("The job file does not say whether to copy or move.", "Il file di job non dice se copiare o spostare.").into(),
        JobFileError::UnknownOperation(v) => format!("{} {v}", tr("Unknown operation in the job file:", "Operazione sconosciuta nel file di job:")),
        JobFileError::UnknownConflict(v) => format!("{} {v}", tr("Unknown rule for existing files:", "Regola sconosciuta per i file esistenti:")),
        JobFileError::NoSources => tr("The job file lists no files to copy.", "Il file di job non elenca file da copiare.").into(),
        JobFileError::NoDestination => tr("The job file has no destination.", "Il file di job non ha una destinazione.").into(),
    }
}

pub fn parse_job_text(text: &str) -> Result<JobRequest, String> {
    JobFile::parse(text).map_err(|e| describe(&e))
}

pub fn write_job_text(req: &JobRequest) -> String {
    req.write()
}

/// Reads a job file and deletes it (job files are one-shot).
pub fn read_job_file(path: &Path) -> Result<JobRequest, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{} {}: {e}", tr("Cannot read", "Non riesco a leggere"), path.display()))?;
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
                        conflict = Some(ConflictPolicy::parse(v).ok_or_else(|| describe(&JobFileError::UnknownConflict(v.clone())))?);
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
                return Err(format!("{} zcopier {} <sources...> <destination>", tr("Usage:", "Uso:"), kind.as_str()));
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
