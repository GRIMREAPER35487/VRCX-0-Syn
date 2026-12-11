use std::collections::{BTreeMap, HashMap};

use serde_json::json;
use vrcx_0_application_activity::notification::{
    ActivityFilterProfile, NotificationActivityFilterProfiles,
};

use super::*;

fn empty_profile(version: u32) -> ActivityFilterProfile {
    ActivityFilterProfile {
        version,
        types: BTreeMap::new(),
    }
}

fn filters() -> NotificationActivityFilterProfiles {
    NotificationActivityFilterProfiles {
        wrist: empty_profile(3),
        vr: empty_profile(1),
        hmd: empty_profile(1),
        desktop: empty_profile(1),
        webhook: empty_profile(1),
        tts: empty_profile(1),
        widget: empty_profile(1),
    }
}

fn config(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries
        .iter()
        .map(|(key, value)| (resolve_config_key(key), value.to_string()))
        .collect()
}

fn load(config_entries: &[(&str, &str)], storage: &[(&str, &str)]) -> LoadedPreferences {
    let storage = storage
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    load_preferences(&config(config_entries), &storage, &filters())
}

fn snapshot(config_entries: &[(&str, &str)]) -> serde_json::Value {
    serde_json::to_value(load(config_entries, &[]).snapshot).unwrap()
}

#[test]
fn empty_config_gives_the_ui_defaults() {
    let value = snapshot(&[]);
    assert_eq!(value["notificationLayout"], "notification-center");
    assert_eq!(value["tableDensity"], "standard");
    assert_eq!(value["showNewDashboardButton"], true);
    assert_eq!(value["recentActionCooldownMinutes"], 60);
    assert_eq!(value["weekStartsOn"], 1);
    assert_eq!(value["desktopToast"], "Never");
    assert_eq!(value["overlayToast"], "Game Running");
    assert_eq!(value["notificationTTSNameMode"], "username");
    assert_eq!(value["hmdNotificationStartMode"], "vrchatVrMode");
    assert_eq!(value["hmdNotificationPosition"], "bottom");
    assert_eq!(value["avatarAutoCleanup"], "Off");
    assert_eq!(value["tablePageSize"], 20);
    assert_eq!(value["tablePageSizes"], json!([10, 15, 20, 25, 50, 100]));
    assert_eq!(
        value["tableLimits"],
        json!({ "maxTableSize": 500, "searchLimit": 50000 })
    );
    assert_eq!(value["trustColor"]["basic"], "#1778FF");
    assert_eq!(value["bioLanguage"], "en");
    assert_eq!(value["appFontFamily"], "geist");
    assert_eq!(value["appCjkFontPack"], "noto");
    assert_eq!(value["proxyEnabled"], false);
    assert!(value["webhookFields"].as_str().unwrap().starts_with('['));
    // activity filter profiles are always version 1 for the UI
    assert_eq!(
        value["overlayActivityFilters"],
        json!({ "version": 1, "types": {} })
    );
}

#[test]
fn booleans_are_true_only_for_the_exact_string_true() {
    let value = snapshot(&[
        ("dataTableStriped", "true"),
        ("showNewDashboardButton", "TRUE"),
        ("screenshotHelper", "undefined"),
    ]);
    assert_eq!(value["dataTableStriped"], true);
    assert_eq!(value["showNewDashboardButton"], false);
    // the literal "undefined" counts as unset, so the default applies
    assert_eq!(value["screenshotHelper"], true);
}

#[test]
fn numbers_parse_like_parse_int_and_are_clamped() {
    let value = snapshot(&[
        ("recentActionCooldownMinutes", "99999"),
        ("notificationTTSVolume", " 42.9abc"),
        ("hmdNotificationTimeout", "10"),
        ("autoDeletePrintsLimit", "nope"),
        ("autoLoginDelaySeconds", "-5"),
        ("weekStartsOn", "6"),
        ("maxTableSize_v2", "50"),
    ]);
    assert_eq!(value["recentActionCooldownMinutes"], 1440);
    assert_eq!(value["notificationTTSVolume"], 42);
    assert_eq!(value["hmdNotificationTimeout"], 1000);
    assert_eq!(value["autoDeletePrintsLimit"], 60);
    assert_eq!(value["autoLoginDelaySeconds"], 0);
    assert_eq!(value["weekStartsOn"], 6);
    assert_eq!(value["tableLimits"]["maxTableSize"], 100);
}

#[test]
fn unknown_choices_fall_back() {
    let value = snapshot(&[
        ("notificationLayout", "table"),
        ("randomUserColourStyle", "neon"),
        ("wristOverlayHand", "both"),
        ("wristOverlaySize", "huge"),
        ("avatarAutoCleanup", "90"),
        ("translationAPIType", "deepl"),
        ("hmdNotificationStartMode", "steamvr"),
        ("weekStartsOn", "3"),
    ]);
    assert_eq!(value["notificationLayout"], "table");
    assert_eq!(value["randomUserColourStyle"], "classic");
    assert_eq!(value["wristOverlayHand"], "both");
    assert_eq!(value["wristOverlaySize"], "normal");
    assert_eq!(value["avatarAutoCleanup"], "90");
    assert_eq!(value["translationAPIType"], "deepl");
    assert_eq!(value["hmdNotificationStartMode"], "steamvr");
    assert_eq!(value["weekStartsOn"], 1);
}

#[test]
fn empty_strings_fall_back_where_the_ui_used_or() {
    let value = snapshot(&[
        ("desktopToast", ""),
        ("webhookFields", ""),
        ("bioLanguage", ""),
    ]);
    assert_eq!(value["desktopToast"], "Never");
    assert_eq!(value["bioLanguage"], "en");
    assert_ne!(value["webhookFields"], "");
}

#[test]
fn table_density_falls_back_to_legacy_compact_mode_and_asks_for_a_rewrite() {
    let legacy = load(&[("compactTableMode", "true")], &[]);
    assert_eq!(legacy.snapshot.table_density, TableDensity::Compact);
    assert!(legacy.table_density_needs_write);

    let unknown = load(&[("tableDensity", "roomy")], &[]);
    assert_eq!(unknown.snapshot.table_density, TableDensity::Standard);
    assert!(unknown.table_density_needs_write);

    let stored = load(&[("tableDensity", "compact")], &[]);
    assert_eq!(stored.snapshot.table_density, TableDensity::Compact);
    assert!(!stored.table_density_needs_write);
}

#[test]
fn tts_name_mode_uses_the_legacy_nickname_flag() {
    assert_eq!(
        snapshot(&[("notificationTTSNickName", "true")])["notificationTTSNameMode"],
        "note"
    );
    assert_eq!(
        snapshot(&[
            ("notificationTTSNickName", "true"),
            ("notificationTTSNameMode", "usernameAndNote")
        ])["notificationTTSNameMode"],
        "usernameAndNote"
    );
}

#[test]
fn table_page_sizes_are_parsed_deduplicated_and_sorted() {
    let value = snapshot(&[(
        "VRCX_tablePageSizes",
        r#"[50, "10", 50, 0, 2000, 12.7, "x"]"#,
    )]);
    assert_eq!(value["tablePageSizes"], json!([10, 12, 50]));
    let empty = snapshot(&[("VRCX_tablePageSizes", "[0]")]);
    assert_eq!(empty["tablePageSizes"], json!([10, 15, 20, 25, 50, 100]));
}

#[test]
fn lists_are_cleaned() {
    let value = snapshot(&[
        ("localFavoriteFriendsGroups", r#"[" a ", "", null, 5]"#),
        (
            "feedHiddenUsers",
            r#"["usr_a", {"userId": " usr_b "}, "usr_a", 7, {"name": "x"}]"#,
        ),
    ]);
    assert_eq!(value["localFavoriteFriendsGroups"], json!(["a", "5"]));
    assert_eq!(value["feedHiddenUsers"], json!(["usr_a", "usr_b"]));
    assert_eq!(
        snapshot(&[("feedHiddenUsers", "not json")])["feedHiddenUsers"],
        json!([])
    );
}

#[test]
fn trust_colors_keep_valid_hex_values_in_upper_case() {
    let value = snapshot(&[(
        "VRCX_trustColor",
        r##"{"basic": "#abcdef", "known": "red", "vip": " #00ff00 "}"##,
    )]);
    assert_eq!(value["trustColor"]["basic"], "#ABCDEF");
    assert_eq!(value["trustColor"]["known"], "#2BCF5C");
    assert_eq!(value["trustColor"]["vip"], "#00FF00");
    assert_eq!(value["trustColor"]["troll"], "#782F2F");
}

#[test]
fn window_and_proxy_settings_come_from_storage() {
    let loaded = load(
        &[],
        &[
            ("VRCX_CloseToTray", "true"),
            ("VRCX_SystemWindowFrame", "True"),
            ("VRCX_ProxyServer", "127.0.0.1:8080"),
        ],
    );
    assert!(loaded.snapshot.is_close_to_tray);
    assert!(!loaded.snapshot.system_window_frame);
    // no explicit flag: a saved server means the proxy is on
    assert!(loaded.snapshot.proxy_enabled);

    let off = load(
        &[],
        &[
            ("VRCX_ProxyEnabled", "off"),
            ("VRCX_ProxyServer", "127.0.0.1:8080"),
        ],
    );
    assert!(!off.snapshot.proxy_enabled);
    let on = load(&[], &[("VRCX_ProxyEnabled", " Yes ")]);
    assert!(on.snapshot.proxy_enabled);
}

#[test]
fn parse_int_matches_javascript() {
    assert_eq!(js_parse_int("12"), Some(12));
    assert_eq!(js_parse_int("  -7px"), Some(-7));
    assert_eq!(js_parse_int("+3"), Some(3));
    assert_eq!(js_parse_int("1e3"), Some(1));
    assert_eq!(js_parse_int(""), None);
    assert_eq!(js_parse_int("-"), None);
    assert_eq!(js_parse_int("abc"), None);
}

#[test]
fn ranges_and_choices_match_the_former_ui_normaliser() {
    let value = snapshot(&[
        ("backgroundModeDelayEnabled", "true"),
        ("backgroundModeDelayMinutes", "5"),
        ("desktopWidgetOpacity", "140"),
        ("autoLoginDelaySeconds", "99"),
        ("hmdNotificationTimeout", "999999"),
        ("hmdNotificationOpacity", "-1"),
        ("hmdNotificationPosition", "right"),
        ("wristOverlayStartMode", "invalid"),
        ("wristOverlayButton", "trigger"),
    ]);
    assert_eq!(value["backgroundModeDelayEnabled"], true);
    assert_eq!(value["backgroundModeDelayMinutes"], 10);
    assert_eq!(value["desktopWidgetOpacity"], 100);
    assert_eq!(value["autoLoginDelaySeconds"], 10);
    assert_eq!(value["hmdNotificationTimeout"], 30000);
    assert_eq!(value["hmdNotificationOpacity"], 0);
    assert_eq!(value["hmdNotificationPosition"], "bottom");
    assert_eq!(value["wristOverlayStartMode"], "vrchatVrMode");
    assert_eq!(value["wristOverlayButton"], "grip");

    let low = snapshot(&[
        ("backgroundModeDelayMinutes", "9999"),
        ("desktopWidgetOpacity", "-5"),
    ]);
    assert_eq!(low["backgroundModeDelayMinutes"], 600);
    assert_eq!(low["desktopWidgetOpacity"], 0);
    let bad = snapshot(&[
        ("backgroundModeDelayMinutes", "bad"),
        ("desktopWidgetOpacity", "bad"),
    ]);
    assert_eq!(bad["backgroundModeDelayMinutes"], 60);
    assert_eq!(bad["desktopWidgetOpacity"], 55);

    for kept in ["Off", "30", "90", "180", "365"] {
        assert_eq!(
            snapshot(&[("avatarAutoCleanup", kept)])["avatarAutoCleanup"],
            kept
        );
    }
    for dropped in ["0", "31", " 30 ", "invalid"] {
        assert_eq!(
            snapshot(&[("avatarAutoCleanup", dropped)])["avatarAutoCleanup"],
            "Off",
            "{dropped}"
        );
    }
}

#[test]
fn defaults_the_ui_relies_on() {
    let value = snapshot(&[]);
    assert_eq!(value["friendLogNotificationDot"], true);
    assert_eq!(value["showUserDialogProfileBackground"], true);
    assert_eq!(value["showUserDialogAvatarFrame"], true);
    assert_eq!(value["autoInstallUpdatesOnStartup"], true);
    assert_eq!(value["backgroundModeDelayEnabled"], false);
    assert_eq!(value["desktopWidgetNewestOnTop"], true);
    assert_eq!(value["desktopWidgetOpacity"], 55);
    assert_eq!(value["webhookAuthEventsEnabled"], true);
    assert_eq!(value["reducedMotionAndBlur"], false);
    assert_eq!(
        value["desktopWidgetActivityFilters"],
        json!({ "version": 1, "types": {} })
    );
}
