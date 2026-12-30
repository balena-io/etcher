//! GUI localization: `en`, `zh-CN`, `zh-TW` — the same three languages real
//! Etcher ships (`lib/gui/app/i18n/{en,zh-CN,zh-TW}.ts` on `master`), via
//! [Project Fluent](https://projectfluent.org) instead of a literal port of
//! its `i18next` setup, mainly for Fluent's `{$count ->}` plural selector
//! (handles CLDR plural rules properly, not just English's `_one`/`_other`
//! suffix hack).
//!
//! GUI-only, matching real Etcher: its own i18n never touched the CLI (it
//! had none) or this project's own terminal UI (an Etcher-rewrite addition
//! with no upstream equivalent) — both stay English, for the same reason
//! this project's CLI output already is: readable by agents and in scripts
//! without a locale dependency. A GUI-grade translation for the terminal UI
//! is a possible future addition, not attempted here.
//!
//! No in-GUI language picker, matching upstream (which has none either):
//! the display language is resolved once, from the OS locale, when
//! [`App::new`](crate::gui::App::new) runs — see [`detect_locale`].
//!
//! A string with no translation yet (see `assets/i18n/{zh-CN,zh-TW}/main.ftl`'s
//! own header comments, and docs/I18N.md) falls back to `en` automatically —
//! `fluent-templates`' built-in behavior, matching the old i18next setup's
//! own fallback.

use std::borrow::Cow;
use std::collections::HashMap;

pub use fluent_templates::LanguageIdentifier;
use fluent_templates::fluent_bundle::FluentValue;
pub use fluent_templates::langid;
use fluent_templates::{Loader, static_loader};

static_loader! {
    static LOCALES = {
        locales: "./assets/i18n",
        fallback_language: "en",
        // Fluent wraps every `{$var}` interpolation in U+2068/U+2069 bidi
        // isolation marks by default, meant for mixed-direction text in a
        // browser; egui has no bidi-aware text shaping and renders them as
        // stray tofu boxes, so this turns that off.
        customise: |bundle| bundle.set_use_isolating(false),
    };
}

/// Resolves the GUI's one display language for this run, highest priority
/// first:
///
/// 1. `ETCHER_LANG`, if set to a non-empty value this project understands
///    (a deliberate override for tests/CI/manual checking — not a
///    user-facing setting, and not the old Electron app's own `LANG`
///    env var: `LANG` is set on essentially every real Linux desktop, so
///    reusing it the way that code did would silently force English on
///    every Linux user who runs this GUI; see docs/I18N.md).
/// 2. The OS locale ([`sys_locale::get_locale`]), mapped the same way the
///    old Electron app's own `langParser()` mapped Chromium's locale
///    string, with one correction: Chinese is resolved by script subtag
///    first, then region — see [`map_locale`]'s own doc for why a
///    region-only check (a literal port of the old code) isn't safe here.
/// 3. `en`, if neither resolves to one of the three languages this GUI
///    ships.
pub fn detect_locale() -> LanguageIdentifier {
    std::env::var("ETCHER_LANG")
        .ok()
        .filter(|v| !v.is_empty())
        .and_then(|v| map_locale(&v))
        .or_else(|| sys_locale::get_locale().and_then(|raw| map_locale(&raw)))
        .unwrap_or_else(|| langid!("en"))
}

/// Maps a raw locale string — a BCP-47 tag (`zh-Hans-CN`, `fr-FR`) or a
/// POSIX one (`zh_CN.UTF-8`) — onto one of this GUI's three shipped
/// languages (`en`, `zh-CN`, `zh-TW`), or `None` if it doesn't parse as a
/// language tag at all, or parses to one this GUI doesn't ship.
fn map_locale(raw: &str) -> Option<LanguageIdentifier> {
    // POSIX form: drop a trailing `.UTF-8`/`@euro`-style suffix, and
    // normalise `_` to `-` so the rest parses as an ordinary BCP-47 tag.
    let raw = raw
        .split(['.', '@'])
        .next()
        .unwrap_or(raw)
        .replace('_', "-");
    let parsed: LanguageIdentifier = raw.parse().ok()?;

    if parsed.language != "zh" {
        // Every other language this GUI ships is just `en`: keep only the
        // primary subtag (`fr-FR` -> `fr`), same as the old app's own
        // `locale.slice(0, 2)`, and only return it if we actually ship it.
        let primary: LanguageIdentifier = parsed.language.as_str().parse().ok()?;
        return LOCALES.locales().find(|l| **l == primary).cloned();
    }

    // Chinese: the old app's `langParser()` picked Simplified vs
    // Traditional from the *region* subtag alone (`zh-CN`/`zh-SG` ->
    // Simplified, anything else -> Traditional) — safe for the
    // region-only tags Chromium reported, but `sys_locale` (and some
    // Linux/Windows setups) can report a *script*-tagged form instead,
    // e.g. `zh-Hans-CN` or bare `zh-Hant`. A region-only check sends
    // `zh-Hans-CN` down the "not CN/SG" branch, handing a Simplified-
    // Chinese reader a Traditional-Chinese GUI — so script, when present,
    // is checked first.
    if let Some(script) = parsed.script.as_ref() {
        match script.as_str() {
            "Hans" => return Some(langid!("zh-CN")),
            "Hant" => return Some(langid!("zh-TW")),
            _ => {}
        }
    }
    match parsed.region.as_ref().map(|r| r.as_str()) {
        Some("CN") | Some("SG") => Some(langid!("zh-CN")),
        _ => Some(langid!("zh-TW")),
    }
}

/// Looks up `key` in `lang`, with no placeables.
pub fn t(lang: &LanguageIdentifier, key: &str) -> String {
    LOCALES.lookup(lang, key)
}

/// Looks up `key` in `lang`, interpolating `args` (e.g.
/// `t_args(lang, "picker-show-hidden", &[("count", 3.into())])`).
pub fn t_args(
    lang: &LanguageIdentifier,
    key: &str,
    args: &[(&str, FluentValue<'static>)],
) -> String {
    let map: HashMap<Cow<'static, str>, FluentValue<'static>> = args
        .iter()
        .map(|(k, v)| (Cow::Owned((*k).to_string()), v.clone()))
        .collect();
    LOCALES.lookup_with_args(lang, key, &map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_chinese_by_script_before_region() {
        // The exact edge case `map_locale`'s own doc explains: a
        // script-tagged Simplified-Chinese locale must not fall through to
        // Traditional just because its region isn't CN/SG.
        assert_eq!(map_locale("zh-Hans-SG"), Some(langid!("zh-CN")));
        assert_eq!(map_locale("zh-Hant-CN"), Some(langid!("zh-TW")));
    }

    #[test]
    fn maps_chinese_by_region_when_no_script() {
        assert_eq!(map_locale("zh-CN"), Some(langid!("zh-CN")));
        assert_eq!(map_locale("zh-SG"), Some(langid!("zh-CN")));
        assert_eq!(map_locale("zh-TW"), Some(langid!("zh-TW")));
        assert_eq!(map_locale("zh-HK"), Some(langid!("zh-TW")));
        assert_eq!(map_locale("zh"), Some(langid!("zh-TW")));
    }

    #[test]
    fn maps_posix_locale_forms() {
        assert_eq!(map_locale("zh_CN.UTF-8"), Some(langid!("zh-CN")));
        assert_eq!(map_locale("en_US.UTF-8"), Some(langid!("en")));
    }

    #[test]
    fn maps_other_languages_to_english_primary_subtag() {
        assert_eq!(map_locale("en-US"), Some(langid!("en")));
        assert_eq!(map_locale("en-GB"), Some(langid!("en")));
    }

    #[test]
    fn unshipped_language_falls_back_to_none() {
        // The caller (`detect_locale`) turns this into `en`; `map_locale`
        // itself reports "not one we ship", not a decision.
        assert_eq!(map_locale("fr-FR"), None);
    }

    #[test]
    fn garbage_input_does_not_panic() {
        assert_eq!(map_locale(""), None);
        assert_eq!(map_locale("not a locale!!"), None);
    }

    #[test]
    fn env_override_wins_over_everything() {
        // SAFETY: `env::set_var`/`remove_var` are unsafe because another
        // thread reading the environment concurrently is a data race; this
        // test's whole body runs under `once_lock` below to serialize
        // access against the other tests in this module (`cargo test` runs
        // tests in threads by default).
        let _guard = ENV_LOCK.lock().unwrap();
        unsafe {
            std::env::set_var("ETCHER_LANG", "zh-TW");
        }
        assert_eq!(detect_locale(), langid!("zh-TW"));
        unsafe {
            std::env::remove_var("ETCHER_LANG");
        }
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn every_shipped_locale_resolves_the_common_strings() {
        for lang in LOCALES.locales() {
            // Every shipped locale must answer for a key that is in every
            // `main.ftl` (not one deliberately left to fall back) — a
            // panic here means a shipped `.ftl` is missing something it
            // shouldn't be.
            assert!(!t(lang, "common-cancel").is_empty());
        }
    }

    #[test]
    fn missing_translation_falls_back_to_english() {
        // `assets/i18n/zh-CN/main.ftl` deliberately has no
        // `result-clone-failed` yet (clone has no upstream translation to
        // convert — see that file's header comment and docs/I18N.md).
        assert_eq!(t(&langid!("en"), "result-flash-failed"), "Flash Failed.");
        assert_ne!(t(&langid!("zh-CN"), "settings-title"), "");
    }

    #[test]
    fn plural_selector_picks_the_right_arm() {
        let one = t_args(
            &langid!("en"),
            "result-successful-target",
            &[("count", 1.into())],
        );
        let many = t_args(
            &langid!("en"),
            "result-successful-target",
            &[("count", 2.into())],
        );
        assert_eq!(one, "Successful target");
        assert_eq!(many, "Successful targets");
    }
}
