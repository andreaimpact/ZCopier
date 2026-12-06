//! The job file: how the extension hands a job to the app.
//!
//! The extension writes a small UTF-8 text file and starts
//! `zcopier.exe --job <file>`, so that thousands of selected files never hit
//! the 32K command-line limit. Format, one `key=value` per line:
//!
//! ```text
//! zcopier-job 1
//! op=copy            (copy | move)
//! dest=D:\Backup     (omit together with ask-dest=1 to let the app ask)
//! ask-dest=1         (optional)
//! conflict=rename    (optional: ask | rename | skip | overwrite | overwrite-if-newer)
//! clear-clipboard=1  (optional: empty the clipboard after a clean move)
//! position=top       (optional: end (default) | top = run next | now = start right away)
//! name=Photos to NAS (optional: the job's name in the queue, e.g. a preset's)
//! src=C:\a.txt       (one line per source)
//! ```
//!
//! Unknown keys are ignored, so an extension newer than the app still works.

use std::fmt;
use std::path::PathBuf;

use crate::{clean_name, ConflictPolicy, JobKind, Position};

pub const HEADER: &str = "zcopier-job 1";

/// A job as the job file (or the command line) asks for it, before the
/// destination is known for sure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobFile {
    pub kind: JobKind,
    pub sources: Vec<PathBuf>,
    /// `None` means: ask the user for a destination folder.
    pub dest: Option<PathBuf>,
    /// `None`: the default rule from Settings.
    pub conflict: Option<ConflictPolicy>,
    pub clear_clipboard: bool,
    /// Where the job goes in the queue.
    pub position: Position,
    /// The job's name (a preset's); empty: named after its sources.
    pub name: String,
}

/// Why a job file could not be read. The app words it for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobFileError {
    /// The first line is not [`HEADER`].
    NotAJobFile,
    /// A line without `=`.
    BadLine(String),
    /// No `op=`.
    NoOperation,
    /// `op=` is neither copy nor move.
    UnknownOperation(String),
    /// `conflict=` names no rule.
    UnknownConflict(String),
    /// No `src=`.
    NoSources,
    /// Neither `dest=` nor `ask-dest=1`.
    NoDestination,
}

impl fmt::Display for JobFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JobFileError::NotAJobFile => write!(f, "not a Zcopier job file"),
            JobFileError::BadLine(l) => write!(f, "invalid line: {l}"),
            JobFileError::NoOperation => write!(f, "no operation (op=)"),
            JobFileError::UnknownOperation(v) => write!(f, "unknown operation: {v}"),
            JobFileError::UnknownConflict(v) => write!(f, "unknown rule for existing files: {v}"),
            JobFileError::NoSources => write!(f, "no source files"),
            JobFileError::NoDestination => write!(f, "no destination (dest=)"),
        }
    }
}

impl JobFile {
    /// The file's text.
    pub fn write(&self) -> String {
        let mut out = String::new();
        out.push_str(HEADER);
        out.push('\n');
        out.push_str(&format!("op={}\n", self.kind.as_str()));
        match &self.dest {
            Some(d) => out.push_str(&format!("dest={}\n", d.display())),
            None => out.push_str("ask-dest=1\n"),
        }
        if let Some(c) = self.conflict {
            out.push_str(&format!("conflict={}\n", c.as_str()));
        }
        if self.clear_clipboard {
            out.push_str("clear-clipboard=1\n");
        }
        if self.position != Position::End {
            out.push_str(&format!("position={}\n", self.position.as_str()));
        }
        let name = clean_name(&self.name);
        if !name.is_empty() {
            out.push_str(&format!("name={name}\n"));
        }
        for s in &self.sources {
            out.push_str(&format!("src={}\n", s.display()));
        }
        out
    }

    /// Reads a file's text (a byte-order mark and CRLF line ends are fine).
    pub fn parse(text: &str) -> Result<JobFile, JobFileError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut lines = text.lines();
        match lines.next() {
            Some(h) if h.trim() == HEADER => {}
            _ => return Err(JobFileError::NotAJobFile),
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
                return Err(JobFileError::BadLine(line.to_string()));
            };
            match key.trim() {
                "op" => kind = Some(JobKind::parse(value).ok_or_else(|| JobFileError::UnknownOperation(value.to_string()))?),
                "dest" => dest = Some(PathBuf::from(value)),
                "ask-dest" => ask_dest = value.trim() == "1",
                "conflict" => {
                    conflict = Some(ConflictPolicy::parse(value).ok_or_else(|| JobFileError::UnknownConflict(value.to_string()))?)
                }
                "clear-clipboard" => clear_clipboard = value.trim() == "1",
                "position" => position = Position::parse(value).unwrap_or(Position::End),
                "name" => name = clean_name(value),
                "src" => sources.push(PathBuf::from(value)),
                _ => {}
            }
        }
        let kind = kind.ok_or(JobFileError::NoOperation)?;
        if sources.is_empty() {
            return Err(JobFileError::NoSources);
        }
        if ask_dest {
            dest = None;
        } else if dest.is_none() {
            return Err(JobFileError::NoDestination);
        }
        Ok(JobFile { kind, sources, dest, conflict, clear_clipboard, position, name })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> JobFile {
        JobFile {
            kind: JobKind::Move,
            sources: vec![PathBuf::from(r"C:\a b\x.txt"), PathBuf::from(r"C:\dir=odd")],
            dest: Some(PathBuf::from(r"D:\dest")),
            conflict: Some(ConflictPolicy::Skip),
            clear_clipboard: true,
            position: Position::Now,
            name: "Photos to NAS".into(),
        }
    }

    #[test]
    fn a_job_reads_back() {
        assert_eq!(JobFile::parse(&job().write()), Ok(job()));
        let ask = JobFile { dest: None, conflict: None, clear_clipboard: false, position: Position::End, name: String::new(), ..job() };
        assert_eq!(ask.write(), "zcopier-job 1\nop=move\nask-dest=1\nsrc=C:\\a b\\x.txt\nsrc=C:\\dir=odd\n");
        assert_eq!(JobFile::parse(&ask.write()), Ok(ask));
    }

    #[test]
    fn names_are_written_on_one_line() {
        let j = JobFile { name: "Two\r\nlines".into(), ..job() };
        assert!(j.write().contains("name=Two lines\n"));
        assert_eq!(JobFile::parse(&j.write()).unwrap().name, "Two lines");
    }

    #[test]
    fn this_format_is_what_older_versions_wrote() {
        // As the 0.6 extension wrote it, with CRLF and a byte-order mark.
        let t = "\u{feff}zcopier-job 1\r\nop=copy\r\ndest=E:\\Backup\r\nposition=top\r\nname=Backup\r\nsrc=C:\\x\r\nfuture-key=1\r\n";
        let j = JobFile::parse(t).unwrap();
        assert_eq!((j.kind, j.dest, j.position, j.name.as_str()), (JobKind::Copy, Some(PathBuf::from(r"E:\Backup")), Position::Top, "Backup"));
        assert_eq!(j.sources, vec![PathBuf::from(r"C:\x")]);
    }

    #[test]
    fn what_is_wrong_with_a_bad_file() {
        use JobFileError::*;
        let cases = [
            ("hello", NotAJobFile),
            ("zcopier-job 1\nsrc=a\ndest=b\n", NoOperation),
            ("zcopier-job 1\nop=zip\n", UnknownOperation("zip".into())),
            ("zcopier-job 1\nop=copy\nconflict=maybe\n", UnknownConflict("maybe".into())),
            ("zcopier-job 1\nop=copy\ndest=D:\\\n", NoSources),
            ("zcopier-job 1\nop=copy\nsrc=a\n", NoDestination),
            ("zcopier-job 1\nop copy\n", BadLine("op copy".into())),
        ];
        for (text, want) in cases {
            assert_eq!(JobFile::parse(text), Err(want), "{text:?}");
        }
    }
}
