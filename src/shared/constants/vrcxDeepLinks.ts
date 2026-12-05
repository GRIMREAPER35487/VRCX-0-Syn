import { isAvatarId, isWorldId } from './vrchatIds';

export const VRCX_OPEN_RELAY_ORIGIN = 'https://open.vrcx-0.dev';

export interface VrcxInstanceLink {
    worldId: string;
    instanceId: string;
    shortName: string;
    launchToken?: string;
}

export function isVrcxInstanceLink(input: VrcxInstanceLink): boolean {
    return (
        isWorldId(input.worldId) &&
        input.worldId === input.worldId.trim() &&
        Boolean(input.instanceId) &&
        !/[\s:/?#&]/.test(input.instanceId) &&
        !/\s/.test(input.shortName + (input.launchToken || '')) &&
        !Array.from(
            input.instanceId + input.shortName + (input.launchToken || '')
        ).some((character) => {
            const code = character.charCodeAt(0);
            return code < 32 || (code >= 127 && code <= 159);
        })
    );
}

export function vrcxInstanceDeepLink(input: VrcxInstanceLink): string {
    if (!isVrcxInstanceLink(input)) {
        return '';
    }
    const params = new URLSearchParams({ instanceId: input.instanceId });
    if (input.shortName) {
        params.set('shortName', input.shortName);
    }
    if (input.launchToken) params.set('launchToken', input.launchToken);
    return `${VRCX_OPEN_RELAY_ORIGIN}/instance/${input.worldId}?${params}`;
}

function entityRelayLink(entity: 'avatar' | 'world', entityId: string): string {
    return `${VRCX_OPEN_RELAY_ORIGIN}/${entity}/${entityId.trim()}`;
}

export function vrcxWorldDeepLink(worldId: string): string {
    return isWorldId(worldId) ? entityRelayLink('world', worldId) : '';
}

export function vrcxAvatarDeepLink(avatarId: string): string {
    return isAvatarId(avatarId) ? entityRelayLink('avatar', avatarId) : '';
}
