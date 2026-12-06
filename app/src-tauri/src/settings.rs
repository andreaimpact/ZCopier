//! The app's settings: what Settings shows, kept in `settings.json` in the
//! app's config folder, and the one place that puts them into effect.

use std::path::Path;

use serde::{Deserialize, Serialize};
use zcopier_core::i18n::{self, tr};
use zcopier_core::model::ConflictPolicy;
use zcopier_core::presets::Preset;
use zcopier_core::queue::Queue;

use crate::finish::FinishAction;
use crate::shell;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub default_conflict: ConflictPolicy,
    pub max_parallel: usize,
    /// Closing the window hides it in the notification area instead of quitting.
    pub close_to_tray: bool,
    /// Jobs on disks no running job uses start right away, in parallel.
    pub parallel_by_disk: bool,
    /// The small window: whole-queue bar, current job, collapsible queue.
    pub compact: bool,
    /// Always open in the compact view, whatever view was used last.
    pub start_compact: bool,
    /// Look for a new Zcopier release when the app starts.
    pub check_updates: bool,
    /// Interface language: "auto" (Windows display language), "en" or "it".
    pub language: String,
    /// Colors: "auto" (follows Windows), "light" or "dark".
    pub theme: String,
    /// Draw the transfer speed as a graph behind the progress bars.
    pub speed_graph: bool,
    /// How the whole-queue bar looks: "graph" (speed graph, when `speed_graph`
    /// is on) or "bar" (a plain, thick bar).
    pub queue_bar: String,
    /// What to do when a copy starts (a job runs while the queue was idle).
    pub on_start: FinishAction,
    /// What to do when the queue has finished its work.
    pub on_finish: FinishAction,
    /// The same when some files could not be transferred ("nothing" counts as "notify").
    pub on_finish_errors: FinishAction,
    /// Saved jobs shown in the File Explorer menu (Settings → Presets).
    pub presets: Vec<Preset>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { default_conflict: ConflictPolicy::Ask, max_parallel: 1, close_to_tray: true, parallel_by_disk: false, compact: false, start_compact: false, check_updates: true, language: "auto".into(), theme: "auto".into(), speed_graph: true, queue_bar: "graph".into(), on_start: FinishAction::Notify, on_finish: FinishAction::Notify, on_finish_errors: FinishAction::Open, presets: Vec::new() }
    }
}


impl Settings {
    /// The settings saved at `path`; the defaults when there is no file, or
    /// one that cannot be read. Fields a file lacks take their default.
    pub fn load(path: Option<&Path>) -> Settings {
        path.and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Settings::from_json(&t)).unwrap_or_default()
    }

    fn from_json(text: &str) -> Settings {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("{}: {e}", tr("could not save the settings", "impossibile salvare le impostazioni")))
    }

    /// Puts the settings into effect: the queue's limits, the interface
    /// language, and what the File Explorer extension reads from the registry
    /// (its language and the presets in its menu). At startup and at every save.
    pub fn apply(&self, queue: &Queue) {
        queue.set_max_parallel(self.max_parallel);
        queue.set_parallel_by_disk(self.parallel_by_disk);
        i18n::set(i18n::resolve(&self.language));
        shell::set_language(&self.language);
        shell::set_presets(&self.presets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_take_their_default() {
        let s = Settings::from_json(r#"{"maxParallel":3,"language":"it"}"#);
        assert_eq!((s.max_parallel, s.language.as_str()), (3, "it"));
        assert_eq!(s.queue_bar, "graph");
        assert_eq!(s.on_finish_errors, FinishAction::Open);
        assert!(s.close_to_tray);
    }

    #[test]
    fn a_broken_file_gives_the_defaults() {
        let s = Settings::from_json("{ not json");
        assert_eq!(s.max_parallel, Settings::default().max_parallel);
        assert_eq!(Settings::load(Some(Path::new("/no/such/settings.json"))).theme, "auto");
        assert_eq!(Settings::load(None).language, "auto");
    }

    #[test]
    fn saved_settings_load_back() {
        let dir = std::env::temp_dir().join(format!("zcopier-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let s = Settings { max_parallel: 2, theme: "dark".into(), on_start: FinishAction::Nothing, ..Settings::default() };
        s.save(&path).unwrap();
        let back = Settings::load(Some(&path));
        assert_eq!((back.max_parallel, back.theme.as_str(), back.on_start), (2, "dark", FinishAction::Nothing));
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains(r#""onFinishErrors": "open""#), "{json}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
