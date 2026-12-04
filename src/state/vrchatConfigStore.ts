import { create } from 'zustand';

type VrchatConfigSnapshot = Record<string, unknown>;

interface VrchatConfigState {
    snapshot: VrchatConfigSnapshot | null;
    setSnapshot: (snapshot: VrchatConfigSnapshot) => void;
    reset: () => void;
}

export const useVrchatConfigStore = create<VrchatConfigState>((set) => ({
    snapshot: null,
    setSnapshot(snapshot) {
        set({ snapshot });
    },
    reset() {
        set({ snapshot: null });
    }
}));

/**
 * The newest Unity version whose packages the dialogs should read (file
 * analysis, cache info). VRCX uses `sdkUnityVersion`, which VRChat still
 * reports as 2022.3 while it accepts Unity 6 uploads, so Unity 6 packages
 * were skipped. Prefer `maximumUnityVersionForUploads`.
 */
export function selectPackageUnityVersion(state: VrchatConfigState): string {
    return String(
        state.snapshot?.maximumUnityVersionForUploads ||
            state.snapshot?.sdkUnityVersion ||
            ''
    );
}

export type { VrchatConfigSnapshot, VrchatConfigState };
