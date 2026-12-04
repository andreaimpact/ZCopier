//! Presets: saved copy / move jobs shown in the File Explorer menu.
//!
//! A preset is an action (copy or move), a destination folder and a position
//! in the queue. Existing files follow the default rule from Settings.
//! The app keeps them in its settings and mirrors the visible ones to
//! `HKCU\Software\Zcopier` `Presets` (REG_MULTI_SZ), which the shell
//! extension reads at every right-click. One string per preset, fields
//! separated by tabs (a tab cannot appear in a Windows path):
//!
//! ```text
//! copy<TAB>now<TAB>E:\Backup<TAB>Copy to Backup
//! move<TAB>top<TAB>\\nas\photos<TAB>Move to NAS
//! ```

use serde::{Deserialize, Serialize};

use crate::model::{JobKind, Position};

/// At most this many presets reach the File Explorer menu.
pub const MAX_IN_MENU: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preset {
    /// Shown in the menu.
    pub name: String,
    pub kind: JobKind,
    pub dest: String,
    pub position: Position,
    /// Hidden presets stay in Settings but not in the menu.
    pub visible: bool,
}

impl Default for Preset {
    fn default() -> Self {
        Preset { name: String::new(), kind: JobKind::Copy, dest: String::new(), position: Position::End, visible: true }
    }
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' || c == '\0' || c == '\r' || c == '\n' { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// The strings written to the registry: visible presets with a destination,
/// in order, at most [`MAX_IN_MENU`].
pub fn registry_lines(presets: &[Preset]) -> Vec<String> {
    presets
        .iter()
        .filter(|p| p.visible && !p.dest.trim().is_empty())
        .take(MAX_IN_MENU)
        .map(|p| {
            let name = clean(&p.name);
            let dest = clean(&p.dest);
            let name = if name.is_empty() { dest.clone() } else { name };
            format!(
                "{}\t{}\t{}\t{}",
                p.kind.as_str(),
                p.position.as_str(),
                dest,
                name
            )
        })
        .collect()
}

/// Reads one registry string back (the shell extension has its own copy of this).
pub fn parse_registry_line(line: &str) -> Option<Preset> {
    let mut f = line.splitn(4, '\t');
    let kind = JobKind::parse(f.next()?)?;
    let position = Position::parse(f.next()?)?;
    let dest = f.next()?.to_string();
    let name = f.next()?.to_string();
    if dest.is_empty() {
        return None;
    }
    Some(Preset { name, kind, dest, position, visible: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, kind: JobKind, dest: &str, position: Position, visible: bool) -> Preset {
        Preset { name: name.into(), kind, dest: dest.into(), position, visible }
    }

    #[test]
    fn registry_roundtrip() {
        let list = vec![
            p("Copy to Backup", JobKind::Copy, r"E:\Backup", Position::Now, true),
            p("Hidden", JobKind::Copy, r"F:\x", Position::End, false),
            p("Move\tto NAS", JobKind::Move, r"\\nas\photos", Position::Top, true),
            p("No destination", JobKind::Move, "  ", Position::Top, true),
        ];
        let lines = registry_lines(&list);
        assert_eq!(lines, vec!["copy\tnow\tE:\\Backup\tCopy to Backup", "move\ttop\t\\\\nas\\photos\tMove to NAS"]);
        let back: Vec<Preset> = lines.iter().filter_map(|l| parse_registry_line(l)).collect();
        assert_eq!(back[0], list[0]);
        assert_eq!(back[1].name, "Move to NAS");
    }

    #[test]
    fn empty_name_falls_back_to_destination_and_menu_is_capped() {
        let list: Vec<Preset> = (0..12).map(|i| p("", JobKind::Copy, &format!(r"D:\{i}"), Position::End, true)).collect();
        let lines = registry_lines(&list);
        assert_eq!(lines.len(), MAX_IN_MENU);
        assert!(lines[0].ends_with("\tD:\\0"));
    }

    #[test]
    fn settings_json_defaults() {
        let p: Preset = serde_json::from_str(r#"{"name":"A","dest":"D:\\A"}"#).unwrap();
        assert_eq!(p.kind, JobKind::Copy);
        assert_eq!(p.position, Position::End);
        assert!(p.visible);
        let json = serde_json::to_string(&Preset { position: Position::Top, ..p }).unwrap();
        assert!(json.contains(r#""position":"top""#), "{json}");
    }
}
