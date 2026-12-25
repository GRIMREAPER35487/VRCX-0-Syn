//! `InstanceActionBar`: join, open in game, self invite, rename, calendar
//! link, refresh and history buttons for an instance, with its summary
//! (`InstanceActionSummary`: players, friends, queue, 18+, close) and the
//! info tooltip (`InstanceInfoTooltipContent`).
//! `useInstanceActionBarController` is [`BarState`] plus the pure checks
//! below.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, prelude::*, AnyElement, App, ElementId, Entity, FontWeight, Hsla, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_date_filter, time_to_text, DateFilter, TimeUnitLabels};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{tooltip_text, Tooltip};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::actions::{self, LaunchDialogTarget};
use super::format::finite_json_number as number;
use super::json::{self, s};
use super::modal;
use super::user::hex;
use crate::roster::Place;
use crate::session::{instance_location_key, Session};

// ------------------------------------------------------------ Target

/// `LocationObjectRecord`: the location and its overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceTarget {
    pub location: String,
    pub launch_location: String,
    pub invite_location: String,
    pub instance_location: String,
    pub short_name: String,
    pub launch_token: String,
    pub world_name: String,
}

impl InstanceTarget {
    pub fn new(location: impl Into<String>) -> Self {
        Self {
            location: location.into(),
            ..Self::default()
        }
    }
}

/// `isUsableInstanceLocation`.
fn usable(place: &Place) -> bool {
    place.is_real_instance && !place.world_id.is_empty() && !place.instance_id.is_empty()
}

/// `buildInstanceActionTarget`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionTarget {
    pub launch_location: String,
    pub invite_location: String,
    pub instance_location: String,
    pub launch: Rc<Place>,
    pub invite: Rc<Place>,
    pub instance: Rc<Place>,
    pub short_name: String,
    pub launch_token: String,
    pub world_name: String,
}

impl ActionTarget {
    pub fn build(target: &InstanceTarget) -> Self {
        let pick = |v: &str, base: &str| {
            let v = v.trim();
            if v.is_empty() {
                base.to_string()
            } else {
                v.to_string()
            }
        };
        let base = target.location.trim().to_string();
        let launch_location = pick(&target.launch_location, &base);
        let invite_location = pick(&target.invite_location, &base);
        let instance_location = pick(&target.instance_location, &base);
        // Mostly one location three times: parsed once.
        let launch = Rc::new(Place::parse(&launch_location));
        let invite = if invite_location == launch_location {
            launch.clone()
        } else {
            Rc::new(Place::parse(&invite_location))
        };
        let instance = if instance_location == launch_location {
            launch.clone()
        } else {
            Rc::new(Place::parse(&instance_location))
        };
        let short_name = [
            target.short_name.trim(),
            launch.short_name.as_str(),
            invite.short_name.as_str(),
            instance.short_name.as_str(),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
        Self {
            launch_token: pick(&target.launch_token, &short_name),
            world_name: target.world_name.trim().to_string(),
            launch_location,
            invite_location,
            instance_location,
            launch,
            invite,
            instance,
            short_name,
        }
    }
    pub fn real_launch(&self) -> bool {
        usable(&self.launch)
    }
    pub fn real_invite(&self) -> bool {
        usable(&self.invite)
    }
    pub fn real_instance(&self) -> bool {
        usable(&self.instance)
    }
}

// ------------------------------------------------------------ Checks

/// `resolveInstanceSource`: the record with its `ref` under it.
pub fn instance_source(instance: &Value) -> Option<Value> {
    let source = instance.as_object()?;
    let Some(reference) = source.get("ref").and_then(Value::as_object) else {
        return Some(instance.clone());
    };
    let mut merged = reference.clone();
    for (k, v) in source {
        merged.insert(k.clone(), v.clone());
    }
    Some(Value::Object(merged))
}

/// `instanceUserCount`.
pub fn user_count(instance: Option<&Value>) -> Option<f64> {
    let i = instance?;
    ["userCount", "occupants", "n_users"]
        .iter()
        .find_map(|k| number(i.get(*k)).filter(|n| *n >= 0.))
        .or_else(|| {
            i.get("users")
                .and_then(Value::as_array)
                .map(|a| a.len() as f64)
        })
}

/// `instanceCapacity`.
pub fn capacity(instance: Option<&Value>) -> Option<f64> {
    let i = instance?;
    number(i.get("capacity")).or_else(|| number(i.pointer("/world/capacity")))
}

fn is_group_id(id: &str) -> bool {
    id.starts_with("grp_")
}

/// `hasGroupPermission`: the member's own permissions, or a role's.
pub fn has_group_permission(group: Option<&Value>, permission: &str) -> bool {
    let Some(group) = group else {
        return false;
    };
    let member = group.get("myMember");
    let direct = json::strings(member, "permissions");
    if direct.iter().any(|p| p == "*" || p == permission) {
        return true;
    }
    let role_ids = json::strings(member, "roleIds");
    group
        .get("roles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|role| {
            role.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty() && role_ids.iter().any(|r| r == id))
        })
        .any(|role| {
            json::strings(Some(role), "permissions")
                .iter()
                .any(|p| p == "*" || p == permission)
        })
}

fn groups(instance: Option<&Value>) -> [Option<&Value>; 2] {
    [
        instance.and_then(|i| i.get("group")),
        instance.and_then(|i| i.get("owner")),
    ]
}

/// `canCloseInstance`.
pub fn can_close(instance: Option<&Value>, user_id: &str) -> bool {
    let owner = s(instance, "ownerId");
    if owner.is_empty() || user_id.is_empty() {
        return false;
    }
    owner == user_id
        || (is_group_id(owner)
            && groups(instance)
                .iter()
                .any(|g| has_group_permission(*g, "group-instance-moderate")))
}

/// `canLinkInstanceCalendarEvent`.
pub fn can_link_calendar(instance: Option<&Value>) -> bool {
    is_group_id(s(instance, "ownerId"))
        && groups(instance).iter().any(|g| {
            has_group_permission(*g, "group-instance-manage")
                && has_group_permission(*g, "group-instance-calendar-link")
        })
}

/// `canRenameInstance`.
pub fn can_rename(instance: Option<&Value>, user_id: &str) -> bool {
    let owner = s(instance, "ownerId");
    if owner.is_empty() || user_id.is_empty() {
        return false;
    }
    owner == user_id
        || (is_group_id(owner)
            && groups(instance)
                .iter()
                .any(|g| has_group_permission(*g, "group-instance-manage")))
}

// ------------------------------------------------------------ Languages

/// `translatedLanguageNameKeys`.
const TRANSLATED_LANGUAGES: [&str; 11] = [
    "ase", "asf", "bfi", "cmn", "dse", "fsl", "gsg", "jsl", "kvk", "nzs", "tws",
];

/// `fallbackLanguageDisplayNames`: each language in its own words.
const NATIVE_LANGUAGE_NAMES: &[(&str, &str)] = &[
    ("afr", "Afrikaans"),
    ("ara", "العربية"),
    ("ase", "American Sign Language"),
    ("asf", "Auslan (Australian Sign Language)"),
    ("ben", "বাংলা"),
    ("bfi", "British Sign Language"),
    ("bul", "български"),
    ("ces", "Čeština"),
    ("cmn", "官话"),
    ("cym", "Cymraeg"),
    ("dan", "Dansk"),
    ("deu", "Deutsch"),
    ("dse", "Nederlandse Gebarentaal"),
    ("ell", "Ελληνικά"),
    ("eng", "English"),
    ("epo", "Esperanto"),
    ("est", "eesti"),
    ("fil", "Filipino"),
    ("fin", "Suomi"),
    ("fra", "Français"),
    ("fsl", "langue des signes française"),
    ("gla", "Gàidhlig"),
    ("gle", "Gaeilge"),
    ("gsg", "Deutsche Gebärdensprache"),
    ("heb", "עברית"),
    ("hin", "हिन्दी"),
    ("hmn", "Hmoob"),
    ("hrv", "hrvatski"),
    ("hun", "Magyar"),
    ("hye", "հայերեն"),
    ("ind", "Bahasa Indonesia"),
    ("isl", "íslenska"),
    ("ita", "Italiano"),
    ("jpn", "日本語"),
    ("jsl", "日本手話"),
    ("kor", "한국어"),
    ("kvk", "한국 수화 언어"),
    ("lav", "Latviešu"),
    ("lit", "lietuvių"),
    ("ltz", "Lëtzebuergesch"),
    ("mar", "मराठी"),
    ("mkd", "македонски"),
    ("mlt", "Malti"),
    ("mri", "Māori"),
    ("msa", "Bahasa Melayu"),
    ("nld", "Nederlands"),
    ("nor", "Norsk"),
    ("nzs", "New Zealand Sign Language"),
    ("pol", "Polski"),
    ("por", "Português"),
    ("ron", "Română"),
    ("rus", "Русский"),
    ("sco", "Scots"),
    ("slk", "slovenčina"),
    ("slv", "slovenščina"),
    ("spa", "Español"),
    ("swe", "Svenska"),
    ("tel", "తెలుగు"),
    ("tha", "ภาษาไทย"),
    ("tok", "toki pona"),
    ("tur", "Türkçe"),
    ("tws", "潮州話"),
    ("ukr", "украї́нська"),
    ("vie", "Tiếng Việt"),
    ("wuu", "吳語"),
    ("yue", "廣東話"),
    ("zho", "中文"),
    ("zxx", "No linguistic content"),
];

/// The two-letter codes `Intl.getCanonicalLocales` gives for the spoken
/// language keys.
const SHORT_LANGUAGE_CODES: &[(&str, &str)] = &[
    ("eng", "en"),
    ("kor", "ko"),
    ("rus", "ru"),
    ("spa", "es"),
    ("por", "pt"),
    ("zho", "zh"),
    ("deu", "de"),
    ("jpn", "ja"),
    ("fra", "fr"),
    ("swe", "sv"),
    ("nld", "nl"),
    ("pol", "pl"),
    ("dan", "da"),
    ("nor", "no"),
    ("ita", "it"),
    ("tha", "th"),
    ("fin", "fi"),
    ("hun", "hu"),
    ("ces", "cs"),
    ("tur", "tr"),
    ("ara", "ar"),
    ("ron", "ro"),
    ("vie", "vi"),
    ("ukr", "uk"),
    ("mlt", "mt"),
    ("ind", "id"),
    ("hrv", "hr"),
    ("heb", "he"),
    ("afr", "af"),
    ("ben", "bn"),
    ("bul", "bg"),
    ("cym", "cy"),
    ("ell", "el"),
    ("est", "et"),
    ("gla", "gd"),
    ("gle", "ga"),
    ("hin", "hi"),
    ("hye", "hy"),
    ("isl", "is"),
    ("lav", "lv"),
    ("lit", "lt"),
    ("ltz", "lb"),
    ("mar", "mr"),
    ("mkd", "mk"),
    ("msa", "ms"),
    ("slk", "sk"),
    ("slv", "sl"),
    ("tel", "te"),
    ("mri", "mi"),
    ("epo", "eo"),
];

/// `normalizeLanguageKey`.
fn language_key(key: &str) -> String {
    let key = key.trim().to_lowercase();
    key.strip_prefix("language_").unwrap_or(&key).to_string()
}

/// `fallbackLanguageDisplayName`: the native name, else the key in capitals.
pub fn native_language_name(key: &str) -> String {
    let key = language_key(key);
    NATIVE_LANGUAGE_NAMES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| key.to_uppercase())
}

/// `languageShortCode`: the two-letter code where there is one, in capitals.
pub fn language_short_code(key: &str) -> String {
    let key = language_key(key);
    SHORT_LANGUAGE_CODES
        .iter()
        .find(|(k, _)| *k == key && !TRANSLATED_LANGUAGES.contains(k))
        .map_or(key.as_str(), |(_, short)| *short)
        .to_uppercase()
}

/// `languageDetail`, a language badge's tooltip: the name, the native name
/// when it says more, and the short code.
pub fn language_detail(key: &str, native: &str, cx: &App) -> String {
    let name = language_name(key, cx);
    let native = match native.trim() {
        "" => native_language_name(key),
        native => native.to_string(),
    };
    let code = language_short_code(key);
    if !native.is_empty() && native != name {
        format!("{name} \u{b7} {native} ({code})")
    } else {
        format!("{name} ({code})")
    }
}

/// `createLanguageNamer` for English: `Intl.DisplayNames(['en'])` names,
/// the translated sign-language names, else the native name or the code.
pub fn language_name(key: &str, cx: &App) -> String {
    let key = language_key(key);
    if key.is_empty() {
        return String::new();
    }
    if TRANSLATED_LANGUAGES.contains(&key.as_str()) {
        let name = t(&format!("common.spoken_language.{key}"), cx);
        if !name.is_empty() && name.as_ref() != format!("common.spoken_language.{key}") {
            return name.to_string();
        }
    }
    let english = match key.as_str() {
        "eng" => "English",
        "kor" => "Korean",
        "rus" => "Russian",
        "spa" => "Spanish",
        "por" => "Portuguese",
        "zho" => "Chinese",
        "deu" => "German",
        "jpn" => "Japanese",
        "fra" => "French",
        "swe" => "Swedish",
        "nld" => "Dutch",
        "pol" => "Polish",
        "dan" => "Danish",
        "nor" => "Norwegian",
        "ita" => "Italian",
        "tha" => "Thai",
        "fin" => "Finnish",
        "hun" => "Hungarian",
        "ces" => "Czech",
        "tur" => "Turkish",
        "ara" => "Arabic",
        "ron" => "Romanian",
        "vie" => "Vietnamese",
        "ukr" => "Ukrainian",
        "mlt" => "Maltese",
        "ind" => "Indonesian",
        "hrv" => "Croatian",
        "heb" => "Hebrew",
        "afr" => "Afrikaans",
        "ben" => "Bangla",
        "bul" => "Bulgarian",
        "cym" => "Welsh",
        "ell" => "Greek",
        "est" => "Estonian",
        "fil" => "Filipino",
        "gla" => "Scottish Gaelic",
        "gle" => "Irish",
        "hin" => "Hindi",
        "hmn" => "Hmong",
        "hye" => "Armenian",
        "isl" => "Icelandic",
        "lav" => "Latvian",
        "lit" => "Lithuanian",
        "ltz" => "Luxembourgish",
        "mar" => "Marathi",
        "mkd" => "Macedonian",
        "msa" => "Malay",
        "sco" => "Scots",
        "slk" => "Slovak",
        "slv" => "Slovenian",
        "tel" => "Telugu",
        "mri" => "Māori",
        "wuu" => "Wu Chinese",
        "yue" => "Cantonese",
        "epo" => "Esperanto",
        "tok" => "Toki Pona",
        "zxx" => "No linguistic content",
        _ => "",
    };
    if !english.is_empty() {
        return english.to_string();
    }
    native_language_name(&key)
}

/// `InstanceLanguageRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct LanguageRow {
    pub code: String,
    pub iso639: String,
    pub label: String,
    pub percent: i64,
    pub declared: bool,
}

impl LanguageRow {
    /// `instanceLanguageRowText`.
    pub fn text(&self) -> String {
        if self.percent != 0 {
            format!("{} {}%", self.label, self.percent)
        } else {
            self.label.clone()
        }
    }
}

/// `instanceLanguageRows`.
pub fn language_rows(instance: Option<&Value>, name: &dyn Fn(&str) -> String) -> Vec<LanguageRow> {
    let strings = |k: &str| -> Vec<String> {
        let mut all = json::strings(instance, k);
        all.retain(|s| !s.trim().is_empty());
        all
    };
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let specific = |code: &String| !same(code, "mul");
    let empty = serde_json::Map::new();
    let ratio = instance
        .and_then(|i| i.get("languageRatio"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let percent_of = |code: &str| -> i64 {
        ratio
            .iter()
            .find(|(k, _)| same(k, code))
            .map(|(_, v)| (number(Some(v)).unwrap_or(0.) * 100.).round() as i64)
            .unwrap_or(0)
    };
    let created: Vec<String> = strings("creationLanguages")
        .into_iter()
        .filter(specific)
        .collect();
    let listed = strings("languages");
    let specific_listed: Vec<String> = listed.iter().filter(|c| specific(c)).cloned().collect();
    let observed: Vec<String> = ratio
        .keys()
        .filter(|code| percent_of(code) > 0 && specific(code))
        .cloned()
        .collect();
    let languages: Vec<String> = if !created.is_empty() {
        let mut all = created.clone();
        all.extend(
            observed
                .iter()
                .filter(|code| !created.iter().any(|c| same(c, code)))
                .cloned(),
        );
        all
    } else if !specific_listed.is_empty() {
        specific_listed
    } else {
        observed
    };
    if languages.is_empty() {
        return Vec::new();
    }
    let base = |code: &str| code.split('-').next().unwrap_or(code).to_lowercase();
    let iso639 = strings("languagesIso639");
    let mut bases: Vec<String> = Vec::new();
    for code in &listed {
        let b = base(code);
        if !bases.contains(&b) {
            bases.push(b);
        }
    }
    let iso_of = |code: &str| -> String {
        bases
            .iter()
            .position(|b| *b == base(code))
            .and_then(|i| iso639.get(i).cloned())
            .unwrap_or_default()
    };
    let mut rows: Vec<LanguageRow> = languages
        .into_iter()
        .map(|code| {
            let region = code.split('-').nth(1).map(str::to_uppercase);
            let iso = iso_of(&code);
            let resolved = if iso.is_empty() {
                String::new()
            } else {
                name(&iso)
            };
            let name = if resolved.is_empty() {
                code.clone()
            } else {
                resolved
            };
            LanguageRow {
                label: match region {
                    Some(region) => format!("{name} ({region})"),
                    None => name,
                },
                percent: percent_of(&code),
                declared: created.iter().any(|c| same(c, &code)),
                iso639: iso,
                code,
            }
        })
        .collect();
    // Declared first (in order), then by share.
    rows.sort_by(|a, b| {
        b.declared.cmp(&a.declared).then_with(|| {
            if a.declared {
                std::cmp::Ordering::Equal
            } else {
                b.percent.cmp(&a.percent)
            }
        })
    });
    rows
}

/// `InstanceLanguageBadge`: an ISO 639 code (upper case) and its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageBadge {
    pub code: String,
    pub tooltip: String,
}

/// `instanceLanguageBadges`: one badge per language the host declared (or,
/// with none declared, per observed language). `declared` and `current`
/// make the tooltip lines ("Set by host: {languages}", "In instance now:
/// {languages}").
pub fn language_badges(
    rows: &[LanguageRow],
    declared: &dyn Fn(&str) -> String,
    current: &dyn Fn(&str) -> String,
) -> Vec<LanguageBadge> {
    let declared_rows: Vec<&LanguageRow> = rows.iter().filter(|r| r.declared).collect();
    let badge_rows: Vec<&LanguageRow> = if declared_rows.is_empty() {
        rows.iter().collect()
    } else {
        declared_rows.clone()
    };
    // `byIso`, in first-seen order.
    let mut by_iso: Vec<(String, Vec<&LanguageRow>)> = Vec::new();
    for row in badge_rows.iter().copied().filter(|r| !r.iso639.is_empty()) {
        match by_iso.iter_mut().find(|(iso, _)| *iso == row.iso639) {
            Some((_, group)) => group.push(row),
            None => by_iso.push((row.iso639.clone(), vec![row])),
        }
    }
    if declared_rows.is_empty() {
        return by_iso
            .into_iter()
            .map(|(iso, group)| LanguageBadge {
                code: iso.to_uppercase(),
                tooltip: group
                    .iter()
                    .map(|r| r.text())
                    .collect::<Vec<_>>()
                    .join(" · "),
            })
            .collect();
    }
    let mut now: Vec<&LanguageRow> = rows.iter().filter(|r| r.percent > 0).collect();
    now.sort_by_key(|r| std::cmp::Reverse(r.percent));
    let now = now.iter().map(|r| r.text()).collect::<Vec<_>>().join(" · ");
    let set_by_host = declared(
        &declared_rows
            .iter()
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>()
            .join(" · "),
    );
    let now = if now.is_empty() { now } else { current(&now) };
    let tooltip = [set_by_host, now]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    by_iso
        .into_iter()
        .map(|(iso, _)| LanguageBadge {
            code: iso.to_uppercase(),
            tooltip: tooltip.clone(),
        })
        .collect()
}

// ------------------------------------------------------------ State

/// `busy`: which action is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Busy {
    #[default]
    None,
    Launch,
    OpenInGame,
    Invite,
    Rename,
    CalendarLink,
    Refresh,
    Close,
}

/// The controller's state: what is running, and the instance record
/// (refreshed, renamed or closed in place).
pub struct BarState {
    busy: Busy,
    info: Option<Rc<Value>>,
    /// The `instance` input and location this state was made for; a change
    /// resets `info` (`setInstanceInfo(resolveInstanceSource(instance))`).
    seed: (Option<Value>, String, String),
}

impl BarState {
    fn sync(&mut self, instance: Option<&Value>, location: &str, endpoint: &str) {
        if self.seed.0.as_ref() != instance || !self.current(location, endpoint) {
            self.info = instance.and_then(instance_source).map(Rc::new);
            self.seed = (
                instance.cloned(),
                location.to_string(),
                endpoint.to_string(),
            );
        }
    }
    fn current(&self, location: &str, endpoint: &str) -> bool {
        self.seed.1 == location && self.seed.2 == endpoint
    }
}

/// Which way the summary's parts read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SummaryOrder {
    #[default]
    CountFirst,
    MarkersFirst,
}

/// `actionVariant`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActionVariant {
    #[default]
    Compact,
    Prominent,
}

/// A refresh handler that returns the instance record in place of
/// `getInstance` (`onRefresh`).
pub type RefreshOverride = std::rc::Rc<dyn Fn(String, &mut Window, &mut App) -> Option<Value>>;

/// `InstanceActionBar`.
#[derive(IntoElement)]
pub struct InstanceActionBar {
    id: ElementId,
    target: InstanceTarget,
    instance: Option<Value>,
    friend_count: usize,
    player_count: Option<f64>,
    capacity: Option<f64>,
    show_launch: bool,
    show_invite: bool,
    show_refresh: bool,
    show_history: bool,
    show_info: bool,
    show_summary: bool,
    info_at_start: bool,
    count_left: bool,
    order: SummaryOrder,
    disable_tooltip: bool,
    disable_info_tooltip: Option<bool>,
    refresh_tooltip: Option<SharedString>,
    history_tooltip: Option<SharedString>,
    on_refresh: Option<RefreshOverride>,
    on_history: Option<super::location::WindowAction>,
    variant: ActionVariant,
}

impl InstanceActionBar {
    pub fn new(id: impl Into<ElementId>, target: InstanceTarget) -> Self {
        Self {
            id: id.into(),
            target,
            instance: None,
            friend_count: 0,
            player_count: None,
            capacity: None,
            show_launch: true,
            show_invite: true,
            show_refresh: true,
            show_history: false,
            show_info: true,
            show_summary: true,
            info_at_start: false,
            count_left: false,
            order: SummaryOrder::CountFirst,
            disable_tooltip: false,
            disable_info_tooltip: None,
            refresh_tooltip: None,
            history_tooltip: None,
            on_refresh: None,
            on_history: None,
            variant: ActionVariant::Compact,
        }
    }
    /// The instance record (`instance`; a `ref` under it is merged).
    pub fn instance(mut self, instance: Option<Value>) -> Self {
        self.instance = instance;
        self
    }
    pub fn friend_count(mut self, n: usize) -> Self {
        self.friend_count = n;
        self
    }
    /// `playerCount` and `capacity` for when the record has none.
    pub fn counts(mut self, players: Option<f64>, capacity: Option<f64>) -> Self {
        self.player_count = players.filter(|n| *n >= 0.);
        self.capacity = capacity;
        self
    }
    pub fn show_launch(mut self, show: bool) -> Self {
        self.show_launch = show;
        self
    }
    pub fn show_invite(mut self, show: bool) -> Self {
        self.show_invite = show;
        self
    }
    pub fn show_refresh(mut self, show: bool) -> Self {
        self.show_refresh = show;
        self
    }
    /// The history button, and what it does (`onHistory`).
    pub fn history(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.show_history = true;
        self.on_history = Some(std::rc::Rc::new(f));
        self
    }
    pub fn show_info(mut self, show: bool) -> Self {
        self.show_info = show;
        self
    }
    /// Native-only: drop the count/markers summary, for a caller that shows
    /// it elsewhere (a second bar with the buttons hidden).
    pub fn show_summary(mut self, show: bool) -> Self {
        self.show_summary = show;
        self
    }
    /// `instanceInfoPlacement="start"`.
    pub fn info_at_start(mut self) -> Self {
        self.info_at_start = true;
        self
    }
    /// `instanceCountAlign="left"`.
    pub fn count_left(mut self) -> Self {
        self.count_left = true;
        self
    }
    pub fn order(mut self, order: SummaryOrder) -> Self {
        self.order = order;
        self
    }
    pub fn refresh_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.refresh_tooltip = Some(text.into());
        self
    }
    pub fn history_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.history_tooltip = Some(text.into());
        self
    }
    pub fn on_refresh(mut self, f: RefreshOverride) -> Self {
        self.on_refresh = Some(f);
        self
    }
    pub fn variant(mut self, variant: ActionVariant) -> Self {
        self.variant = variant;
        self
    }
}

fn child_id(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), name.into())
}

/// `toast.add({ type: 'error', title: error.message || fallback })`.
fn error_toast(message: Option<String>, fallback: &str, cx: &mut App) {
    let title: SharedString = match message.filter(|m| !m.trim().is_empty()) {
        Some(m) => m.into(),
        None => t(fallback, cx),
    };
    actions::toast(ToastKind::Error, title, cx);
}

/// Runs a VRChat instance request, then puts its record in `state` if the
/// bar still shows the same location.
#[allow(clippy::too_many_arguments)]
fn run_instance_request(
    state: &Entity<BarState>,
    session: &Entity<Session>,
    busy: Busy,
    location: String,
    endpoint: String,
    request: impl FnOnce(
            Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>>
        + Send
        + 'static,
    success_key: &'static str,
    failure_key: &'static str,
    cx: &mut App,
) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    state.update(cx, |s, cx| {
        s.busy = busy;
        cx.notify();
    });
    let state = state.downgrade();
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(request)
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| {
            let _ = state.update(cx, |s, cx| {
                s.busy = Busy::None;
                if let Ok(json) = &result {
                    if s.current(&location, &endpoint) && json.is_object() {
                        s.info = instance_source(json).map(Rc::new);
                    }
                }
                cx.notify();
            });
            match result {
                Ok(_) => actions::toast(ToastKind::Success, t(success_key, cx), cx),
                Err(message) => error_toast(Some(message), failure_key, cx),
            }
        });
    })
    .detach();
}

fn response_json(
    response: Result<vrcx_0_contracts::vrchat_api::VrchatResponse, impl std::fmt::Display>,
) -> Result<Value, String> {
    let response = response.map_err(|e| e.to_string())?;
    if !(200..300).contains(&response.status) {
        let message = serde_json::from_str::<Value>(&response.data)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        return Err(message);
    }
    Ok(serde_json::from_str(&response.data).unwrap_or(Value::Null))
}

/// `ActionButton`.
#[allow(clippy::too_many_arguments)]
fn action_button(
    id: ElementId,
    variant: ActionVariant,
    label: SharedString,
    text: Option<SharedString>,
    icon_name: &'static str,
    disable_tooltip: bool,
    loading: bool,
    disabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let prominent = variant == ActionVariant::Prominent;
    let show_text = prominent && text.is_some();
    let mut button = Button::new(
        id.clone(),
        if show_text {
            text.clone().unwrap_or_default()
        } else {
            SharedString::default()
        },
    )
    .icon(icon_name)
    .variant(ButtonVariant::Ghost)
    .size(if show_text {
        ButtonSize::Sm
    } else if prominent {
        ButtonSize::IconSm
    } else {
        ButtonSize::IconXsMd
    })
    .loading(loading)
    .disabled(disabled || loading)
    .on_click(move |_, window, cx| on_click(window, cx));
    if prominent {
        button = button.text_color(muted).icon_size(14.);
    }
    if show_text && text.as_ref() != Some(&label) {
        button = button.title(label.clone());
    }
    if disable_tooltip || show_text {
        return button.into_any_element();
    }
    Tooltip::new(child_id(&id, "tip"), button, label)
        .intent()
        .into_any_element()
}

impl RenderOnce for InstanceActionBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(session) = cx.try_global::<super::AppSession>().map(|s| s.0.clone()) else {
            return div().into_any_element();
        };
        let target = Rc::new(ActionTarget::build(&self.target));
        if target.instance_location.is_empty()
            && target.launch_location.is_empty()
            && target.invite_location.is_empty()
        {
            return div().into_any_element();
        }
        let (user_id, endpoint, game_running, joined_at_ms) = {
            let s = session.read(cx);
            let joined = instance_location_key(&target.instance_location)
                .and_then(|k| s.joined_at.get(&k).copied())
                .unwrap_or(0.);
            (
                s.user_id.to_string(),
                s.endpoint.clone(),
                s.game_running,
                joined,
            )
        };
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| BarState {
            busy: Busy::None,
            info: None,
            seed: (Some(Value::Bool(false)), String::new(), String::new()),
        });
        state.update(cx, |s, _| {
            s.sync(self.instance.as_ref(), &target.instance_location, &endpoint)
        });
        let (busy, info) = {
            let s = state.read(cx);
            (s.busy, s.info.clone())
        };
        let info_ref = info.as_deref();
        let count = user_count(info_ref);
        let resolved_count = count.or(self.player_count);
        let cap = capacity(info_ref).or(self.capacity).unwrap_or(0.);
        let has_count = count.is_some() || self.player_count.is_some();
        let closable = can_close(info_ref, &user_id);
        let linkable = can_link_calendar(info_ref);
        let renamable = can_rename(info_ref, &user_id);
        let has_summary =
            info.is_some() || has_count || cap != 0. || self.friend_count > 0 || joined_at_ms > 0.;
        let queue = number(info_ref.and_then(|i| i.get("queueSize"))).unwrap_or(0.);
        let age_gate = info_ref
            .and_then(|i| i.get("ageGate"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || target.instance_location.contains("~ageGate");
        let can_launch = self.show_launch && target.real_launch();
        let can_open = can_launch && game_running;
        let any_busy = busy != Busy::None;
        let muted = theme(cx).palette().get("muted-foreground");
        let id = self.id.clone();
        let mut buttons: Vec<AnyElement> = Vec::new();

        if can_launch {
            let target = target.clone();
            buttons.push(action_button(
                child_id(&id, "launch"),
                self.variant,
                t("dialog.instance.action.launch_instance", cx),
                Some(t("component.instance_action_bar.join", cx)),
                "log-in",
                self.disable_tooltip,
                busy == Busy::Launch,
                any_busy,
                move |window, cx| {
                    actions::launch_dialog(
                        LaunchDialogTarget {
                            tag: target.launch_location.clone(),
                            short_name: target.launch.short_name.clone(),
                            launch_token: target.short_name.clone(),
                            world_name: target.world_name.clone(),
                        },
                        window,
                        cx,
                    )
                },
                cx,
            ));
        }
        if can_open {
            let (target, state, session) = (target.clone(), state.clone(), session.clone());
            buttons.push(action_button(
                child_id(&id, "open"),
                self.variant,
                t("dialog.instance.action.open_in_game", cx),
                None,
                "gamepad-2",
                self.disable_tooltip,
                busy == Busy::OpenInGame,
                any_busy,
                move |_, cx| {
                    state.update(cx, |s, cx| {
                        s.busy = Busy::OpenInGame;
                        cx.notify();
                    });
                    let short = if target.launch.short_name.is_empty() {
                        target.short_name.clone()
                    } else {
                        target.launch.short_name.clone()
                    };
                    let done = state.downgrade();
                    actions::open_in_game_then(
                        &target.launch_location,
                        &short,
                        &session,
                        move |cx| {
                            let _ = done.update(cx, |s, cx| {
                                s.busy = Busy::None;
                                cx.notify();
                            });
                        },
                        cx,
                    );
                },
                cx,
            ));
        }
        if self.show_invite && target.real_invite() {
            let (target, state, session) = (target.clone(), state.clone(), session.clone());
            let label = t("dialog.instance.label.self_invite", cx);
            buttons.push(action_button(
                child_id(&id, "invite"),
                self.variant,
                label.clone(),
                Some(label),
                "mail",
                self.disable_tooltip,
                busy == Busy::Invite,
                any_busy,
                move |_, cx| {
                    state.update(cx, |s, cx| {
                        s.busy = Busy::Invite;
                        cx.notify();
                    });
                    let short = if target.invite.short_name.is_empty() {
                        target.short_name.clone()
                    } else {
                        target.invite.short_name.clone()
                    };
                    let done = state.downgrade();
                    actions::self_invite_then(
                        &target.invite_location,
                        &short,
                        &session,
                        move |cx| {
                            let _ = done.update(cx, |s, cx| {
                                s.busy = Busy::None;
                                cx.notify();
                            });
                        },
                        cx,
                    );
                },
                cx,
            ));
        }
        if renamable && target.real_instance() {
            let (location, state, session, endpoint) = (
                target.instance_location.clone(),
                state.clone(),
                session.clone(),
                endpoint.clone(),
            );
            let current_name = s(info_ref, "displayName").to_string();
            buttons.push(action_button(
                child_id(&id, "rename"),
                self.variant,
                t("component.instance_action_bar.rename.header", cx),
                None,
                "pencil",
                self.disable_tooltip,
                busy == Busy::Rename,
                any_busy,
                move |window, cx| {
                    let (location, state, session, endpoint, current) = (
                        location.clone(),
                        state.clone(),
                        session.clone(),
                        endpoint.clone(),
                        current_name.clone(),
                    );
                    modal::prompt(
                        modal::Prompt {
                            title: t("component.instance_action_bar.rename.header", cx).into(),
                            description: t("component.instance_action_bar.rename.description", cx)
                                .into(),
                            input_value: current.clone(),
                            confirm_text: t("common.actions.save", cx).into(),
                            cancel_text: t("common.actions.cancel", cx).into(),
                        },
                        move |value, _, cx| {
                            let Some(value) = value else {
                                return;
                            };
                            let next = value.trim().to_string();
                            if next == current {
                                return;
                            }
                            let request_location = location.clone();
                            run_instance_request(
                                &state,
                                &session,
                                Busy::Rename,
                                location,
                                endpoint,
                                move |h| {
                                    Box::pin(async move {
                                        response_json(
                                            h.vrchat_remote()
                                                .instance_display_name(
                                                    request_location,
                                                    (!next.is_empty()).then_some(next),
                                                )
                                                .await,
                                        )
                                    })
                                },
                                "component.instance_action_bar.rename.renamed",
                                "component.instance_action_bar.rename.failed",
                                cx,
                            );
                        },
                        window,
                        cx,
                    );
                },
                cx,
            ));
        }
        if linkable && target.real_instance() {
            // `InstanceCalendarLinkDialog`; a link or unlink refreshes the
            // record (`setInstanceInfo(resolveInstanceSource(json))`).
            let linked_state = state.clone();
            let (location, group) = (
                target.instance_location.clone(),
                s(info_ref, "ownerId").to_string(),
            );
            let current = s(info_ref, "calendarEntryId").to_string();
            buttons.push(action_button(
                child_id(&id, "calendar"),
                self.variant,
                t("component.instance_action_bar.calendar_link.header", cx),
                None,
                "calendar-plus",
                self.disable_tooltip,
                busy == Busy::CalendarLink,
                any_busy,
                move |window, cx| {
                    let state = linked_state.clone();
                    let on_linked: crate::dialogs::calendar_link::OnLinked =
                        std::rc::Rc::new(move |record: &Value, cx: &mut App| {
                            state.update(cx, |s, cx| {
                                s.info = instance_source(record).map(Rc::new);
                                cx.notify();
                            });
                        });
                    crate::dialogs::calendar_link::open_with(
                        (location.clone(), group.clone(), current.clone()),
                        Some(on_linked),
                        window,
                        cx,
                    )
                },
                cx,
            ));
        }
        if self.show_refresh && target.real_instance() {
            let (place, location, state, session, endpoint, on_refresh) = (
                target.instance.clone(),
                target.instance_location.clone(),
                state.clone(),
                session.clone(),
                endpoint.clone(),
                self.on_refresh.clone(),
            );
            let label = self
                .refresh_tooltip
                .clone()
                .unwrap_or_else(|| "Refresh instance info".into());
            buttons.push(action_button(
                child_id(&id, "refresh"),
                self.variant,
                label,
                Some(t("common.actions.refresh", cx)),
                "refresh-cw",
                self.disable_tooltip,
                busy == Busy::Refresh,
                any_busy,
                move |window, cx| {
                    if let Some(record) = on_refresh
                        .as_ref()
                        .and_then(|f| f(location.clone(), window, cx))
                    {
                        state.update(cx, |s, cx| {
                            s.info = instance_source(&record).map(Rc::new);
                            cx.notify();
                        });
                        actions::toast(
                            ToastKind::Success,
                            t("dialog.instance.success.instance_refreshed", cx),
                            cx,
                        );
                        return;
                    }
                    let (world, instance) = (place.world_id.clone(), place.instance_id.clone());
                    run_instance_request(
                        &state,
                        &session,
                        Busy::Refresh,
                        location.clone(),
                        endpoint.clone(),
                        move |h| {
                            Box::pin(async move {
                                response_json(h.vrchat_remote().instance_get(world, instance).await)
                            })
                        },
                        "dialog.instance.success.instance_refreshed",
                        "component.instance_action_bar.toast.failed_to_refresh_instance",
                        cx,
                    );
                },
                cx,
            ));
        }
        if self.show_history {
            let on_history = self.on_history.clone();
            let label = self
                .history_tooltip
                .clone()
                .unwrap_or_else(|| "Previous instance history".into());
            buttons.push(action_button(
                child_id(&id, "history"),
                self.variant,
                label,
                None,
                "history",
                self.disable_tooltip,
                false,
                any_busy,
                move |window, cx| {
                    if let Some(f) = &on_history {
                        f(window, cx)
                    }
                },
                cx,
            ));
        }

        // `InstanceActionSummary`.
        let summary = {
            let count_summary = (has_count || cap != 0.).then(|| {
                let shown = match resolved_count.filter(|_| has_count) {
                    Some(n) => format!("{n}"),
                    None => "—".to_string(),
                };
                let cap_text = if cap != 0. {
                    format!("/{cap}")
                } else {
                    String::new()
                };
                div()
                    .min_w(px(36.))
                    .when(self.count_left, |el| el.text_left())
                    .when(!self.count_left, |el| el.text_right())
                    .child(format!("{shown}{cap_text}"))
                    .into_any_element()
            });
            let mut markers: Vec<AnyElement> = Vec::new();
            if self.friend_count > 0 {
                markers.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(icon("users-round", 14., muted))
                        .child(self.friend_count.to_string())
                        .into_any_element(),
                );
            }
            if queue != 0. {
                markers.push(
                    div()
                        .child(format!(
                            "{} {queue}",
                            t("dialog.new_instance.queueEnabled", cx)
                        ))
                        .into_any_element(),
                );
            }
            if age_gate {
                let amber = hex("#f59e0b").unwrap_or(muted);
                markers.push(
                    Tooltip::new(
                        child_id(&id, "age-gate"),
                        div()
                            .flex()
                            .items_center()
                            .h(px(16.))
                            .px(px(4.))
                            .rounded(px(6.))
                            .bg(Hsla { a: 0.15, ..amber })
                            .text_color(hex("#fcd34d").unwrap_or(muted))
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("18+"),
                        t("dialog.new_instance.ageGate", cx),
                    )
                    .into_any_element(),
                );
            }
            let close_label = t("dialog.instance.action.close_instance", cx);
            let close_button = (self.show_info && closable).then(|| {
                let closed = !s(info_ref, "closedAt").is_empty();
                let (location, state, session, endpoint) = (
                    target.instance_location.clone(),
                    state.clone(),
                    session.clone(),
                    endpoint.clone(),
                );
                let button = Button::new(child_id(&id, "close"), "")
                    .icon("circle-x")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconXsMd)
                    .loading(busy == Busy::Close)
                    .disabled(any_busy || closed)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let (location, state, session, endpoint) = (
                            location.clone(),
                            state.clone(),
                            session.clone(),
                            endpoint.clone(),
                        );
                        modal::confirm(
                            modal::Confirm {
                                title: t("confirm.title", cx).into(),
                                description: t("confirm.close_instance", cx).into(),
                                destructive: true,
                                ..modal::Confirm::default()
                            },
                            move |ok, _, cx| {
                                if !ok {
                                    return;
                                }
                                let request_location = location.clone();
                                run_instance_request(
                                    &state,
                                    &session,
                                    Busy::Close,
                                    location,
                                    endpoint,
                                    move |h| {
                                        Box::pin(async move {
                                            response_json(
                                                h.vrchat_remote()
                                                    .instance_close(request_location, false)
                                                    .await,
                                            )
                                        })
                                    },
                                    "dialog.instance.label.instance_closed",
                                    "component.instance_action_bar.toast.failed_to_close_instance",
                                    cx,
                                );
                            },
                            window,
                            cx,
                        );
                    });
                if self.disable_tooltip {
                    button.into_any_element()
                } else {
                    Tooltip::new(child_id(&id, "close-tip"), button, close_label.clone())
                        .intent()
                        .into_any_element()
                }
            });
            let info_summary = (self.show_info && has_summary).then(|| {
                let row = div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .map(|el| match self.order {
                        SummaryOrder::MarkersFirst => el.children(markers).children(count_summary),
                        SummaryOrder::CountFirst => el.children(count_summary).children(markers),
                    });
                if self.disable_info_tooltip.unwrap_or(self.disable_tooltip) {
                    return row.into_any_element();
                }
                let info = info.clone();
                Tooltip::new(child_id(&id, "info"), row, "")
                    .intent()
                    .max_width(Some(384.))
                    .content(move |_, cx| info_tooltip(info.as_deref(), joined_at_ms, cx))
                    .into_any_element()
            });
            let calendar_id = s(info_ref, "calendarEntryId");
            let calendar_marker =
                (self.show_info && !calendar_id.is_empty() && !s(info_ref, "ownerId").is_empty())
                    .then(|| {
                        // `InstanceCalendarEventMarker`.
                        crate::dialogs::calendar_link::marker::CalendarEventMarker::new(
                            child_id(&id, "calendar-event"),
                            s(info_ref, "ownerId"),
                            info_ref
                                .and_then(|i| i.pointer("/group/name"))
                                .and_then(Value::as_str)
                                .unwrap_or_default(),
                            calendar_id,
                            info_ref
                                .and_then(|i| i.pointer("/group/myMember"))
                                .is_some_and(|m| !m.is_null() && m != &Value::Bool(false)),
                        )
                        .color(muted)
                        .into_any_element()
                    });
            (info_summary.is_some() || close_button.is_some() || calendar_marker.is_some()).then(
                || {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .children(calendar_marker)
                        .map(|el| match self.order {
                            SummaryOrder::MarkersFirst => {
                                el.children(close_button).children(info_summary)
                            }
                            SummaryOrder::CountFirst => {
                                el.children(info_summary).children(close_button)
                            }
                        })
                        .into_any_element()
                },
            )
        };

        let summary = summary.filter(|_| self.show_summary);
        let (start, end) = if self.info_at_start {
            (summary, None)
        } else {
            (None, summary)
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(start)
            .children(buttons)
            .children(end)
            .into_any_element()
    }
}

/// `InstanceInfoTooltipContent`.
fn info_tooltip(instance: Option<&Value>, joined_at_ms: f64, cx: &mut App) -> AnyElement {
    let platform = |k: &str| {
        number(instance.and_then(|i| i.pointer(&format!("/platforms/{k}")))).unwrap_or(0.)
    };
    let closed_at = s(instance, "closedAt").to_string();
    let prefs = cx
        .try_global::<super::AppSession>()
        .map(|s| super::text::date_prefs(s.0.read(cx)))
        .unwrap_or_else(|| vrcx_0_native_kit::dates::DatePrefs::new("en"));
    let mut disabled = json::strings(instance, "$disabledContentSettings");
    disabled.retain(|s| !s.is_empty());
    let languages = language_rows(instance, &|key| language_name(key, cx));
    let now = crate::session::now_ms();
    let pc = hex("#0078d4").unwrap_or(gpui::white());
    let quest = hex("#3ddc84").unwrap_or(gpui::white());
    let line = |s: String| tooltip_text(s).into_any_element();
    let mut rows: Vec<AnyElement> = Vec::new();
    if !closed_at.is_empty() {
        rows.push(line(format!(
            "{} {}",
            t("dialog.instance.label.closed_at", cx),
            format_date_filter(closed_at.as_str(), DateFilter::Long, &prefs)
        )));
    }
    if joined_at_ms > 0. {
        rows.push(line(
            t_with(
                "dialog.instance.label.open_for_at_least",
                &[(
                    "duration",
                    time_to_text(now - joined_at_ms, false, &TimeUnitLabels::default(), " "),
                )],
                cx,
            )
            .to_string(),
        ));
    }
    rows.push(
        div()
            .flex()
            .child(div().text_color(pc).child("PC: "))
            .child(format!("{}", platform("standalonewindows")))
            .child(
                div()
                    .ml(px(8.))
                    .text_color(quest)
                    .child(format!("{} ", t("dialog.instance.label.android", cx))),
            )
            .child(format!("{}", platform("android")))
            .into_any_element(),
    );
    rows.push(line(format!(
        "{} {}",
        t("dialog.instance.label.ios", cx),
        platform("ios")
    )));
    if !languages.is_empty() {
        rows.push(line(format!(
            "{} {}",
            t("dialog.instance.label.languages", cx),
            languages
                .iter()
                .map(LanguageRow::text)
                .collect::<Vec<_>>()
                .join(" · ")
        )));
    }
    if let Some(version) =
        number(instance.and_then(|i| i.get("gameServerVersion"))).filter(|v| *v != 0.)
    {
        rows.push(line(format!(
            "{} {version}",
            t("dialog.instance.label.game_version", cx)
        )));
    }
    if instance
        .and_then(|i| i.get("queueEnabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        rows.push(line(
            t("dialog.instance.label.instance_queuing_enabled", cx).to_string(),
        ));
    }
    if !disabled.is_empty() {
        rows.push(line(format!(
            "{} {}",
            t("dialog.instance.label.disabled_content", cx),
            disabled.join(", ")
        )));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .children(rows)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LOC: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:12345~region(eu)";

    #[test]
    fn target_takes_overrides_and_short_names() {
        let target = ActionTarget::build(&InstanceTarget {
            location: LOC.into(),
            short_name: " abc ".into(),
            ..InstanceTarget::default()
        });
        assert_eq!(target.launch_location, LOC);
        assert!(target.real_launch() && target.real_invite() && target.real_instance());
        assert_eq!(target.short_name, "abc");
        assert_eq!(target.launch_token, "abc");
    }

    #[test]
    fn source_merges_ref_under_record() {
        let merged = instance_source(&json!({ "ref": { "a": 1, "b": 1 }, "b": 2 })).unwrap();
        assert_eq!(merged, json!({ "ref": { "a": 1, "b": 1 }, "a": 1, "b": 2 }));
    }

    #[test]
    fn counts_and_capacity() {
        let i = json!({ "users": [1, 2], "world": { "capacity": 32 } });
        assert_eq!(user_count(Some(&i)), Some(2.));
        assert_eq!(capacity(Some(&i)), Some(32.));
    }

    #[test]
    fn permissions_from_roles() {
        let group = json!({
            "myMember": { "permissions": [], "roleIds": ["r1"] },
            "roles": [{ "id": "r1", "permissions": ["group-instance-moderate"] }]
        });
        let instance = json!({ "ownerId": "grp_x", "group": group });
        assert!(can_close(Some(&instance), "usr_me"));
        assert!(!can_rename(Some(&instance), "usr_me"));
        assert!(can_rename(Some(&json!({ "ownerId": "usr_me" })), "usr_me"));
        assert!(!can_link_calendar(Some(&instance)));
    }

    #[test]
    fn spoken_language_keys_get_short_codes_and_native_names() {
        assert_eq!(language_short_code("eng"), "EN");
        assert_eq!(language_short_code("language_jpn"), "JA");
        assert_eq!(language_short_code("cmn"), "CMN");
        assert_eq!(language_short_code("yue"), "YUE");
        assert_eq!(native_language_name("jpn"), "日本語");
        assert_eq!(native_language_name("xyz"), "XYZ");
    }

    #[test]
    fn language_badges_explain_declared_and_current() {
        let instance = json!({
            "creationLanguages": ["jpn"],
            "languages": ["eng", "jpn"],
            "languagesIso639": ["eng", "jpn"],
            "languageRatio": { "eng": 0.6, "jpn": 0.3 }
        });
        let rows = language_rows(Some(&instance), &|k: &str| k.to_uppercase());
        let badges = language_badges(&rows, &|l| format!("Set by host: {l}"), &|l| {
            format!("In instance now: {l}")
        });
        assert_eq!(badges.len(), 1);
        assert_eq!(badges[0].code, "JPN");
        assert_eq!(
            badges[0].tooltip,
            "Set by host: JPN\nIn instance now: ENG 60% · JPN 30%"
        );
        // Nothing declared: every observed language, each with its share.
        let observed = json!({
            "languages": ["eng"], "languagesIso639": ["eng"], "languageRatio": { "eng": 1.0 }
        });
        let rows = language_rows(Some(&observed), &|k: &str| k.to_uppercase());
        let badges = language_badges(&rows, &|l| l.into(), &|l| l.into());
        assert_eq!(badges[0].code, "ENG");
        assert_eq!(badges[0].tooltip, "ENG 100%");
    }

    #[test]
    fn language_rows_put_declared_first() {
        let instance = json!({
            "creationLanguages": ["jpn"],
            "languages": ["eng", "jpn"],
            "languagesIso639": ["eng", "jpn"],
            "languageRatio": { "eng": 0.6, "jpn": 0.3 }
        });
        let rows = language_rows(Some(&instance), &|k: &str| k.to_uppercase());
        assert_eq!(
            rows.iter().map(LanguageRow::text).collect::<Vec<_>>(),
            vec!["JPN 30%", "ENG 60%"]
        );
        assert!(rows[0].declared);
    }
}
