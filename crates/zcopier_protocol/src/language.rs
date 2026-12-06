//! Which language the interface speaks. The app keeps the setting ("auto",
//! "en" or "it") and writes it to the registry; the extension reads it there.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    It,
}

/// "auto" (or anything unknown) follows the Windows display language.
pub fn resolve(setting: &str) -> Lang {
    resolve_with(setting, system())
}

/// [`resolve`], given the system language.
pub fn resolve_with(setting: &str, system: Lang) -> Lang {
    match setting.trim() {
        "it" => Lang::It,
        "en" => Lang::En,
        _ => system,
    }
}

/// The setting's code for a language.
pub fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::It => "it",
    }
}

/// The Windows display language, if it is one Zcopier speaks; else English.
#[cfg(windows)]
pub fn system() -> Lang {
    // LANG_ITALIAN is primary language 0x10.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x10 { Lang::It } else { Lang::En }
}

/// Outside Windows (tests, the browser preview's tooling): `$LANG`.
#[cfg(not(windows))]
pub fn system() -> Lang {
    match std::env::var("LANG") {
        Ok(v) if v.starts_with("it") => Lang::It,
        _ => Lang::En,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_the_system() {
        assert_eq!(resolve_with("it", Lang::En), Lang::It);
        assert_eq!(resolve_with("en", Lang::It), Lang::En);
        assert_eq!(resolve_with("auto", Lang::It), Lang::It);
        assert_eq!(resolve_with("", Lang::En), Lang::En);
        assert_eq!(code(resolve_with("it", Lang::En)), "it");
    }
}
