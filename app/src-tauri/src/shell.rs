//! Turning the Explorer integration and the start with Windows on and off.
//!
//! The extension lives in `zcopier_shell.dll` next to `zcopier.exe`.
//! `regsvr32` calls its `DllRegisterServer`, which writes only under
//! HKEY_CURRENT_USER, so no admin rights are needed.

use serde::Serialize;
use zcopier_core::presets::Preset;

/// Must match `CLSID_CONTEXT_MENU` in the zcopier_shell crate.
#[cfg_attr(not(windows), allow(dead_code))]
const CLSID_CONTEXT_MENU: &str = "{1FDFEAE5-AA6E-48E6-A628-17C12F333856}";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellStatus {
    pub dll_found: bool,
    pub installed: bool,
    pub dll_path: String,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use zcopier_core::i18n::tr;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn dll_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("zcopier_shell.dll")))
            .unwrap_or_else(|| PathBuf::from("zcopier_shell.dll"))
    }

    pub fn status() -> ShellStatus {
        let dll = dll_path();
        let key = format!(r"HKCU\Software\Classes\CLSID\{CLSID_CONTEXT_MENU}\InprocServer32");
        let registered = Command::new("reg")
            .args(["query", &key, "/ve"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&dll.display().to_string().to_lowercase())
            })
            .unwrap_or(false);
        ShellStatus { dll_found: dll.exists(), installed: registered, dll_path: dll.display().to_string() }
    }

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> bool {
        Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
    }

    pub fn autostart_enabled() -> bool {
        reg(&["query", RUN_KEY, "/v", "Zcopier"])
    }

    /// Starts Zcopier at login, hidden (`--minimized`), for the current user only.
    pub fn set_autostart(on: bool) -> Result<(), String> {
        let ok = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value = format!("\"{}\" --minimized", exe.display());
            reg(&["add", RUN_KEY, "/v", "Zcopier", "/t", "REG_SZ", "/d", &value, "/f"])
        } else {
            !autostart_enabled() || reg(&["delete", RUN_KEY, "/v", "Zcopier", "/f"])
        };
        if ok {
            Ok(())
        } else {
            Err(tr("Could not change the startup entry in the registry.", "Non riesco a modificare l'avvio automatico nel registro.").into())
        }
    }

    /// Read by zcopier_shell.dll: when 1, Zcopier takes over plain drag and
    /// drop and Ctrl+V in Explorer.
    const SETTINGS_KEY: &str = r"HKCU\Software\Zcopier";

    pub fn default_handler_enabled() -> bool {
        Command::new("reg")
            .args(["query", SETTINGS_KEY, "/v", "DefaultHandler"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("0x1"))
            .unwrap_or(false)
    }

    pub fn set_default_handler(on: bool) -> Result<(), String> {
        let v = if on { "1" } else { "0" };
        if reg(&["add", SETTINGS_KEY, "/v", "DefaultHandler", "/t", "REG_DWORD", "/d", v, "/f"]) {
            Ok(())
        } else {
            Err(tr("Could not save the setting in the registry.", "Non riesco a salvare l'impostazione nel registro.").into())
        }
    }

    /// Read by zcopier_shell.dll to pick the language of its menu entries.
    pub fn set_language(setting: &str) {
        let _ = reg(&["add", SETTINGS_KEY, "/v", "Language", "/t", "REG_SZ", "/d", setting, "/f"]);
    }

    /// Read by zcopier_shell.dll at every right-click: the visible presets,
    /// one string each (format in `zcopier_core::presets`).
    pub fn set_presets(presets: &[Preset]) {
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_MULTI_SZ,
            REG_OPTION_NON_VOLATILE,
        };
        let lines = zcopier_core::presets::registry_lines(presets);
        unsafe {
            let mut key = HKEY::default();
            if RegCreateKeyExW(HKEY_CURRENT_USER, w!("Software\\Zcopier"), 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None)
                != ERROR_SUCCESS
            {
                return;
            }
            if lines.is_empty() {
                let _ = RegDeleteValueW(key, w!("Presets"));
            } else {
                let mut data: Vec<u16> = Vec::new();
                for l in &lines {
                    data.extend(l.encode_utf16());
                    data.push(0);
                }
                data.push(0);
                let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
                let _ = RegSetValueExW(key, w!("Presets"), 0, REG_MULTI_SZ, Some(bytes));
            }
            let _ = RegCloseKey(key);
        }
    }

    pub fn set_installed(install: bool) -> Result<(), String> {
        let dll = dll_path();
        if !dll.exists() {
            return Err(match zcopier_core::i18n::get() {
                zcopier_core::i18n::Lang::It => format!("Non trovo {}. Deve stare nella stessa cartella di zcopier.exe.", dll.display()),
                zcopier_core::i18n::Lang::En => format!("{} not found. It must be in the same folder as zcopier.exe.", dll.display()),
            });
        }
        let mut cmd = Command::new("regsvr32");
        cmd.arg("/s");
        if !install {
            cmd.arg("/u");
        }
        let st = cmd.arg(&dll).creation_flags(CREATE_NO_WINDOW).status().map_err(|e| e.to_string())?;
        if st.success() {
            Ok(())
        } else {
            Err(format!("{} ({:?})", tr("regsvr32 failed", "regsvr32 non è riuscito, codice"), st.code()))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn status() -> ShellStatus {
        ShellStatus { dll_found: false, installed: false, dll_path: String::new() }
    }

    pub fn set_installed(_install: bool) -> Result<(), String> {
        Err("The File Explorer integration exists only on Windows.".into())
    }

    pub fn autostart_enabled() -> bool {
        false
    }

    pub fn default_handler_enabled() -> bool {
        false
    }

    pub fn set_default_handler(_on: bool) -> Result<(), String> {
        Err("Windows only.".into())
    }

    pub fn set_autostart(_on: bool) -> Result<(), String> {
        Err("Start with Windows exists only on Windows.".into())
    }

    pub fn set_language(_setting: &str) {}

    pub fn set_presets(_presets: &[Preset]) {}
}

pub use imp::{autostart_enabled, default_handler_enabled, set_autostart, set_default_handler, set_installed, set_language, set_presets, status};
