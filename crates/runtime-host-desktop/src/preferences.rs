//! The app's preferences as one typed model, read in one go from the profile
//! config table and the window storage file. Defaults, legacy fallbacks and
//! value ranges live here; the UI receives final values.
//!
//! Left to the UI on purpose: values that depend on UI catalogues (language
//! codes, font keys) arrive as stored and are checked there, and the nav panel
//! width lives in the webview's own storage.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;
use vrcx_0_application_activity::notification::{
    default_webhook_fields, ActivityFilterProfile, NotificationActivityFilterProfiles,
};
use vrcx_0_contracts::resolve_config_key;

const MINUTES_PER_DAY: i64 = 24 * 60;
const DEFAULT_TABLE_PAGE_SIZE: i64 = 20;
const DEFAULT_TABLE_PAGE_SIZES: [i64; 6] = [10, 15, 20, 25, 50, 100];
const DEFAULT_MAX_TABLE_SIZE: i64 = 500;
const DEFAULT_SEARCH_LIMIT: i64 = 50_000;
const DEFAULT_PRINT_AUTO_DELETE_LIMIT: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub enum NotificationLayout {
    #[serde(rename = "notification-center")]
    NotificationCenter,
    #[serde(rename = "table")]
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TableDensity {
    Standard,
    Compact,
}

impl TableDensity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Compact => "compact",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum UserNameColourStyle {
    Classic,
    Pastel,
    Warm,
    Cool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NotificationTtsNameMode {
    Username,
    Note,
    UsernameAndNote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OverlayStartMode {
    VrchatVrMode,
    Steamvr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HmdNotificationPosition {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HmdNotificationStyle {
    Standard,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WebhookFormat {
    Generic,
    Discord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WristOverlayButton {
    Grip,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WristOverlayHand {
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WristOverlaySize {
    Compact,
    Normal,
    Large,
}

/// Which group invites are declined automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub enum GroupInviteAutoDecline {
    Off,
    NonFriends,
    Everyone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub enum AvatarAutoCleanup {
    #[serde(rename = "Off")]
    Off,
    #[serde(rename = "30")]
    Days30,
    #[serde(rename = "90")]
    Days90,
    #[serde(rename = "180")]
    Days180,
    #[serde(rename = "365")]
    Days365,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FeedTimeDisplayMode {
    Relative,
    Exact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TranslationApiType {
    Google,
    Openai,
    Deepl,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct TrustColors {
    pub untrusted: String,
    pub basic: String,
    pub known: String,
    pub trusted: String,
    pub veteran: String,
    pub vip: String,
    pub troll: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TableLimits {
    pub max_table_size: i64,
    pub search_limit: i64,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesSnapshot {
    pub notification_layout: NotificationLayout,
    pub data_table_striped: bool,
    pub table_density: TableDensity,
    pub reduced_motion_and_blur: bool,
    pub ctrl_wheel_zoom: bool,
    pub accessible_status_indicators: bool,
    pub show_new_dashboard_button: bool,
    pub nav_peek_on_hover: bool,
    pub recent_action_cooldown_enabled: bool,
    pub auto_decline_friend_requests: bool,
    pub auto_decline_group_invites: GroupInviteAutoDecline,
    pub recent_action_cooldown_minutes: i64,
    pub screenshot_helper: bool,
    pub screenshot_helper_modify_filename: bool,
    pub screenshot_helper_copy_to_clipboard: bool,
    pub save_instance_prints: bool,
    pub crop_instance_prints: bool,
    pub auto_delete_old_prints: bool,
    pub auto_delete_prints_limit: i64,
    pub save_instance_stickers: bool,
    pub save_instance_emoji: bool,
    pub user_generated_content_path: String,
    pub show_instance_id_in_location: bool,
    pub is_age_gated_instances_visible: bool,
    pub hide_nicknames: bool,
    pub show_user_dialog_profile_background: bool,
    pub show_user_dialog_avatar_frame: bool,
    pub show_user_dialog_profile_effect: bool,
    pub show_user_dialog_nameplate_effect: bool,
    pub show_sidebar_avatar_frame: bool,
    pub show_sidebar_nameplate: bool,
    pub show_hover_card_avatar_frame: bool,
    pub show_hover_card_profile_effect: bool,
    pub show_hover_card_nameplate: bool,
    pub show_friends_locations_people_avatar_frame: bool,
    pub show_friends_locations_people_nameplate: bool,
    pub show_friends_locations_worlds_avatar_frame: bool,
    pub show_friends_locations_worlds_nameplate: bool,
    pub show_activity_journey_avatar_frame: bool,
    pub show_activity_journey_nameplate: bool,
    /// 0 (Sunday), 1 (Monday) or 6 (Saturday).
    pub week_starts_on: u8,
    pub dt_iso_format: bool,
    pub dt_hour12: bool,
    pub hide_user_notes: bool,
    pub hide_user_memos: bool,
    pub friend_log_notification_dot: bool,
    pub hide_unfriends: bool,
    pub profile_bio_scan_enabled: bool,
    pub random_user_colours: bool,
    pub random_user_colour_style: UserNameColourStyle,
    pub notification_icon_dot: bool,
    pub taskbar_icon_dot: bool,
    pub show_post_update_changelog_toast: bool,
    pub auto_install_updates_on_startup: bool,
    pub desktop_toast: String,
    pub afk_desktop_toast: bool,
    pub overlay_toast: String,
    pub desktop_notification_sound: bool,
    pub queue_ready_sound_follows_notification_sound: bool,
    pub desktop_notification_avatars: bool,
    pub notification_do_not_disturb_end_on_game_start: bool,
    pub busy_status_do_not_disturb: bool,
    pub hide_video_error_notifications: bool,
    #[serde(rename = "notificationTTS")]
    pub notification_tts: String,
    #[serde(rename = "notificationTTSNameMode")]
    pub notification_tts_name_mode: NotificationTtsNameMode,
    #[serde(rename = "notificationTTSNickName")]
    pub notification_tts_nick_name: bool,
    #[serde(rename = "notificationTTSVoiceNative")]
    pub notification_tts_voice_native: String,
    #[serde(rename = "notificationTTSVolume")]
    pub notification_tts_volume: i64,
    pub xs_notifications: bool,
    pub ovrt_hud_notifications: bool,
    pub ovrt_wrist_notifications: bool,
    pub image_notifications: bool,
    pub notification_timeout: i64,
    pub notification_opacity: i64,
    pub hmd_notifications_enabled: bool,
    pub hmd_notification_start_mode: OverlayStartMode,
    pub hmd_notification_timeout: i64,
    pub hmd_notification_opacity: i64,
    pub hmd_notification_position: HmdNotificationPosition,
    pub hmd_notification_style: HmdNotificationStyle,
    pub hmd_notification_avatars: bool,
    pub hmd_notification_tracker_disconnect: bool,
    pub desktop_widget_opacity: i64,
    pub desktop_widget_newest_on_top: bool,
    pub webhook_enabled: bool,
    pub webhook_auth_events_enabled: bool,
    pub webhook_pause_with_do_not_disturb: bool,
    pub webhook_url: String,
    pub webhook_format: WebhookFormat,
    pub webhook_fields: String,
    pub wrist_overlay_enabled: bool,
    pub wrist_overlay_start_mode: OverlayStartMode,
    pub wrist_overlay_button: WristOverlayButton,
    pub wrist_overlay_hand: WristOverlayHand,
    pub wrist_overlay_size: WristOverlaySize,
    pub wrist_overlay_hide_private_worlds: bool,
    pub wrist_overlay_dark_background: bool,
    pub wrist_overlay_show_devices: bool,
    pub wrist_overlay_show_battery_percent: bool,
    pub wrist_overlay_show_seconds: bool,
    #[serde(rename = "relaunchVRChatAfterCrash")]
    pub relaunch_vrchat_after_crash: bool,
    pub vrc_quit_fix: bool,
    pub focus_vrchat_on_join: bool,
    #[serde(rename = "autoSweepVRChatCache")]
    pub auto_sweep_vrchat_cache: bool,
    pub game_log_disabled: bool,
    pub feed_persistence_disabled: bool,
    pub avatar_auto_cleanup: AvatarAutoCleanup,
    pub anonymous_usage_telemetry: bool,
    pub udon_exception_logging: bool,
    pub log_resource_load: bool,
    pub auto_login_delay_enabled: bool,
    pub auto_login_delay_seconds: i64,
    pub background_mode_enabled: bool,
    pub background_mode_delay_enabled: bool,
    pub background_mode_delay_minutes: i64,
    pub is_start_at_windows_startup: bool,
    pub is_start_as_minimized_state: bool,
    pub is_close_to_tray: bool,
    pub system_window_frame: bool,
    pub nav_is_collapsed: bool,
    pub proxy_enabled: bool,
    pub proxy_server: String,
    pub table_page_size: i64,
    pub table_page_sizes: Vec<i64>,
    pub table_limits: TableLimits,
    pub local_favorite_friends_groups: Vec<String>,
    pub feed_hidden_users: Vec<String>,
    pub feed_hidden_users_hide_notifications: bool,
    pub feed_hidden_users_hide_all: bool,
    pub hide_private_from_feed: bool,
    pub overlay_activity_filters: ActivityFilterProfile,
    pub vr_notification_activity_filters: ActivityFilterProfile,
    pub hmd_notification_activity_filters: ActivityFilterProfile,
    pub desktop_notification_activity_filters: ActivityFilterProfile,
    pub desktop_widget_activity_filters: ActivityFilterProfile,
    pub webhook_activity_filters: ActivityFilterProfile,
    pub tts_notification_activity_filters: ActivityFilterProfile,
    pub feed_time_display_mode: FeedTimeDisplayMode,
    pub trust_color: TrustColors,
    #[serde(rename = "youtubeAPI")]
    pub youtube_api: bool,
    #[serde(rename = "translationAPI")]
    pub translation_api: bool,
    /// As stored; the UI maps it onto its language list.
    pub bio_language: String,
    #[serde(rename = "translationAPIType")]
    pub translation_api_type: TranslationApiType,
    pub translation_endpoint_id: String,
    #[serde(rename = "translationAPIModel")]
    pub translation_api_model: String,
    #[serde(rename = "translationAPIPrompt")]
    pub translation_api_prompt: String,
    #[serde(rename = "translationAPIReasoningEffort")]
    pub translation_api_reasoning_effort: String,
    /// As stored; the UI maps it onto its font list.
    pub app_font_family: String,
    /// As stored; the UI maps it onto its font list.
    pub app_cjk_font_pack: String,
    pub custom_font_family: String,
    pub custom_font_primary: String,
    pub custom_font_secondary: String,
    pub custom_font_override: String,
    pub discord_active: bool,
    pub discord_instance: bool,
    pub discord_hide_player_count: bool,
    pub discord_listening_mode: bool,
    pub discord_listening_text: String,
    pub discord_hide_invite: bool,
    pub discord_join_button: bool,
    pub discord_hide_image: bool,
    pub discord_show_platform: bool,
    pub discord_world_integration: bool,
    pub discord_world_name_as_discord_status: bool,
}

/// What `load_preferences` read, plus whether the stored table density needs
/// rewriting (missing, legacy `compactTableMode`, or an unknown value).
pub struct LoadedPreferences {
    pub snapshot: PreferencesSnapshot,
    pub table_density_needs_write: bool,
}

/// Config values keyed by database key (`config:vrcx_…`), read with the same
/// rules as the UI's config repository.
struct Config<'a>(&'a HashMap<String, String>);

impl Config<'_> {
    fn raw(&self, key: &str) -> Option<&str> {
        self.0
            .get(&resolve_config_key(key))
            .map(String::as_str)
            .filter(|value| *value != "undefined")
    }

    fn bool(&self, key: &str, default: bool) -> bool {
        self.raw(key).map_or(default, |value| value == "true")
    }

    fn int(&self, key: &str, default: i64) -> i64 {
        self.raw(key).and_then(js_parse_int).unwrap_or(default)
    }

    fn bounded(&self, key: &str, default: i64, min: i64, max: i64) -> i64 {
        self.int(key, default).clamp(min, max)
    }

    fn string(&self, key: &str, default: &str) -> String {
        self.raw(key).unwrap_or(default).to_string()
    }

    /// `getString(key) || default`: an empty stored value also falls back.
    fn text(&self, key: &str, default: &str) -> String {
        match self.raw(key) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => default.to_string(),
        }
    }

    fn json(&self, key: &str) -> Option<Value> {
        self.raw(key)
            .and_then(|value| serde_json::from_str(value).ok())
    }
}

/// The window storage file (`VRCX_…` keys), read like the UI's storage
/// repository: missing and the literal `"undefined"` mean unset.
struct Storage<'a>(&'a HashMap<String, String>);

impl Storage<'_> {
    fn raw(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(String::as_str)
            .filter(|value| *value != "undefined")
    }

    fn flag(&self, key: &str) -> bool {
        self.raw(key) == Some("true")
    }
}

/// JavaScript `parseInt(value, 10)`: leading whitespace, an optional sign,
/// then as many digits as there are.
fn js_parse_int(value: &str) -> Option<i64> {
    let trimmed = value.trim_start();
    let (negative, digits) = match trimmed.as_bytes().first() {
        Some(b'-') => (true, &trimmed[1..]),
        Some(b'+') => (false, &trimmed[1..]),
        _ => (false, trimmed),
    };
    let end = digits
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let magnitude = digits[..end].bytes().fold(0i64, |total, digit| {
        total
            .saturating_mul(10)
            .saturating_add(i64::from(digit - b'0'))
    });
    Some(if negative { -magnitude } else { magnitude })
}

/// `parseInt(String(value), 10)` for a JSON value.
fn json_parse_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.trunc() as i64)
        }),
        Value::String(text) => js_parse_int(text),
        _ => None,
    }
}

/// `String(value ?? '')` for a JSON value.
fn json_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => items.iter().map(json_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn notification_tts_name_mode(value: &str, legacy_nickname: bool) -> NotificationTtsNameMode {
    match value {
        "username" => NotificationTtsNameMode::Username,
        "note" => NotificationTtsNameMode::Note,
        "usernameAndNote" => NotificationTtsNameMode::UsernameAndNote,
        _ if legacy_nickname => NotificationTtsNameMode::Note,
        _ => NotificationTtsNameMode::Username,
    }
}

fn overlay_start_mode(value: &str) -> OverlayStartMode {
    if value == "steamvr" {
        OverlayStartMode::Steamvr
    } else {
        OverlayStartMode::VrchatVrMode
    }
}

fn user_name_colour_style(value: &str) -> UserNameColourStyle {
    match value {
        "pastel" => UserNameColourStyle::Pastel,
        "warm" => UserNameColourStyle::Warm,
        "cool" => UserNameColourStyle::Cool,
        _ => UserNameColourStyle::Classic,
    }
}

fn hmd_notification_position(value: &str) -> HmdNotificationPosition {
    match value {
        "top" => HmdNotificationPosition::Top,
        "center" => HmdNotificationPosition::Center,
        _ => HmdNotificationPosition::Bottom,
    }
}

fn group_invite_auto_decline(value: &str) -> GroupInviteAutoDecline {
    match value {
        "NonFriends" => GroupInviteAutoDecline::NonFriends,
        "Everyone" => GroupInviteAutoDecline::Everyone,
        _ => GroupInviteAutoDecline::Off,
    }
}

fn avatar_auto_cleanup(value: &str) -> AvatarAutoCleanup {
    match value {
        "30" => AvatarAutoCleanup::Days30,
        "90" => AvatarAutoCleanup::Days90,
        "180" => AvatarAutoCleanup::Days180,
        "365" => AvatarAutoCleanup::Days365,
        _ => AvatarAutoCleanup::Off,
    }
}

fn table_density(value: &str) -> TableDensity {
    if value == "compact" {
        TableDensity::Compact
    } else {
        TableDensity::Standard
    }
}

fn table_page_sizes(value: Option<Value>) -> Vec<i64> {
    let Some(Value::Array(entries)) = value else {
        return DEFAULT_TABLE_PAGE_SIZES.to_vec();
    };
    let mut sizes: Vec<i64> = entries
        .iter()
        .filter_map(json_parse_int)
        .filter(|size| (1..=1000).contains(size))
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        DEFAULT_TABLE_PAGE_SIZES.to_vec()
    } else {
        sizes
    }
}

fn string_list(value: Option<Value>) -> Vec<String> {
    let Some(Value::Array(entries)) = value else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| json_text(entry).trim().to_string())
        .filter(|entry| !entry.is_empty())
        .collect()
}

/// Hidden feed users are stored as a JSON array of ids or `{ userId }`
/// objects; returns trimmed, unique ids in stored order.
fn feed_hidden_users(stored: &str) -> Vec<String> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(stored) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| {
            let id = match entry {
                Value::String(id) => id.trim().to_string(),
                Value::Object(fields) => fields
                    .get("userId")
                    .map(|id| json_text(id).trim().to_string())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            (!id.is_empty() && seen.insert(id.clone())).then_some(id)
        })
        .collect()
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn trust_colors(value: Option<Value>) -> TrustColors {
    let source = match value {
        Some(Value::Object(fields)) => fields,
        Some(Value::String(text)) => match serde_json::from_str(&text) {
            Ok(Value::Object(fields)) => fields,
            _ => Default::default(),
        },
        _ => Default::default(),
    };
    let pick = |key: &str, default: &str| {
        let color = source.get(key).map(json_text).unwrap_or_default();
        let color = color.trim();
        if is_hex_color(color) {
            color.to_uppercase()
        } else {
            default.to_string()
        }
    };
    TrustColors {
        untrusted: pick("untrusted", "#CCCCCC"),
        basic: pick("basic", "#1778FF"),
        known: pick("known", "#2BCF5C"),
        trusted: pick("trusted", "#FF7B42"),
        veteran: pick("veteran", "#B18FFF"),
        vip: pick("vip", "#FF2626"),
        troll: pick("troll", "#782F2F"),
    }
}

fn proxy_enabled(stored: Option<&str>, server: &str) -> bool {
    let stored = stored.unwrap_or("").trim();
    if stored.is_empty() {
        return !server.trim().is_empty();
    }
    matches!(stored.to_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

fn activity_profile(profile: &ActivityFilterProfile) -> ActivityFilterProfile {
    ActivityFilterProfile {
        version: 1,
        types: profile.types.clone(),
    }
}

pub fn load_preferences(
    config_values: &HashMap<String, String>,
    storage_values: &HashMap<String, String>,
    activity_filters: &NotificationActivityFilterProfiles,
) -> LoadedPreferences {
    let config = Config(config_values);
    let storage = Storage(storage_values);

    let stored_density = config.raw("tableDensity").unwrap_or("");
    let density = table_density(if !stored_density.is_empty() {
        stored_density
    } else if config.bool("compactTableMode", false) {
        "compact"
    } else {
        "standard"
    });
    let table_density_needs_write = stored_density != density.as_str();

    let tts_nickname = config.bool("notificationTTSNickName", false);
    let default_webhook_fields =
        serde_json::to_string(&default_webhook_fields()).unwrap_or_else(|_| "[]".to_string());
    let proxy_server = storage.raw("VRCX_ProxyServer").unwrap_or("").to_string();

    let snapshot = PreferencesSnapshot {
        notification_layout: if config.raw("notificationLayout") == Some("table") {
            NotificationLayout::Table
        } else {
            NotificationLayout::NotificationCenter
        },
        data_table_striped: config.bool("dataTableStriped", false),
        table_density: density,
        reduced_motion_and_blur: config.bool("reducedMotionAndBlur", false),
        ctrl_wheel_zoom: config.bool("ctrlWheelZoom", false),
        accessible_status_indicators: config.bool("VRCX_accessibleStatusIndicators", false),
        show_new_dashboard_button: config.bool("showNewDashboardButton", true),
        nav_peek_on_hover: config.bool("navPeekOnHover", true),
        recent_action_cooldown_enabled: config.bool("recentActionCooldownEnabled", false),
        auto_decline_friend_requests: config.bool("autoDeclineFriendRequests", false),
        auto_decline_group_invites: group_invite_auto_decline(
            &config.string("autoDeclineGroupInvites", "Off"),
        ),
        recent_action_cooldown_minutes: config.bounded(
            "recentActionCooldownMinutes",
            60,
            1,
            MINUTES_PER_DAY,
        ),
        screenshot_helper: config.bool("screenshotHelper", true),
        screenshot_helper_modify_filename: config.bool("screenshotHelperModifyFilename", false),
        screenshot_helper_copy_to_clipboard: config.bool("screenshotHelperCopyToClipboard", false),
        save_instance_prints: config.bool("saveInstancePrints", false),
        crop_instance_prints: config.bool("cropInstancePrints", false),
        auto_delete_old_prints: config.bool("autoDeleteOldPrints", false),
        auto_delete_prints_limit: config.bounded(
            "autoDeletePrintsLimit",
            DEFAULT_PRINT_AUTO_DELETE_LIMIT,
            30,
            60,
        ),
        save_instance_stickers: config.bool("saveInstanceStickers", false),
        save_instance_emoji: config.bool("saveInstanceEmoji", false),
        user_generated_content_path: config.text("userGeneratedContentPath", ""),
        show_instance_id_in_location: config.bool("VRCX_showInstanceIdInLocation", false),
        is_age_gated_instances_visible: config.bool("VRCX_isAgeGatedInstancesVisible", true),
        hide_nicknames: config.bool("hideNicknames", false),
        show_user_dialog_profile_background: config.bool("showUserDialogProfileBackground", true),
        show_user_dialog_avatar_frame: config.bool("showUserDialogAvatarFrame", true),
        show_user_dialog_profile_effect: config.bool("showUserDialogProfileEffect", true),
        show_user_dialog_nameplate_effect: config.bool("showUserDialogNameplateEffect", true),
        show_sidebar_avatar_frame: config.bool("showSidebarAvatarFrame", true),
        show_sidebar_nameplate: config.bool("showSidebarNameplate", true),
        show_hover_card_avatar_frame: config.bool("showHoverCardAvatarFrame", true),
        show_hover_card_profile_effect: config.bool("showHoverCardProfileEffect", false),
        show_hover_card_nameplate: config.bool("showHoverCardNameplate", false),
        show_friends_locations_people_avatar_frame: config
            .bool("showFriendsLocationsPeopleAvatarFrame", true),
        show_friends_locations_people_nameplate: config
            .bool("showFriendsLocationsPeopleNameplate", false),
        show_friends_locations_worlds_avatar_frame: config
            .bool("showFriendsLocationsWorldsAvatarFrame", true),
        show_friends_locations_worlds_nameplate: config
            .bool("showFriendsLocationsWorldsNameplate", true),
        show_activity_journey_avatar_frame: config.bool("showActivityJourneyAvatarFrame", true),
        show_activity_journey_nameplate: config.bool("showActivityJourneyNameplate", true),
        week_starts_on: match config.int("weekStartsOn", 1) {
            0 => 0,
            6 => 6,
            _ => 1,
        },
        dt_iso_format: config.bool("dtIsoFormat", false),
        dt_hour12: config.bool("dtHour12", false),
        hide_user_notes: config.bool("hideUserNotes", false),
        hide_user_memos: config.bool("hideUserMemos", false),
        friend_log_notification_dot: config.bool("friendLogNotificationDot", true),
        hide_unfriends: config.bool("hideUnfriends", false),
        profile_bio_scan_enabled: config.bool("profileBioScanEnabled", false),
        random_user_colours: config.bool("randomUserColours", false),
        random_user_colour_style: user_name_colour_style(
            &config.string("randomUserColourStyle", "classic"),
        ),
        notification_icon_dot: config.bool("notificationIconDot", true),
        taskbar_icon_dot: config.bool("taskbarIconDot", true),
        show_post_update_changelog_toast: config.bool("VRCX_showPostUpdateChangelogToast", true),
        auto_install_updates_on_startup: config.bool("autoInstallUpdatesOnStartup", true),
        desktop_toast: config.text("desktopToast", "Never"),
        afk_desktop_toast: config.bool("afkDesktopToast", false),
        overlay_toast: config.text("overlayToast", "Game Running"),
        desktop_notification_sound: config.bool("desktopNotificationSound", false),
        queue_ready_sound_follows_notification_sound: config
            .bool("queueReadySoundFollowsNotificationSound", true),
        desktop_notification_avatars: config.bool("desktopNotificationAvatars", true),
        notification_do_not_disturb_end_on_game_start: config
            .bool("notificationDoNotDisturbEndOnGameStart", true),
        busy_status_do_not_disturb: config.bool("busyStatusDoNotDisturb", true),
        hide_video_error_notifications: config.bool("hideVideoErrorNotifications", false),
        notification_tts: config.text("notificationTTS", "Never"),
        notification_tts_name_mode: notification_tts_name_mode(
            &config.string("notificationTTSNameMode", ""),
            tts_nickname,
        ),
        notification_tts_nick_name: tts_nickname,
        notification_tts_voice_native: config.text("notificationTTSVoiceNative", ""),
        notification_tts_volume: config.bounded("notificationTTSVolume", 100, 0, 100),
        xs_notifications: config.bool("xsNotifications", false),
        ovrt_hud_notifications: config.bool("ovrtHudNotifications", false),
        ovrt_wrist_notifications: config.bool("ovrtWristNotifications", false),
        image_notifications: config.bool("imageNotifications", true),
        notification_timeout: config.bounded("notificationTimeout", 3000, 0, 600_000),
        notification_opacity: config.bounded("notificationOpacity", 100, 0, 100),
        hmd_notifications_enabled: config.bool("hmdNotificationsEnabled", false),
        hmd_notification_start_mode: overlay_start_mode(
            &config.string("hmdNotificationStartMode", "vrchatVrMode"),
        ),
        hmd_notification_timeout: config.bounded("hmdNotificationTimeout", 5000, 1000, 30_000),
        hmd_notification_opacity: config.bounded("hmdNotificationOpacity", 90, 0, 100),
        hmd_notification_position: hmd_notification_position(
            &config.string("hmdNotificationPosition", "bottom"),
        ),
        hmd_notification_style: if config.raw("hmdNotificationStyle") == Some("compact") {
            HmdNotificationStyle::Compact
        } else {
            HmdNotificationStyle::Standard
        },
        hmd_notification_avatars: config.bool("hmdNotificationAvatars", true),
        hmd_notification_tracker_disconnect: config.bool("hmdNotificationTrackerDisconnect", true),
        desktop_widget_opacity: config.bounded("desktopWidgetOpacity", 55, 0, 100),
        desktop_widget_newest_on_top: config.bool("desktopWidgetNewestOnTop", true),
        webhook_enabled: config.bool("webhookEnabled", false),
        webhook_auth_events_enabled: config.bool("webhookAuthEventsEnabled", true),
        webhook_pause_with_do_not_disturb: config.bool("webhookPauseWithDoNotDisturb", false),
        webhook_url: config.text("webhookUrl", ""),
        webhook_format: if config.raw("webhookFormat") == Some("discord") {
            WebhookFormat::Discord
        } else {
            WebhookFormat::Generic
        },
        webhook_fields: config.text("webhookFields", &default_webhook_fields),
        wrist_overlay_enabled: config.bool("wristOverlayEnabled", false),
        wrist_overlay_start_mode: overlay_start_mode(
            &config.string("wristOverlayStartMode", "vrchatVrMode"),
        ),
        wrist_overlay_button: if config.raw("wristOverlayButton") == Some("menu") {
            WristOverlayButton::Menu
        } else {
            WristOverlayButton::Grip
        },
        wrist_overlay_hand: match config.raw("wristOverlayHand") {
            Some("right") => WristOverlayHand::Right,
            Some("both") => WristOverlayHand::Both,
            _ => WristOverlayHand::Left,
        },
        wrist_overlay_size: match config.raw("wristOverlaySize") {
            Some("compact") => WristOverlaySize::Compact,
            Some("large") => WristOverlaySize::Large,
            _ => WristOverlaySize::Normal,
        },
        wrist_overlay_hide_private_worlds: config.bool("wristOverlayHidePrivateWorlds", false),
        wrist_overlay_dark_background: config.bool("wristOverlayDarkBackground", true),
        wrist_overlay_show_devices: config.bool("wristOverlayShowDevices", true),
        wrist_overlay_show_battery_percent: config.bool("wristOverlayShowBatteryPercent", false),
        wrist_overlay_show_seconds: config.bool("wristOverlayShowSeconds", false),
        relaunch_vrchat_after_crash: config.bool("relaunchVRChatAfterCrash", false),
        vrc_quit_fix: config.bool("vrcQuitFix", true),
        focus_vrchat_on_join: config.bool("focusVrchatOnJoin", false),
        auto_sweep_vrchat_cache: config.bool("autoSweepVRChatCache", false),
        game_log_disabled: config.bool("gameLogDisabled", false),
        feed_persistence_disabled: config.bool("feedPersistenceDisabled", false),
        avatar_auto_cleanup: avatar_auto_cleanup(&config.string("avatarAutoCleanup", "Off")),
        anonymous_usage_telemetry: config.bool("anonymousUsageTelemetry", true),
        udon_exception_logging: config.bool("udonExceptionLogging", false),
        log_resource_load: config.bool("logResourceLoad", false),
        auto_login_delay_enabled: config.bool("autoLoginDelayEnabled", false),
        auto_login_delay_seconds: config.bounded("autoLoginDelaySeconds", 0, 0, 10),
        background_mode_enabled: config.bool("backgroundModeEnabled", false),
        background_mode_delay_enabled: config.bool("backgroundModeDelayEnabled", false),
        background_mode_delay_minutes: config.bounded("backgroundModeDelayMinutes", 60, 10, 600),
        is_start_at_windows_startup: config.bool("StartAtWindowsStartup", false),
        is_start_as_minimized_state: storage.flag("VRCX_StartAsMinimizedState"),
        is_close_to_tray: storage.flag("VRCX_CloseToTray"),
        system_window_frame: storage.flag("VRCX_SystemWindowFrame"),
        nav_is_collapsed: config.bool("navIsCollapsed", false),
        proxy_enabled: proxy_enabled(storage.raw("VRCX_ProxyEnabled"), &proxy_server),
        proxy_server,
        table_page_size: config.bounded("VRCX_tablePageSize", DEFAULT_TABLE_PAGE_SIZE, 1, 1000),
        table_page_sizes: table_page_sizes(config.json("VRCX_tablePageSizes")),
        table_limits: TableLimits {
            max_table_size: config.bounded("maxTableSize_v2", DEFAULT_MAX_TABLE_SIZE, 100, 10_000),
            search_limit: config.bounded("searchLimit", DEFAULT_SEARCH_LIMIT, 10_000, 100_000),
        },
        local_favorite_friends_groups: string_list(config.json("localFavoriteFriendsGroups")),
        feed_hidden_users: feed_hidden_users(&config.string("feedHiddenUsers", "[]")),
        feed_hidden_users_hide_notifications: config.bool("feedHiddenUsersHideNotifications", true),
        feed_hidden_users_hide_all: config.bool("feedHiddenUsersHideAll", false),
        hide_private_from_feed: config.bool("hidePrivateFromFeed", false),
        overlay_activity_filters: activity_profile(&activity_filters.wrist),
        vr_notification_activity_filters: activity_profile(&activity_filters.vr),
        hmd_notification_activity_filters: activity_profile(&activity_filters.hmd),
        desktop_notification_activity_filters: activity_profile(&activity_filters.desktop),
        desktop_widget_activity_filters: activity_profile(&activity_filters.widget),
        webhook_activity_filters: activity_profile(&activity_filters.webhook),
        tts_notification_activity_filters: activity_profile(&activity_filters.tts),
        feed_time_display_mode: if config.raw("feedTimeDisplayMode") == Some("exact") {
            FeedTimeDisplayMode::Exact
        } else {
            FeedTimeDisplayMode::Relative
        },
        trust_color: trust_colors(config.json("VRCX_trustColor")),
        youtube_api: config.bool("youtubeAPI", false),
        translation_api: config.bool("translationAPI", false),
        bio_language: config.text("bioLanguage", "en"),
        translation_api_type: match config.raw("translationAPIType") {
            Some("openai") => TranslationApiType::Openai,
            Some("deepl") => TranslationApiType::Deepl,
            _ => TranslationApiType::Google,
        },
        translation_endpoint_id: config.text("translationEndpointId", ""),
        translation_api_model: config.text("translationAPIModel", ""),
        translation_api_prompt: config.text("translationAPIPrompt", ""),
        translation_api_reasoning_effort: config.text("translationAPIReasoningEffort", ""),
        app_font_family: config.text("VRCX_fontFamily", "geist"),
        app_cjk_font_pack: config.text("VRCX_cjkFontPack", "noto"),
        custom_font_family: config.text("customFontFamily", ""),
        custom_font_primary: config.text("customFontPrimary", ""),
        custom_font_secondary: config.text("customFontSecondary", ""),
        custom_font_override: config.text("customFontOverride", ""),
        discord_active: config.bool("discordActive", false),
        discord_instance: config.bool("discordInstance", true),
        discord_hide_player_count: config.bool("discordHidePlayerCount", false),
        discord_listening_mode: config.bool("discordListeningMode", false),
        discord_listening_text: config.text("discordListeningText", ""),
        discord_hide_invite: config.bool("discordHideInvite", true),
        discord_join_button: config.bool("discordJoinButton", false),
        discord_hide_image: config.bool("discordHideImage", false),
        discord_show_platform: config.bool("discordShowPlatform", true),
        discord_world_integration: config.bool("discordWorldIntegration", true),
        discord_world_name_as_discord_status: config.bool("discordWorldNameAsDiscordStatus", false),
    };

    LoadedPreferences {
        snapshot,
        table_density_needs_write,
    }
}

#[cfg(test)]
mod tests;
