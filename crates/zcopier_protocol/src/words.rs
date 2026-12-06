//! The words the job file and the presets are made of.

/// Copy or move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum JobKind {
    Copy,
    Move,
}

impl JobKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobKind::Copy => "copy",
            JobKind::Move => "move",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "copy" | "copia" => Some(JobKind::Copy),
            "move" | "sposta" => Some(JobKind::Move),
            _ => None,
        }
    }
}

/// Where a new job goes in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Position {
    /// After every other job.
    #[default]
    End,
    /// Ahead of the waiting jobs: starts when a slot frees up.
    Top,
    /// Starts right away, even if other jobs are running.
    Now,
}

impl Position {
    pub fn as_str(&self) -> &'static str {
        match self {
            Position::End => "end",
            Position::Top => "top",
            Position::Now => "now",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "end" => Some(Position::End),
            "top" => Some(Position::Top),
            "now" => Some(Position::Now),
            _ => None,
        }
    }
}

/// What to do when a destination file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum ConflictPolicy {
    /// Ask the user, file by file (with "apply to all").
    #[default]
    Ask,
    /// Keep both: the new file gets a " (2)" style suffix.
    Rename,
    /// Leave the existing file alone.
    Skip,
    /// Always replace the existing file.
    Overwrite,
    /// Replace only when the source is newer than the existing file.
    OverwriteIfNewer,
}

impl ConflictPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            ConflictPolicy::Ask => "ask",
            ConflictPolicy::Rename => "rename",
            ConflictPolicy::Skip => "skip",
            ConflictPolicy::Overwrite => "overwrite",
            ConflictPolicy::OverwriteIfNewer => "overwrite-if-newer",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ask" => Some(ConflictPolicy::Ask),
            "rename" => Some(ConflictPolicy::Rename),
            "skip" => Some(ConflictPolicy::Skip),
            "overwrite" => Some(ConflictPolicy::Overwrite),
            "overwrite-if-newer" | "newer" => Some(ConflictPolicy::OverwriteIfNewer),
            _ => None,
        }
    }
}

/// At most this many characters in a job's name.
pub const NAME_MAX: usize = 120;

/// A job name as it is kept: one line, no control characters, spaces
/// trimmed, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> String {
    let one_line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    one_line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_read_back() {
        for k in [JobKind::Copy, JobKind::Move] {
            assert_eq!(JobKind::parse(k.as_str()), Some(k));
        }
        for p in [Position::End, Position::Top, Position::Now] {
            assert_eq!(Position::parse(p.as_str()), Some(p));
        }
        for c in [
            ConflictPolicy::Ask,
            ConflictPolicy::Rename,
            ConflictPolicy::Skip,
            ConflictPolicy::Overwrite,
            ConflictPolicy::OverwriteIfNewer,
        ] {
            assert_eq!(ConflictPolicy::parse(c.as_str()), Some(c));
        }
        assert_eq!(JobKind::parse("Sposta"), Some(JobKind::Move));
        assert_eq!(ConflictPolicy::parse("newer"), Some(ConflictPolicy::OverwriteIfNewer));
    }

    #[test]
    fn names_are_one_clean_line() {
        assert_eq!(clean_name("  Holiday\n\tphotos  "), "Holiday photos");
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), NAME_MAX);
    }
}
