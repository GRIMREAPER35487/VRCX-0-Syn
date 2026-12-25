//! The preferences snapshot and its defaults (`settingsDefaultPrefs.ts`,
//! `settingsFieldState.ts`), and the page's small shared state
//! (`settingsHighlightStore.ts`, `restartPendingStore`, the open/closed
//! cards of `navigationCacheStore`).
//!
//! [`Prefs`] is the one way settings read and write preferences:
//!
//! - **Read** from `Session::preferences` (the loaded `PreferencesSnapshot`,
//!   keyed by its serialized names), falling back to the default in
//!   [`PREFS`].
//! - **Write** both the config row (`Session::set_config`, with the key and
//!   value format the TSX uses: bools are `"true"`/`"false"`, ints decimal,
//!   objects JSON) and the in-memory snapshot, so everything that reads
//!   `Session::pref_bool(..)` (feed, nav, dialogs) changes at once.

use std::collections::HashMap;

use gpui::{App, Entity, Global, ScrollHandle};
use serde_json::{json, Value};

use crate::session::Session;

pub use super::prefs_table::PREFS;

/// A preference's default (`DEFAULT_PREFERENCES`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PrefDefault {
    Bool(bool),
    Int(i64),
    Str(&'static str),
}

/// One preference: its snapshot key, the config key it is stored under and
/// its default.
#[derive(Clone, Copy, Debug)]
pub struct PrefDef {
    pub key: &'static str,
    pub config: &'static str,
    pub default: PrefDefault,
}

/// The definition of a snapshot key (`tableLimits.maxTableSize` for the
/// nested ones). Keys are case-sensitive, spelled as the snapshot spells
/// them (`notificationTTS`, not the field's camelCase).
pub fn def(key: &str) -> Option<&'static PrefDef> {
    PREFS.iter().find(|d| d.key == key)
}

/// `SETTINGS_DEFAULT_VALUES[key]` as a bool; `false` when not a bool.
pub fn default_bool(key: &str) -> bool {
    matches!(def(key).map(|d| d.default), Some(PrefDefault::Bool(true)))
}

/// `SETTINGS_DEFAULT_VALUES[key]` as an int.
pub fn default_int(key: &str) -> i64 {
    match def(key).map(|d| d.default) {
        Some(PrefDefault::Int(v)) => v,
        _ => 0,
    }
}

/// `SETTINGS_DEFAULT_VALUES[key]` as a string.
pub fn default_str(key: &str) -> &'static str {
    match def(key).map(|d| d.default) {
        Some(PrefDefault::Str(v)) => v,
        _ => "",
    }
}

fn lookup<'a>(snapshot: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(snapshot, |value, part| value.get(part))
}

fn store(snapshot: &mut Value, key: &str, new: Value) {
    if !snapshot.is_object() {
        *snapshot = json!({});
    }
    let mut node = snapshot;
    let mut parts = key.split('.').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            node[part] = new;
            return;
        }
        if !node[part].is_object() {
            node[part] = json!({});
        }
        node = &mut node[part];
    }
}

/// Typed access to the preferences. Cheap to clone; hold one per tab view.
#[derive(Clone)]
pub struct Prefs {
    session: Entity<Session>,
}

impl Prefs {
    pub fn new(session: Entity<Session>) -> Self {
        Self { session }
    }

    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    fn value<'a>(&self, key: &str, cx: &'a App) -> Option<&'a Value> {
        lookup(&self.session.read(cx).preferences, key)
    }

    /// The current bool (the loaded value, else the default).
    pub fn bool(&self, key: &str, cx: &App) -> bool {
        self.value(key, cx)
            .and_then(Value::as_bool)
            .unwrap_or_else(|| default_bool(key))
    }

    pub fn int(&self, key: &str, cx: &App) -> i64 {
        self.value(key, cx)
            .and_then(Value::as_i64)
            .unwrap_or_else(|| default_int(key))
    }

    pub fn string(&self, key: &str, cx: &App) -> String {
        self.value(key, cx)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| default_str(key).to_string())
    }

    /// The raw snapshot value (objects and lists such as `trustColor`,
    /// `tablePageSizes`).
    pub fn json(&self, key: &str, cx: &App) -> Option<Value> {
        self.value(key, cx).cloned()
    }

    /// `isSettingModified`: the value differs from the default (false for
    /// keys without a bool/int/string default).
    pub fn is_modified(&self, key: &str, cx: &App) -> bool {
        match def(key).map(|d| d.default) {
            Some(PrefDefault::Bool(d)) => self.bool(key, cx) != d,
            Some(PrefDefault::Int(d)) => self.int(key, cx) != d,
            Some(PrefDefault::Str(d)) => self.string(key, cx) != d,
            None => false,
        }
    }

    /// `saveBoolPreference`.
    pub fn set_bool(&self, key: &str, value: bool, cx: &mut App) {
        self.write(key, json!(value), value.to_string(), cx);
    }

    /// `setIntConfigPreference` (the caller clamps).
    pub fn set_int(&self, key: &str, value: i64, cx: &mut App) {
        self.write(key, json!(value), value.to_string(), cx);
    }

    /// `saveStringPreference`.
    pub fn set_string(&self, key: &str, value: &str, cx: &mut App) {
        self.write(key, json!(value), value.to_string(), cx);
    }

    /// An object or list stored as JSON text (`setObject` / `setArray`): the
    /// snapshot gets `value`, the config row its JSON.
    pub fn set_json(&self, key: &str, value: Value, cx: &mut App) {
        let text = value.to_string();
        self.write(key, value, text, cx);
    }

    /// [`Self::set_json`] with the toast title key to show when the write
    /// fails and the error has no message of its own.
    pub fn set_json_or(&self, key: &str, value: Value, failure_key: &'static str, cx: &mut App) {
        let text = value.to_string();
        self.write_or(key, value, text, failure_key, cx);
    }

    /// Writes several config rows at once and patches the snapshot
    /// (`configRepository.setMany` + `setPrefs`), for settings that span
    /// keys (the custom font, the table limits). `entries` are
    /// (snapshot key, snapshot value, config text).
    pub fn set_many(&self, entries: Vec<(&'static str, Value, String)>, cx: &mut App) {
        self.set_many_or(entries, "view.settings.toast.failed_to_save_setting", cx);
    }

    /// [`Self::set_many`] with the toast title key to show when the write
    /// fails and the error has no message of its own.
    pub fn set_many_or(
        &self,
        entries: Vec<(&'static str, Value, String)>,
        failure_key: &'static str,
        cx: &mut App,
    ) {
        self.session.update(cx, |s, cx| {
            let mut writes = Vec::new();
            for (key, value, text) in entries {
                let Some(d) = def(key) else {
                    tracing::warn!("settings: unknown preference {key}");
                    continue;
                };
                store(&mut s.preferences, key, value);
                writes.push((d.config, text));
            }
            s.set_config_or(writes, failure_key, cx);
            cx.notify();
        });
    }

    /// Resets one preference to its default (the field's reset button).
    pub fn reset(&self, key: &str, cx: &mut App) {
        match def(key).map(|d| d.default) {
            Some(PrefDefault::Bool(v)) => self.set_bool(key, v, cx),
            Some(PrefDefault::Int(v)) => self.set_int(key, v, cx),
            Some(PrefDefault::Str(v)) => self.set_string(key, v, cx),
            None => {}
        }
    }

    fn write(&self, key: &str, value: Value, text: String, cx: &mut App) {
        self.write_or(
            key,
            value,
            text,
            "view.settings.toast.failed_to_save_setting",
            cx,
        );
    }

    fn write_or(
        &self,
        key: &str,
        value: Value,
        text: String,
        failure_key: &'static str,
        cx: &mut App,
    ) {
        let Some(d) = def(key) else {
            tracing::warn!("settings: unknown preference {key}");
            return;
        };
        self.session.update(cx, |s, cx| {
            store(&mut s.preferences, key, value);
            s.set_config_or(vec![(d.config, text)], failure_key, cx);
            cx.notify();
        });
    }

    /// `findDisabledAncestor`: the farthest `dependsOn` ancestor whose
    /// preference is off, which blocks the setting.
    pub fn blocking_ancestor(
        &self,
        entry: &super::manifest::Entry,
        cx: &App,
    ) -> Option<&'static super::manifest::Entry> {
        let mut blocking = None;
        for ancestor in super::manifest::ancestors(entry) {
            if let Some(key) = ancestor.pref_key {
                if matches!(def(key).map(|d| d.default), Some(PrefDefault::Bool(_)))
                    && !self.bool(key, cx)
                {
                    blocking = Some(ancestor);
                }
            }
        }
        blocking
    }
}

// ----------------------------------------------------------------- Globals

/// `useSettingsHighlightStore`: the setting a search or deep link opened,
/// and what it takes to scroll it into view.
#[derive(Default)]
pub struct Highlight {
    id: Option<String>,
    /// The row still has to be scrolled to.
    scroll_pending: bool,
    /// The shown tab's scroll position.
    tab_scroll: Option<ScrollHandle>,
}
impl Global for Highlight {}

/// The highlighted setting id.
pub fn highlighted(cx: &App) -> Option<String> {
    cx.try_global::<Highlight>().and_then(|h| h.id.clone())
}

pub fn set_highlight(id: Option<String>, cx: &mut App) {
    let highlight = cx.default_global::<Highlight>();
    highlight.scroll_pending = id.is_some();
    highlight.id = id;
}

/// The shown tab's scroll handle, for [`take_scroll`].
pub fn set_tab_scroll(handle: ScrollHandle, cx: &mut App) {
    cx.default_global::<Highlight>().tab_scroll = Some(handle);
}

/// Whether the highlighted row still has to be scrolled to.
pub fn scroll_pending(cx: &App) -> bool {
    cx.try_global::<Highlight>()
        .is_some_and(|h| h.scroll_pending)
}

/// The tab's scroll handle, once for each highlight.
pub fn take_scroll(cx: &mut App) -> Option<ScrollHandle> {
    let highlight = cx.default_global::<Highlight>();
    if !highlight.scroll_pending {
        return None;
    }
    let handle = highlight.tab_scroll.clone()?;
    highlight.scroll_pending = false;
    Some(handle)
}

/// `useRestartPendingStore`.
#[derive(Default)]
pub struct RestartPending(pub bool);
impl Global for RestartPending {}

/// Whether a setting that needs a restart was changed.
pub fn restart_pending(cx: &App) -> bool {
    cx.try_global::<RestartPending>().is_some_and(|p| p.0)
}

/// `markRestartPending`: shows the page's restart notice.
pub fn mark_restart_pending(cx: &mut App) {
    cx.set_global(RestartPending(true));
    cx.refresh_windows();
}

/// `navigationCacheStore.settingsCards`: cards the user collapsed or opened.
#[derive(Default)]
pub struct CardOpen(pub HashMap<String, bool>);
impl Global for CardOpen {}

pub fn card_open(card_id: &str, default_open: bool, cx: &App) -> bool {
    cx.try_global::<CardOpen>()
        .and_then(|c| c.0.get(card_id).copied())
        .unwrap_or(default_open)
}

pub fn set_card_open(card_id: &str, open: bool, cx: &mut App) {
    if !cx.has_global::<CardOpen>() {
        cx.set_global(CardOpen::default());
    }
    cx.global_mut::<CardOpen>()
        .0
        .insert(card_id.to_string(), open);
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_nested_keys() {
        assert!(default_bool("showNewDashboardButton"));
        assert!(!default_bool("ctrlWheelZoom"));
        assert_eq!(default_int("weekStartsOn"), 1);
        assert_eq!(default_str("tableDensity"), "standard");
        assert_eq!(default_int("tableLimits.maxTableSize"), 500);
        assert_eq!(
            def("accessibleStatusIndicators").map(|d| d.config),
            Some("VRCX_accessibleStatusIndicators")
        );
    }

    #[test]
    fn stores_nested_values() {
        let mut snapshot = Value::Null;
        store(&mut snapshot, "tableLimits.searchLimit", json!(20000));
        store(&mut snapshot, "dtHour12", json!(true));
        assert_eq!(
            lookup(&snapshot, "tableLimits.searchLimit"),
            Some(&json!(20000))
        );
        assert_eq!(lookup(&snapshot, "dtHour12"), Some(&json!(true)));
    }

    #[test]
    fn pref_keys_are_unique() {
        for (i, d) in PREFS.iter().enumerate() {
            assert!(PREFS[..i].iter().all(|o| o.key != d.key), "{}", d.key);
        }
    }

    /// The keys `PreferencesSnapshot` serializes to, read from its source
    /// (the loader is private to the runtime host).
    fn snapshot_keys() -> Vec<String> {
        let source = include_str!("../../../runtime-host-desktop/src/preferences.rs");
        let body = source
            .split_once("pub struct PreferencesSnapshot {")
            .and_then(|(_, rest)| rest.split_once("\n}"))
            .map(|(body, _)| body)
            .unwrap_or_default();
        let mut keys = Vec::new();
        let mut rename = None;
        for line in body.lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("#[serde(rename = \"") {
                rename = rest.split('"').next().map(str::to_string);
            } else if let Some((field, _)) = line
                .strip_prefix("pub ")
                .and_then(|rest| rest.split_once(':'))
            {
                keys.push(rename.take().unwrap_or_else(|| camel_case(field)));
            }
        }
        keys
    }

    fn camel_case(field: &str) -> String {
        let mut out = String::new();
        let mut upper = false;
        for c in field.chars() {
            if c == '_' {
                upper = true;
            } else if upper {
                out.push(c.to_ascii_uppercase());
                upper = false;
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn every_pref_key_is_in_the_snapshot() {
        let keys = snapshot_keys();
        for expected in ["weekStartsOn", "notificationTTS", "tableLimits"] {
            assert!(keys.iter().any(|k| k == expected), "{expected}");
        }
        for d in PREFS {
            let head = d.key.split('.').next().unwrap_or(d.key);
            assert!(keys.iter().any(|k| k == head), "{}", d.key);
        }
    }

    /// A key written with other casing anywhere in the app reads the default
    /// after a restart.
    #[test]
    fn no_source_misspells_a_snapshot_key() {
        let keys = snapshot_keys();
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut wrong = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).unwrap();
                let lower = source.to_ascii_lowercase();
                for key in &keys {
                    let quoted = format!("\"{key}\"");
                    for (at, _) in lower.match_indices(&quoted.to_ascii_lowercase()) {
                        if source[at..at + quoted.len()] != quoted {
                            wrong.push(format!("{}: {key}", path.display()));
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
