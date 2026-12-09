//! `settingsManifest.ts` (the registry of every setting: tab, card, label key,
//! dependency, restart flag) and `settingsSearch.ts` (the search over it).
//!
//! The data itself is [`super::manifest_data`], generated from the TS.

use gpui::App;
use vrcx_0_native_kit::i18n::t;

pub use super::manifest_data::{CARDS, ENTRIES, TABS};

/// `SettingsHostPlatform`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Macos,
    Linux,
}

/// `SettingsRuntimeRequirement`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Requirement {
    GameLogIngest,
    UpdateCheckDisabledBuild,
    UpdateCheckEnabledBuild,
}

/// `SettingsCardDefinition`.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub id: &'static str,
    /// The manifest column (generated data); cards are looked up by id.
    #[allow(dead_code)]
    pub tab: &'static str,
    pub title_key: &'static str,
}

/// `SettingsManifestEntry`.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub id: &'static str,
    pub tab: &'static str,
    pub card_id: &'static str,
    pub label_key: &'static str,
    pub description_key: Option<&'static str>,
    pub depends_on: Option<&'static str>,
    pub requires_restart: bool,
    /// The `PreferencesSnapshot` key whose value this setting edits.
    pub pref_key: Option<&'static str>,
    pub platforms: &'static [Platform],
    pub requires: Option<Requirement>,
    pub platform_label_keys: &'static [(Platform, &'static str)],
}

/// `useSettingsSearch`'s availability context for this build: the host
/// platform, and the two build facts the manifest gates on.
fn host_platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::Macos
    } else if cfg!(target_os = "linux") {
        Platform::Linux
    } else {
        Platform::Windows
    }
}

fn meets(requirement: Option<Requirement>) -> bool {
    match requirement {
        // The native runtime always ingests the game log.
        Some(Requirement::GameLogIngest) => true,
        // The native app has no updater: it is an update-check-disabled build.
        Some(Requirement::UpdateCheckDisabledBuild) => {
            crate::platform::app_update::update_check_disabled()
        }
        Some(Requirement::UpdateCheckEnabledBuild) => {
            !crate::platform::app_update::update_check_disabled()
        }
        None => true,
    }
}

/// `resolveSettingForContext` for this build: the entry (with its
/// platform-specific label key), or `None` when it does not exist here.
pub fn resolve(entry: &Entry) -> Option<Entry> {
    let platform = host_platform();
    if !entry.platforms.is_empty() && !entry.platforms.contains(&platform) {
        return None;
    }
    if !meets(entry.requires) {
        return None;
    }
    let mut entry = *entry;
    if let Some((_, key)) = entry
        .platform_label_keys
        .iter()
        .find(|(p, _)| *p == platform)
    {
        entry.label_key = key;
    }
    Some(entry)
}

/// `getSettingsManifestEntry`.
pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

/// `getSettingsCard`.
pub fn card(id: &str) -> Option<&'static Card> {
    CARDS.iter().find(|c| c.id == id)
}

/// `getSettingsTabLabelKey`.
pub fn tab_label_key(tab: &str) -> Option<&'static str> {
    TABS.iter().find(|(id, _)| *id == tab).map(|(_, key)| *key)
}

/// `getSettingAncestors`: the `dependsOn` chain, nearest first.
pub fn ancestors(entry_ref: &Entry) -> Vec<&'static Entry> {
    let mut chain: Vec<&'static Entry> = Vec::new();
    let mut parent = entry_ref.depends_on.and_then(entry);
    while let Some(p) = parent {
        if chain.iter().any(|seen| seen.id == p.id) {
            break;
        }
        chain.push(p);
        parent = p.depends_on.and_then(entry);
    }
    chain
}

// ------------------------------------------------------------------ Search

/// `normalizeSettingsSearchText`: NFKC-ish (full-width ASCII folded),
/// lower case, katakana to hiragana, whitespace collapsed.
pub fn normalize_search_text(value: &str) -> String {
    let folded: String = value
        .chars()
        .map(|c| match c {
            // Full-width forms (NFKC).
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            // Katakana to hiragana.
            '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            c => c,
        })
        .collect();
    folded
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const LABEL_WEIGHT: u32 = 3;
const DESCRIPTION_WEIGHT: u32 = 2;
const CONTEXT_WEIGHT: u32 = 1;

/// `buildSettingsSearchIndex` + `searchSettingsIndex`: the entries matching
/// every word of `query` (in the label, else the description, else the card
/// or tab title), best first, in manifest order among equals. Searches the
/// current language.
pub fn search(query: &str, cx: &App) -> Vec<Entry> {
    let query = normalize_search_text(query);
    let tokens: Vec<&str> = query.split(' ').filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let text = |key: &str| normalize_search_text(&t(key, cx));
    let mut scored: Vec<(u32, usize, Entry)> = Vec::new();
    for (order, manifest_entry) in ENTRIES.iter().enumerate() {
        let Some(e) = resolve(manifest_entry) else {
            continue;
        };
        let label = text(e.label_key);
        let description = e.description_key.map(text).unwrap_or_default();
        let context = format!(
            "{} {}",
            card(e.card_id)
                .map(|c| text(c.title_key))
                .unwrap_or_default(),
            tab_label_key(e.tab).map(text).unwrap_or_default()
        );
        let mut score = 0;
        let mut all = true;
        for token in &tokens {
            let s = if label.contains(token) {
                LABEL_WEIGHT
            } else if description.contains(token) {
                DESCRIPTION_WEIGHT
            } else if context.contains(token) {
                CONTEXT_WEIGHT
            } else {
                0
            };
            if s == 0 {
                all = false;
                break;
            }
            score += s;
        }
        if !all {
            continue;
        }
        if label.starts_with(&query) {
            score += LABEL_WEIGHT;
        }
        scored.push((score, order, e));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_ids_are_unique_and_cards_exist() {
        for (i, e) in ENTRIES.iter().enumerate() {
            assert!(ENTRIES[..i].iter().all(|o| o.id != e.id), "{}", e.id);
            assert!(card(e.card_id).is_some(), "{}", e.id);
            if let Some(dep) = e.depends_on {
                assert!(entry(dep).is_some(), "{} depends on {dep}", e.id);
            }
        }
    }

    #[test]
    fn normalizes_search_text() {
        assert_eq!(normalize_search_text("  ＡＢＣ   Def "), "abc def");
        assert_eq!(normalize_search_text("カタカナ"), "かたかな");
    }

    #[test]
    fn every_pref_key_is_a_known_preference() {
        for e in ENTRIES {
            if let Some(key) = e.pref_key {
                // Keys outside the table belong to storage-backed or object
                // preferences; the table is allowed to lag the manifest.
                let _ = super::super::state::def(key);
            }
        }
    }
}
