//! A preset as File Explorer's menu sees it.
//!
//! The app mirrors the visible presets to `HKCU\Software\Zcopier` `Presets`
//! (REG_MULTI_SZ), one string each, fields separated by tabs (a tab cannot
//! appear in a Windows path):
//!
//! ```text
//! copy<TAB>now<TAB>E:\Backup<TAB>Copy to Backup
//! move<TAB>top<TAB>\\nas\photos<TAB>Move to NAS
//! ```

use crate::{JobKind, Position};

/// At most this many presets reach the File Explorer menu.
pub const MAX_IN_MENU: usize = 8;

/// One entry of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPreset {
    pub kind: JobKind,
    pub position: Position,
    pub dest: String,
    /// The menu text. The app writes the destination when the preset has no name.
    pub name: String,
}

impl MenuPreset {
    /// A menu entry, with tabs and line breaks taken out of its text and an
    /// empty name replaced by the destination. `None` without a destination.
    pub fn new(kind: JobKind, position: Position, dest: &str, name: &str) -> Option<Self> {
        let dest = one_field(dest);
        if dest.is_empty() {
            return None;
        }
        let name = one_field(name);
        let name = if name.is_empty() { dest.clone() } else { name };
        Some(MenuPreset { kind, position, dest, name })
    }

    /// The job's name in the queue: the preset's, or none (named after its
    /// sources) when the menu shows its destination in place of a name.
    pub fn job_name(&self) -> &str {
        if self.name == self.dest { "" } else { &self.name }
    }

    /// The registry string.
    pub fn to_line(&self) -> String {
        format!("{}\t{}\t{}\t{}", self.kind.as_str(), self.position.as_str(), one_field(&self.dest), one_field(&self.name))
    }

    /// Reads a registry string back; `None` if it is not one.
    pub fn parse(line: &str) -> Option<Self> {
        let mut f = line.splitn(4, '\t');
        let kind = JobKind::parse(f.next()?)?;
        let position = Position::parse(f.next()?)?;
        let dest = f.next()?.to_string();
        let name = f.next()?.to_string();
        if dest.is_empty() {
            return None;
        }
        Some(MenuPreset { kind, position, dest, name })
    }
}

fn one_field(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\0' | '\r' | '\n') { ' ' } else { c }).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_read_back() {
        let p = MenuPreset::new(JobKind::Move, Position::Top, r"\\nas\photos", "Move\tto NAS").unwrap();
        assert_eq!(p.to_line(), "move\ttop\t\\\\nas\\photos\tMove to NAS");
        assert_eq!(MenuPreset::parse(&p.to_line()), Some(p.clone()));
        assert_eq!(p.job_name(), "Move to NAS");
    }

    #[test]
    fn no_name_shows_the_destination_and_names_the_job_after_its_sources() {
        let p = MenuPreset::new(JobKind::Copy, Position::End, r" D:\x ", "  ").unwrap();
        assert_eq!((p.dest.as_str(), p.name.as_str(), p.job_name()), (r"D:\x", r"D:\x", ""));
        assert_eq!(MenuPreset::new(JobKind::Copy, Position::End, "  ", "A"), None);
    }

    #[test]
    fn this_format_is_what_older_versions_wrote() {
        // Written by 0.4 to 0.6: the menu must keep reading it after an update.
        let p = MenuPreset::parse("copy\tnow\tE:\\Backup\tCopy to Backup").unwrap();
        assert_eq!((p.kind, p.position, p.dest.as_str(), p.name.as_str()), (JobKind::Copy, Position::Now, r"E:\Backup", "Copy to Backup"));
        for bad in ["", "copy", "zip\tnow\tE:\\\tx", "copy\tsoon\tE:\\\tx", "copy\tnow\t\tx", "copy\tnow\tE:\\"] {
            assert_eq!(MenuPreset::parse(bad), None, "{bad:?}");
        }
    }
}
