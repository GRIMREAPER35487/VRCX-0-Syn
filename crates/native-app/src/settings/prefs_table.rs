//! Every preference with its config key and default: the Rust loader's
//! `load_preferences` (`crates/runtime-host-desktop/src/preferences.rs`) and
//! `DEFAULT_PREFERENCES` in one table, keyed by the camelCase name the
//! `PreferencesSnapshot` serializes to. The first block is generated from the
//! loader's `config.bool/text/int/bounded` reads; the second is the enum-like
//! and nested ones written by hand. Not here: window-storage flags
//! (`isStartAsMinimizedState`, `isCloseToTray`, `systemWindowFrame`, the proxy
//! ones), lists (`localFavoriteFriendsGroups`, `feedHiddenUsers`), objects
//! (the activity filters) and `webhookFields`: their tab writes
//! them itself.

use super::state::{PrefDef, PrefDefault};

pub const PREFS: &[PrefDef] = &[
    PrefDef {
        key: "dataTableStriped",
        config: "dataTableStriped",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "reducedMotionAndBlur",
        config: "reducedMotionAndBlur",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "ctrlWheelZoom",
        config: "ctrlWheelZoom",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "accessibleStatusIndicators",
        config: "VRCX_accessibleStatusIndicators",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "showNewDashboardButton",
        config: "showNewDashboardButton",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "navPeekOnHover",
        config: "navPeekOnHover",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "recentActionCooldownEnabled",
        config: "recentActionCooldownEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoDeclineFriendRequests",
        config: "autoDeclineFriendRequests",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "recentActionCooldownMinutes",
        config: "recentActionCooldownMinutes",
        default: PrefDefault::Int(60),
    },
    PrefDef {
        key: "screenshotHelper",
        config: "screenshotHelper",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "screenshotHelperModifyFilename",
        config: "screenshotHelperModifyFilename",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "screenshotHelperCopyToClipboard",
        config: "screenshotHelperCopyToClipboard",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "saveInstancePrints",
        config: "saveInstancePrints",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "cropInstancePrints",
        config: "cropInstancePrints",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoDeleteOldPrints",
        config: "autoDeleteOldPrints",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoDeletePrintsLimit",
        config: "autoDeletePrintsLimit",
        default: PrefDefault::Int(60),
    },
    PrefDef {
        key: "saveInstanceStickers",
        config: "saveInstanceStickers",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "saveInstanceEmoji",
        config: "saveInstanceEmoji",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "userGeneratedContentPath",
        config: "userGeneratedContentPath",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "showInstanceIdInLocation",
        config: "VRCX_showInstanceIdInLocation",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "isAgeGatedInstancesVisible",
        config: "VRCX_isAgeGatedInstancesVisible",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "hideNicknames",
        config: "hideNicknames",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "showUserDialogProfileBackground",
        config: "showUserDialogProfileBackground",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showUserDialogAvatarFrame",
        config: "showUserDialogAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showUserDialogProfileEffect",
        config: "showUserDialogProfileEffect",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showUserDialogNameplateEffect",
        config: "showUserDialogNameplateEffect",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showSidebarAvatarFrame",
        config: "showSidebarAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showSidebarNameplate",
        config: "showSidebarNameplate",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showHoverCardAvatarFrame",
        config: "showHoverCardAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showHoverCardProfileEffect",
        config: "showHoverCardProfileEffect",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "showHoverCardNameplate",
        config: "showHoverCardNameplate",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "showFriendsLocationsPeopleAvatarFrame",
        config: "showFriendsLocationsPeopleAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showFriendsLocationsPeopleNameplate",
        config: "showFriendsLocationsPeopleNameplate",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "showFriendsLocationsWorldsAvatarFrame",
        config: "showFriendsLocationsWorldsAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showFriendsLocationsWorldsNameplate",
        config: "showFriendsLocationsWorldsNameplate",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showActivityJourneyAvatarFrame",
        config: "showActivityJourneyAvatarFrame",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showActivityJourneyNameplate",
        config: "showActivityJourneyNameplate",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "dtIsoFormat",
        config: "dtIsoFormat",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "dtHour12",
        config: "dtHour12",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "hideUserNotes",
        config: "hideUserNotes",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "hideUserMemos",
        config: "hideUserMemos",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "friendLogNotificationDot",
        config: "friendLogNotificationDot",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "hideUnfriends",
        config: "hideUnfriends",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "profileBioScanEnabled",
        config: "profileBioScanEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "randomUserColours",
        config: "randomUserColours",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "notificationIconDot",
        config: "notificationIconDot",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "taskbarIconDot",
        config: "taskbarIconDot",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "showPostUpdateChangelogToast",
        config: "VRCX_showPostUpdateChangelogToast",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "autoInstallUpdatesOnStartup",
        config: "autoInstallUpdatesOnStartup",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "desktopToast",
        config: "desktopToast",
        default: PrefDefault::Str("Never"),
    },
    PrefDef {
        key: "afkDesktopToast",
        config: "afkDesktopToast",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "overlayToast",
        config: "overlayToast",
        default: PrefDefault::Str("Game Running"),
    },
    PrefDef {
        key: "desktopNotificationSound",
        config: "desktopNotificationSound",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "queueReadySoundFollowsNotificationSound",
        config: "queueReadySoundFollowsNotificationSound",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "desktopNotificationAvatars",
        config: "desktopNotificationAvatars",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "notificationDoNotDisturbEndOnGameStart",
        config: "notificationDoNotDisturbEndOnGameStart",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "busyStatusDoNotDisturb",
        config: "busyStatusDoNotDisturb",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "hideVideoErrorNotifications",
        config: "hideVideoErrorNotifications",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "notificationTts",
        config: "notificationTTS",
        default: PrefDefault::Str("Never"),
    },
    PrefDef {
        key: "notificationTtsVoiceNative",
        config: "notificationTTSVoiceNative",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "notificationTtsVolume",
        config: "notificationTTSVolume",
        default: PrefDefault::Int(100),
    },
    PrefDef {
        key: "xsNotifications",
        config: "xsNotifications",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "ovrtHudNotifications",
        config: "ovrtHudNotifications",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "ovrtWristNotifications",
        config: "ovrtWristNotifications",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "imageNotifications",
        config: "imageNotifications",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "notificationTimeout",
        config: "notificationTimeout",
        default: PrefDefault::Int(3000),
    },
    PrefDef {
        key: "notificationOpacity",
        config: "notificationOpacity",
        default: PrefDefault::Int(100),
    },
    PrefDef {
        key: "hmdNotificationsEnabled",
        config: "hmdNotificationsEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "hmdNotificationTimeout",
        config: "hmdNotificationTimeout",
        default: PrefDefault::Int(5000),
    },
    PrefDef {
        key: "hmdNotificationOpacity",
        config: "hmdNotificationOpacity",
        default: PrefDefault::Int(90),
    },
    PrefDef {
        key: "hmdNotificationAvatars",
        config: "hmdNotificationAvatars",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "hmdNotificationTrackerDisconnect",
        config: "hmdNotificationTrackerDisconnect",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "desktopWidgetOpacity",
        config: "desktopWidgetOpacity",
        default: PrefDefault::Int(55),
    },
    PrefDef {
        key: "desktopWidgetNewestOnTop",
        config: "desktopWidgetNewestOnTop",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "webhookEnabled",
        config: "webhookEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "webhookAuthEventsEnabled",
        config: "webhookAuthEventsEnabled",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "webhookPauseWithDoNotDisturb",
        config: "webhookPauseWithDoNotDisturb",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "webhookUrl",
        config: "webhookUrl",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "wristOverlayEnabled",
        config: "wristOverlayEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "wristOverlayHidePrivateWorlds",
        config: "wristOverlayHidePrivateWorlds",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "wristOverlayDarkBackground",
        config: "wristOverlayDarkBackground",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "wristOverlayShowDevices",
        config: "wristOverlayShowDevices",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "wristOverlayShowBatteryPercent",
        config: "wristOverlayShowBatteryPercent",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "wristOverlayShowSeconds",
        config: "wristOverlayShowSeconds",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "relaunchVrchatAfterCrash",
        config: "relaunchVRChatAfterCrash",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "vrcQuitFix",
        config: "vrcQuitFix",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "focusVrchatOnJoin",
        config: "focusVrchatOnJoin",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoSweepVrchatCache",
        config: "autoSweepVRChatCache",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "gameLogDisabled",
        config: "gameLogDisabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "feedPersistenceDisabled",
        config: "feedPersistenceDisabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "anonymousUsageTelemetry",
        config: "anonymousUsageTelemetry",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "udonExceptionLogging",
        config: "udonExceptionLogging",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "logResourceLoad",
        config: "logResourceLoad",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoLoginDelayEnabled",
        config: "autoLoginDelayEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "autoLoginDelaySeconds",
        config: "autoLoginDelaySeconds",
        default: PrefDefault::Int(0),
    },
    PrefDef {
        key: "backgroundModeEnabled",
        config: "backgroundModeEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "backgroundModeDelayEnabled",
        config: "backgroundModeDelayEnabled",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "backgroundModeDelayMinutes",
        config: "backgroundModeDelayMinutes",
        default: PrefDefault::Int(60),
    },
    PrefDef {
        key: "isStartAtWindowsStartup",
        config: "StartAtWindowsStartup",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "navIsCollapsed",
        config: "navIsCollapsed",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "tablePageSize",
        config: "VRCX_tablePageSize",
        default: PrefDefault::Int(20),
    },
    PrefDef {
        key: "feedHiddenUsersHideNotifications",
        config: "feedHiddenUsersHideNotifications",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "feedHiddenUsersHideAll",
        config: "feedHiddenUsersHideAll",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "hidePrivateFromFeed",
        config: "hidePrivateFromFeed",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "youtubeApi",
        config: "youtubeAPI",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "translationApi",
        config: "translationAPI",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "bioLanguage",
        config: "bioLanguage",
        default: PrefDefault::Str("en"),
    },
    PrefDef {
        key: "translationEndpointId",
        config: "translationEndpointId",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "translationApiModel",
        config: "translationAPIModel",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "translationApiPrompt",
        config: "translationAPIPrompt",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "translationApiReasoningEffort",
        config: "translationAPIReasoningEffort",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "appFontFamily",
        config: "VRCX_fontFamily",
        default: PrefDefault::Str("geist"),
    },
    PrefDef {
        key: "appCjkFontPack",
        config: "VRCX_cjkFontPack",
        default: PrefDefault::Str("noto"),
    },
    PrefDef {
        key: "customFontFamily",
        config: "customFontFamily",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "customFontPrimary",
        config: "customFontPrimary",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "customFontSecondary",
        config: "customFontSecondary",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "customFontOverride",
        config: "customFontOverride",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "discordActive",
        config: "discordActive",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "discordInstance",
        config: "discordInstance",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "discordHidePlayerCount",
        config: "discordHidePlayerCount",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "discordListeningMode",
        config: "discordListeningMode",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "discordListeningText",
        config: "discordListeningText",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "discordHideInvite",
        config: "discordHideInvite",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "discordJoinButton",
        config: "discordJoinButton",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "discordHideImage",
        config: "discordHideImage",
        default: PrefDefault::Bool(false),
    },
    PrefDef {
        key: "discordShowPlatform",
        config: "discordShowPlatform",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "discordWorldIntegration",
        config: "discordWorldIntegration",
        default: PrefDefault::Bool(true),
    },
    PrefDef {
        key: "discordWorldNameAsDiscordStatus",
        config: "discordWorldNameAsDiscordStatus",
        default: PrefDefault::Bool(false),
    },
    // Enum-like and nested ones.
    PrefDef {
        key: "notificationLayout",
        config: "notificationLayout",
        default: PrefDefault::Str("notification-center"),
    },
    PrefDef {
        key: "tableDensity",
        config: "VRCX_tableDensity",
        default: PrefDefault::Str("standard"),
    },
    PrefDef {
        key: "weekStartsOn",
        config: "weekStartsOn",
        default: PrefDefault::Int(1),
    },
    PrefDef {
        key: "randomUserColourStyle",
        config: "randomUserColourStyle",
        default: PrefDefault::Str("classic"),
    },
    PrefDef {
        key: "feedTimeDisplayMode",
        config: "feedTimeDisplayMode",
        default: PrefDefault::Str("relative"),
    },
    PrefDef {
        key: "notificationTtsNameMode",
        config: "notificationTTSNameMode",
        default: PrefDefault::Str("username"),
    },
    PrefDef {
        key: "hmdNotificationStartMode",
        config: "hmdNotificationStartMode",
        default: PrefDefault::Str("vrchatVrMode"),
    },
    PrefDef {
        key: "hmdNotificationPosition",
        config: "hmdNotificationPosition",
        default: PrefDefault::Str("bottom"),
    },
    PrefDef {
        key: "hmdNotificationStyle",
        config: "hmdNotificationStyle",
        default: PrefDefault::Str("standard"),
    },
    PrefDef {
        key: "wristOverlayStartMode",
        config: "wristOverlayStartMode",
        default: PrefDefault::Str("vrchatVrMode"),
    },
    PrefDef {
        key: "wristOverlayButton",
        config: "wristOverlayButton",
        default: PrefDefault::Str("grip"),
    },
    PrefDef {
        key: "wristOverlayHand",
        config: "wristOverlayHand",
        default: PrefDefault::Str("left"),
    },
    PrefDef {
        key: "wristOverlaySize",
        config: "wristOverlaySize",
        default: PrefDefault::Str("normal"),
    },
    PrefDef {
        key: "webhookFormat",
        config: "webhookFormat",
        default: PrefDefault::Str("generic"),
    },
    PrefDef {
        key: "translationApiType",
        config: "translationAPIType",
        default: PrefDefault::Str("google"),
    },
    PrefDef {
        key: "avatarAutoCleanup",
        config: "avatarAutoCleanup",
        default: PrefDefault::Str("Off"),
    },
    PrefDef {
        key: "autoDeclineGroupInvites",
        config: "autoDeclineGroupInvites",
        default: PrefDefault::Str("Off"),
    },
    PrefDef {
        key: "tableLimits.maxTableSize",
        config: "maxTableSize_v2",
        default: PrefDefault::Int(500),
    },
    PrefDef {
        key: "tableLimits.searchLimit",
        config: "searchLimit",
        default: PrefDefault::Int(50000),
    },
    PrefDef {
        key: "trustColor",
        config: "VRCX_trustColor",
        default: PrefDefault::Str(""),
    },
    PrefDef {
        key: "tablePageSizes",
        config: "VRCX_tablePageSizes",
        default: PrefDefault::Str("[10,15,20,25,50,100]"),
    },
];
