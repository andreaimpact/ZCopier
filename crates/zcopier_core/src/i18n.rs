//! Interface language for the few messages produced outside the web UI
//! (engine errors, tray menu, taskbar thumbnail, dialogs). English is the
//! default; the app switches it from its settings.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    It,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    LANG.store(if lang == Lang::It { 1 } else { 0 }, Ordering::Relaxed);
}

pub fn get() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::It } else { Lang::En }
}

/// Picks the text for the current language.
pub fn tr<'a>(en: &'a str, it: &'a str) -> &'a str {
    match get() {
        Lang::En => en,
        Lang::It => it,
    }
}

/// "auto" follows the Windows display language; anything else names a language.
pub fn resolve(setting: &str) -> Lang {
    match setting {
        "it" => Lang::It,
        "en" => Lang::En,
        _ => system(),
    }
}

#[cfg(windows)]
fn system() -> Lang {
    // LANG_ITALIAN is primary language 0x10.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x10 { Lang::It } else { Lang::En }
}

#[cfg(not(windows))]
fn system() -> Lang {
    match std::env::var("LANG") {
        Ok(v) if v.starts_with("it") => Lang::It,
        _ => Lang::En,
    }
}

pub fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::It => "it",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches() {
        set(Lang::It);
        assert_eq!(tr("Copy", "Copia"), "Copia");
        set(Lang::En);
        assert_eq!(tr("Copy", "Copia"), "Copy");
        assert_eq!(resolve("it"), Lang::It);
        assert_eq!(resolve("en"), Lang::En);
    }
}
