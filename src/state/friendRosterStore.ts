import { replaceEqualDeep } from '@tanstack/react-query';
import { create } from 'zustand';

import { presenceSection } from '@/domain/friends/presence';
import {
    type FriendPatchEntry,
    type FriendPresenceById,
    type FriendRecord,
    type FriendRecordInput,
    type FriendRosterBucket,
    type FriendRosterById,
    type FriendRosterInputById,
    type FriendRosterOrdering,
    type FriendRosterSections,
    type FriendRosterSnapshotInput,
    type FriendRosterState,
    type FriendRosterStore
} from '@/domain/friends/types';
import { isRecord } from '@/shared/utils/record';
import { computeTrustLevel } from '@/shared/utils/userTransforms';

function normalizeUserId(value: unknown): string {
    return typeof value === 'string'
        ? value.trim()
        : String(value ?? '').trim();
}

/**
 * Entry for an id the store does not hold yet. Roster entries come finished
 * from the backend (`finish_roster_record`); this only covers patches that
 * arrive before them.
 */
function placeholderEntry(userId: string): FriendRecord {
    const trust = computeTrustLevel([], '');
    return {
        id: userId,
        displayName: userId,
        tags: [],
        $presence: { kind: 'offline' },
        $friendNumber: 0,
        $trustLevel: trust.trustLevel,
        $trustClass: trust.trustClass,
        $trustSortNum: trust.trustSortNum,
        $isModerator: trust.isModerator,
        $isTroll: trust.isTroll,
        $isProbableTroll: trust.isProbableTroll,
        $platform: ''
    };
}

/**
 * The backend sorts the roster (friend number, then name, then id) and sends
 * the sections; this only drops ids the store does not hold. Without a backend
 * order (tests, local-only patches) friends keep their insertion order.
 */
function rosterOrdering(
    friendsById: FriendRosterById,
    sections?: FriendRosterSections | null
): FriendRosterOrdering {
    const buckets: Record<FriendRosterBucket, string[]> = {
        online: [],
        active: [],
        offline: []
    };
    const placed = new Set<string>();
    const place = (id: string) => {
        const friend = friendsById[id];
        if (friend && !placed.has(id)) {
            placed.add(id);
            buckets[presenceSection(friend.$presence)].push(id);
        }
    };
    if (sections) {
        // Backend order; a friend whose presence moved since then goes to the
        // end of its new section until the next backend order arrives.
        sections.onlineIds.forEach(place);
        sections.activeIds.forEach(place);
        sections.offlineIds.forEach(place);
    }
    Object.keys(friendsById).forEach(place);
    const { online, active, offline } = buckets;
    return {
        onlineIds: online,
        activeIds: active,
        offlineIds: offline,
        orderedFriendIds: [...online, ...active, ...offline]
    };
}

function withoutId(ids: string[], userId: string): string[] {
    return ids.includes(userId) ? ids.filter((id) => id !== userId) : ids;
}

function snapshotFriends(
    friendsById: FriendRosterInputById | null | undefined,
    presenceById: FriendPresenceById | null | undefined,
    presenceRevById: Record<string, number>
): FriendRosterById {
    const entries: FriendRosterById = {};
    if (!isRecord(friendsById)) {
        return entries;
    }
    for (const [rawUserId, friend] of Object.entries(friendsById)) {
        const userId =
            normalizeUserId(friend?.id) || normalizeUserId(rawUserId);
        if (!userId || !isRecord(friend)) {
            continue;
        }
        const presence = presenceById?.[rawUserId];
        if (presence) {
            presenceRevById[userId] = presence.rev;
        }
        entries[userId] = {
            ...placeholderEntry(userId),
            ...friend,
            id: userId,
            $presence: presence?.view ?? { kind: 'offline' }
        };
    }
    return entries;
}

const initialState: FriendRosterState = {
    currentUserId: null,
    loadStatus: 'idle',
    detail: '',
    lastLoadedAt: null,
    friendsById: {},
    presenceRevById: {},
    presenceGeneration: null,
    orderedFriendIds: [],
    onlineIds: [],
    activeIds: [],
    offlineIds: []
};

function isStalePresence(
    presenceRevById: Record<string, number>,
    presenceGeneration: number | null,
    userId: string,
    entry: FriendPatchEntry
): boolean {
    if (!entry.presence || entry.generation === undefined) {
        return false;
    }
    if (presenceGeneration === null) {
        return false;
    }
    if (entry.generation !== presenceGeneration) {
        return entry.generation < presenceGeneration;
    }
    const existingRev = presenceRevById[userId];
    return existingRev !== undefined && existingRev > entry.presence.rev;
}

export const useFriendRosterStore = create<FriendRosterStore>((set) => ({
    ...initialState,
    setRosterLoading(currentUserId: string, detail = '') {
        set((state) => {
            const normalizedCurrentUserId =
                normalizeUserId(currentUserId) || null;
            const isSameUser =
                normalizeUserId(state.currentUserId) ===
                normalizedCurrentUserId;
            const hasRoster =
                Object.keys(state.friendsById || {}).length > 0 ||
                state.orderedFriendIds.length > 0;

            if (isSameUser && hasRoster) {
                return {
                    ...state,
                    currentUserId: normalizedCurrentUserId,
                    loadStatus: 'running',
                    detail
                };
            }

            return {
                currentUserId: normalizedCurrentUserId,
                loadStatus: 'running',
                detail,
                lastLoadedAt: null,
                friendsById: {},
                presenceRevById: {},
                presenceGeneration: null,
                orderedFriendIds: [],
                onlineIds: [],
                activeIds: [],
                offlineIds: []
            };
        });
    },
    setRosterReady(detail = '') {
        set((state) => ({
            ...state,
            loadStatus: 'ready',
            detail,
            lastLoadedAt: new Date().toISOString()
        }));
    },
    setRosterSnapshot({
        currentUserId,
        friendsById,
        presenceById,
        generation,
        ordering,
        detail = ''
    }: FriendRosterSnapshotInput) {
        set((state) => {
            if (
                generation != null &&
                state.presenceGeneration != null &&
                generation < state.presenceGeneration
            ) {
                return state;
            }
            const nextPresenceRevById: Record<string, number> = {};
            const nextFriendsById = snapshotFriends(
                friendsById,
                presenceById,
                nextPresenceRevById
            );
            if (
                generation !== undefined &&
                generation !== null &&
                generation === state.presenceGeneration
            ) {
                for (const [userId, existingRev] of Object.entries(
                    state.presenceRevById
                )) {
                    const incomingRev = nextPresenceRevById[userId];
                    const existingFriend = state.friendsById[userId];
                    if (
                        incomingRev !== undefined &&
                        existingFriend &&
                        existingRev > incomingRev
                    ) {
                        nextFriendsById[userId] = existingFriend;
                        nextPresenceRevById[userId] = existingRev;
                    }
                }
            }
            return {
                currentUserId: normalizeUserId(currentUserId) || null,
                loadStatus: 'ready',
                detail,
                lastLoadedAt: new Date().toISOString(),
                friendsById: nextFriendsById,
                presenceRevById: nextPresenceRevById,
                presenceGeneration: generation ?? state.presenceGeneration,
                ...rosterOrdering(nextFriendsById, ordering)
            };
        });
    },
    setRosterError(detail: string) {
        set((state) => ({
            ...state,
            loadStatus: 'error',
            detail,
            lastLoadedAt: new Date().toISOString()
        }));
    },
    applyFriendPatch({
        detail = '',
        ...entry
    }: FriendPatchEntry & { detail?: string }) {
        useFriendRosterStore.getState().applyFriendPatches([entry], detail);
    },
    applyFriendPatches(
        patches: FriendPatchEntry[] = [],
        detail = '',
        ordering?: FriendRosterSections | null
    ) {
        set((state) => {
            if (
                (!Array.isArray(patches) || patches.length === 0) &&
                !ordering
            ) {
                return state;
            }

            let changed = Boolean(ordering);
            let sectionsDirty = false;
            let friendsById = state.friendsById;
            let presenceRevById = state.presenceRevById;
            let presenceGeneration = state.presenceGeneration;

            for (const entry of patches) {
                const basePatch: FriendRecordInput = isRecord(entry?.patch)
                    ? entry.patch
                    : {};
                const patch: FriendRecordInput = entry.presence
                    ? { ...basePatch, $presence: entry.presence.view }
                    : basePatch;
                const normalizedUserId = normalizeUserId(
                    entry?.userId || patch?.id
                );
                if (
                    !normalizedUserId ||
                    isStalePresence(
                        presenceRevById,
                        presenceGeneration,
                        normalizedUserId,
                        entry
                    )
                ) {
                    continue;
                }
                if (entry.presence) {
                    if (
                        presenceRevById[normalizedUserId] !== entry.presence.rev
                    ) {
                        if (presenceRevById === state.presenceRevById) {
                            presenceRevById = { ...presenceRevById };
                        }
                        presenceRevById[normalizedUserId] = entry.presence.rev;
                        changed = true;
                    }
                    if (entry.generation !== undefined) {
                        presenceGeneration = entry.generation;
                    }
                }

                const existingEntry = friendsById[normalizedUserId] ?? null;
                const normalizedEntry: FriendRecord = replaceEqualDeep(
                    existingEntry,
                    {
                        ...(existingEntry ??
                            placeholderEntry(normalizedUserId)),
                        ...patch,
                        id: normalizedUserId
                    }
                );
                if (existingEntry === normalizedEntry) {
                    continue;
                }
                if (friendsById === state.friendsById) {
                    friendsById = { ...friendsById };
                }
                if (
                    !existingEntry ||
                    presenceSection(existingEntry.$presence) !==
                        presenceSection(normalizedEntry.$presence)
                ) {
                    sectionsDirty = true;
                }
                friendsById[normalizedUserId] = normalizedEntry;
                changed = true;
            }

            if (!changed) {
                return state;
            }

            const nextOrdering =
                ordering || sectionsDirty
                    ? rosterOrdering(
                          friendsById,
                          ordering ?? {
                              onlineIds: state.onlineIds,
                              activeIds: state.activeIds,
                              offlineIds: state.offlineIds
                          }
                      )
                    : {};
            const nextState = {
                ...state,
                ...nextOrdering,
                friendsById,
                presenceRevById,
                presenceGeneration,
                loadStatus:
                    state.loadStatus === 'idle' ? 'ready' : state.loadStatus,
                detail: detail || state.detail,
                lastLoadedAt: new Date().toISOString()
            };
            return nextState;
        });
    },
    removeFriend(userId: string, detail = '') {
        set((state) => {
            const normalizedUserId = normalizeUserId(userId);
            if (!normalizedUserId || !state.friendsById[normalizedUserId]) {
                return state;
            }

            const friendsById: FriendRosterById = { ...state.friendsById };
            delete friendsById[normalizedUserId];
            const presenceRevById = { ...state.presenceRevById };
            delete presenceRevById[normalizedUserId];

            const nextState = {
                ...state,
                onlineIds: withoutId(state.onlineIds, normalizedUserId),
                activeIds: withoutId(state.activeIds, normalizedUserId),
                offlineIds: withoutId(state.offlineIds, normalizedUserId),
                orderedFriendIds: withoutId(
                    state.orderedFriendIds,
                    normalizedUserId
                ),
                friendsById,
                presenceRevById,
                detail: detail || state.detail,
                lastLoadedAt: new Date().toISOString()
            };
            return nextState;
        });
    },
    resetRoster() {
        set(initialState);
    }
}));
