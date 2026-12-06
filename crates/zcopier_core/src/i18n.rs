//! Interface language for the few messages produced outside the web UI
//! (engine errors, tray menu, taskbar thumbnail, dialogs). English is the
//! default; the app switches it from its settings.

use std::sync::atomic::{AtomicU8, Ordering};

/// The language rule is shared with the shell extension.
pub use zcopier_protocol::language::{code, resolve, Lang};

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
