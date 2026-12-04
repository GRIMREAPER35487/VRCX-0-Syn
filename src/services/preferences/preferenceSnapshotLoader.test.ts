import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    appPreferencesLoad: vi.fn(),
    appSystemCulture: vi.fn(),
    getBool: vi.fn(),
    configureRecentActionCooldown: vi.fn(),
    applyTrustColorClasses: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appPreferencesLoad: mocks.appPreferencesLoad,
        appSystemCulture: mocks.appSystemCulture
    }
}));

vi.mock('@/repositories/configRepository', () => ({
    default: {
        getBool: mocks.getBool
    }
}));

vi.mock('../recentActionService', () => ({
    configureRecentActionCooldown: mocks.configureRecentActionCooldown
}));

vi.mock('../trustColorService', () => ({
    applyTrustColorClasses: mocks.applyTrustColorClasses
}));

import { STORAGE_KEYS, writeStoredText } from '@/lib/browserStorage';
import { normalizeLanguageCode } from '@/localization/locales';
import {
    DEFAULT_PREFERENCES,
    usePreferencesStore
} from '@/state/preferencesStore';
import { useShellStore } from '@/state/shellStore';

import { loadPreferenceSnapshot } from './preferenceSnapshotLoader';

/** What `app__preferences_load` returns: final values, no nav width. */
function backendSnapshot(overrides: Record<string, unknown> = {}) {
    const { navPanelWidth: _navPanelWidth, ...rest } = DEFAULT_PREFERENCES;
    return { ...rest, ...overrides };
}

function installDocumentStub() {
    const classes = new Set<string>();
    globalThis.document = {
        documentElement: {
            setAttribute: vi.fn(),
            classList: {
                add: vi.fn((name: string) => classes.add(name)),
                remove: vi.fn((name: string) => classes.delete(name)),
                toggle: vi.fn((name: string, enabled?: boolean) => {
                    const nextEnabled =
                        enabled === undefined ? !classes.has(name) : enabled;
                    if (nextEnabled) {
                        classes.add(name);
                    } else {
                        classes.delete(name);
                    }
                    return nextEnabled;
                }),
                contains: vi.fn((name: string) => classes.has(name))
            },
            style: {
                setProperty: vi.fn(),
                removeProperty: vi.fn()
            }
        }
    } as unknown as Document;
    return classes;
}

describe('preferenceSnapshotLoader', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        localStorage.clear();
        installDocumentStub();
        usePreferencesStore.getState().hydratePreferences(DEFAULT_PREFERENCES);
        useShellStore.setState({
            locale: 'en',
            tableDensity: 'standard',
            notificationLayout: 'notification-center',
            navWidth: 240,
            rightSidebarOpen: true
        } as Partial<ReturnType<typeof useShellStore.getState>>);
        mocks.appPreferencesLoad.mockResolvedValue(backendSnapshot());
        mocks.getBool.mockImplementation((_key: string, fallback = false) =>
            Promise.resolve(Boolean(fallback))
        );
        mocks.appSystemCulture.mockResolvedValue('ja-JP');
    });

    it('applies the backend snapshot to the shell, the page and the store', async () => {
        const classes = installDocumentStub();
        mocks.appPreferencesLoad.mockResolvedValue(
            backendSnapshot({
                notificationLayout: 'table',
                tableDensity: 'compact',
                dataTableStriped: true,
                reducedMotionAndBlur: true,
                recentActionCooldownEnabled: true,
                recentActionCooldownMinutes: 30,
                hideNicknames: true,
                navIsCollapsed: true,
                proxyEnabled: true,
                proxyServer: '127.0.0.1:7890'
            })
        );
        mocks.getBool.mockResolvedValue(false);
        writeStoredText(STORAGE_KEYS.navPanelWidth, '9999');

        const snapshot = await loadPreferenceSnapshot();

        expect(snapshot).toMatchObject({
            notificationLayout: 'table',
            tableDensity: 'compact',
            navPanelWidth: 480,
            proxyEnabled: true
        });
        expect(usePreferencesStore.getState()).toMatchObject({
            preferencesHydrated: true,
            notificationLayout: 'table',
            tableDensity: 'compact',
            proxyServer: '127.0.0.1:7890'
        });
        expect(useShellStore.getState()).toMatchObject({
            notificationLayout: 'table',
            tableDensity: 'compact',
            navWidth: 480,
            sidebarOpen: false,
            rightSidebarOpen: false,
            dateCulture: 'ja-JP'
        });
        expect(classes.has('is-compact-table')).toBe(true);
        expect(classes.has('is-striped-table')).toBe(true);
        expect(classes.has('reduce-effects')).toBe(true);
        expect(mocks.configureRecentActionCooldown).toHaveBeenCalledWith({
            enabled: true,
            minutes: 30
        });
        expect(mocks.applyTrustColorClasses).toHaveBeenCalledWith(
            DEFAULT_PREFERENCES.trustColor
        );
        expect(mocks.appPreferencesLoad).toHaveBeenCalledOnce();
    });

    it('maps stored language and font values onto the UI catalogues', async () => {
        mocks.appPreferencesLoad.mockResolvedValue(
            backendSnapshot({
                bioLanguage: 'zh_Hant',
                appFontFamily: 'invalid-font',
                appCjkFontPack: 'invalid-cjk',
                customFontFamily: 'Custom Font'
            })
        );

        const snapshot = await loadPreferenceSnapshot();

        expect(snapshot).toMatchObject({
            bioLanguage: normalizeLanguageCode('zh_Hant'),
            appFontFamily: 'geist',
            appCjkFontPack: 'noto',
            customFontFamily: 'Custom Font'
        });
    });

    it('passes activity filter profiles through to the store', async () => {
        const widget = {
            version: 1,
            types: {
                Online: { scope: 'allFavorites', favoriteGroupKeys: 'all' }
            }
        };
        mocks.appPreferencesLoad.mockResolvedValue(
            backendSnapshot({ desktopWidgetActivityFilters: widget })
        );

        await loadPreferenceSnapshot();

        expect(
            usePreferencesStore.getState().desktopWidgetActivityFilters
        ).toEqual(widget);
    });
});
