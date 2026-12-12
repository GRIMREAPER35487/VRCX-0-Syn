import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { NotificationRow } from '@/repositories/notificationPersistenceRepository';
import i18n from '@/services/i18nService';

type Deferred<T> = {
    promise: Promise<T>;
    resolve(value: T): void;
    reject(reason?: unknown): void;
};

function createDeferred<T>(): Deferred<T> {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, resolve, reject };
}

const notificationRepositoryMock = vi.hoisted(() => ({
    queryNotifications: vi.fn()
}));

const commandMocks = vi.hoisted(() => ({
    markSeenBatch: vi.fn(),
    markAllSeen: vi.fn(),
    sync: vi.fn(),
    subscribe: vi.fn()
}));

const notificationActionMocks = vi.hoisted(() => ({
    sendNotificationButtonResponse: vi.fn()
}));

vi.mock('@/platform/tauri/bindings', () => ({
    commands: {
        appNotificationMarkSeenBatch: commandMocks.markSeenBatch,
        appNotificationMarkAllSeen: commandMocks.markAllSeen,
        appNotificationSync: commandMocks.sync
    }
}));

vi.mock('@/platform/tauri/events', () => ({
    tauriEvents: { subscribe: commandMocks.subscribe }
}));

vi.mock(
    '@/repositories/notificationPersistenceRepository',
    async (importOriginal) => ({
        ...(await importOriginal<
            typeof import('@/repositories/notificationPersistenceRepository')
        >()),
        default: notificationRepositoryMock
    })
);

vi.mock('@/services/notificationActionService', () => ({
    sendNotificationButtonResponse:
        notificationActionMocks.sendNotificationButtonResponse
}));

vi.mock('@/services/shellIntegrationService', () => ({
    setTrayIconNotification: vi.fn(() => Promise.resolve()),
    setTaskbarOverlayNotification: vi.fn(() => Promise.resolve())
}));

import { useRuntimeStore } from '@/state/runtimeStore';
import { useShellStore } from '@/state/shellStore';
import {
    selectCanMarkAllSeen,
    selectMarkAllSeenRowState,
    useVrcNotificationStore
} from '@/state/vrcNotificationStore';

import {
    expireVrcNotifications,
    hideVrcNotificationsFromDrawer,
    loadOlderVrcNotificationsForCurrentUser,
    loadVrcNotificationsForCurrentUser,
    markAllVrcNotificationsSeen,
    markVrcNotificationRead,
    markVrcNotificationsSeen,
    openVrcNotificationCenter,
    patchVrcNotification,
    refreshVrcNotificationsForCurrentUser,
    resetVrcNotificationState,
    setVrcNotificationCenterOpen,
    upsertVrcNotification
} from './vrcNotificationService';

describe('vrcNotificationStore', () => {
    beforeEach(() => {
        notificationRepositoryMock.queryNotifications.mockReset();
        commandMocks.markSeenBatch.mockReset();
        commandMocks.sync.mockReset();
        commandMocks.markAllSeen.mockReset();
        commandMocks.subscribe.mockReset();
        commandMocks.subscribe.mockResolvedValue(() => {});
        notificationActionMocks.sendNotificationButtonResponse.mockReset();
        notificationActionMocks.sendNotificationButtonResponse.mockResolvedValue(
            undefined
        );
        commandMocks.markSeenBatch.mockImplementation(
            async ({
                items
            }: {
                items: Array<{ id: string; version: number }>;
            }) => ({
                total: items.length,
                succeeded: items.length,
                failed: 0,
                items: items.map((item) => ({
                    id: item.id,
                    state: 'succeeded',
                    attempts: 1,
                    message: ''
                })),
                lastError: null
            })
        );
        commandMocks.sync.mockResolvedValue({
            v1Count: 0,
            v2Count: 0,
            hiddenFriendRequestCount: 0,
            truncated: false
        });
        useRuntimeStore.getState().resetRuntimeState();
        useRuntimeStore.getState().setAuthBootstrap({
            currentUserId: 'usr_me',
            currentUserEndpoint: 'https://api.example.test/api/1'
        });
        resetVrcNotificationState();
    });

    async function loadRowsAtCap() {
        notificationRepositoryMock.queryNotifications.mockResolvedValue(
            Array.from({ length: 2000 }, (_, index) => ({
                id: `notif_${index}`,
                type: 'inviteResponse',
                version: 2,
                seen: true,
                created_at: new Date(1700000000000 + index).toISOString()
            }))
        );
        await loadVrcNotificationsForCurrentUser();
        expect(useVrcNotificationStore.getState().rows).toHaveLength(2000);
    }

    it('caps live upserts so a long session cannot grow rows without bound', async () => {
        await loadRowsAtCap();
        for (let index = 2000; index < 2050; index += 1) {
            upsertVrcNotification({
                id: `notif_${index}`,
                type: 'inviteResponse',
                version: 2,
                seen: true,
                created_at: new Date(1700000000000 + index).toISOString()
            });
        }

        const { rows } = useVrcNotificationStore.getState();
        expect(rows).toHaveLength(2000);
        expect(rows[0].id).toBe('notif_2049');
        expect(rows.some((row) => row.id === 'notif_0')).toBe(false);
    });

    it('keeps an upserted notification even when it sorts past the cap', async () => {
        await loadRowsAtCap();

        upsertVrcNotification({
            id: 'notif_backfill',
            type: 'inviteResponse',
            version: 2,
            seen: true
        });

        const { rows } = useVrcNotificationStore.getState();
        expect(rows).toHaveLength(2000);
        expect(rows.some((row) => row.id === 'notif_backfill')).toBe(true);
        expect(rows.some((row) => row.id === 'notif_0')).toBe(false);
    });

    function pagedRows(prefix: string, start: number, count: number) {
        return Array.from({ length: count }, (_, index) => ({
            id: `${prefix}_${start + index}`,
            type: 'inviteResponse',
            version: 2,
            seen: true,
            createdAt: new Date(
                1800000000000 - (start + index) * 1000
            ).toISOString()
        }));
    }

    it('reloads as deep as the reader scrolled and restarts from the top on entry', async () => {
        const firstPage = pagedRows('notif', 0, 500);
        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            firstPage
        );
        await loadVrcNotificationsForCurrentUser();
        expect(useVrcNotificationStore.getState().olderCursor).toEqual({
            createdAt: firstPage[499].createdAt,
            id: 'notif_499'
        });

        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            pagedRows('notif', 500, 100)
        );
        await loadOlderVrcNotificationsForCurrentUser();
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenLastCalledWith({
            userId: 'usr_me',
            cursor: { createdAt: firstPage[499].createdAt, id: 'notif_499' },
            limit: 100
        });
        expect(useVrcNotificationStore.getState().rows).toHaveLength(600);

        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            pagedRows('notif', 0, 600)
        );
        await loadVrcNotificationsForCurrentUser();
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenLastCalledWith({ userId: 'usr_me', limit: 600 });

        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            pagedRows('notif', 0, 500)
        );
        await loadVrcNotificationsForCurrentUser({ fromTop: true });
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenLastCalledWith({ userId: 'usr_me', limit: 500 });
        expect(useVrcNotificationStore.getState().rows).toHaveLength(500);
    });

    it('keeps unchanged row objects when a reload returns the same data', async () => {
        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            pagedRows('notif', 0, 2)
        );
        await loadVrcNotificationsForCurrentUser();
        const [first, second] = useVrcNotificationStore.getState().rows;

        const reloaded = pagedRows('notif', 0, 2);
        reloaded[1] = { ...reloaded[1], seen: false };
        notificationRepositoryMock.queryNotifications.mockResolvedValueOnce(
            reloaded
        );
        await loadVrcNotificationsForCurrentUser();

        const rows = useVrcNotificationStore.getState().rows;
        expect(rows[0]).toBe(first);
        expect(rows[1]).not.toBe(second);
        expect(rows[1].seen).toBe(false);
    });

    it('never truncates a list that was loaded from the database', async () => {
        const loaded = Array.from({ length: 2400 }, (_, index) => ({
            id: `notif_loaded_${index}`,
            type: 'inviteResponse',
            version: 2,
            seen: true,
            created_at: new Date(1700000000000 + index).toISOString()
        }));
        notificationRepositoryMock.queryNotifications.mockResolvedValue(loaded);

        await loadVrcNotificationsForCurrentUser();
        expect(useVrcNotificationStore.getState().rows).toHaveLength(2400);

        upsertVrcNotification({
            id: 'notif_live',
            type: 'inviteResponse',
            version: 2,
            seen: true,
            created_at: new Date(1800000000000).toISOString()
        });

        const { rows } = useVrcNotificationStore.getState();
        expect(rows).toHaveLength(2400);
        expect(rows[0].id).toBe('notif_live');
    });

    it('ignores a previous account load that finishes after the new account', async () => {
        const previousLoad = createDeferred<NotificationRow[]>();
        notificationRepositoryMock.queryNotifications
            .mockReturnValueOnce(previousLoad.promise)
            .mockResolvedValueOnce([
                {
                    id: 'notif_current_account',
                    type: 'inviteResponse',
                    version: 2,
                    seen: false,
                    created_at: '2026-08-16T01:00:00.000Z'
                }
            ]);

        const previousLoadPromise = loadVrcNotificationsForCurrentUser();
        resetVrcNotificationState();
        useRuntimeStore.getState().setAuthBootstrap({
            currentUserId: 'usr_other',
            currentUserEndpoint: 'https://api.example.test/api/1'
        });
        await loadVrcNotificationsForCurrentUser();

        previousLoad.resolve([
            {
                id: 'notif_previous_account',
                type: 'inviteResponse',
                version: 2,
                seen: true,
                created_at: '2026-08-16T02:00:00.000Z'
            }
        ]);
        await previousLoadPromise;

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [expect.objectContaining({ id: 'notif_current_account' })],
            unseenCount: 1,
            loadStatus: 'ready'
        });
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenCalledWith({ userId: 'usr_me', limit: 500 });
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenCalledWith({ userId: 'usr_other', limit: 500 });
    });

    it('preserves a realtime notification received while persisted rows load', async () => {
        const persistedRows = createDeferred<NotificationRow[]>();
        notificationRepositoryMock.queryNotifications.mockReturnValueOnce(
            persistedRows.promise
        );
        const load = loadVrcNotificationsForCurrentUser();
        upsertVrcNotification({
            id: 'notif_live',
            type: 'invite',
            version: 2,
            seen: false,
            created_at: '2026-09-01T00:01:00.000Z',
            message: 'Live update'
        });

        persistedRows.resolve([
            {
                id: 'notif_live',
                type: 'invite',
                version: 2,
                seen: true,
                created_at: '2026-09-01T00:00:30.000Z',
                senderUsername: 'Persisted Sender'
            },
            {
                id: 'notif_persisted',
                type: 'friendRequest',
                version: 1,
                seen: false,
                created_at: '2026-09-01T00:00:00.000Z'
            }
        ]);
        await load;

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [
                expect.objectContaining({
                    id: 'notif_live',
                    seen: false,
                    message: 'Live update',
                    senderUsername: 'Persisted Sender'
                }),
                expect.objectContaining({ id: 'notif_persisted' })
            ],
            unseenCount: 2,
            loadStatus: 'ready'
        });
    });

    it('preserves a realtime notification when the concurrent persisted load fails', async () => {
        const persistedRows = createDeferred<NotificationRow[]>();
        notificationRepositoryMock.queryNotifications.mockReturnValueOnce(
            persistedRows.promise
        );
        const load = loadVrcNotificationsForCurrentUser();
        upsertVrcNotification({
            id: 'notif_live',
            type: 'invite',
            version: 2,
            seen: false,
            created_at: '2026-09-01T00:01:00.000Z'
        });

        persistedRows.reject(new Error('query failed'));
        await expect(load).rejects.toThrow('query failed');

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [expect.objectContaining({ id: 'notif_live' })],
            unseenCount: 1,
            loadStatus: 'error',
            detail: 'query failed'
        });
    });

    it('ignores a refresh error from a previous account', async () => {
        const previousSync = createDeferred<{
            v1Count: number;
            v2Count: number;
            hiddenFriendRequestCount: number;
            truncated: boolean;
        }>();
        commandMocks.sync.mockReturnValueOnce(previousSync.promise);

        const previousRefreshPromise = refreshVrcNotificationsForCurrentUser();
        resetVrcNotificationState();
        useRuntimeStore.getState().setAuthBootstrap({
            currentUserId: 'usr_other',
            currentUserEndpoint: 'https://api.example.test/api/1'
        });
        upsertVrcNotification({
            id: 'notif_current_account',
            type: 'inviteResponse',
            version: 2,
            seen: false,
            created_at: '2026-08-16T02:00:00.000Z'
        });

        previousSync.reject(new Error('Previous account sync failed'));
        await expect(previousRefreshPromise).resolves.toEqual([]);

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [expect.objectContaining({ id: 'notif_current_account' })],
            unseenCount: 1,
            loadStatus: 'idle',
            detail: ''
        });
        expect(
            notificationRepositoryMock.queryNotifications
        ).not.toHaveBeenCalled();
    });

    it('marks a v1 friend request seen', async () => {
        const friendRequest = {
            id: 'notif_friend_request',
            type: 'friendRequest',
            version: 1,
            seen: false,
            created_at: '2020-01-01T00:00:00.000Z'
        };
        upsertVrcNotification(friendRequest);

        await expect(markVrcNotificationRead(friendRequest)).resolves.toEqual({
            remoteFailed: false,
            message: ''
        });

        expect(commandMocks.markSeenBatch).toHaveBeenCalledWith({
            items: [
                {
                    id: 'notif_friend_request',
                    version: 1
                }
            ]
        });
        expect(useVrcNotificationStore.getState().unseenCount).toBe(0);
        expect(useVrcNotificationStore.getState().rows[0]).toMatchObject({
            id: 'notif_friend_request',
            seen: true
        });
        expect(
            notificationRepositoryMock.queryNotifications
        ).not.toHaveBeenCalled();
    });

    it('keeps a single read local and flags the row when VRChat rejects it', async () => {
        const boop = {
            id: 'notif_boop',
            type: 'boop',
            version: 2,
            seen: false,
            created_at: new Date().toISOString()
        };
        commandMocks.markSeenBatch.mockResolvedValue({
            total: 1,
            succeeded: 0,
            failed: 1,
            items: [
                {
                    id: boop.id,
                    state: 'remoteFailed',
                    attempts: 1,
                    message: 'HTTP 500'
                }
            ],
            lastError: 'HTTP 500'
        });
        upsertVrcNotification(boop);

        await expect(markVrcNotificationRead(boop)).resolves.toEqual({
            remoteFailed: true,
            message: 'HTTP 500'
        });

        const state = useVrcNotificationStore.getState();
        expect(state.rows[0]).toMatchObject({ id: boop.id, seen: true });
        expect(state.unseenCount).toBe(0);
        expect(selectMarkAllSeenRowState(state, boop.id)).toBe('failed');
        expect(
            notificationRepositoryMock.queryNotifications
        ).not.toHaveBeenCalled();
    });

    it('marks a pending invite read on VRChat and clears it from pending invites', async () => {
        const invite = {
            id: 'notif_invite',
            type: 'invite',
            version: 1,
            seen: false,
            created_at: new Date().toISOString()
        };
        upsertVrcNotification(invite);
        expect(useVrcNotificationStore.getState().unreadInviteCount).toBe(1);

        await markVrcNotificationRead(invite);

        expect(commandMocks.markSeenBatch).toHaveBeenCalledWith({
            items: [{ id: 'notif_invite', version: 1 }]
        });
        const state = useVrcNotificationStore.getState();
        expect(state.unreadInviteCount).toBe(0);
        expect(state.rows[0]).toMatchObject({ id: 'notif_invite', seen: true });
        expect(state.rows[0].expired).toBeUndefined();
        expect(state.categories.friend.recent).toEqual([]);
    });

    it('excludes expired friend requests from the notification center', () => {
        upsertVrcNotification({
            id: 'notif_expired_friend_request',
            type: 'friendRequest',
            version: 1,
            seen: false,
            expired: true,
            created_at: '2020-01-01T00:00:00.000Z'
        });

        const state = useVrcNotificationStore.getState();
        expect(state.unseenCount).toBe(0);
        expect(state.categories.friend).toEqual({
            unseen: [],
            recent: []
        });
    });

    it('syncs remote notifications before loading persisted rows', async () => {
        notificationRepositoryMock.queryNotifications.mockResolvedValue([
            {
                id: 'notif_offline',
                type: 'invite',
                version: 1,
                seen: false,
                created_at: new Date().toISOString()
            }
        ]);

        await refreshVrcNotificationsForCurrentUser();

        expect(commandMocks.sync).toHaveBeenCalledTimes(1);
        expect(commandMocks.sync.mock.invocationCallOrder[0]).toBeLessThan(
            notificationRepositoryMock.queryNotifications.mock
                .invocationCallOrder[0]
        );
        expect(useVrcNotificationStore.getState().rows[0]?.id).toBe(
            'notif_offline'
        );
    });

    it('keeps local rows available when remote sync fails', async () => {
        commandMocks.sync.mockRejectedValue(new Error('Network unavailable'));
        notificationRepositoryMock.queryNotifications.mockResolvedValue([
            {
                id: 'notif_local',
                type: 'invite',
                version: 1,
                seen: false,
                created_at: new Date().toISOString()
            }
        ]);

        await expect(refreshVrcNotificationsForCurrentUser()).rejects.toThrow(
            'Network unavailable'
        );

        expect(useVrcNotificationStore.getState().rows[0]?.id).toBe(
            'notif_local'
        );
        expect(useVrcNotificationStore.getState()).toMatchObject({
            loadStatus: 'error',
            detail: 'Network unavailable'
        });
    });

    it('clears local group changes from the drawer on mark-all-seen but keeps them in the list', async () => {
        const groupChange = {
            id: 'groupChange:grp_1:2026-10-30T00:00:00Z',
            type: 'groupChange',
            version: 1,
            seen: true,
            responses: [],
            created_at: new Date().toISOString()
        };
        upsertVrcNotification(groupChange);
        expect(
            useVrcNotificationStore.getState().categories.group.recent
        ).toHaveLength(1);
        expect(selectCanMarkAllSeen(useVrcNotificationStore.getState())).toBe(
            true
        );

        await expect(markAllVrcNotificationsSeen()).resolves.toEqual({
            failedCount: 0
        });

        expect(commandMocks.markSeenBatch).not.toHaveBeenCalled();
        let state = useVrcNotificationStore.getState();
        expect(state.categories.group.recent).toEqual([]);
        expect(state.rows.map((row) => row.id)).toEqual([groupChange.id]);
        expect(selectCanMarkAllSeen(state)).toBe(false);

        notificationRepositoryMock.queryNotifications.mockResolvedValue([
            groupChange
        ]);
        await loadVrcNotificationsForCurrentUser();

        state = useVrcNotificationStore.getState();
        expect(state.rows.map((row) => row.id)).toEqual([groupChange.id]);
        expect(state.categories.group.recent).toEqual([]);
    });

    it('clears a single local group change from the drawer', () => {
        const createdAt = new Date().toISOString();
        upsertVrcNotification({
            id: 'groupChange:grp_1:a',
            type: 'groupChange',
            seen: true,
            created_at: createdAt
        });
        upsertVrcNotification({
            id: 'groupChange:grp_2:b',
            type: 'groupChange',
            seen: true,
            created_at: createdAt
        });

        hideVrcNotificationsFromDrawer('groupChange:grp_1:a');

        expect(
            useVrcNotificationStore
                .getState()
                .categories.group.recent.map((row) => row.id)
        ).toEqual(['groupChange:grp_2:b']);
    });

    it('keeps mark-all enabled for a read dismissible boop hidden from the drawer', () => {
        upsertVrcNotification({
            id: 'notif_read_dismissible_boop',
            type: 'boop',
            version: 2,
            seen: true,
            responses: [{ type: 'delete', data: '' }],
            created_at: new Date().toISOString()
        });

        const state = useVrcNotificationStore.getState();
        expect(state.categories.friend.recent).toEqual([]);
        expect(selectCanMarkAllSeen(state)).toBe(true);
    });

    it('drops a same-account load that finishes after a direct reset', async () => {
        const staleLoad = createDeferred<NotificationRow[]>();
        notificationRepositoryMock.queryNotifications.mockReturnValueOnce(
            staleLoad.promise
        );

        const load = loadVrcNotificationsForCurrentUser();
        resetVrcNotificationState();
        staleLoad.resolve([
            {
                id: 'notif_stale',
                type: 'inviteResponse',
                version: 2,
                seen: false,
                created_at: '2026-08-16T02:00:00.000Z'
            }
        ]);
        await expect(load).resolves.toEqual([
            expect.objectContaining({ id: 'notif_stale' })
        ]);

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [],
            unseenCount: 0,
            loadStatus: 'idle'
        });
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(0);
    });

    it('drops a same-account load failure that lands after a direct reset', async () => {
        const staleLoad = createDeferred<NotificationRow[]>();
        notificationRepositoryMock.queryNotifications.mockReturnValueOnce(
            staleLoad.promise
        );

        const load = loadVrcNotificationsForCurrentUser();
        resetVrcNotificationState();
        staleLoad.reject(new Error('stale failure'));

        await expect(load).resolves.toEqual([]);
        expect(useVrcNotificationStore.getState()).toMatchObject({
            loadStatus: 'idle',
            detail: ''
        });
    });

    it('clears rows and reports the missing session when no user is signed in', async () => {
        upsertVrcNotification({
            id: 'notif_unseen',
            type: 'invite',
            version: 2,
            seen: false
        });
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(1);
        useRuntimeStore.getState().setAuthBootstrap({ currentUserId: '' });

        await expect(loadVrcNotificationsForCurrentUser()).resolves.toEqual([]);

        expect(useVrcNotificationStore.getState()).toMatchObject({
            rows: [],
            unseenCount: 0,
            loadStatus: 'idle',
            detail: i18n.t('view.notifications.toast.no_current_user_session')
        });
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(0);
        expect(
            notificationRepositoryMock.queryNotifications
        ).not.toHaveBeenCalled();
    });

    it('falls back to a plain load when refreshing without a session', async () => {
        useRuntimeStore.getState().setAuthBootstrap({ currentUserId: '' });

        await expect(refreshVrcNotificationsForCurrentUser()).resolves.toEqual(
            []
        );

        expect(commandMocks.sync).not.toHaveBeenCalled();
    });

    it('refreshes from VRChat when the center opens but not when it closes', async () => {
        notificationRepositoryMock.queryNotifications.mockResolvedValue([]);

        setVrcNotificationCenterOpen(false);
        expect(useVrcNotificationStore.getState().isCenterOpen).toBe(false);
        expect(commandMocks.sync).not.toHaveBeenCalled();

        openVrcNotificationCenter();
        expect(useVrcNotificationStore.getState()).toMatchObject({
            isCenterOpen: true,
            loadStatus: 'running'
        });
        await vi.waitFor(() =>
            expect(useVrcNotificationStore.getState().loadStatus).toBe('ready')
        );
        expect(commandMocks.sync).toHaveBeenCalledOnce();
        expect(
            notificationRepositoryMock.queryNotifications
        ).toHaveBeenCalledWith({ userId: 'usr_me', limit: 500 });
    });

    it('swallows a refresh failure triggered by opening the center', async () => {
        commandMocks.sync.mockRejectedValue(new Error('sync failed'));
        notificationRepositoryMock.queryNotifications.mockResolvedValue([]);

        setVrcNotificationCenterOpen(true);

        await vi.waitFor(() =>
            expect(useVrcNotificationStore.getState()).toMatchObject({
                loadStatus: 'error',
                detail: 'sync failed'
            })
        );
    });

    it('mirrors the unseen count into the shell as rows change', () => {
        upsertVrcNotification({
            id: 'notif_a',
            type: 'invite',
            version: 2,
            seen: false
        });
        upsertVrcNotification({
            id: 'notif_b',
            type: 'invite',
            version: 2,
            seen: false
        });
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(2);

        markVrcNotificationsSeen(' notif_a ');
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(1);

        expireVrcNotifications(['notif_b']);
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(0);
        expect(
            useVrcNotificationStore
                .getState()
                .rows.find((row) => row.id === 'notif_b')
        ).toMatchObject({ expired: true, seen: true });

        upsertVrcNotification({
            id: 'notif_c',
            type: 'invite',
            version: 2,
            seen: false
        });
        resetVrcNotificationState();
        expect(useShellStore.getState().vrcUnseenNotificationCount).toBe(0);
    });

    it('ignores upserts without an id and blank id lists', () => {
        upsertVrcNotification({ id: '', type: 'invite', seen: false });
        markVrcNotificationsSeen(['', '  ']);
        expireVrcNotifications([]);
        patchVrcNotification('  ', { worldName: 'World' });

        expect(useVrcNotificationStore.getState().rows).toEqual([]);
    });

    it('patches non-empty display fields and mirrors world fields into details', () => {
        upsertVrcNotification({
            id: 'notif_patch',
            type: 'invite',
            version: 2,
            seen: true,
            senderDisplayName: 'Old Name',
            details: { worldId: 'wrld_1' }
        });

        patchVrcNotification(' notif_patch ', {
            senderDisplayName: 'New Name',
            senderUsername: '  ',
            worldName: 'World One',
            displayLocation: 'World One #123'
        });

        expect(useVrcNotificationStore.getState().rows[0]).toMatchObject({
            senderDisplayName: 'New Name',
            worldName: 'World One',
            displayLocation: 'World One #123',
            details: {
                worldId: 'wrld_1',
                worldName: 'World One',
                displayLocation: 'World One #123'
            }
        });
        expect(
            useVrcNotificationStore.getState().rows[0].senderUsername
        ).toBeUndefined();
    });

    it('keeps the same rows when a patch carries only blank fields', () => {
        upsertVrcNotification({
            id: 'notif_patch',
            type: 'invite',
            version: 2,
            seen: true
        });
        const rows = useVrcNotificationStore.getState().rows;

        patchVrcNotification('notif_patch', { worldName: '   ' });

        expect(useVrcNotificationStore.getState().rows).toBe(rows);
    });

    it('clears a failed flag once the row is later seen or expired', async () => {
        const first = {
            id: 'notif_first',
            type: 'invite',
            version: 2,
            seen: false
        };
        const second = { ...first, id: 'notif_second' };
        upsertVrcNotification(first);
        upsertVrcNotification(second);
        useVrcNotificationStore.setState({
            markAllSeenFailedIds: [first.id, second.id]
        });

        markVrcNotificationsSeen(first.id);
        expireVrcNotifications(second.id);

        expect(useVrcNotificationStore.getState().markAllSeenFailedIds).toEqual(
            []
        );
    });

    it('treats a read of a missing, already read or unscoped notification as a no-op', async () => {
        const seenRow = {
            id: 'notif_seen',
            type: 'inviteResponse',
            version: 2,
            seen: true
        };

        await expect(markVrcNotificationRead(null)).resolves.toEqual({
            remoteFailed: false,
            message: ''
        });
        await expect(markVrcNotificationRead(seenRow)).resolves.toEqual({
            remoteFailed: false,
            message: ''
        });
        useRuntimeStore.getState().setAuthBootstrap({ currentUserId: '' });
        await expect(
            markVrcNotificationRead({
                ...seenRow,
                seen: false
            })
        ).resolves.toEqual({ remoteFailed: false, message: '' });

        expect(commandMocks.markSeenBatch).not.toHaveBeenCalled();
    });

    it('keeps a pending optimistic read applied to rows loaded mid-batch', async () => {
        const unseen = {
            id: 'notif_pending',
            type: 'inviteResponse',
            version: 2,
            seen: false,
            created_at: new Date().toISOString()
        };
        upsertVrcNotification(unseen);
        const batch = createDeferred<unknown>();
        commandMocks.markSeenBatch.mockReturnValueOnce(batch.promise);
        notificationRepositoryMock.queryNotifications.mockResolvedValue([
            unseen
        ]);

        const reading = markVrcNotificationRead(unseen);
        await loadVrcNotificationsForCurrentUser();

        expect(useVrcNotificationStore.getState().rows[0]).toMatchObject({
            id: unseen.id,
            seen: true
        });
        batch.resolve({
            total: 1,
            succeeded: 1,
            failed: 0,
            items: [
                {
                    id: unseen.id,
                    state: 'succeeded',
                    attempts: 1,
                    message: ''
                }
            ],
            lastError: null
        });
        await expect(reading).resolves.toEqual({
            remoteFailed: false,
            message: ''
        });
    });

    it('runs mark-all-seen in the backend, shows its progress and reloads', async () => {
        upsertVrcNotification({
            id: 'notif_unseen',
            type: 'group.announcement',
            version: 2,
            seen: false,
            created_at: new Date().toISOString()
        });
        let pushProgress: ((progress: unknown) => void) | undefined;
        const stop = vi.fn();
        commandMocks.subscribe.mockImplementation(
            async (name: string, handler: (progress: unknown) => void) => {
                expect(name).toBe('notificationMarkAllSeenProgress');
                pushProgress = handler;
                return stop;
            }
        );
        const finish = createDeferred<{ failedIds: string[] }>();
        commandMocks.markAllSeen.mockReturnValue(finish.promise);
        notificationRepositoryMock.queryNotifications.mockResolvedValue([
            {
                id: 'notif_unseen',
                type: 'group.announcement',
                version: 2,
                seen: true,
                created_at: new Date().toISOString()
            }
        ]);

        const run = markAllVrcNotificationsSeen();
        await vi.waitFor(() => expect(pushProgress).toBeDefined());
        pushProgress?.({
            total: 2,
            done: 1,
            activeId: 'notif_b',
            queuedIds: []
        });
        expect(useVrcNotificationStore.getState().markAllSeenProgress).toEqual({
            total: 2,
            done: 1,
            activeId: 'notif_b',
            queuedIds: []
        });
        finish.resolve({ failedIds: ['notif_b'] });

        await expect(run).resolves.toEqual({ failedCount: 1 });
        expect(commandMocks.markAllSeen).toHaveBeenCalledWith(500);
        expect(stop).toHaveBeenCalled();
        expect(
            useVrcNotificationStore.getState().markAllSeenProgress
        ).toBeNull();
        expect(useVrcNotificationStore.getState().unseenCount).toBe(0);
    });

    it('does not call the backend when nothing needs marking', async () => {
        upsertVrcNotification({
            id: 'notif_seen',
            type: 'message',
            version: 2,
            seen: true,
            created_at: '2020-01-01T00:00:00Z'
        });

        await expect(markAllVrcNotificationsSeen()).resolves.toEqual({
            failedCount: 0
        });
        expect(commandMocks.markAllSeen).not.toHaveBeenCalled();
    });

    it('ends progress when the backend run fails', async () => {
        upsertVrcNotification({
            id: 'notif_unseen',
            type: 'group.announcement',
            version: 2,
            seen: false,
            created_at: new Date().toISOString()
        });
        commandMocks.markAllSeen.mockRejectedValue(new Error('offline'));

        await expect(markAllVrcNotificationsSeen()).rejects.toThrow('offline');
        expect(
            useVrcNotificationStore.getState().markAllSeenProgress
        ).toBeNull();
    });
});
