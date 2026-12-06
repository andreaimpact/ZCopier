//! Presets: saved copy / move jobs shown in the File Explorer menu.
//!
//! A preset is an action (copy or move), a destination folder and a position
//! in the queue. Existing files follow the default rule from Settings.
//! The app keeps them in its settings and mirrors the visible ones to the
//! registry, which the shell extension reads at every right-click; that
//! format is `zcopier_protocol::preset`.

use serde::{Deserialize, Serialize};

use crate::model::{JobKind, Position};

pub use zcopier_protocol::preset::{MenuPreset, MAX_IN_MENU};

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

/// The File Explorer menu's entries: the visible presets with a
/// destination, in order, at most [`MAX_IN_MENU`]. The shell extension
/// reads them from the registry (`zcopier_protocol::registry::set_presets`).
pub fn menu_entries(presets: &[Preset]) -> Vec<MenuPreset> {
    presets
        .iter()
        .filter(|p| p.visible)
        .filter_map(|p| MenuPreset::new(p.kind, p.position, &p.dest, &p.name))
        .take(MAX_IN_MENU)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, kind: JobKind, dest: &str, position: Position, visible: bool) -> Preset {
        Preset { name: name.into(), kind, dest: dest.into(), position, visible }
    }

    #[test]
    fn visible_presets_with_a_destination_reach_the_menu() {
        let list = vec![
            p("Copy to Backup", JobKind::Copy, r"E:\Backup", Position::Now, true),
            p("Hidden", JobKind::Copy, r"F:\x", Position::End, false),
            p("Move\tto NAS", JobKind::Move, r"\\nas\photos", Position::Top, true),
            p("No destination", JobKind::Move, "  ", Position::Top, true),
        ];
        let lines: Vec<String> = menu_entries(&list).iter().map(MenuPreset::to_line).collect();
        assert_eq!(lines, vec!["copy\tnow\tE:\\Backup\tCopy to Backup", "move\ttop\t\\\\nas\\photos\tMove to NAS"]);
    }

    #[test]
    fn empty_name_falls_back_to_destination_and_menu_is_capped() {
        let list: Vec<Preset> = (0..12).map(|i| p("", JobKind::Copy, &format!(r"D:\{i}"), Position::End, true)).collect();
        let menu = menu_entries(&list);
        assert_eq!(menu.len(), MAX_IN_MENU);
        assert_eq!(menu[0].name, "D:\\0");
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
