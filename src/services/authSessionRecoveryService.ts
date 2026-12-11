import type { AuthSessionExpiredPayload } from '@/platform/tauri/bindings';
import { toast } from '@/services/toastService';
import { useRuntimeStore } from '@/state/runtimeStore';

import {
    beginAuthAttempt,
    isCurrentAuthAttempt,
    type AuthAttempt
} from './authAttempt';
import {
    resetCurrentUserRuntimeAuth,
    setSignedOutSessionState
} from './authExecutionService';
import { applySavedAuthSnapshot } from './authSnapshotService';
import i18n from './i18nService';

type StartupTaskState = ReturnType<
    typeof useRuntimeStore.getState
>['startup'][string];

// The backend decides when a rejected session expires and ends it (see
// `session_expiry.rs`); this only reflects that in the UI.
let pending: {
    attempt: AuthAttempt;
    userId: string;
    previousTask: StartupTaskState;
    ready: Promise<void>;
} | null = null;

async function announceExpiry(
    payload: Extract<AuthSessionExpiredPayload, { status: 'started' }>,
    attempt: AuthAttempt
): Promise<void> {
    const [title, description] = await Promise.all([
        i18n.t('message.auth.session_expired'),
        i18n.t(
            payload.requiresLogin
                ? 'message.auth.session_requires_login'
                : 'message.auth.session_restore_available'
        )
    ]);
    if (!isCurrentAuthAttempt(attempt)) {
        return;
    }
    useRuntimeStore.getState().setStartupTask('auth', 'running', title);
    toast.add({ type: 'warning', title, description });
}

export function handleAuthSessionExpired(
    payload: AuthSessionExpiredPayload
): Promise<void> {
    if (payload.status === 'started') {
        const attempt = beginAuthAttempt();
        pending = {
            attempt,
            userId: payload.userId,
            previousTask: { ...useRuntimeStore.getState().startup.auth },
            ready: Promise.resolve()
        };
        pending.ready = announceExpiry(payload, attempt);
        return pending.ready;
    }

    const run = pending;
    if (!run || run.userId !== payload.userId) {
        return Promise.resolve();
    }
    pending = null;
    return run.ready.then(() => {
        if (!isCurrentAuthAttempt(run.attempt)) {
            return;
        }
        const runtimeStore = useRuntimeStore.getState();
        switch (payload.status) {
            case 'unchanged':
                runtimeStore.setStartupTask(
                    'auth',
                    run.previousTask.status,
                    run.previousTask.detail
                );
                return;
            case 'failed':
                resetCurrentUserRuntimeAuth();
                setSignedOutSessionState();
                runtimeStore.setStartupTask('auth', 'error', payload.message);
                return;
            case 'ended':
                resetCurrentUserRuntimeAuth();
                setSignedOutSessionState();
                applySavedAuthSnapshot(payload.snapshot);
                return;
        }
    });
}
