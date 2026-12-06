//! The settings the app writes under `HKCU\Software\Zcopier` and the
//! extension reads at every right-click or drop. Per user, no admin rights.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_DWORD, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ,
    RRF_RT_REG_SZ,
};

use crate::preset::{MenuPreset, MAX_IN_MENU};

/// The key, under HKEY_CURRENT_USER.
pub const KEY: &str = r"Software\Zcopier";
const KEY_W: PCWSTR = w!("Software\\Zcopier");

/// REG_SZ: the language setting, "auto", "en" or "it" ([`crate::language`]).
pub const LANGUAGE: &str = "Language";
/// REG_MULTI_SZ: the presets in the menu, one [`MenuPreset::to_line`] each.
pub const PRESETS: &str = "Presets";
/// REG_DWORD: 1 when Zcopier takes plain drag and drop and Ctrl+V over from Windows.
pub const DEFAULT_HANDLER: &str = "DefaultHandler";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The language setting; empty when the app never wrote one.
pub fn language() -> String {
    read_strings(LANGUAGE, RRF_RT_REG_SZ).into_iter().next().unwrap_or_default()
}

pub fn set_language(setting: &str) -> bool {
    let mut data: Vec<u16> = setting.encode_utf16().collect();
    data.push(0);
    write(LANGUAGE, REG_SZ, Some(&data))
}

/// The presets in the menu, at most [`MAX_IN_MENU`]; strings that are not
/// presets are skipped.
pub fn presets() -> Vec<MenuPreset> {
    read_strings(PRESETS, RRF_RT_REG_MULTI_SZ).iter().filter_map(|l| MenuPreset::parse(l)).take(MAX_IN_MENU).collect()
}

/// Writes the menu's presets (at most [`MAX_IN_MENU`]); none removes the value.
pub fn set_presets(presets: &[MenuPreset]) -> bool {
    if presets.is_empty() {
        return write(PRESETS, REG_MULTI_SZ, None);
    }
    let mut data: Vec<u16> = Vec::new();
    for p in presets.iter().take(MAX_IN_MENU) {
        data.extend(p.to_line().encode_utf16());
        data.push(0);
    }
    data.push(0);
    write(PRESETS, REG_MULTI_SZ, Some(&data))
}

pub fn default_handler() -> bool {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let name = wide(DEFAULT_HANDLER);
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY_W,
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    r == ERROR_SUCCESS && value == 1
}

pub fn set_default_handler(on: bool) -> bool {
    write(DEFAULT_HANDLER, REG_DWORD, Some(&[on as u16, 0]))
}

/// A REG_SZ (one string) or REG_MULTI_SZ value; nothing if missing or too big.
fn read_strings(value: &str, kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS) -> Vec<String> {
    let name = wide(value);
    let mut size: u32 = 0;
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, KEY_W, PCWSTR(name.as_ptr()), kind, None, None, Some(&mut size));
        if r != ERROR_SUCCESS || size == 0 || size > 256 * 1024 {
            return Vec::new();
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            KEY_W,
            PCWSTR(name.as_ptr()),
            kind,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if r != ERROR_SUCCESS {
            return Vec::new();
        }
        buf.truncate(size as usize / 2);
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// Writes a value (`data` as UTF-16 units, or two units holding a DWORD), or
/// deletes it when `data` is `None`.
fn write(value: &str, kind: REG_VALUE_TYPE, data: Option<&[u16]>) -> bool {
    let name = wide(value);
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, KEY_W, 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None)
            != ERROR_SUCCESS
        {
            return false;
        }
        let r = match data {
            Some(d) => {
                let bytes = std::slice::from_raw_parts(d.as_ptr() as *const u8, d.len() * 2);
                RegSetValueExW(key, PCWSTR(name.as_ptr()), 0, kind, Some(bytes))
            }
            None => {
                let r = RegDeleteValueW(key, PCWSTR(name.as_ptr()));
                if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { ERROR_SUCCESS } else { r }
            }
        };
        let _ = RegCloseKey(key);
        r == ERROR_SUCCESS
    }
}
