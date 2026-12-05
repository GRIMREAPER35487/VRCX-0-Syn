import {
    DEFAULT_PREFERENCES,
    pickPreferenceSnapshot
} from '@/state/preferencesStore';

export function createDefaultSettingsPrefs() {
    return pickPreferenceSnapshot(DEFAULT_PREFERENCES);
}
