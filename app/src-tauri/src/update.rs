//! "Cerca aggiornamenti": reads the latest GitHub release of Zcopier, and
//! downloads and starts its installer.
//!
//! Downloads go through URLDownloadToFileW, so they use the system proxy and
//! TLS settings and need no extra HTTP stack.

use serde::{Deserialize, Serialize};
use zcopier_core::i18n::tr;

/// Repository whose releases carry the installer (see .github/workflows/release.yml).
pub const REPO: &str = "Impact-Spa/ZCopier";

/// Where the repository lived before it moved to the organization. Asked when
/// REPO does not answer yet (before the move), and accepted as installer source.
pub const PREVIOUS_REPO: &str = "andreaimpact/zcopier";

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: String,
    pub page_url: String,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// "v1.2.3" or "1.2.3-beta" -> (1, 2, 3). Missing parts count as 0.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let core = v.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    let patch = parts.next().unwrap_or(Ok(0)).ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn from_release(json: &str, current: &str) -> Result<UpdateInfo, String> {
    let rel: Release = serde_json::from_str(json).map_err(|e| format!("{}: {e}", tr("invalid answer from GitHub", "risposta di GitHub non valida")))?;
    let installer = rel
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
        .or_else(|| rel.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with(".exe")));
    let latest = rel.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(UpdateInfo {
        current: current.to_string(),
        available: is_newer(&latest, current),
        latest,
        notes: rel.body.unwrap_or_default(),
        page_url: rel.html_url,
        installer_url: installer.map(|a| a.browser_download_url.clone()),
        installer_name: installer.map(|a| a.name.clone()),
    })
}

#[cfg(windows)]
fn download(url: &str, to: &std::path::Path) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    let _ = std::fs::remove_file(to);
    unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to.as_os_str()), 0, None) }
        .map_err(|e| format!("{} ({e})", tr("download failed", "download non riuscito")))
}

#[cfg(not(windows))]
fn download(_url: &str, _to: &std::path::Path) -> Result<(), String> {
    Err("updates are available only on Windows".into())
}

fn work_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("Zcopier-update");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Asks GitHub for the latest release, first of REPO and then, if REPO does not
/// answer with a release (before the move), of PREVIOUS_REPO.
pub fn check() -> Result<UpdateInfo, String> {
    latest_release(REPO).or_else(|_| latest_release(PREVIOUS_REPO))
}

fn latest_release(repo: &str) -> Result<UpdateInfo, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    // The query string keeps the system download cache from answering with an old copy.
    let url = format!("https://api.github.com/repos/{repo}/releases/latest?t={stamp}");
    let file = work_dir().join("latest.json");
    download(&url, &file).map_err(|e| format!("{}: {e}", tr("Could not reach GitHub", "Impossibile contattare GitHub")))?;
    let json = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&file);
    from_release(&json, current_version())
}

/// True when `url` is a release download of REPO or PREVIOUS_REPO.
fn is_release_download(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    [REPO, PREVIOUS_REPO]
        .iter()
        .any(|repo| url.starts_with(&format!("https://github.com/{repo}/releases/download/").to_ascii_lowercase()))
}

/// Downloads the installer and starts it. The caller then quits Zcopier so the
/// installer can replace it.
pub fn download_and_start(url: &str, name: &str) -> Result<(), String> {
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect();
    if !safe.to_ascii_lowercase().ends_with(".exe") {
        return Err(tr("the release installer is not an .exe", "l'installer della release non è un .exe").into());
    }
    if !is_release_download(url) {
        return Err(tr("unexpected installer address", "indirizzo dell'installer inatteso").into());
    }
    let path = work_dir().join(safe);
    download(url, &path)?;
    std::process::Command::new(&path).spawn().map_err(|e| format!("{}: {e}", tr("could not start the installer", "impossibile avviare l'installer")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_sources() {
        assert!(is_release_download("https://github.com/Impact-Spa/ZCopier/releases/download/v0.7.0/Zcopier-setup.exe"));
        assert!(is_release_download("https://github.com/impact-spa/zcopier/releases/download/v0.7.0/Zcopier-setup.exe"));
        assert!(is_release_download("https://github.com/andreaimpact/zcopier/releases/download/v0.6.2/Zcopier-setup.exe"));
        assert!(!is_release_download("https://github.com/someone/zcopier/releases/download/v0.7.0/Zcopier-setup.exe"));
        assert!(!is_release_download("https://github.com/Impact-Spa/ZCopier-evil/releases/download/v1/x.exe"));
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.2.10"), Some((0, 2, 10)));
        assert_eq!(parse_version("1.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("abc"), None);
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn picks_installer() {
        let json = r#"{"tag_name":"v0.3.0","body":"Novità","html_url":"https://github.com/andreaimpact/zcopier/releases/tag/v0.3.0",
          "assets":[{"name":"Zcopier-portable-0.3.0.zip","browser_download_url":"https://x/zip"},
                    {"name":"Zcopier_0.3.0_x64-setup.exe","browser_download_url":"https://x/exe"}]}"#;
        let info = from_release(json, "0.2.0").unwrap();
        assert!(info.available);
        assert_eq!(info.latest, "0.3.0");
        assert_eq!(info.installer_url.as_deref(), Some("https://x/exe"));
        let same = from_release(json, "0.3.0").unwrap();
        assert!(!same.available);
    }
}
