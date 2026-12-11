import { describe, expect, it } from 'vitest';

import {
    DEFAULT_PREFERENCES,
    normalizeFeedHiddenUsers,
    normalizeTableLimits,
    normalizeTablePageSizes,
    pickPreferenceSnapshot,
    usePreferencesStore
} from './preferencesStore';

// Loaded values are normalised in Rust (runtime-host-desktop/src/preferences,
// tests.rs). These cover what the UI still owns: defaults before the load,
// taking a snapshot as is, and the helpers setters use.
describe('preferencesStore', () => {
    it('starts with the same defaults Rust loads for an empty config', () => {
        expect(DEFAULT_PREFERENCES).toMatchObject({
            friendLogNotificationDot: true,
            showUserDialogProfileBackground: true,
            showUserDialogAvatarFrame: true,
            showUserDialogProfileEffect: true,
            showUserDialogNameplateEffect: true,
            autoInstallUpdatesOnStartup: true,
            backgroundModeDelayEnabled: false,
            backgroundModeDelayMinutes: 60,
            desktopWidgetNewestOnTop: true,
            desktopWidgetOpacity: 55,
            webhookAuthEventsEnabled: true,
            reducedMotionAndBlur: false,
            proxyEnabled: false,
            customFontPrimary: '',
            desktopWidgetActivityFilters: { version: 1, types: {} }
        });
    });

    it('takes known keys as they come and ignores the rest', () => {
        const picked = pickPreferenceSnapshot({
            notificationLayout: 'table',
            avatarAutoCleanup: '90',
            unknownKey: 'x',
            desktopWidgetOpacity: undefined
        });
        expect(picked.notificationLayout).toBe('table');
        expect(picked.avatarAutoCleanup).toBe('90');
        expect(picked.desktopWidgetOpacity).toBe(55);
        expect('unknownKey' in picked).toBe(false);
    });

    it('hydrates from the loaded snapshot and merges typed patches', () => {
        const store = usePreferencesStore.getState();
        store.hydratePreferences({
            ...DEFAULT_PREFERENCES,
            dataTableStriped: true
        });
        expect(usePreferencesStore.getState()).toMatchObject({
            preferencesHydrated: true,
            dataTableStriped: true
        });
        store.patchPreferences({ tableDensity: 'compact' });
        store.setPreferenceValue('hideNicknames', true);
        expect(usePreferencesStore.getState()).toMatchObject({
            dataTableStriped: true,
            tableDensity: 'compact',
            hideNicknames: true
        });
    });

    it('normalizes table page sizes into a positive sorted unique list', () => {
        expect(
            normalizeTablePageSizes(['50', 10, 'bad', 10, 0, 1001, 25])
        ).toEqual([10, 25, 50]);
        expect(normalizeTablePageSizes([])).toEqual(
            DEFAULT_PREFERENCES.tablePageSizes
        );
        expect(normalizeTablePageSizes('not an array')).toEqual(
            DEFAULT_PREFERENCES.tablePageSizes
        );
    });

    it('clamps table limits to supported bounds with defaults for invalid values', () => {
        expect(
            normalizeTableLimits({
                maxTableSize: 50,
                searchLimit: 200000
            })
        ).toEqual({
            maxTableSize: 100,
            searchLimit: 100000
        });

        expect(
            normalizeTableLimits({
                maxTableSize: 'bad',
                searchLimit: null
            })
        ).toEqual(DEFAULT_PREFERENCES.tableLimits);
    });

    it('normalizes hidden feed users into a unique user id list', () => {
        expect(
            normalizeFeedHiddenUsers([
                'usr_alice',
                { userId: '' },
                null,
                { userId: 'usr_alice' },
                ' usr_bob '
            ])
        ).toEqual(['usr_alice', 'usr_bob']);
    });
});
