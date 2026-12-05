import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { SavedAuthSnapshot } from '@/platform/tauri/bindings';
import type { AppToastOptions } from '@/services/toastService';

const mocks = vi.hoisted(() => ({
    toastWarning: vi.fn(),
    resetCurrentUserRuntimeAuth: vi.fn(),
    setSignedOutSessionState: vi.fn(),
    applySavedAuthSnapshot: vi.fn(),
    t: vi.fn()
}));

vi.mock('@/services/toastService', () => ({
    toast: {
        add: (options: AppToastOptions) => {
            if (options.type !== 'warning') {
                throw new Error('Unhandled toast type: ' + options.type);
            }
            return mocks.toastWarning(options);
        }
    }
}));

vi.mock('./authExecutionService', () => ({
    resetCurrentUserRuntimeAuth: mocks.resetCurrentUserRuntimeAuth,
    setSignedOutSessionState: mocks.setSignedOutSessionState
}));

vi.mock('./authSnapshotService', () => ({
    applySavedAuthSnapshot: mocks.applySavedAuthSnapshot
}));

vi.mock('./i18nService', () => ({
    default: { t: mocks.t }
}));

import { useRuntimeStore } from '@/state/runtimeStore';

import { beginAuthAttempt } from './authAttempt';
import { handleAuthSessionExpired } from './authSessionRecoveryService';

const snapshot = {
    lastUserLoggedIn: 'usr_1',
    savedCredentialsList: []
} as unknown as SavedAuthSnapshot;

function started(requiresLogin = false) {
    return handleAuthSessionExpired({
        status: 'started',
        userId: 'usr_1',
        requiresLogin
    });
}

describe('authSessionRecoveryService', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        mocks.t.mockImplementation(async (key: string) => key);
        useRuntimeStore.getState().setStartupTask('auth', 'ready', 'ok');
    });

    it('warns that the session expired and marks auth as running', async () => {
        await started();
        expect(mocks.toastWarning).toHaveBeenCalledWith(
            expect.objectContaining({
                title: 'message.auth.session_expired',
                description: 'message.auth.session_restore_available'
            })
        );
        expect(useRuntimeStore.getState().startup.auth).toMatchObject({
            status: 'running',
            detail: 'message.auth.session_expired'
        });
    });

    it('tells a passwordless account it will not sign in again by itself', async () => {
        await started(true);
        expect(mocks.toastWarning).toHaveBeenCalledWith(
            expect.objectContaining({
                description: 'message.auth.session_requires_login'
            })
        );
    });

    it('signs out and applies the saved snapshot once the backend ends it', async () => {
        await started();
        await handleAuthSessionExpired({
            status: 'ended',
            userId: 'usr_1',
            snapshot
        });
        expect(mocks.resetCurrentUserRuntimeAuth).toHaveBeenCalledTimes(1);
        expect(mocks.setSignedOutSessionState).toHaveBeenCalledTimes(1);
        expect(mocks.applySavedAuthSnapshot).toHaveBeenCalledWith(snapshot);
    });

    it('restores the auth task when the session had already moved on', async () => {
        await started();
        await handleAuthSessionExpired({
            status: 'unchanged',
            userId: 'usr_1'
        });
        expect(useRuntimeStore.getState().startup.auth).toMatchObject({
            status: 'ready',
            detail: 'ok'
        });
        expect(mocks.setSignedOutSessionState).not.toHaveBeenCalled();
    });

    it('signs out locally and shows the error when ending fails', async () => {
        await started();
        await handleAuthSessionExpired({
            status: 'failed',
            userId: 'usr_1',
            message: 'boom'
        });
        expect(mocks.setSignedOutSessionState).toHaveBeenCalledTimes(1);
        expect(useRuntimeStore.getState().startup.auth).toMatchObject({
            status: 'error',
            detail: 'boom'
        });
    });

    it('leaves a newer sign-in alone', async () => {
        await started();
        beginAuthAttempt();
        await handleAuthSessionExpired({
            status: 'ended',
            userId: 'usr_1',
            snapshot
        });
        expect(mocks.setSignedOutSessionState).not.toHaveBeenCalled();
        expect(mocks.applySavedAuthSnapshot).not.toHaveBeenCalled();
    });

    it('ignores results without a matching start', async () => {
        await handleAuthSessionExpired({
            status: 'ended',
            userId: 'usr_2',
            snapshot
        });
        expect(mocks.applySavedAuthSnapshot).not.toHaveBeenCalled();
    });
});
