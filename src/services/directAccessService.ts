import { commands, type DirectAccessTarget } from '@/platform/tauri/bindings';
import vrchatInstanceRepository from '@/repositories/vrchatInstanceRepository';
import {
    openAvatarDialog,
    openGroupDialog,
    openUserDialog,
    openWorldDialog
} from '@/services/dialogService';
import { openInstanceInGame } from '@/services/instanceActionService';
import { parseLocation } from '@/shared/utils/location';
import { isRecord } from '@/shared/utils/record';
import { normalizeString } from '@/shared/utils/string';
import { useLaunchStore } from '@/state/launchStore';

export type DirectAccessMode = 'open' | 'detect';
type ParsedLocation = ReturnType<typeof parseLocation>;

function buildVrcLaunchUrl(location: string, shortName = '') {
    const normalizedLocation = normalizeString(location);
    const normalizedShortName = normalizeString(shortName);
    let launchUrl = `vrchat://launch?id=${normalizedLocation}`;
    if (normalizedShortName) {
        launchUrl += `&shortName=${normalizedShortName}`;
    }
    return launchUrl;
}

function normalizeLaunchLocation(location: string) {
    const normalizedLocation = normalizeString(location);
    const parsed = parseLocation(normalizedLocation);
    if (parsed.worldId && parsed.instanceId) {
        return {
            location: `${parsed.worldId}:${parsed.instanceId}`,
            parsed
        };
    }
    return {
        location: normalizedLocation,
        parsed
    };
}

function shouldUseProvidedLaunchToken(
    parsed: ParsedLocation,
    shortName: string
) {
    return Boolean(
        shortName &&
        parsed.accessType !== 'public' &&
        parsed.groupAccessType !== 'public'
    );
}

async function resolveInstanceLaunchToken(location: string, shortName = '') {
    const { parsed } = normalizeLaunchLocation(location);
    let launchToken = normalizeString(shortName || parsed.shortName);

    if (shouldUseProvidedLaunchToken(parsed, launchToken)) {
        return launchToken;
    }

    if (parsed.worldId && parsed.instanceId) {
        try {
            const response =
                await vrchatInstanceRepository.getInstanceShortName({
                    worldId: parsed.worldId,
                    instanceId: parsed.instanceId
                });
            launchToken = normalizeString(
                response.json?.shortName || response.json?.secureName
            );
        } catch (error) {
            console.warn(
                'Failed to resolve VRChat launch shortName, falling back to worldId and instanceId:',
                error
            );
        }
    }

    return launchToken;
}

export async function resolveVrcLaunchUrl(location: string, shortName = '') {
    const { location: normalizedLocation, parsed } =
        normalizeLaunchLocation(location);
    const launchToken = await resolveInstanceLaunchToken(
        normalizedLocation,
        shortName || parsed.shortName
    );
    return buildVrcLaunchUrl(normalizedLocation, launchToken);
}

export async function tryOpenLaunchLocation(location: string, shortName = '') {
    const { location: normalizedLocation, parsed } =
        normalizeLaunchLocation(location);
    if (!normalizedLocation || !normalizedLocation.includes(':')) {
        return false;
    }

    return openInstanceInGame(
        normalizedLocation,
        normalizeString(shortName || parsed.shortName)
    );
}

function openDirectAccessTarget(target: DirectAccessTarget): boolean {
    switch (target.kind) {
        case 'user':
            openUserDialog({ userId: target.userId });
            return true;
        case 'avatar':
            openAvatarDialog({ avatarId: target.avatarId });
            return true;
        case 'group':
            openGroupDialog({
                groupId: target.groupId,
                title: target.title || undefined,
                ...(isRecord(target.seed) ? { seedData: target.seed } : {})
            });
            return true;
        case 'world':
            openWorldDialog({
                worldId: target.worldId,
                title: target.title || undefined
            });
            if (target.launch) {
                useLaunchStore
                    .getState()
                    .showLaunchDialog(
                        target.launch.location,
                        target.launch.shortName,
                        target.launch.launchToken
                    );
            }
            return true;
        default:
            // short names and group codes the lookup could not resolve
            return false;
    }
}

/**
 * Opens what pasted text points at (ids, VRChat / VRCX-0 links, short names,
 * group codes). Parsing and lookups run in Rust (`app__direct_access_resolve`);
 * `detect` only reports whether the text is openable, without lookups.
 */
export async function directAccessParse(
    input: unknown,
    mode: DirectAccessMode = 'open'
) {
    const value = normalizeString(input).trim();
    if (!value) {
        return false;
    }
    const resolution = await commands.appDirectAccessResolve(
        value,
        mode === 'open'
    );
    if (mode === 'detect') {
        return resolution.detected;
    }
    return resolution.target
        ? openDirectAccessTarget(resolution.target)
        : false;
}
