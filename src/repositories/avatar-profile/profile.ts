import type { AvatarProfileRecord } from '@/domain/entities/avatar';
import {
    entityQueryPolicies,
    fetchCachedData,
    queryKeys
} from '@/lib/entityQueryCache';
import {
    commands,
    type VrchatAvatarListByUserInput
} from '@/platform/tauri/bindings';
import { VRCHAT_API_DEFAULT_PAGE_SIZE } from '@/shared/constants/pagination';
import { DEFAULT_VRCHAT_API_ENDPOINT } from '@/shared/vrchatEndpoint';

import {
    collectPages,
    isRecord,
    normalizeEntityId,
    normalizeString,
    unwrapVrchatAvatarResponse
} from './shared';
import type {
    AvatarListOptions,
    AvatarProfileInput,
    AvatarRecord,
    AvatarStyleRecord,
    AvatarStylesInput
} from './types';

function asShapedProfile(avatar: unknown): AvatarProfileRecord {
    return (isRecord(avatar) ? avatar : {}) as AvatarProfileRecord;
}

/** One backend call returns the avatar shaped, with local tags, memo and
 * time spent merged for dialogs and the cached copy as fallback. */
export async function getAvatarProfile({
    avatarId,
    force = false,
    dialog = false,
    allowLocalFallback = true
}: AvatarProfileInput): Promise<AvatarProfileRecord> {
    const normalizedAvatarId = normalizeEntityId(avatarId);
    if (!normalizedAvatarId) {
        throw new Error(
            'AvatarProfileRepository.getAvatarProfile requires an avatar id.'
        );
    }

    const avatar = await commands.appAvatarGet({
        avatarId: normalizedAvatarId,
        full: dialog || force,
        fresh: force,
        withLocalData: dialog,
        allowCachedFallback: allowLocalFallback
    });
    if (!isRecord(avatar)) {
        throw new Error(`Avatar request failed: ${normalizedAvatarId}`);
    }
    return asShapedProfile(avatar);
}

export async function getCachedAvatarProfiles(
    avatarIds: string[]
): Promise<Record<string, AvatarProfileRecord>> {
    const avatars = await commands.appAvatarResolveSummaries(avatarIds);
    const profiles: Record<string, AvatarProfileRecord> = {};
    for (const [avatarId, avatar] of Object.entries(avatars)) {
        if (isRecord(avatar)) {
            profiles[avatarId] = asShapedProfile(avatar);
        }
    }
    return profiles;
}

export async function findAvatarByImageUrl(
    imageUrl: string
): Promise<AvatarProfileRecord | null> {
    const normalizedImageUrl = normalizeString(imageUrl);
    if (!normalizedImageUrl) {
        return null;
    }
    const avatar = await commands.appAvatarFindByImageUrl(normalizedImageUrl);
    if (!isRecord(avatar)) {
        return null;
    }
    return asShapedProfile(avatar);
}

export async function getAvatarsByUser({
    userId,
    user = '',
    n = VRCHAT_API_DEFAULT_PAGE_SIZE,
    offset = 0,
    sort = 'updated',
    order = 'descending',
    releaseStatus = 'all'
}: AvatarListOptions = {}): Promise<AvatarProfileRecord[]> {
    const normalizedUserId = normalizeEntityId(userId);
    if (!normalizedUserId) {
        throw new Error(
            'AvatarProfileRepository.getAvatarsByUser requires a user id.'
        );
    }

    const input = {
        userId: normalizedUserId,
        user,
        n,
        offset,
        sort,
        order,
        releaseStatus
    } satisfies VrchatAvatarListByUserInput;
    const response = unwrapVrchatAvatarResponse<AvatarRecord[]>(
        await commands.appVrchatAvatarListByUserGet(input),
        'avatars'
    );
    return Array.isArray(response.json)
        ? response.json.map(asShapedProfile)
        : [];
}

export async function getAllAvatarsByUser({
    userId,
    user = '',
    sort = 'updated',
    order = 'descending',
    releaseStatus = 'all'
}: Omit<AvatarListOptions, 'n' | 'offset'> = {}): Promise<
    AvatarProfileRecord[]
> {
    return collectPages(({ n, offset }) =>
        getAvatarsByUser({
            userId,
            user,
            n,
            offset,
            sort,
            order,
            releaseStatus
        })
    );
}

export async function getAvatarStyles({
    force = false
}: AvatarStylesInput = {}): Promise<AvatarStyleRecord[]> {
    return fetchCachedData({
        queryKey: queryKeys.avatarStyles(DEFAULT_VRCHAT_API_ENDPOINT),
        policy: entityQueryPolicies.avatarStyles,
        force,
        queryFn: async () => {
            const response = unwrapVrchatAvatarResponse<AvatarStyleRecord[]>(
                await commands.appVrchatAvatarStylesGet(),
                'avatarStyles'
            );
            return Array.isArray(response.json) ? response.json : [];
        }
    });
}
