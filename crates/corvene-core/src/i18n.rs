//! Application language for presentation only. Callers mark UI messages
//! at their source, before inserting repository names, paths or user text.
//! English is the source language and the fallback for a missing translation.

use std::collections::HashMap;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

static CHINESE: AtomicBool = AtomicBool::new(false);

fn resolve(choice: &str, languages: &[String]) -> bool {
    match choice {
        "zh-CN" => true,
        "system" => languages.iter().any(|s| {
            s.split(['-', '_', '.', '@'])
                .next()
                .is_some_and(|language| language.eq_ignore_ascii_case("zh"))
        }),
        _ => false,
    }
}

/// All windows and native menus share the app language. Cache the OS
/// lookup so observing state changes never has to call platform APIs.
pub fn set_language(choice: &str) -> bool {
    static SYSTEM: OnceLock<Vec<String>> = OnceLock::new();
    let languages = SYSTEM.get_or_init(corvene_platform::locale::preferred_languages);
    let next = resolve(choice, languages);
    CHINESE.swap(next, Ordering::Relaxed) != next
}

#[inline]
pub fn chinese() -> bool {
    CHINESE.load(Ordering::Relaxed)
}

fn catalog() -> &'static HashMap<String, String> {
    static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("i18n/zh-CN.json")).expect("bundled zh-CN catalog")
    })
}

#[inline]
pub fn tr(text: &str) -> &str {
    if chinese() {
        catalog().get(text).map_or(text, String::as_str)
    } else {
        text
    }
}

/// Both templates go through Rust's format checker, including positional
/// arguments when a translation reorders them.
#[macro_export]
macro_rules! tr_format {
    ($english:literal, $chinese:literal $($rest:tt)*) => {{
        if $crate::i18n::chinese() {
            format!($chinese $($rest)*)
        } else {
            format!($english $($rest)*)
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_language_overrides_the_system_preference_list() {
        let languages = vec!["en-US".into(), "zh_Hans_CN.UTF-8".into()];
        assert!(resolve("system", &languages));
        assert!(!resolve("en", &languages));
        assert!(resolve("zh-CN", &[]));
        assert!(resolve("system", &["zh-HK".into()]));
        assert!(!resolve("system", &["fr-CA".into(), "en".into()]));
        assert!(!resolve("unknown", &languages));
    }

    #[test]
    fn flags_and_presets_have_localized_descriptions() {
        use crate::flags::{Preset, REGISTRY};

        let translations = catalog();
        for def in REGISTRY {
            for text in [def.title, def.summary, def.ghd_behaviour] {
                assert!(
                    translations.get(text).is_some_and(|s| !s.is_empty()),
                    "{} {text}",
                    def.ident()
                );
            }
        }
        for preset in Preset::ALL {
            for text in [preset.description(), preset.details()] {
                assert!(
                    translations.get(text).is_some_and(|s| !s.is_empty()),
                    "{} {text}",
                    preset.title()
                );
            }
        }
    }

    #[test]
    fn ui_catalog_has_translations_for_the_main_entry_points() {
        for message in [
            "Cancel",
            "Settings",
            "Changes",
            "History",
            "Current Repository",
            "Add to Favorites",
            "Use GitHub CLI (gh)",
            "Interface language",
            "Git identities",
        ] {
            let translated = &catalog()[message];
            assert!(!translated.is_empty() && translated != message, "{message}");
        }
    }
}
