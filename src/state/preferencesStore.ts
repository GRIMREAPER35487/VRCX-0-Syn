import { create } from 'zustand';

import type {
    PreferencesSnapshot as LoadedPreferencesSnapshot,
    ActivityFilterProfile,
    TranslationProvider
} from '@/platform/tauri/bindings';
import {
    DEFAULT_TABLE_PAGE_SIZE,
    DEFAULT_TABLE_PAGE_SIZES,
    DEFAULT_PRINT_AUTO_DELETE_LIMIT,
    PRINT_AUTO_DELETE_LIMIT_MIN,
    PRINT_AUTO_DELETE_LIMIT_MAX
} from '@/shared/constants/settings';
import {
    DEFAULT_MAX_TABLE_SIZE,
    DEFAULT_SEARCH_LIMIT,
    SEARCH_LIMIT_MAX,
    SEARCH_LIMIT_MIN,
    TABLE_MAX_SIZE_MAX,
    TABLE_MAX_SIZE_MIN
} from '@/shared/constants/settings';
import { TRUST_COLOR_DEFAULTS } from '@/shared/constants/trustColors';
import { DEFAULT_GENERIC_WEBHOOK_FIELDS } from '@/shared/constants/webhook';
import {
    USER_NAME_COLOUR_STYLES,
    type UserNameColourStyle
} from '@/shared/utils/entityMedia';

export type FeedTimeDisplayModePreference = 'exact' | 'relative';
export type TranslationApiType = TranslationProvider;
export type WeekStartsOnPreference = 0 | 1 | 6;
export type WristOverlayHandPreference = 'left' | 'right' | 'both';
export type WristOverlaySizePreference = 'compact' | 'normal' | 'large';
export type OverlayStartModePreference = 'steamvr' | 'vrchatVrMode';
export type WristOverlayStartModePreference = OverlayStartModePreference;
export type WristOverlayButtonPreference = 'grip' | 'menu';
const HMD_NOTIFICATION_POSITIONS = ['top', 'center', 'bottom'] as const;
export type HmdNotificationPositionPreference =
    (typeof HMD_NOTIFICATION_POSITIONS)[number];
export type HmdNotificationStylePreference = 'standard' | 'compact';
export type GroupInviteAutoDeclinePreference =
    | 'Off'
    | 'NonFriends'
    | 'Everyone';
export type TrustColorKey = keyof typeof TRUST_COLOR_DEFAULTS;
export type DiscordPreferenceKey =
    | 'discordActive'
    | 'discordInstance'
    | 'discordHidePlayerCount'
    | 'discordListeningMode'
    | 'discordHideInvite'
    | 'discordJoinButton'
    | 'discordHideImage'
    | 'discordShowPlatform'
    | 'discordWorldIntegration'
    | 'discordWorldNameAsDiscordStatus';

type BoundedIntOptions = {
    min?: number;
    max?: number;
    fallback?: number;
};

const EMPTY_ACTIVITY_FILTER_PROFILE: ActivityFilterProfile = Object.freeze({
    version: 1,
    types: {}
});
export type NotificationTtsNameMode = 'username' | 'note' | 'usernameAndNote';

function asRecord(value: unknown): Record<string, unknown> {
    return value && typeof value === 'object'
        ? Object.fromEntries(Object.entries(value))
        : {};
}

function normalizeBool(value: unknown): boolean {
    if (typeof value === 'boolean') {
        return value;
    }
    if (typeof value === 'string') {
        return value.trim().toLowerCase() === 'true';
    }
    return Boolean(value);
}

export function normalizeNotificationTtsNameMode(
    value: unknown,
    legacyNicknameEnabled: unknown = false
): NotificationTtsNameMode {
    if (
        value === 'username' ||
        value === 'note' ||
        value === 'usernameAndNote'
    ) {
        return value;
    }
    return normalizeBool(legacyNicknameEnabled) ? 'note' : 'username';
}

function normalizeText(value: unknown): string {
    return typeof value === 'string'
        ? value.trim()
        : String(value ?? '').trim();
}

function normalizeBoundedInt(
    value: unknown,
    {
        min = Number.MIN_SAFE_INTEGER,
        max = Number.MAX_SAFE_INTEGER,
        fallback = 0
    }: BoundedIntOptions = {}
): number {
    const parsed = Number.parseInt(String(value), 10);
    if (!Number.isFinite(parsed)) {
        return fallback;
    }
    return Math.min(max, Math.max(min, parsed));
}

export function normalizeWeekStartsOn(value: unknown): WeekStartsOnPreference {
    const numeric = Number(value);
    return numeric === 0 || numeric === 6 ? numeric : 1;
}

export function normalizeFeedTimeDisplayMode(
    value: unknown
): FeedTimeDisplayModePreference {
    return value === 'exact' ? 'exact' : 'relative';
}

export function normalizeUserNameColourStyle(
    value: unknown
): UserNameColourStyle {
    return (
        USER_NAME_COLOUR_STYLES.find((style) => style === value) ?? 'classic'
    );
}

export function normalizeTranslationApiType(
    value: unknown
): TranslationApiType {
    return value === 'openai' || value === 'deepl' ? value : 'google';
}

export function normalizeGroupInviteAutoDecline(
    value: unknown
): GroupInviteAutoDeclinePreference {
    return value === 'NonFriends' || value === 'Everyone' ? value : 'Off';
}

export function normalizeTablePageSizes(value: unknown): number[] {
    const source: readonly unknown[] = Array.isArray(value)
        ? value
        : DEFAULT_TABLE_PAGE_SIZES;
    const nextSizes = source
        .map((entry) => Number.parseInt(String(entry), 10))
        .filter(
            (entry): entry is number =>
                Number.isFinite(entry) && entry > 0 && entry <= 1000
        );
    const normalized = Array.from(new Set(nextSizes)).sort(
        (left, right) => left - right
    );
    return normalized.length ? normalized : [...DEFAULT_TABLE_PAGE_SIZES];
}

export function normalizeTablePageSize(
    value: unknown,
    fallback: number = DEFAULT_TABLE_PAGE_SIZE
): number {
    return normalizeBoundedInt(value, {
        min: 1,
        max: 1000,
        fallback
    });
}

export function normalizeAutoDeletePrintsLimit(value: unknown): number {
    return normalizeBoundedInt(value, {
        min: PRINT_AUTO_DELETE_LIMIT_MIN,
        max: PRINT_AUTO_DELETE_LIMIT_MAX,
        fallback: DEFAULT_PRINT_AUTO_DELETE_LIMIT
    });
}

export function normalizeBackgroundModeDelayMinutes(value: unknown): number {
    return normalizeBoundedInt(value, {
        min: 10,
        max: 600,
        fallback: 60
    });
}

export function normalizeTableLimits(value: unknown = {}): {
    maxTableSize: number;
    searchLimit: number;
} {
    const limits = asRecord(value);
    return {
        maxTableSize: normalizeBoundedInt(limits.maxTableSize, {
            min: TABLE_MAX_SIZE_MIN,
            max: TABLE_MAX_SIZE_MAX,
            fallback: DEFAULT_MAX_TABLE_SIZE
        }),
        searchLimit: normalizeBoundedInt(limits.searchLimit, {
            min: SEARCH_LIMIT_MIN,
            max: SEARCH_LIMIT_MAX,
            fallback: DEFAULT_SEARCH_LIMIT
        })
    };
}

export function normalizeFeedHiddenUsers(value: unknown): string[] {
    if (typeof value === 'string') {
        try {
            return normalizeFeedHiddenUsers(JSON.parse(value));
        } catch {
            return [];
        }
    }
    if (!Array.isArray(value)) {
        return [];
    }
    const seen = new Set<string>();
    const userIds: string[] = [];
    for (const entry of value) {
        const userId =
            typeof entry === 'string'
                ? normalizeText(entry)
                : normalizeText(asRecord(entry).userId);
        if (!userId || seen.has(userId)) {
            continue;
        }
        seen.add(userId);
        userIds.push(userId);
    }
    return userIds;
}

export const DEFAULT_PREFERENCES: PreferencesSnapshot = Object.freeze({
    notificationLayout: 'notification-center',
    dataTableStriped: false,
    tableDensity: 'standard',
    reducedMotionAndBlur: false,
    ctrlWheelZoom: false,
    accessibleStatusIndicators: false,
    showNewDashboardButton: true,
    navPeekOnHover: true,
    recentActionCooldownEnabled: false,
    autoDeclineFriendRequests: false,
    autoDeclineGroupInvites: 'Off',
    recentActionCooldownMinutes: 60,
    screenshotHelper: true,
    screenshotHelperModifyFilename: false,
    screenshotHelperCopyToClipboard: false,
    saveInstancePrints: false,
    cropInstancePrints: false,
    autoDeleteOldPrints: false,
    autoDeletePrintsLimit: DEFAULT_PRINT_AUTO_DELETE_LIMIT,
    saveInstanceStickers: false,
    saveInstanceEmoji: false,
    userGeneratedContentPath: '',
    showInstanceIdInLocation: false,
    isAgeGatedInstancesVisible: true,
    hideNicknames: false,
    showUserDialogProfileBackground: true,
    showUserDialogAvatarFrame: true,
    showUserDialogProfileEffect: true,
    showUserDialogNameplateEffect: true,
    showSidebarAvatarFrame: true,
    showSidebarNameplate: true,
    showHoverCardAvatarFrame: true,
    showHoverCardProfileEffect: false,
    showHoverCardNameplate: false,
    showFriendsLocationsPeopleAvatarFrame: true,
    showFriendsLocationsPeopleNameplate: false,
    showFriendsLocationsWorldsAvatarFrame: true,
    showFriendsLocationsWorldsNameplate: true,
    showActivityJourneyAvatarFrame: true,
    showActivityJourneyNameplate: true,
    weekStartsOn: 1,
    dtIsoFormat: false,
    dtHour12: false,
    hideUserNotes: false,
    hideUserMemos: false,
    friendLogNotificationDot: true,
    hideUnfriends: false,
    profileBioScanEnabled: false,
    randomUserColours: false,
    randomUserColourStyle: 'classic',
    notificationIconDot: true,
    taskbarIconDot: true,
    showPostUpdateChangelogToast: true,
    autoInstallUpdatesOnStartup: true,
    desktopToast: 'Never',
    afkDesktopToast: false,
    overlayToast: 'Game Running',
    desktopNotificationSound: false,
    queueReadySoundFollowsNotificationSound: true,
    desktopNotificationAvatars: true,
    notificationDoNotDisturbEndOnGameStart: true,
    busyStatusDoNotDisturb: true,
    hideVideoErrorNotifications: false,
    notificationTTS: 'Never',
    notificationTTSNameMode: 'username',
    notificationTTSNickName: false,
    notificationTTSVoiceNative: '',
    notificationTTSVolume: 100,
    xsNotifications: false,
    ovrtHudNotifications: false,
    ovrtWristNotifications: false,
    imageNotifications: true,
    notificationTimeout: 3000,
    notificationOpacity: 100,
    hmdNotificationsEnabled: false,
    hmdNotificationStartMode: 'vrchatVrMode',
    hmdNotificationTimeout: 5000,
    hmdNotificationOpacity: 90,
    hmdNotificationPosition: 'bottom',
    hmdNotificationStyle: 'standard',
    hmdNotificationAvatars: true,
    hmdNotificationTrackerDisconnect: true,
    desktopWidgetOpacity: 55,
    desktopWidgetNewestOnTop: true,
    webhookEnabled: false,
    webhookAuthEventsEnabled: true,
    webhookPauseWithDoNotDisturb: false,
    webhookUrl: '',
    webhookFormat: 'generic',
    webhookFields: DEFAULT_GENERIC_WEBHOOK_FIELDS,
    wristOverlayEnabled: false,
    wristOverlayStartMode: 'vrchatVrMode',
    wristOverlayButton: 'grip',
    wristOverlayHand: 'left',
    wristOverlaySize: 'normal',
    wristOverlayHidePrivateWorlds: false,
    wristOverlayDarkBackground: true,
    wristOverlayShowDevices: true,
    wristOverlayShowBatteryPercent: false,
    wristOverlayShowSeconds: false,
    relaunchVRChatAfterCrash: false,
    vrcQuitFix: true,
    focusVrchatOnJoin: false,
    autoSweepVRChatCache: false,
    gameLogDisabled: false,
    feedPersistenceDisabled: false,
    avatarAutoCleanup: 'Off',
    anonymousUsageTelemetry: true,
    udonExceptionLogging: false,
    logResourceLoad: false,
    autoLoginDelayEnabled: false,
    autoLoginDelaySeconds: 0,
    backgroundModeEnabled: false,
    backgroundModeDelayEnabled: false,
    backgroundModeDelayMinutes: 60,
    isStartAtWindowsStartup: false,
    isStartAsMinimizedState: false,
    isCloseToTray: false,
    systemWindowFrame: false,
    navPanelWidth: 240,
    navIsCollapsed: false,
    proxyEnabled: false,
    proxyServer: '',
    tablePageSize: DEFAULT_TABLE_PAGE_SIZE,
    tablePageSizes: [...DEFAULT_TABLE_PAGE_SIZES],
    tableLimits: {
        maxTableSize: DEFAULT_MAX_TABLE_SIZE,
        searchLimit: DEFAULT_SEARCH_LIMIT
    },
    localFavoriteFriendsGroups: [],
    feedHiddenUsers: [],
    feedHiddenUsersHideNotifications: true,
    feedHiddenUsersHideAll: false,
    hidePrivateFromFeed: false,
    overlayActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    vrNotificationActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    hmdNotificationActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    desktopNotificationActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    desktopWidgetActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    webhookActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    ttsNotificationActivityFilters: EMPTY_ACTIVITY_FILTER_PROFILE,
    feedTimeDisplayMode: 'relative',
    trustColor: { ...TRUST_COLOR_DEFAULTS },
    youtubeAPI: false,
    translationAPI: false,
    bioLanguage: 'en',
    translationAPIType: 'google',
    translationEndpointId: '',
    translationAPIModel: '',
    translationAPIPrompt: '',
    translationAPIReasoningEffort: '',
    appFontFamily: 'geist',
    appCjkFontPack: 'noto',
    customFontFamily: '',
    customFontPrimary: '',
    customFontSecondary: '',
    customFontOverride: '',
    discordActive: false,
    discordInstance: true,
    discordHidePlayerCount: false,
    discordListeningMode: false,
    discordListeningText: '',
    discordHideInvite: true,
    discordJoinButton: false,
    discordHideImage: false,
    discordShowPlatform: true,
    discordWorldIntegration: true,
    discordWorldNameAsDiscordStatus: false
});

/**
 * The Rust preferences snapshot (`app__preferences_load`, normalised there)
 * plus the nav panel width, which lives in the webview's storage.
 */
export type PreferencesSnapshot = Omit<
    LoadedPreferencesSnapshot,
    'weekStartsOn'
> & {
    /** Rust only returns 0, 1 or 6. */
    weekStartsOn: WeekStartsOnPreference;
    navPanelWidth: number;
};

const PREFERENCE_KEYS = Object.keys(DEFAULT_PREFERENCES) as Array<
    keyof PreferencesSnapshot
>;

/**
 * Takes the known preference keys from `source` over `base`. Values are not
 * coerced: the loaded snapshot comes normalised from Rust and setters pass
 * typed values.
 */
export function pickPreferenceSnapshot(
    source: unknown,
    base: PreferencesSnapshot = DEFAULT_PREFERENCES
): PreferencesSnapshot {
    const record = asRecord(source);
    const next: Record<string, unknown> = { ...base };
    for (const key of PREFERENCE_KEYS) {
        if (record[key] !== undefined) {
            next[key] = record[key];
        }
    }
    return next as PreferencesSnapshot;
}

export type PreferencesStoreState = PreferencesSnapshot & {
    preferencesHydrated: boolean;
    hydratePreferences(snapshot: unknown): void;
    patchPreferences(patch: Partial<PreferencesSnapshot>): void;
    setPreferenceValue<K extends keyof PreferencesSnapshot>(
        key: K,
        value: PreferencesSnapshot[K]
    ): void;
};

export const usePreferencesStore = create<PreferencesStoreState>((set) => ({
    ...DEFAULT_PREFERENCES,
    preferencesHydrated: false,
    hydratePreferences(snapshot: unknown) {
        set({
            ...pickPreferenceSnapshot(snapshot),
            preferencesHydrated: true
        });
    },
    patchPreferences(patch: Partial<PreferencesSnapshot>) {
        set(patch);
    },
    setPreferenceValue(key, value) {
        set({ [key]: value } as Partial<PreferencesSnapshot>);
    }
}));
