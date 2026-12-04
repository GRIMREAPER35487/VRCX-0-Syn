import { STORAGE_KEYS, readStoredText } from '@/lib/browserStorage';
import { normalizeLanguageCode } from '@/localization/locales';
import { commands } from '@/platform/tauri/bindings';
import configRepository from '@/repositories/configRepository';
import { getPrefetchedSystemCulture } from '@/services/startupBootstrapSnapshot';
import {
    normalizeWeekStartsOn,
    type PreferencesSnapshot,
    usePreferencesStore
} from '@/state/preferencesStore';
import { normalizeNavWidth, useShellStore } from '@/state/shellStore';

import { configureRecentActionCooldown } from '../recentActionService';
import {
    setShellNotificationIconDot,
    setShellNotificationLayout,
    setShellTaskbarIconDot
} from '../shellNotificationDotService';
import {
    normalizeAppCjkFontPack,
    normalizeAppFontFamily
} from '../themeService';
import { applyTrustColorClasses } from '../trustColorService';
import {
    applyAccessibleStatusClass,
    applyDataTableStripedClass,
    applyReducedMotionAndBlurClass,
    applyTableDensityClass,
    setDocumentLanguage
} from './preferencesCore';

/**
 * Loads every preference with one backend call (defaults, legacy fallbacks
 * and value ranges are applied in Rust), then applies the parts that live in
 * the webview: shell layout, DOM classes and the UI's own catalogues
 * (languages, fonts, nav width).
 */
export async function loadPreferenceSnapshot() {
    const [loaded, rightSidebarOpen, currentCulture] = await Promise.all([
        commands.appPreferencesLoad(),
        configRepository.getBool('rightSidebarOpen', true),
        getPrefetchedSystemCulture() ??
            commands
                .appSystemCulture()
                .catch(() => navigator.language || 'en-gb')
    ]);

    const snapshot: PreferencesSnapshot = {
        ...loaded,
        weekStartsOn: normalizeWeekStartsOn(loaded.weekStartsOn),
        navPanelWidth: normalizeNavWidth(
            Number(readStoredText(STORAGE_KEYS.navPanelWidth) ?? 240)
        ),
        bioLanguage: normalizeLanguageCode(loaded.bioLanguage),
        appFontFamily: normalizeAppFontFamily(loaded.appFontFamily),
        appCjkFontPack: normalizeAppCjkFontPack(loaded.appCjkFontPack)
    };

    const shell = useShellStore.getState();
    shell.setSidebarOpen(!snapshot.navIsCollapsed);
    shell.setNavWidth(snapshot.navPanelWidth);
    shell.setRightSidebarOpen(rightSidebarOpen);
    setShellNotificationLayout(snapshot.notificationLayout);
    setShellNotificationIconDot(snapshot.notificationIconDot);
    setShellTaskbarIconDot(snapshot.taskbarIconDot);
    shell.setAppearancePreferences({ hideNicknames: snapshot.hideNicknames });
    shell.setTableDensity(snapshot.tableDensity);
    shell.setDatePreferences({
        dateCulture: String(currentCulture || ''),
        dateIsoFormat: snapshot.dtIsoFormat,
        dateHour12: snapshot.dtHour12
    });
    applyTableDensityClass(snapshot.tableDensity);
    applyDataTableStripedClass(snapshot.dataTableStriped);
    applyReducedMotionAndBlurClass(snapshot.reducedMotionAndBlur);
    applyAccessibleStatusClass(snapshot.accessibleStatusIndicators);
    applyTrustColorClasses(snapshot.trustColor);
    configureRecentActionCooldown({
        enabled: snapshot.recentActionCooldownEnabled,
        minutes: snapshot.recentActionCooldownMinutes
    });
    setDocumentLanguage(useShellStore.getState().locale || 'en');

    usePreferencesStore.getState().hydratePreferences(snapshot);
    return snapshot;
}
