//! The app's translations (`src/localization/*.json`) with i18next's rules as
//! the web app configures them (`services/i18nService.ts`):
//!
//! - nested keys, looked up as `a.b.c`;
//! - `{name}` interpolation; a placeholder with no value is left as written
//!   (i18next's `skipOnVariables`);
//! - plurals: with a count, `key_one` / `key_few` / `key_many` / `key_other`
//!   by the language's plural rules (`Intl.PluralRules`), then `key`;
//! - fallback to English, then the key itself; an empty translation stays
//!   empty (`returnEmptyString: true`);
//! - locale codes normalised like `normalizeLanguageCode` (`zh-Hant` and
//!   `zh-TW/HK/MO` to `zh-TW`, other `zh` to `zh-CN`, unknown to `en`).
//!
//! In views: [`set_locale`] once, then [`t`], [`t_with`] and [`t_count`].

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use gpui::{App, Context, Global, SharedString, Window};

/// The locale codes the app ships (`languageCodes.json`).
pub const LOCALES: [&str; 11] = [
    "cs", "de", "en", "es", "fr", "ja", "ko", "pt", "ru", "zh-CN", "zh-TW",
];

fn source(locale: &str) -> &'static str {
    macro_rules! file {
        ($name:literal) => {
            include_str!(concat!("../../i18n/localization/", $name, ".json"))
        };
    }
    match locale {
        "cs" => file!("cs"),
        "de" => file!("de"),
        "es" => file!("es"),
        "fr" => file!("fr"),
        "ja" => file!("ja"),
        "ko" => file!("ko"),
        "pt" => file!("pt"),
        "ru" => file!("ru"),
        "zh-CN" => file!("zh-CN"),
        "zh-TW" => file!("zh-TW"),
        _ => file!("en"),
    }
}

/// `normalizeLanguageCode` from `localization/locales.ts`.
pub fn normalize_locale(language: &str) -> &'static str {
    let candidate = language.trim().replace('_', "-");
    if let Some(code) = LOCALES.iter().find(|code| **code == candidate) {
        return code;
    }
    let parts: Vec<String> = candidate
        .split('-')
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let Some(base) = parts.first() else {
        return "en";
    };
    if base == "zh" {
        let traditional = parts[1..]
            .iter()
            .any(|part| matches!(part.as_str(), "hant" | "tw" | "hk" | "mo"));
        return if traditional { "zh-TW" } else { "zh-CN" };
    }
    LOCALES
        .iter()
        .find(|code| code.eq_ignore_ascii_case(base))
        .copied()
        .unwrap_or("en")
}

type Table = HashMap<String, SharedString>;

fn flatten(value: &serde_json::Value, prefix: &mut String, out: &mut Table) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let len = prefix.len();
                if !prefix.is_empty() {
                    prefix.push('.');
                }
                prefix.push_str(key);
                flatten(child, prefix, out);
                prefix.truncate(len);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.clone(), text.into());
        }
        other => {
            out.insert(prefix.clone(), other.to_string().into());
        }
    }
}

fn parse(locale: &str) -> Table {
    let value: serde_json::Value =
        serde_json::from_str(source(locale)).expect("locale files are valid JSON");
    let mut table = Table::new();
    flatten(&value, &mut String::new(), &mut table);
    table
}

fn english() -> &'static Arc<Table> {
    static EN: OnceLock<Arc<Table>> = OnceLock::new();
    EN.get_or_init(|| Arc::new(parse("en")))
}

/// The plural category of an integer count (`Intl.PluralRules`, CLDR).
pub fn plural_category(locale: &str, count: i64) -> &'static str {
    let n = count.unsigned_abs();
    match locale {
        "ja" | "ko" | "zh-CN" | "zh-TW" => "other",
        "cs" => match n {
            1 => "one",
            2..=4 => "few",
            _ => "other",
        },
        "ru" => {
            let (d, h) = (n % 10, n % 100);
            if d == 1 && h != 11 {
                "one"
            } else if (2..=4).contains(&d) && !(12..=14).contains(&h) {
                "few"
            } else {
                "many"
            }
        }
        // `one` for 0 and 1; `many` for whole millions.
        "fr" | "pt" => match n {
            0 | 1 => "one",
            _ if n.is_multiple_of(1_000_000) => "many",
            _ => "other",
        },
        "es" => match n {
            1 => "one",
            _ if n != 0 && n.is_multiple_of(1_000_000) => "many",
            _ => "other",
        },
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

/// Replaces `{name}` with its value; unknown names stay as written.
pub fn interpolate(template: &str, params: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = after[..close].trim();
                match params.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => out.push_str(value),
                    None => out.push_str(&rest[open..open + close + 2]),
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// One locale's strings with English behind them.
pub struct Translations {
    locale: &'static str,
    table: Arc<Table>,
}

impl Global for Translations {}

impl Translations {
    pub fn new(language: &str) -> Self {
        let locale = normalize_locale(language);
        let table = if locale == "en" {
            english().clone()
        } else {
            Arc::new(parse(locale))
        };
        Self { locale, table }
    }

    pub fn locale(&self) -> &'static str {
        self.locale
    }

    fn lookup(&self, key: &str) -> Option<&SharedString> {
        self.table.get(key).or_else(|| english().get(key))
    }

    /// [`text`](Self::text) with nothing to fill in: the stored string, not
    /// a copy of it.
    fn plain(&self, key: &str) -> SharedString {
        match self.lookup(key) {
            Some(text) => text.clone(),
            None => key.into(),
        }
    }

    /// The text for `key`, its plural form for `count` when given, with
    /// `params` (and `count`) filled in.
    pub fn text(&self, key: &str, count: Option<i64>, params: &[(&str, String)]) -> String {
        let template = match count {
            // i18next's order in each locale (this one, then English):
            // `key_zero` for 0, the plural form, `key`, then `key_other`.
            Some(n) => [(self.locale, &*self.table), ("en", &**english())]
                .into_iter()
                .find_map(|(locale, table)| {
                    let form = plural_category(locale, n);
                    let mut keys = Vec::with_capacity(4);
                    if n == 0 {
                        keys.push(format!("{key}_zero"));
                    }
                    keys.push(format!("{key}_{form}"));
                    keys.push(key.to_string());
                    if form != "other" {
                        keys.push(format!("{key}_other"));
                    }
                    keys.iter()
                        .find_map(|k| table.get(k).map(SharedString::as_str))
                }),
            None => self.lookup(key).map(SharedString::as_str),
        };
        let Some(template) = template else {
            return key.to_string();
        };
        match count {
            Some(n) => {
                let mut all: Vec<(&str, String)> = params.to_vec();
                if !all.iter().any(|(name, _)| *name == "count") {
                    all.push(("count", n.to_string()));
                }
                interpolate(template, &all)
            }
            None if params.is_empty() => template.to_string(),
            None => interpolate(template, params),
        }
    }
}

/// The locale of the last [`set_locale`], for code without an `App`.
static ACTIVE: RwLock<&'static str> = RwLock::new("en");

/// Switches the app's language (any code; normalised). Everything is drawn
/// again.
pub fn set_locale(language: &str, cx: &mut App) {
    let translations = Translations::new(language);
    *ACTIVE.write().unwrap_or_else(PoisonError::into_inner) = translations.locale();
    cx.set_global(translations);
    cx.refresh_windows();
}

/// The active locale code, where there is no `App` (date preferences read
/// from the session).
pub fn active_locale() -> &'static str {
    *ACTIVE.read().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `f` in the entity whenever the app's language changes.
pub fn on_locale_change<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    f: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    cx.observe_global_in::<Translations>(window, f).detach();
}

fn translations(cx: &App) -> &Translations {
    if !cx.has_global::<Translations>() {
        static FALLBACK: OnceLock<Translations> = OnceLock::new();
        return FALLBACK.get_or_init(|| Translations::new("en"));
    }
    cx.global::<Translations>()
}

/// The active locale code (`en` until `set_locale` runs).
pub fn current_locale(cx: &App) -> &'static str {
    translations(cx).locale()
}

/// `t(key)`.
pub fn t(key: &str, cx: &App) -> SharedString {
    translations(cx).plain(key)
}

/// `t(key, { name: value, … })`.
pub fn t_with(key: &str, params: &[(&str, String)], cx: &App) -> SharedString {
    translations(cx).text(key, None, params).into()
}

/// `t(key, { count, … })`: the plural form for `count`.
pub fn t_count(key: &str, count: i64, params: &[(&str, String)], cx: &App) -> SharedString {
    translations(cx).text(key, Some(count), params).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_codes_normalise_like_the_web() {
        assert_eq!(normalize_locale("de_DE"), "de");
        assert_eq!(normalize_locale("zh-Hant"), "zh-TW");
        assert_eq!(normalize_locale("zh-HK"), "zh-TW");
        assert_eq!(normalize_locale("zh"), "zh-CN");
        assert_eq!(normalize_locale("PT-br"), "pt");
        assert_eq!(normalize_locale("xx"), "en");
        assert_eq!(normalize_locale(""), "en");
    }

    #[test]
    fn plural_rules() {
        assert_eq!(plural_category("en", 1), "one");
        assert_eq!(plural_category("en", 0), "other");
        assert_eq!(plural_category("fr", 0), "one");
        assert_eq!(plural_category("cs", 3), "few");
        assert_eq!(plural_category("cs", 5), "other");
        assert_eq!(plural_category("ru", 21), "one");
        assert_eq!(plural_category("ru", 22), "few");
        assert_eq!(plural_category("ru", 12), "many");
        assert_eq!(plural_category("ja", 1), "other");
    }

    #[test]
    fn interpolation_keeps_unknown_placeholders() {
        assert_eq!(
            interpolate("Hi {name}, {missing}!", &[("name", "Ayla".into())]),
            "Hi Ayla, {missing}!"
        );
    }

    #[test]
    fn english_lookups_plurals_and_fallback() {
        let en = Translations::new("en");
        assert_eq!(en.text("nav_tooltip.feed", None, &[]), "Feed");
        assert_eq!(
            en.text("assistant.choice.encounters", Some(1), &[]),
            "Met 1 time"
        );
        assert_eq!(
            en.text("assistant.choice.encounters", Some(3), &[]),
            "Met 3 times"
        );
        assert_eq!(en.text("no.such.key", None, &[]), "no.such.key");
        let de = Translations::new("de");
        assert_ne!(de.text("nav_tooltip.feed", None, &[]), "");
        for key in ["nav_tooltip.feed", "no.such.key", ""] {
            assert_eq!(de.plain(key), de.text(key, None, &[]), "{key}");
        }
        // Every locale file parses.
        for code in LOCALES {
            assert!(!Translations::new(code).table.is_empty(), "{code}");
        }
    }

    /// Replays cases produced by real i18next (a JSON list of
    /// `[locale, key, count|null, expected]`, the plain cases with
    /// `{ name: "Ayla" }`): `I18N_REFERENCE=path cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn matches_i18next_reference() {
        let path = std::env::var("I18N_REFERENCE").expect("I18N_REFERENCE");
        let cases: Vec<(String, String, Option<i64>, String)> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut bundles: HashMap<String, Translations> = HashMap::new();
        let mut failures = Vec::new();
        for (locale, key, count, expected) in &cases {
            let tr = bundles
                .entry(locale.clone())
                .or_insert_with(|| Translations::new(locale));
            let got = match count {
                Some(n) => tr.text(key, Some(*n), &[]),
                None => tr.text(key, None, &[("name", "Ayla".into())]),
            };
            if &got != expected {
                failures.push(format!("{locale} {key} {count:?}: {got:?} != {expected:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {}:
{}",
            failures.len(),
            cases.len(),
            failures[..failures.len().min(20)].join(
                "
"
            )
        );
    }
}
