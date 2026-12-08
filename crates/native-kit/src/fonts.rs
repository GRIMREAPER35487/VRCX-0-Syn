//! The app font preferences (`applyAppFontPreferences`, `APP_FONT_CONFIG`,
//! `APP_CJK_FONT_PACK_CONFIG` in the web app) resolved to GPUI fonts.
//!
//! The web app builds a CSS stack (`--vrcx-app-font-family`): the western
//! font, the CJK pack's fonts, then `system-ui`; or the user's own stack
//! for the `custom` choice. GPUI takes one family plus a fallback list, so
//! the stack is parsed into names, each name is matched against the fonts
//! the text system knows (the bundled Geist and the installed ones; GPUI
//! cannot download the web app's Google/CDN fonts) and the first match
//! becomes the family, the rest the fallbacks. [`apply`] sets the result as
//! the kit's UI font (`theme::set_font_stack`).

use gpui::App;

/// `APP_FONT_DEFAULT_KEY`.
pub const DEFAULT_FONT_KEY: &str = "geist";
/// `APP_CJK_FONT_PACK_DEFAULT_KEY`.
pub const DEFAULT_CJK_PACK: &str = "noto";

/// `APP_FONT_FAMILIES`.
pub const FONT_KEYS: [&str; 9] = [
    "inter",
    "noto_sans",
    "geist",
    "nunito_sans",
    "ibm_plex_sans",
    "jetbrains_mono",
    "fantasque_sans_mono",
    "system_ui",
    "custom",
];
/// `APP_CJK_FONT_PACKS`.
pub const CJK_PACKS: [&str; 3] = ["noto", "puhuiti", "system"];
/// `CONFIGURABLE_CJK_FONT_LOCALES`.
const CJK_LOCALES: [&str; 4] = ["ja", "ko", "zh-CN", "zh-TW"];

/// The font preferences, as stored (`VRCX_fontFamily`, `customFontFamily`,
/// `VRCX_cjkFontPack`) plus the UI locale.
#[derive(Clone, Copy, Debug, Default)]
pub struct FontPrefs<'a> {
    pub family: &'a str,
    pub custom_family: &'a str,
    pub cjk_pack: &'a str,
    pub locale: &'a str,
}

/// `normalizeAppFontFamily`.
pub fn normalize_family(value: &str) -> &'static str {
    let value = value.trim().to_lowercase();
    FONT_KEYS
        .iter()
        .copied()
        .find(|key| *key == value)
        .unwrap_or(DEFAULT_FONT_KEY)
}

/// `normalizeAppCjkFontPack`.
pub fn normalize_cjk_pack(value: &str) -> &'static str {
    let value = value.trim().to_lowercase();
    CJK_PACKS
        .iter()
        .copied()
        .find(|key| *key == value)
        .unwrap_or(DEFAULT_CJK_PACK)
}

/// `supportsConfigurableCjkFontPack`.
pub fn supports_configurable_cjk(locale: &str) -> bool {
    CJK_LOCALES.contains(&crate::i18n::normalize_locale(locale))
}

/// `APP_FONT_CONFIG[key].cssName`, as names.
fn western_names(key: &str) -> &'static [&'static str] {
    match key {
        "inter" => &["Inter Variable", "Inter"],
        "noto_sans" => &["Noto Sans"],
        "geist" => &["Geist Variable", "Geist"],
        "nunito_sans" => &["Nunito Sans"],
        "ibm_plex_sans" => &["IBM Plex Sans"],
        "jetbrains_mono" => &["JetBrains Mono"],
        "fantasque_sans_mono" => &["Fantasque Sans Mono"],
        "system_ui" => &["system-ui"],
        _ => &[],
    }
}

/// The CJK fonts of the `noto` pack for `locale`: Noto Sans of the locale's
/// script (a Google font in the web app) then the platform's own CJK UI
/// font, which GPUI can actually find.
fn noto_names(locale: &str) -> &'static [&'static str] {
    match locale {
        "ja" => &[
            "Noto Sans JP",
            "Yu Gothic UI",
            "Meiryo UI",
            "Hiragino Sans",
            "Hiragino Kaku Gothic ProN",
        ],
        "zh-TW" => &[
            "Noto Sans TC",
            "Microsoft JhengHei UI",
            "PingFang TC",
            "PingFang HK",
        ],
        "ko" => &["Noto Sans KR", "Malgun Gothic", "Apple SD Gothic Neo"],
        // `zh-CN` and the default of `resolveNotoCjkFontConfig`.
        _ => &[
            "Noto Sans SC",
            "Microsoft YaHei UI",
            "PingFang SC",
            "Hiragino Sans GB",
        ],
    }
}

/// `resolveCjkFontConfig`: the CJK names for a pack and locale.
fn cjk_names(pack: &str, locale: &str) -> Vec<String> {
    if !supports_configurable_cjk(locale) {
        return Vec::new();
    }
    let locale = crate::i18n::normalize_locale(locale);
    match normalize_cjk_pack(pack) {
        "noto" => noto_names(locale).iter().map(|s| s.to_string()).collect(),
        "puhuiti" => ["PHT Sans SC", "PHT Sans TC", "PHT Sans JP", "PHT Sans KR"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        // `system`: the platform's CJK UI fonts, no web font.
        _ => noto_names(locale)
            .iter()
            .filter(|name| !name.starts_with("Noto"))
            .map(|s| s.to_string())
            .collect(),
    }
}

/// One CSS font-family list as names, unquoted and unescaped; generic
/// families stay as their keyword (`system-ui`, `monospace`).
pub fn parse_css_font_list(list: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = list.chars().peekable();
    let push = |current: &mut String, names: &mut Vec<String>| {
        let name = current.trim().to_string();
        if !name.is_empty() {
            names.push(name);
        }
        current.clear();
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(_), '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, ',') => push(&mut current, &mut names),
            (None, c) => current.push(c),
        }
    }
    push(&mut current, &mut names);
    names
}

/// Candidates for a CSS generic family, best first.
fn generic_candidates(name: &str) -> Option<&'static [&'static str]> {
    Some(match name.to_ascii_lowercase().as_str() {
        "system-ui" | "ui-sans-serif" | "sans-serif" | "-apple-system" => &[
            "Segoe UI Variable Text",
            "Segoe UI",
            ".AppleSystemUIFont",
            "Helvetica Neue",
            "Cantarell",
            "Ubuntu",
            "Noto Sans",
            "DejaVu Sans",
            "Arial",
        ],
        "monospace" | "ui-monospace" => &[
            "Cascadia Mono",
            "Consolas",
            "Menlo",
            "SF Mono",
            "DejaVu Sans Mono",
            "Courier New",
        ],
        "serif" | "ui-serif" => &["Times New Roman", "Georgia", "Times", "DejaVu Serif"],
        "ui-rounded" | "cursive" | "fantasy" | "emoji" | "math" | "fangsong" => &[],
        _ => return None,
    })
}

/// The CSS stack for `prefs` as names (`applyAppFontPreferences`).
pub fn css_stack(prefs: &FontPrefs) -> Vec<String> {
    let key = normalize_family(prefs.family);
    if key == "custom" {
        let custom = parse_css_font_list(prefs.custom_family);
        if !custom.is_empty() {
            return custom;
        }
        let mut stack: Vec<String> = western_names(DEFAULT_FONT_KEY)
            .iter()
            .map(|s| s.to_string())
            .collect();
        stack.push("system-ui".into());
        return stack;
    }
    let mut stack: Vec<String> = western_names(key).iter().map(|s| s.to_string()).collect();
    stack.extend(cjk_names(prefs.cjk_pack, prefs.locale));
    stack.push("system-ui".into());
    stack
}

/// Matches `stack` against the available font names (case-insensitive).
/// Generic families pick their first available candidate. Returns the
/// family (the first match, else the bundled default) and the other matches
/// as fallbacks, without duplicates.
pub fn resolve(stack: &[String], available: &[String]) -> (String, Vec<String>) {
    let find = |name: &str| {
        available
            .iter()
            .find(|have| have.eq_ignore_ascii_case(name))
            .cloned()
    };
    let mut matched: Vec<String> = Vec::new();
    for name in stack {
        let found = match generic_candidates(name) {
            Some(candidates) => candidates.iter().find_map(|c| find(c)),
            None => find(name),
        };
        if let Some(found) = found {
            if !matched.contains(&found) {
                matched.push(found);
            }
        }
    }
    // Always end on the bundled font, so a stack of unavailable fonts still
    // draws (and glyphs a chosen font lacks fall to it before the platform).
    let bundled = crate::theme::FONT.to_string();
    if !matched.contains(&bundled) {
        matched.push(bundled);
    }
    let family = matched.remove(0);
    (family, matched)
}

/// The preferences [`apply`] last resolved, as a key.
static LAST_APPLIED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Resolves `prefs` against the text system's fonts and sets the kit's UI
/// font. Returns whether the font changed. Does nothing when `prefs` are the
/// ones it last resolved, so it is cheap enough to call every frame from the
/// root view (which also picks up preferences loaded after startup).
pub fn apply(prefs: &FontPrefs, cx: &mut App) -> bool {
    let key = format!(
        "{}|{}|{}|{}",
        prefs.family, prefs.custom_family, prefs.cjk_pack, prefs.locale
    );
    if let Ok(mut last) = LAST_APPLIED.lock() {
        if last.as_deref() == Some(key.as_str()) {
            return false;
        }
        *last = Some(key);
    }
    let available = cx.text_system().all_font_names();
    let resolved = resolve(&css_stack(prefs), &available);
    if let Ok(mut slot) = PREF_STACK.lock() {
        *slot = Some(resolved);
    }
    commit(cx)
}

/// The font the preferences resolved to ([`apply`]).
static PREF_STACK: std::sync::Mutex<Option<(String, Vec<String>)>> = std::sync::Mutex::new(None);

/// The font a theme's CSS asks for (`body { font-family: ... }`,
/// `--vrcx-app-font-family`), as family names; it replaces the preferences'
/// font while set.
static THEME_FONT: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// Sets (or, with `None`, removes) the font a theme's CSS asks for: the
/// names of a CSS `font-family` list (`parse_css_font_list`, generic
/// families included). Returns whether the font in use changed.
pub fn set_theme_font(names: Option<Vec<String>>, cx: &mut App) -> bool {
    let names = names.map(|mut list| {
        // Like `applyAppFontPreferences`: the platform UI font ends the stack.
        if !list.iter().any(|n| n.eq_ignore_ascii_case("system-ui")) {
            list.push("system-ui".to_string());
        }
        list
    });
    if let Ok(mut slot) = THEME_FONT.lock() {
        if *slot == names {
            return false;
        }
        *slot = names;
    }
    commit(cx)
}

/// Applies the theme's font when it set one, else the preferences' one.
fn commit(cx: &mut App) -> bool {
    let theme_names = THEME_FONT.lock().ok().and_then(|slot| slot.clone());
    let (family, fallbacks) = match theme_names {
        Some(names) => {
            let available = cx.text_system().all_font_names();
            resolve(&names, &available)
        }
        None => match PREF_STACK.lock().ok().and_then(|slot| slot.clone()) {
            Some(resolved) => resolved,
            // Nothing resolved yet: the bundled default.
            None => (crate::theme::FONT.to_string(), Vec::new()),
        },
    };
    crate::theme::set_font_stack(&family, fallbacks, cx)
}

/// The installed font families, for pickers; the platform's own list
/// (`all_font_names`), minus names starting with `.` or `@` (internal and
/// vertical variants), sorted and de-duplicated case-insensitively.
pub fn installed_families(cx: &App) -> Vec<String> {
    normalize_names(cx.text_system().all_font_names())
}

/// The name clean-up of `normalize_font_family_names` in `host-desktop`.
pub fn normalize_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::BTreeMap::<String, String>::new();
    for name in names {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.starts_with('@') || trimmed.starts_with('.') {
            continue;
        }
        seen.entry(trimmed.to_lowercase())
            .or_insert_with(|| trimmed.to_string());
    }
    seen.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn families_and_packs_normalise() {
        assert_eq!(normalize_family(" Inter "), "inter");
        assert_eq!(normalize_family("nope"), "geist");
        assert_eq!(normalize_family("CUSTOM"), "custom");
        assert_eq!(normalize_cjk_pack("PuHuiTi"), "puhuiti");
        assert_eq!(normalize_cjk_pack("x"), "noto");
    }

    #[test]
    fn css_lists_parse_with_quotes_and_escapes() {
        assert_eq!(
            parse_css_font_list("'My Font', \"Other, One\", Arial , system-ui"),
            names(&["My Font", "Other, One", "Arial", "system-ui"])
        );
        assert_eq!(parse_css_font_list("'It\\'s'"), names(&["It's"]));
        assert!(parse_css_font_list("  ").is_empty());
    }

    #[test]
    fn the_stack_follows_the_preferences() {
        let geist = FontPrefs {
            family: "geist",
            custom_family: "",
            cjk_pack: "noto",
            locale: "en",
        };
        assert_eq!(
            css_stack(&geist),
            names(&["Geist Variable", "Geist", "system-ui"])
        );
        let ja = FontPrefs {
            locale: "ja",
            ..geist
        };
        assert_eq!(css_stack(&ja)[2], "Noto Sans JP");
        let system_ja = FontPrefs {
            cjk_pack: "system",
            ..ja
        };
        assert!(!css_stack(&system_ja).iter().any(|n| n.starts_with("Noto")));
        let custom = FontPrefs {
            family: "custom",
            custom_family: "'My Font', serif",
            ..geist
        };
        assert_eq!(css_stack(&custom), names(&["My Font", "serif"]));
        let empty_custom = FontPrefs {
            custom_family: "",
            ..custom
        };
        assert_eq!(css_stack(&empty_custom)[1], "Geist");
    }

    #[test]
    fn resolving_picks_the_first_available_and_keeps_the_rest() {
        let available = names(&["Geist", "Segoe UI", "Yu Gothic UI"]);
        let stack = names(&["Inter", "Yu Gothic UI", "system-ui"]);
        let (family, fallbacks) = resolve(&stack, &available);
        assert_eq!(family, "Yu Gothic UI");
        assert_eq!(fallbacks, names(&["Segoe UI", "Geist"]));
        // Nothing available: the bundled font.
        let (family, fallbacks) = resolve(&names(&["Nope"]), &names(&["Segoe UI"]));
        assert_eq!(family, crate::theme::FONT);
        assert!(fallbacks.is_empty());
        // Case-insensitive, returning the installed spelling.
        let (family, _) = resolve(&names(&["segoe ui"]), &available);
        assert_eq!(family, "Segoe UI");
    }

    #[test]
    fn font_names_are_cleaned() {
        assert_eq!(
            normalize_names(names(&[
                "Arial",
                "arial",
                "@Vertical",
                ".Hidden",
                " ",
                "Zed"
            ])),
            names(&["Arial", "Zed"])
        );
    }
}
